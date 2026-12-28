use super::*;

impl EvalCtx<'_> {
    pub(super) fn eval_expr(&mut self, expr: &syn::Expr) -> Result<Value, DslEvalError> {
        match expr {
            syn::Expr::Lit(expr_lit) => self.eval_lit(&expr_lit.lit, expr_lit.span()),
            syn::Expr::Paren(p) => self.eval_expr(&p.expr),
            syn::Expr::Group(g) => self.eval_expr(&g.expr),
            syn::Expr::Reference(r) => {
                if r.mutability.is_some() {
                    return Err(self
                        .source
                        .err(r.span(), "mutable references `&mut` are not supported"));
                }
                self.eval_expr(&r.expr)
            }
            syn::Expr::Unary(u) => self.eval_unary(u),
            syn::Expr::Binary(b) => self.eval_binary(b),
            syn::Expr::Cast(c) => self.eval_cast(c),
            syn::Expr::Path(p) => self.eval_path(p),
            syn::Expr::Call(c) => self.eval_call_dispatch(c),
            syn::Expr::MethodCall(m) => self.eval_method_call(m),
            syn::Expr::Field(f) => self.eval_field_access(f),
            syn::Expr::Struct(s) => self.eval_struct(s),
            syn::Expr::If(i) => self.eval_if_expr(i),
            syn::Expr::Tuple(t) => {
                let mut items = Vec::with_capacity(t.elems.len());
                for elem in &t.elems {
                    items.push(self.eval_expr(elem)?);
                }
                Ok(Value::Tuple(items))
            }
            syn::Expr::Array(a) => {
                let mut items = Vec::with_capacity(a.elems.len());
                for elem in &a.elems {
                    items.push(self.eval_expr(elem)?);
                }
                Ok(Value::Array(items))
            }
            syn::Expr::Repeat(r) => {
                let elem = self.eval_expr(&r.expr)?;
                let len_val = self.eval_expr(&r.len)?;
                let count = expect_usize(&len_val, r.len.span(), self.source)?;
                if count > MAX_LOOP_ITERATIONS {
                    return Err(self.source.err(
                        r.span(),
                        format!("array repeat length `{count}` exceeds safety cap"),
                    ));
                }
                Ok(Value::Array(vec![elem; count]))
            }
            syn::Expr::Block(b) => self.eval_block(&b.block),
            syn::Expr::ForLoop(f) => self.eval_for_loop(f),
            syn::Expr::Assign(a) => self.eval_assign(a),
            syn::Expr::Try(t) => self.eval_expr(&t.expr),
            syn::Expr::Macro(m) => self.eval_macro(&m.mac),
            syn::Expr::Return(r) => {
                let val = if let Some(inner) = &r.expr {
                    self.eval_expr(inner)?
                } else {
                    Value::Unit
                };
                self.pending_return = Some(val.clone());
                Ok(val)
            }
            other => Err(self.source.err(
                other.span(),
                "unsupported Rust expression in cadio-design DSL",
            )),
        }
    }

    #[inline(never)]
    fn eval_call_dispatch(&mut self, c: &syn::ExprCall) -> Result<Value, DslEvalError> {
        if let Some(val) = self.try_eval_pmi_call(c)? {
            Ok(val)
        } else if let Some(val) = self.try_eval_advanced_assembly_call(c)? {
            Ok(val)
        } else {
            self.eval_call(c)
        }
    }

    #[inline(never)]
    fn eval_lit(&self, lit: &syn::Lit, span: Span) -> Result<Value, DslEvalError> {
        match lit {
            syn::Lit::Float(f) => {
                let value: f64 = f.base10_parse().map_err(|err| {
                    self.source
                        .err(span, format!("invalid float literal: {err}"))
                })?;
                if !value.is_finite() {
                    return Err(self
                        .source
                        .err(span, "non-finite float literal is not allowed"));
                }
                let (byte_start, byte_end) = self.source.span_range(span);
                let line = self.source.line_col(span).0;
                let expr_text = self.source.slice(span).trim().to_owned();
                Ok(Value::Scalar(TrackedScalar {
                    value: clean_zero(value),
                    origin: match self.active_loop() {
                        Some(loop_line) => ScalarOrigin::Loop {
                            loop_line,
                            expr: expr_text.clone(),
                        },
                        None => ScalarOrigin::DirectLiteral {
                            line,
                            byte_start,
                            byte_end,
                        },
                    },
                    model_expr: Some(fmt_rust_float(clean_zero(value))),
                    refs_param: false,
                }))
            }
            syn::Lit::Int(i) => {
                let value: i64 = i.base10_parse().map_err(|err| {
                    self.source
                        .err(span, format!("invalid integer literal: {err}"))
                })?;
                let (byte_start, byte_end) = self.source.span_range(span);
                let line = self.source.line_col(span).0;
                Ok(Value::Int {
                    value,
                    span_line: line,
                    byte_start,
                    byte_end,
                    is_literal: true,
                    from_loop: self.active_loop(),
                    expr_text: self.source.slice(span).trim().to_owned(),
                })
            }
            syn::Lit::Str(s) => Ok(Value::Str(s.value())),
            syn::Lit::Char(c) => Ok(Value::Char(c.value())),
            syn::Lit::Bool(b) => Ok(Value::Bool(b.value)),
            other => Err(self
                .source
                .err(other.span(), "unsupported literal kind in cadio-design DSL")),
        }
    }

    #[inline(never)]
    fn eval_unary(&mut self, u: &syn::ExprUnary) -> Result<Value, DslEvalError> {
        match u.op {
            syn::UnOp::Neg(_) => {
                // Keep `-12.5` (direct unary negation of a numeric literal) as DirectLiteral
                // whose byte range spans the `-` sign too.
                if let syn::Expr::Lit(expr_lit) = u.expr.as_ref() {
                    match &expr_lit.lit {
                        syn::Lit::Float(f) => {
                            let mag: f64 = f.base10_parse().map_err(|err| {
                                self.source
                                    .err(u.span(), format!("invalid float literal: {err}"))
                            })?;
                            let value = clean_zero(-mag);
                            if !value.is_finite() {
                                return Err(self.source.err(u.span(), "non-finite float"));
                            }
                            let (byte_start, byte_end) = self.source.span_range(u.span());
                            let line = self.source.line_col(u.span()).0;
                            let expr_text = self.source.slice(u.span()).trim().to_owned();
                            return Ok(Value::Scalar(TrackedScalar {
                                value,
                                origin: match self.active_loop() {
                                    Some(loop_line) => ScalarOrigin::Loop {
                                        loop_line,
                                        expr: expr_text,
                                    },
                                    None => ScalarOrigin::DirectLiteral {
                                        line,
                                        byte_start,
                                        byte_end,
                                    },
                                },
                                model_expr: Some(fmt_rust_float(value)),
                                refs_param: false,
                            }));
                        }
                        syn::Lit::Int(i) => {
                            let mag: i64 = i.base10_parse().map_err(|err| {
                                self.source
                                    .err(u.span(), format!("invalid integer literal: {err}"))
                            })?;
                            let value = mag.checked_neg().ok_or_else(|| {
                                self.source.err(u.span(), "integer negation overflow")
                            })?;
                            let (byte_start, byte_end) = self.source.span_range(u.span());
                            let line = self.source.line_col(u.span()).0;
                            return Ok(Value::Int {
                                value,
                                span_line: line,
                                byte_start,
                                byte_end,
                                is_literal: true,
                                from_loop: self.active_loop(),
                                expr_text: self.source.slice(u.span()).trim().to_owned(),
                            });
                        }
                        _ => {}
                    }
                }
                let inner = self.eval_expr(&u.expr)?;
                match inner {
                    Value::Scalar(s) => {
                        let line = self.source.line_col(u.span()).0;
                        let expr_text = self.source.slice(u.span()).trim().to_owned();
                        let model_expr = s.model_expr.as_deref().map(|m| format!("-({m})"));
                        Ok(Value::Scalar(TrackedScalar {
                            value: clean_zero(-s.value),
                            origin: self.formula_or_loop(expr_text, line),
                            model_expr,
                            refs_param: s.refs_param,
                        }))
                    }
                    Value::LengthMm(s) => {
                        let line = self.source.line_col(u.span()).0;
                        let expr_text = self.source.slice(u.span()).trim().to_owned();
                        let model_expr = s.model_expr.as_deref().map(|m| format!("-({m})"));
                        Ok(Value::LengthMm(TrackedScalar {
                            value: clean_zero(-s.value),
                            origin: self.formula_or_loop(expr_text, line),
                            model_expr,
                            refs_param: s.refs_param,
                        }))
                    }
                    Value::AngleDeg(s) => {
                        let line = self.source.line_col(u.span()).0;
                        let expr_text = self.source.slice(u.span()).trim().to_owned();
                        let model_expr = s.model_expr.as_deref().map(|m| format!("-({m})"));
                        Ok(Value::AngleDeg(TrackedScalar {
                            value: clean_zero(-s.value),
                            origin: self.formula_or_loop(expr_text, line),
                            model_expr,
                            refs_param: s.refs_param,
                        }))
                    }
                    Value::Int { value, .. } => {
                        let negated = value.checked_neg().ok_or_else(|| {
                            self.source.err(u.span(), "integer negation overflow")
                        })?;
                        let (byte_start, byte_end) = self.source.span_range(u.span());
                        Ok(Value::Int {
                            value: negated,
                            span_line: self.source.line_col(u.span()).0,
                            byte_start,
                            byte_end,
                            is_literal: false,
                            from_loop: self.active_loop(),
                            expr_text: self.source.slice(u.span()).trim().to_owned(),
                        })
                    }
                    _ => Err(self
                        .source
                        .err(u.span(), "unary `-` requires a numeric operand")),
                }
            }
            syn::UnOp::Not(_) => match self.eval_expr(&u.expr)? {
                Value::Bool(b) => Ok(Value::Bool(!b)),
                _ => Err(self
                    .source
                    .err(u.span(), "unary `!` requires a boolean operand")),
            },
            _ => Err(self
                .source
                .err(u.span(), "unsupported unary operator in cadio-design DSL")),
        }
    }

    fn eval_binary(&mut self, b: &syn::ExprBinary) -> Result<Value, DslEvalError> {
        // Short-circuiting logical operators must evaluate `rhs` lazily.
        match b.op {
            syn::BinOp::And(_) => {
                let lhs = self.eval_expr(&b.left)?;
                let l = expect_bool(&lhs, b.left.span(), self.source)?;
                if !l {
                    return Ok(Value::Bool(false));
                }
                let rhs = self.eval_expr(&b.right)?;
                let r = expect_bool(&rhs, b.right.span(), self.source)?;
                return Ok(Value::Bool(r));
            }
            syn::BinOp::Or(_) => {
                let lhs = self.eval_expr(&b.left)?;
                let l = expect_bool(&lhs, b.left.span(), self.source)?;
                if l {
                    return Ok(Value::Bool(true));
                }
                let rhs = self.eval_expr(&b.right)?;
                let r = expect_bool(&rhs, b.right.span(), self.source)?;
                return Ok(Value::Bool(r));
            }
            _ => {}
        }

        let lhs = self.eval_expr(&b.left)?;
        let rhs = self.eval_expr(&b.right)?;
        let span = b.span();
        let line = self.source.line_col(span).0;
        let expr_text = self.source.slice(span).trim().to_owned();

        // Comparison operators across ints, floats, lengths, angles, bools, and strings.
        if matches!(
            b.op,
            syn::BinOp::Eq(_)
                | syn::BinOp::Ne(_)
                | syn::BinOp::Lt(_)
                | syn::BinOp::Le(_)
                | syn::BinOp::Gt(_)
                | syn::BinOp::Ge(_)
        ) {
            return eval_comparison(&b.op, &lhs, &rhs, span, self.source);
        }

        match (lhs, rhs) {
            (Value::LengthMm(l), Value::LengthMm(r)) => {
                let (val, op_ch) = match b.op {
                    syn::BinOp::Add(_) => (l.value + r.value, '+'),
                    syn::BinOp::Sub(_) => (l.value - r.value, '-'),
                    _ => {
                        return Err(self.source.err(
                            span,
                            "lengths only support `+` and `-` with another length of the same unit",
                        ));
                    }
                };
                if !val.is_finite() {
                    return Err(self.source.err(span, "non-finite length arithmetic result"));
                }
                let model_expr = match (&l.model_expr, &r.model_expr) {
                    (Some(a), Some(c)) => Some(format!("({a}) {op_ch} ({c})")),
                    _ => None,
                };
                Ok(Value::LengthMm(TrackedScalar {
                    value: clean_zero(val),
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: l.refs_param || r.refs_param,
                }))
            }
            (Value::LengthMm(l), Value::Scalar(r)) => {
                let (val, op_ch) = match b.op {
                    syn::BinOp::Mul(_) => (l.value * r.value, '*'),
                    syn::BinOp::Div(_) => {
                        if r.value == 0.0 {
                            return Err(self.source.err(span, "division by zero"));
                        }
                        (l.value / r.value, '/')
                    }
                    _ => {
                        return Err(self
                            .source
                            .err(span, "unsupported operator between `Length` and `f64`"));
                    }
                };
                if !val.is_finite() {
                    return Err(self.source.err(span, "non-finite length arithmetic result"));
                }
                let model_expr = match (&l.model_expr, &r.model_expr) {
                    (Some(a), Some(c)) => Some(join_model_binop(op_ch, a, c)),
                    _ => None,
                };
                Ok(Value::LengthMm(TrackedScalar {
                    value: clean_zero(val),
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: l.refs_param || r.refs_param,
                }))
            }
            (Value::Scalar(l), Value::LengthMm(r)) => {
                let syn::BinOp::Mul(_) = b.op else {
                    return Err(self
                        .source
                        .err(span, "unsupported operator between `f64` and `Length`"));
                };
                let val = l.value * r.value;
                if !val.is_finite() {
                    return Err(self.source.err(span, "non-finite length arithmetic result"));
                }
                let model_expr = match (&l.model_expr, &r.model_expr) {
                    (Some(a), Some(c)) => Some(join_model_binop('*', a, c)),
                    _ => None,
                };
                Ok(Value::LengthMm(TrackedScalar {
                    value: clean_zero(val),
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: l.refs_param || r.refs_param,
                }))
            }
            (Value::AngleDeg(l), Value::AngleDeg(r)) => {
                let (val, op_ch) = match b.op {
                    syn::BinOp::Add(_) => (l.value + r.value, '+'),
                    syn::BinOp::Sub(_) => (l.value - r.value, '-'),
                    _ => {
                        return Err(self
                            .source
                            .err(span, "angles only support `+` and `-` with another `Angle`"));
                    }
                };
                if !val.is_finite() {
                    return Err(self.source.err(span, "non-finite angle arithmetic result"));
                }
                let model_expr = match (&l.model_expr, &r.model_expr) {
                    (Some(a), Some(c)) => Some(join_model_binop(op_ch, a, c)),
                    _ => None,
                };
                Ok(Value::AngleDeg(TrackedScalar {
                    value: clean_zero(val),
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: l.refs_param || r.refs_param,
                }))
            }
            (Value::AngleDeg(l), Value::Scalar(r)) => {
                let (val, op_ch) = match b.op {
                    syn::BinOp::Mul(_) => (l.value * r.value, '*'),
                    syn::BinOp::Div(_) => {
                        if r.value == 0.0 {
                            return Err(self.source.err(span, "division by zero"));
                        }
                        (l.value / r.value, '/')
                    }
                    _ => {
                        return Err(self
                            .source
                            .err(span, "unsupported operator between `Angle` and `f64`"));
                    }
                };
                if !val.is_finite() {
                    return Err(self.source.err(span, "non-finite angle arithmetic result"));
                }
                let model_expr = match (&l.model_expr, &r.model_expr) {
                    (Some(a), Some(c)) => Some(join_model_binop(op_ch, a, c)),
                    _ => None,
                };
                Ok(Value::AngleDeg(TrackedScalar {
                    value: clean_zero(val),
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: l.refs_param || r.refs_param,
                }))
            }
            (Value::Scalar(l), Value::AngleDeg(r)) => {
                let syn::BinOp::Mul(_) = b.op else {
                    return Err(self
                        .source
                        .err(span, "unsupported operator between `f64` and `Angle`"));
                };
                let val = l.value * r.value;
                if !val.is_finite() {
                    return Err(self.source.err(span, "non-finite angle arithmetic result"));
                }
                let model_expr = match (&l.model_expr, &r.model_expr) {
                    (Some(a), Some(c)) => Some(join_model_binop('*', a, c)),
                    _ => None,
                };
                Ok(Value::AngleDeg(TrackedScalar {
                    value: clean_zero(val),
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: l.refs_param || r.refs_param,
                }))
            }
            (
                Value::Int {
                    value: l,
                    from_loop: fl,
                    ..
                },
                Value::Int {
                    value: r,
                    from_loop: fr,
                    ..
                },
            ) => {
                let res = match b.op {
                    syn::BinOp::Add(_) => l.checked_add(r),
                    syn::BinOp::Sub(_) => l.checked_sub(r),
                    syn::BinOp::Mul(_) => l.checked_mul(r),
                    syn::BinOp::Div(_) => {
                        if r == 0 {
                            return Err(self.source.err(span, "integer division by zero"));
                        }
                        l.checked_div(r)
                    }
                    syn::BinOp::Rem(_) => {
                        if r == 0 {
                            return Err(self.source.err(span, "integer remainder by zero"));
                        }
                        l.checked_rem(r)
                    }
                    _ => {
                        return Err(self
                            .source
                            .err(span, "unsupported binary operator on integers"));
                    }
                }
                .ok_or_else(|| self.source.err(span, "integer arithmetic overflow"))?;
                let (byte_start, byte_end) = self.source.span_range(span);
                Ok(Value::Int {
                    value: res,
                    span_line: line,
                    byte_start,
                    byte_end,
                    is_literal: false,
                    from_loop: self.active_loop().or(fl).or(fr),
                    expr_text,
                })
            }
            (Value::Scalar(l), Value::Scalar(r)) => {
                let (val, op_ch) = match b.op {
                    syn::BinOp::Add(_) => (l.value + r.value, '+'),
                    syn::BinOp::Sub(_) => (l.value - r.value, '-'),
                    syn::BinOp::Mul(_) => (l.value * r.value, '*'),
                    syn::BinOp::Div(_) => {
                        if r.value == 0.0 {
                            return Err(self.source.err(span, "division by zero"));
                        }
                        (l.value / r.value, '/')
                    }
                    _ => {
                        return Err(self
                            .source
                            .err(span, "unsupported binary operator on floats"));
                    }
                };
                if !val.is_finite() {
                    return Err(self.source.err(span, "non-finite floating-point result"));
                }
                let model_expr = match (&l.model_expr, &r.model_expr) {
                    (Some(a), Some(c)) => Some(join_model_binop(op_ch, a, c)),
                    _ => None,
                };
                Ok(Value::Scalar(TrackedScalar {
                    value: clean_zero(val),
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: l.refs_param || r.refs_param,
                }))
            }
            _ => Err(self.source.err(
                span,
                "mismatched or unsupported operand types in binary expression",
            )),
        }
    }

    fn eval_cast(&mut self, c: &syn::ExprCast) -> Result<Value, DslEvalError> {
        let val = self.eval_expr(&c.expr)?;
        let ty_str = path_or_type_name(&c.ty);
        let span = c.span();
        let line = self.source.line_col(span).0;
        let expr_text = self.source.slice(span).trim().to_owned();
        match ty_str.as_str() {
            "f64" | "f32" => match val {
                Value::Int {
                    value, from_loop, ..
                } => Ok(Value::Scalar(TrackedScalar {
                    value: clean_zero(value as f64),
                    origin: match self.active_loop().or(from_loop) {
                        Some(loop_line) => ScalarOrigin::Loop {
                            loop_line,
                            expr: expr_text,
                        },
                        None => ScalarOrigin::Formula {
                            expr: expr_text,
                            line,
                        },
                    },
                    model_expr: Some(fmt_rust_float(clean_zero(value as f64))),
                    refs_param: false,
                })),
                Value::Scalar(s) => Ok(Value::Scalar(s)),
                _ => Err(self
                    .source
                    .err(span, format!("cannot cast value to `{ty_str}`"))),
            },
            "usize" | "i64" | "i32" | "u32" | "isize" => match val {
                Value::Int { .. } => Ok(val),
                Value::Scalar(s) => {
                    let (byte_start, byte_end) = self.source.span_range(span);
                    Ok(Value::Int {
                        value: s.value as i64,
                        span_line: line,
                        byte_start,
                        byte_end,
                        is_literal: false,
                        from_loop: self.active_loop(),
                        expr_text,
                    })
                }
                _ => Err(self
                    .source
                    .err(span, format!("cannot cast value to `{ty_str}`"))),
            },
            _ => Err(self
                .source
                .err(c.ty.span(), format!("unsupported cast target `{ty_str}`"))),
        }
    }

    fn eval_path(&self, p: &syn::ExprPath) -> Result<Value, DslEvalError> {
        let joined = path_string(&p.path);
        match joined.as_str() {
            "std::f64::consts::PI" | "core::f64::consts::PI" | "f64::consts::PI" | "PI" | "pi" => {
                let line = self.source.line_col(p.span()).0;
                return Ok(Value::Scalar(TrackedScalar {
                    value: std::f64::consts::PI,
                    origin: self.formula_or_loop(joined, line),
                    model_expr: Some("PI".to_owned()),
                    refs_param: false,
                }));
            }
            "Plane::XY" | "cadio_design::Plane::XY" => return Ok(Value::Plane(Plane::XY)),
            "Plane::XZ" | "cadio_design::Plane::XZ" => return Ok(Value::Plane(Plane::XZ)),
            "Plane::YZ" | "cadio_design::Plane::YZ" => return Ok(Value::Plane(Plane::YZ)),
            "Axis3D::X" | "cadio_design::Axis3D::X" | "cadio_model::Axis3D::X" => {
                return Ok(Value::Axis3D(cadio_model::Axis3D::X));
            }
            "Axis3D::Y" | "cadio_design::Axis3D::Y" | "cadio_model::Axis3D::Y" => {
                return Ok(Value::Axis3D(cadio_model::Axis3D::Y));
            }
            "Axis3D::Z" | "cadio_design::Axis3D::Z" | "cadio_model::Axis3D::Z" => {
                return Ok(Value::Axis3D(cadio_model::Axis3D::Z));
            }
            "None" | "Option::None" | "std::option::Option::None" => {
                return Ok(Value::Option(None));
            }
            "DefeatureMode::Holes"
            | "cadio_model::commands::DefeatureMode::Holes"
            | "cadio_design::DefeatureMode::Holes" => {
                return Ok(Value::DefeatureMode(DefeatureMode::Holes));
            }
            "DefeatureMode::Chamfers"
            | "cadio_model::commands::DefeatureMode::Chamfers"
            | "cadio_design::DefeatureMode::Chamfers" => {
                return Ok(Value::DefeatureMode(DefeatureMode::Chamfers));
            }
            "DefeatureMode::Pockets"
            | "cadio_model::commands::DefeatureMode::Pockets"
            | "cadio_design::DefeatureMode::Pockets" => {
                return Ok(Value::DefeatureMode(DefeatureMode::Pockets));
            }
            "DefeatureMode::Faces"
            | "cadio_model::commands::DefeatureMode::Faces"
            | "cadio_design::DefeatureMode::Faces" => {
                return Ok(Value::DefeatureMode(DefeatureMode::Faces));
            }
            "PartitionKeepMode::AllVolumes"
            | "cadio_model::commands::PartitionKeepMode::AllVolumes"
            | "cadio_design::PartitionKeepMode::AllVolumes" => {
                return Ok(Value::PartitionKeepMode(PartitionKeepMode::AllVolumes));
            }
            "PartitionKeepMode::OnlyVolumes"
            | "cadio_model::commands::PartitionKeepMode::OnlyVolumes"
            | "cadio_design::PartitionKeepMode::OnlyVolumes" => {
                return Ok(Value::PartitionKeepMode(PartitionKeepMode::OnlyVolumes));
            }
            "PartitionKeepMode::Sheets"
            | "cadio_model::commands::PartitionKeepMode::Sheets"
            | "cadio_design::PartitionKeepMode::Sheets" => {
                return Ok(Value::PartitionKeepMode(PartitionKeepMode::Sheets));
            }
            "PartitionKeepMode::Wires"
            | "cadio_model::commands::PartitionKeepMode::Wires"
            | "cadio_design::PartitionKeepMode::Wires" => {
                return Ok(Value::PartitionKeepMode(PartitionKeepMode::Wires));
            }
            "BlendContinuityMode::G1"
            | "cadio_model::commands::BlendContinuityMode::G1"
            | "cadio_design::BlendContinuityMode::G1" => {
                return Ok(Value::BlendContinuityMode(BlendContinuityMode::G1));
            }
            "BlendContinuityMode::G2"
            | "cadio_model::commands::BlendContinuityMode::G2"
            | "cadio_design::BlendContinuityMode::G2" => {
                return Ok(Value::BlendContinuityMode(BlendContinuityMode::G2));
            }
            "Axis::X" | "cadio_model::Axis::X" | "cadio_design::Axis::X" => {
                return Ok(Value::Axis(crate::anchor::Axis::X));
            }
            "Axis::Y" | "cadio_model::Axis::Y" | "cadio_design::Axis::Y" => {
                return Ok(Value::Axis(crate::anchor::Axis::Y));
            }
            "Axis::Z" | "cadio_model::Axis::Z" | "cadio_design::Axis::Z" => {
                return Ok(Value::Axis(crate::anchor::Axis::Z));
            }
            "Axis::NegX" | "cadio_design::Axis::NegX" => {
                return Ok(Value::Axis(crate::anchor::Axis::NegX));
            }
            "Axis::NegY" | "cadio_design::Axis::NegY" => {
                return Ok(Value::Axis(crate::anchor::Axis::NegY));
            }
            "Axis::NegZ" | "cadio_design::Axis::NegZ" => {
                return Ok(Value::Axis(crate::anchor::Axis::NegZ));
            }
            "Process::Fdm" | "cadio_design::Process::Fdm" => {
                return Ok(Value::Process(Process::Fdm));
            }
            "Process::Sla" | "cadio_design::Process::Sla" => {
                return Ok(Value::Process(Process::Sla));
            }
            "Process::Sls" | "cadio_design::Process::Sls" => {
                return Ok(Value::Process(Process::Sls));
            }
            "SurfaceKindFilter::Plane"
            | "cadio_model::SurfaceKindFilter::Plane"
            | "cadio_design::SurfaceKindFilter::Plane" => {
                return Ok(Value::SurfaceKindFilter(
                    cadio_model::SurfaceKindFilter::Plane,
                ));
            }
            "SurfaceKindFilter::Cylinder"
            | "cadio_model::SurfaceKindFilter::Cylinder"
            | "cadio_design::SurfaceKindFilter::Cylinder" => {
                return Ok(Value::SurfaceKindFilter(
                    cadio_model::SurfaceKindFilter::Cylinder,
                ));
            }
            "SurfaceKindFilter::Cone"
            | "cadio_model::SurfaceKindFilter::Cone"
            | "cadio_design::SurfaceKindFilter::Cone" => {
                return Ok(Value::SurfaceKindFilter(
                    cadio_model::SurfaceKindFilter::Cone,
                ));
            }
            "SurfaceKindFilter::Sphere"
            | "cadio_model::SurfaceKindFilter::Sphere"
            | "cadio_design::SurfaceKindFilter::Sphere" => {
                return Ok(Value::SurfaceKindFilter(
                    cadio_model::SurfaceKindFilter::Sphere,
                ));
            }
            "SurfaceKindFilter::Torus"
            | "cadio_model::SurfaceKindFilter::Torus"
            | "cadio_design::SurfaceKindFilter::Torus" => {
                return Ok(Value::SurfaceKindFilter(
                    cadio_model::SurfaceKindFilter::Torus,
                ));
            }
            "SurfaceKindFilter::Nurbs"
            | "cadio_model::SurfaceKindFilter::Nurbs"
            | "cadio_design::SurfaceKindFilter::Nurbs" => {
                return Ok(Value::SurfaceKindFilter(
                    cadio_model::SurfaceKindFilter::Nurbs,
                ));
            }
            "Sense::Forward" | "cadio_model::Sense::Forward" => {
                return Ok(Value::Sense(Sense::Forward));
            }
            "Sense::Reversed" | "cadio_model::Sense::Reversed" => {
                return Ok(Value::Sense(Sense::Reversed));
            }
            _ => {}
        }
        if let Some(material) = parse_material_path(&joined) {
            return Ok(Value::Material(material.as_str().to_owned()));
        }
        if let Some(standard_val) = self.try_eval_standard_path(&joined) {
            return Ok(standard_val);
        }
        if let Some(pmi_val) = self.try_eval_pmi_path(&joined) {
            return Ok(pmi_val);
        }
        match strip_mate_prefix(&joined) {
            "MateKind::Coincident" => return Ok(Value::MateKind(TrackedMateKind::Coincident)),
            "MateKind::Concentric" => return Ok(Value::MateKind(TrackedMateKind::Concentric)),
            "MateKind::Parallel" => return Ok(Value::MateKind(TrackedMateKind::Parallel)),
            "MateKind::Perpendicular" => {
                return Ok(Value::MateKind(TrackedMateKind::Perpendicular));
            }
            "MateKind::FreeRevolute" => {
                return Ok(Value::MateKind(TrackedMateKind::FreeRevolute));
            }
            "MateKind::FreeSlider" => {
                return Ok(Value::MateKind(TrackedMateKind::FreeSlider));
            }
            "JointKind::Miter" | "cadio_design::JointKind::Miter" => {
                return Ok(Value::JointKind(crate::weldment::JointKind::Miter));
            }
            "JointKind::Butt" | "cadio_design::JointKind::Butt" => {
                return Ok(Value::JointKind(crate::weldment::JointKind::Butt));
            }
            "JointKind::Cope" | "cadio_design::JointKind::Cope" => {
                return Ok(Value::JointKind(crate::weldment::JointKind::Cope));
            }
            "WeldStandard::AwsA24"
            | "cadio_design::WeldStandard::AwsA24"
            | "cadio_model::WeldStandard::AwsA24" => {
                return Ok(Value::WeldStandard(cadio_model::WeldStandard::AwsA24));
            }
            "WeldStandard::Iso2553"
            | "cadio_design::WeldStandard::Iso2553"
            | "cadio_model::WeldStandard::Iso2553" => {
                return Ok(Value::WeldStandard(cadio_model::WeldStandard::Iso2553));
            }
            "WeldKind::Fillet"
            | "cadio_design::WeldKind::Fillet"
            | "cadio_model::WeldKind::Fillet" => {
                return Ok(Value::WeldKind(cadio_model::WeldKind::Fillet));
            }
            "WeldKind::Groove"
            | "cadio_design::WeldKind::Groove"
            | "cadio_model::WeldKind::Groove" => {
                return Ok(Value::WeldKind(cadio_model::WeldKind::Groove));
            }
            "WeldKind::Butt" | "cadio_design::WeldKind::Butt" | "cadio_model::WeldKind::Butt" => {
                return Ok(Value::WeldKind(cadio_model::WeldKind::Butt));
            }
            "WeldKind::Plug" | "cadio_design::WeldKind::Plug" | "cadio_model::WeldKind::Plug" => {
                return Ok(Value::WeldKind(cadio_model::WeldKind::Plug));
            }
            "WeldKind::Seam" | "cadio_design::WeldKind::Seam" | "cadio_model::WeldKind::Seam" => {
                return Ok(Value::WeldKind(cadio_model::WeldKind::Seam));
            }
            "ReliefKind::Rectangular"
            | "CornerReliefKind::Rectangular"
            | "cadio_design::ReliefKind::Rectangular"
            | "cadio_design::CornerReliefKind::Rectangular"
            | "cadio_model::CornerReliefKind::Rectangular" => {
                return Ok(Value::ReliefKind(
                    cadio_model::CornerReliefKind::Rectangular,
                ));
            }
            "ReliefKind::Obround"
            | "CornerReliefKind::Obround"
            | "cadio_design::ReliefKind::Obround"
            | "cadio_design::CornerReliefKind::Obround"
            | "cadio_model::CornerReliefKind::Obround" => {
                return Ok(Value::ReliefKind(cadio_model::CornerReliefKind::Obround));
            }
            "ReliefKind::Tear"
            | "CornerReliefKind::Tear"
            | "cadio_design::ReliefKind::Tear"
            | "cadio_design::CornerReliefKind::Tear"
            | "cadio_model::CornerReliefKind::Tear" => {
                return Ok(Value::ReliefKind(cadio_model::CornerReliefKind::Tear));
            }
            "BendDirection::Up"
            | "cadio_design::BendDirection::Up"
            | "cadio_model::BendDirection::Up" => {
                return Ok(Value::BendDirection(cadio_model::BendDirection::Up));
            }
            "BendDirection::Down"
            | "cadio_design::BendDirection::Down"
            | "cadio_model::BendDirection::Down" => {
                return Ok(Value::BendDirection(cadio_model::BendDirection::Down));
            }
            "RotaryConvention::Ab"
            | "cadio_design::RotaryConvention::Ab"
            | "cadio_model::RotaryConvention::Ab" => {
                return Ok(Value::RotaryConvention(cadio_model::RotaryConvention::Ab));
            }
            "RotaryConvention::Bc"
            | "cadio_design::RotaryConvention::Bc"
            | "cadio_model::RotaryConvention::Bc" => {
                return Ok(Value::RotaryConvention(cadio_model::RotaryConvention::Bc));
            }
            _ => {}
        }
        if let Some(val) = self.try_eval_surfacing_path(&joined) {
            return Ok(val);
        }
        if let Some(ident) = p.path.get_ident() {
            let name = ident.to_string();
            if let Some(binding) = self.lookup(&name) {
                return Ok(binding.value.clone());
            }
            if let Some(part_name) = self.part_fn_to_name.get(&name) {
                return Ok(Value::PartRef(part_name.clone()));
            }
            return Err(self
                .source
                .err(p.span(), format!("unknown identifier `{name}`")));
        }
        Err(self
            .source
            .err(p.span(), format!("unsupported path `{joined}`")))
    }

    fn eval_for_loop(&mut self, f: &syn::ExprForLoop) -> Result<Value, DslEvalError> {
        let loop_line = self.source.line_col(f.for_token.span).0;
        let items = self.eval_loop_iterable(&f.expr, loop_line)?;
        if items.len() > MAX_LOOP_ITERATIONS {
            return Err(self.source.err(
                f.expr.span(),
                format!(
                    "loop iteration count {} exceeds safety cap ({MAX_LOOP_ITERATIONS})",
                    items.len()
                ),
            ));
        }

        self.loop_stack.push(loop_line);
        let res = (|| -> Result<(), DslEvalError> {
            for item in items {
                self.push_scope();
                self.bind_pattern(&f.pat, item, loop_line, f.expr.span())?;
                self.eval_block(&f.body)?;
                self.pop_scope();
                if self.pending_return.is_some() {
                    break;
                }
            }
            Ok(())
        })();
        self.loop_stack.pop();
        res?;
        Ok(Value::Unit)
    }

    fn eval_loop_iterable(
        &mut self,
        expr: &syn::Expr,
        loop_line: usize,
    ) -> Result<Vec<Value>, DslEvalError> {
        if let syn::Expr::Range(range) = expr {
            let Some(start_expr) = &range.start else {
                return Err(self
                    .source
                    .err(range.span(), "open-start range `..end` is not supported"));
            };
            let Some(end_expr) = &range.end else {
                return Err(self
                    .source
                    .err(range.span(), "unbounded range `start..` is not supported"));
            };
            let start_val = self.eval_expr(start_expr)?;
            let end_val = self.eval_expr(end_expr)?;
            let start = expect_i64(&start_val, start_expr.span(), self.source)?;
            let end = expect_i64(&end_val, end_expr.span(), self.source)?;
            let inclusive = matches!(range.limits, syn::RangeLimits::Closed(_));
            let count = if inclusive {
                if end < start {
                    0
                } else {
                    (end - start).saturating_add(1) as usize
                }
            } else if end <= start {
                0
            } else {
                (end - start) as usize
            };
            if count > MAX_LOOP_ITERATIONS {
                return Err(self.source.err(
                    range.span(),
                    format!("loop range has {count} iterations (max {MAX_LOOP_ITERATIONS})"),
                ));
            }
            let iter: Box<dyn Iterator<Item = i64>> = if inclusive {
                Box::new(start..=end)
            } else {
                Box::new(start..end)
            };
            let values = iter
                .map(|v| Value::Int {
                    value: v,
                    span_line: loop_line,
                    byte_start: 0,
                    byte_end: 0,
                    is_literal: false,
                    from_loop: Some(loop_line),
                    expr_text: v.to_string(),
                })
                .collect();
            return Ok(values);
        }

        let val = self.eval_expr(expr)?;
        match val {
            Value::Array(items) => Ok(items
                .into_iter()
                .map(|item| mark_value_from_loop(item, loop_line))
                .collect()),
            _ => Err(self.source.err(
                expr.span(),
                "`for` loop expects an integer range (`a..b`, `a..=b`) or array literal `[...]`",
            )),
        }
    }

    fn eval_assign(&mut self, a: &syn::ExprAssign) -> Result<Value, DslEvalError> {
        let syn::Expr::Path(p) = a.left.as_ref() else {
            return Err(self.source.err(
                a.left.span(),
                "only simple variable assignment `var = expr` is supported",
            ));
        };
        let Some(ident) = p.path.get_ident() else {
            return Err(self
                .source
                .err(a.left.span(), "assignment target must be a local variable"));
        };
        let name = ident.to_string();
        let val = self.eval_expr(&a.right)?;
        let line = self.source.line_col(a.span()).0;
        let expr_text = self.source.slice(a.right.span()).trim().to_owned();
        let updated = match val {
            Value::Scalar(s) => Value::Scalar(TrackedScalar {
                value: s.value,
                origin: self.formula_or_loop(expr_text, line),
                model_expr: s.model_expr,
                refs_param: s.refs_param,
            }),
            Value::LengthMm(s) => Value::LengthMm(TrackedScalar {
                value: s.value,
                origin: self.formula_or_loop(expr_text, line),
                model_expr: s.model_expr,
                refs_param: s.refs_param,
            }),
            Value::AngleDeg(s) => Value::AngleDeg(TrackedScalar {
                value: s.value,
                origin: self.formula_or_loop(expr_text, line),
                model_expr: s.model_expr,
                refs_param: s.refs_param,
            }),
            other => other,
        };
        self.update_var(&name, updated, a.left.span())?;
        Ok(Value::Unit)
    }

    pub(super) fn eval_macro(&mut self, mac: &syn::Macro) -> Result<Value, DslEvalError> {
        let name = path_string(&mac.path);
        match name.as_str() {
            "format" | "std::format" => self.eval_format_macro(mac),
            "vec" | "std::vec" => self.eval_vec_macro(mac),
            _ => Err(self
                .source
                .err(mac.span(), format!("unsupported macro `{name}!`"))),
        }
    }

    fn eval_vec_macro(&mut self, mac: &syn::Macro) -> Result<Value, DslEvalError> {
        struct VecArgs {
            items: Vec<syn::Expr>,
            repeat: Option<syn::Expr>,
        }
        impl syn::parse::Parse for VecArgs {
            fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
                if input.is_empty() {
                    return Ok(Self {
                        items: Vec::new(),
                        repeat: None,
                    });
                }
                let first: syn::Expr = input.parse()?;
                if input.peek(syn::Token![;]) {
                    let _: syn::Token![;] = input.parse()?;
                    let count: syn::Expr = input.parse()?;
                    return Ok(Self {
                        items: vec![first],
                        repeat: Some(count),
                    });
                }
                let mut items = vec![first];
                while input.peek(syn::Token![,]) {
                    let _: syn::Token![,] = input.parse()?;
                    if input.is_empty() {
                        break;
                    }
                    items.push(input.parse()?);
                }
                Ok(Self {
                    items,
                    repeat: None,
                })
            }
        }
        let parsed: VecArgs = mac.parse_body().map_err(|err| {
            self.source
                .err(mac.span(), format!("invalid `vec!`: {err}"))
        })?;
        if let Some(count_expr) = parsed.repeat {
            let elem = self.eval_expr(&parsed.items[0])?;
            let count_val = self.eval_expr(&count_expr)?;
            let count = expect_usize(&count_val, count_expr.span(), self.source)?;
            if count > MAX_LOOP_ITERATIONS {
                return Err(self
                    .source
                    .err(mac.span(), format!("`vec![_; {count}]` exceeds safety cap")));
            }
            return Ok(Value::Array(vec![elem; count]));
        }
        let mut out = Vec::with_capacity(parsed.items.len());
        for expr in &parsed.items {
            out.push(self.eval_expr(expr)?);
        }
        Ok(Value::Array(out))
    }

    fn eval_format_macro(&mut self, mac: &syn::Macro) -> Result<Value, DslEvalError> {
        struct FormatArgs {
            template: syn::LitStr,
            args: Vec<syn::Expr>,
        }
        impl syn::parse::Parse for FormatArgs {
            fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
                let template: syn::LitStr = input.parse()?;
                let mut args = Vec::new();
                while input.peek(syn::Token![,]) {
                    let _: syn::Token![,] = input.parse()?;
                    if input.is_empty() {
                        break;
                    }
                    args.push(input.parse()?);
                }
                Ok(Self { template, args })
            }
        }
        let parsed: FormatArgs = mac.parse_body().map_err(|err| {
            self.source
                .err(mac.span(), format!("invalid `format!`: {err}"))
        })?;

        let mut pos_vals = Vec::with_capacity(parsed.args.len());
        let mut named_vals: BTreeMap<String, Value> = BTreeMap::new();
        for arg in &parsed.args {
            if let syn::Expr::Assign(assign) = arg
                && let syn::Expr::Path(p) = assign.left.as_ref()
                && let Some(ident) = p.path.get_ident()
            {
                let v = self.eval_expr(&assign.right)?;
                named_vals.insert(ident.to_string(), v);
            } else {
                pos_vals.push(self.eval_expr(arg)?);
            }
        }

        let fmt_str = parsed.template.value();
        let mut out = String::new();
        let chars: Vec<char> = fmt_str.chars().collect();
        let mut i = 0usize;
        let mut next_pos = 0usize;

        while i < chars.len() {
            if chars[i] == '{' {
                if i + 1 < chars.len() && chars[i + 1] == '{' {
                    out.push('{');
                    i += 2;
                    continue;
                }
                let start = i + 1;
                let mut end = start;
                while end < chars.len() && chars[end] != '}' {
                    end += 1;
                }
                if end >= chars.len() {
                    return Err(self
                        .source
                        .err(parsed.template.span(), "unclosed `{` in `format!`"));
                }
                let inner: String = chars[start..end].iter().collect();
                let (key, spec) = match inner.split_once(':') {
                    Some((k, s)) => (k.trim(), Some(s)),
                    None => (inner.trim(), None),
                };
                let val = if key.is_empty() {
                    let v = pos_vals.get(next_pos).ok_or_else(|| {
                        self.source
                            .err(mac.span(), "not enough positional arguments for `format!`")
                    })?;
                    next_pos += 1;
                    v.clone()
                } else if let Ok(idx) = key.parse::<usize>() {
                    pos_vals
                        .get(idx)
                        .ok_or_else(|| {
                            self.source.err(
                                mac.span(),
                                format!("missing positional arg {idx} in `format!`"),
                            )
                        })?
                        .clone()
                } else if let Some(v) = named_vals.get(key) {
                    v.clone()
                } else if let Some(binding) = self.lookup(key) {
                    binding.value.clone()
                } else {
                    return Err(self
                        .source
                        .err(mac.span(), format!("unknown `format!` argument `{key}`")));
                };
                out.push_str(&format_value(&val, spec, mac.span(), self.source)?);
                i = end + 1;
            } else if chars[i] == '}' {
                if i + 1 < chars.len() && chars[i + 1] == '}' {
                    out.push('}');
                    i += 2;
                    continue;
                }
                return Err(self
                    .source
                    .err(parsed.template.span(), "unmatched `}` in `format!`"));
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        Ok(Value::Str(out))
    }
}
