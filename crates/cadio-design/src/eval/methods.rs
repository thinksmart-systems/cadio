use super::*;

impl EvalCtx<'_> {
    #[inline(never)]
    pub(super) fn eval_method_call(
        &mut self,
        m: &syn::ExprMethodCall,
    ) -> Result<Value, DslEvalError> {
        // Builder chains can have hundreds of calls. Walk the receiver spine
        // once, then apply the methods in source order without recursive frames.
        let mut calls = Vec::new();
        let mut base = &*m.receiver;
        while let syn::Expr::MethodCall(call) = base {
            calls.push(call);
            base = &call.receiver;
        }
        let mut receiver = self.eval_expr(base)?;
        for call in calls.into_iter().rev() {
            receiver = self.apply_method(receiver, call)?;
        }
        self.apply_method(receiver, m)
    }

    #[inline(never)]
    fn apply_method(
        &mut self,
        receiver: Value,
        m: &syn::ExprMethodCall,
    ) -> Result<Value, DslEvalError> {
        let method = m.method.to_string();
        let span = m.method.span();
        let line = self.source.line_col(m.dot_token.span).0;

        // Special handling for closure-taking methods (`constrain` and `set_constraints`).
        if method == "constrain" {
            let Value::Sketch(sketch) = receiver else {
                return Err(self
                    .source
                    .err(m.receiver.span(), "`.constrain(...)` requires a `Sketch`"));
            };
            if m.args.len() != 1 {
                return Err(self
                    .source
                    .err(span, "`.constrain(...)` expects 1 closure argument"));
            }
            let constraints = self.eval_constraint_closure(&m.args[0])?;
            let mut updated = sketch;
            updated.constraints.extend(constraints);
            return Ok(Value::Sketch(updated));
        }

        if method == "set_constraints" {
            let Value::Part(tracked_part) = receiver else {
                return Err(self.source.err(
                    m.receiver.span(),
                    "`.set_constraints(...)` requires a `Part`",
                ));
            };
            if m.args.len() != 3 {
                return Err(self.source.err(
                    span,
                    "`.set_constraints(id, target, |c| ...)` expects 3 arguments",
                ));
            }
            let id_val = self.eval_expr(&m.args[0])?;
            let target_val = self.eval_expr(&m.args[1])?;
            let id = expect_str(&id_val, m.args[0].span(), self.source)?;
            let target = expect_str(&target_val, m.args[1].span(), self.source)?;
            let constraints = self.eval_constraint_closure(&m.args[2])?;
            return self.apply_set_constraints(tracked_part, &id, &target, constraints, line, span);
        }

        let mut args = Vec::with_capacity(m.args.len());
        for arg in &m.args {
            args.push(self.eval_expr(arg)?);
        }

        match receiver {
            Value::Scalar(s) => self.eval_scalar_method(s, &method, &args, &m.args, m.span(), span),
            Value::LengthMm(s) => self.eval_length_method(s, &method, &args, m, span),
            Value::AngleDeg(s) => self.eval_angle_method(s, &method, &args, m.span(), span),
            Value::BodyRef(s) | Value::MemberRef(s) => match method.as_str() {
                "id" | "as_str" | "to_owned" | "to_string" | "into" => {
                    check_arity(&method, &args, 0, span, self.source)?;
                    Ok(Value::Str(s))
                }
                _ => Err(self
                    .source
                    .err(span, format!("unsupported method `.{method}` on handle"))),
            },
            Value::WeldmentBuilderRef(idx) => {
                self.eval_weldment_builder_method(idx, &method, &args, &m.args, line, span)
            }
            Value::PartBuilderRef(idx) => {
                self.eval_part_builder_method(idx, &method, &args, &m.args, line, span)
            }
            Value::AssemblyBuilderRef(idx) => {
                self.eval_assembly_builder_method(idx, &method, &args, &m.args, line, span)
            }
            Value::InstanceRef(inst) => {
                self.eval_instance_ref_method(inst, &method, &args, &m.args, line, span)
            }
            Value::SubAssemblyRef(sub) => {
                self.eval_sub_assembly_ref_method(sub, &method, &args, &m.args, line, span)
            }
            Value::PendingJoint(joint) => {
                self.eval_pending_joint_method(joint, &method, &args, &m.args, span)
            }
            Value::Str(s) => match method.as_str() {
                "to_owned" | "to_string" | "into" | "as_str" => {
                    check_arity(&method, &args, 0, span, self.source)?;
                    Ok(Value::Str(s))
                }
                _ => Err(self
                    .source
                    .err(span, format!("unsupported method `.{method}` on string"))),
            },
            Value::Array(items) => match method.as_str() {
                "into_iter" | "iter" | "copied" | "cloned" => {
                    check_arity(&method, &args, 0, span, self.source)?;
                    Ok(Value::Array(items))
                }
                "enumerate" => {
                    check_arity(&method, &args, 0, span, self.source)?;
                    let enumerated = items
                        .into_iter()
                        .enumerate()
                        .map(|(idx, item)| {
                            Value::Tuple(vec![
                                Value::Int {
                                    value: idx as i64,
                                    span_line: line,
                                    byte_start: 0,
                                    byte_end: 0,
                                    is_literal: false,
                                    from_loop: self.active_loop(),
                                    expr_text: idx.to_string(),
                                },
                                item,
                            ])
                        })
                        .collect();
                    Ok(Value::Array(enumerated))
                }
                _ => Err(self
                    .source
                    .err(span, format!("unsupported method `.{method}` on array"))),
            },
            Value::Placement(p) => self.eval_placement_method(p, &method, &args, &m.args, span),
            Value::FaceQuery(q) => self.eval_face_query_method(q, &method, &args, &m.args, span),
            Value::EdgeQuery(q) => self.eval_edge_query_method(q, &method, &args, &m.args, span),
            Value::SweepOptions(opts) => {
                self.eval_sweep_options_method(opts, &method, &args, &m.args, line, span)
            }
            Value::LoftSection(sec) => {
                self.eval_loft_section_method(*sec, &method, &args, &m.args, span)
            }
            Value::Sketch(sk) => self.eval_sketch_method(sk, &method, &args, &m.args, line, span),
            Value::Sketch3D(sk) => self.eval_sketch3d_method(*sk, &method, &args, &m.args, span),
            Value::PmiDatum(d) => self.eval_pmi_datum_method(d, &method, &args, &m.args, span),
            Value::PmiFcf(tf) => self.eval_pmi_fcf_method(tf, &method, &args, &m.args, span),
            Value::ToolSpec(t) => self.eval_tool_spec_method(*t, &method, &args, &m.args, span),
            Value::CamSetup(s) => self.eval_cam_setup_method(*s, &method, &args, &m.args, span),
            Value::Sketch3DRef(r) => match method.as_str() {
                "id" | "as_str" | "to_owned" | "to_string" | "into" => {
                    check_arity(&method, &args, 0, span, self.source)?;
                    Ok(Value::Str(r.id().to_owned()))
                }
                "clone" => {
                    check_arity(&method, &args, 0, span, self.source)?;
                    Ok(Value::Sketch3DRef(r))
                }
                _ => Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on `Sketch3DRef`"),
                )),
            },
            Value::ImportedProfile(profile) => {
                self.eval_imported_profile_method(*profile, &method, &args, &m.args, line, span)
            }
            Value::ConstraintBuilderRef => {
                self.eval_constraint_builder_method(&method, &args, &m.args, span)
            }
            Value::Part(tp) => self.eval_part_method(tp, &method, &args, &m.args, line, span),
            Value::SheetMetal(sm) => {
                self.eval_sheet_metal_method(sm, &method, &args, &m.args, line, span)
            }
            Value::StandardBuilder(sb) => {
                self.eval_standard_builder_method(*sb, &method, &args, &m.args, line, span)
            }
            Value::Vertical(v) => self.eval_vertical_method(*v, &method, &args, &m.args, span),
            Value::Surfacing(sv) => {
                self.eval_surfacing_value_method(*sv, &method, &args, &m.args, span)
            }
            Value::Assembly(ta) => {
                self.eval_assembly_method(ta, &method, &args, &m.args, line, span)
            }
            other => Err(self.source.err(
                span,
                format!(
                    "unsupported method `.{method}` on {}",
                    value_kind_name(&other)
                ),
            )),
        }
    }

    fn eval_scalar_method(
        &self,
        recv: TrackedScalar,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        full_span: Span,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let line = self.source.line_col(span).0;
        let expr_text = self.source.slice(full_span).trim().to_owned();
        match method {
            "mm" => {
                check_arity(method, args, 0, span, self.source)?;
                return Ok(Value::LengthMm(recv));
            }
            "cm" => {
                check_arity(method, args, 0, span, self.source)?;
                return Ok(Value::LengthMm(self.scale_scalar(recv, 10.0, full_span)));
            }
            "m" => {
                check_arity(method, args, 0, span, self.source)?;
                return Ok(Value::LengthMm(self.scale_scalar(recv, 1000.0, full_span)));
            }
            "inch" => {
                check_arity(method, args, 0, span, self.source)?;
                return Ok(Value::LengthMm(self.scale_scalar(recv, 25.4, full_span)));
            }
            "deg" => {
                check_arity(method, args, 0, span, self.source)?;
                return Ok(Value::AngleDeg(recv));
            }
            "rad" => {
                check_arity(method, args, 0, span, self.source)?;
                let deg_val = clean_zero(recv.value.to_degrees());
                let model_expr = recv.model_expr.as_deref().map(|a| format!("to_deg({a})"));
                return Ok(Value::AngleDeg(TrackedScalar {
                    value: deg_val,
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: recv.refs_param,
                }));
            }
            _ => {}
        }
        let (expected, model_fn) = match method {
            "abs" => (0, "abs"),
            "sqrt" => (0, "sqrt"),
            "sin" => (0, "sin"),
            "cos" => (0, "cos"),
            "tan" => (0, "tan"),
            "asin" => (0, "asin"),
            "acos" => (0, "acos"),
            "atan" => (0, "atan"),
            "floor" => (0, "floor"),
            "ceil" => (0, "ceil"),
            "round" => (0, "round"),
            "to_radians" => (0, "to_rad"),
            "to_degrees" => (0, "to_deg"),
            "min" => (1, "min"),
            "max" => (1, "max"),
            "atan2" => (1, "atan2"),
            "powf" | "pow" => (1, "pow"),
            "powi" => (1, "pow"),
            _ => {
                return Err(self
                    .source
                    .err(span, format!("unsupported method `.{method}` on `f64`")));
            }
        };
        check_arity(method, args, expected, span, self.source)?;

        if expected == 0 {
            let val = match method {
                "abs" => recv.value.abs(),
                "sqrt" => recv.value.sqrt(),
                "sin" => recv.value.sin(),
                "cos" => recv.value.cos(),
                "tan" => recv.value.tan(),
                "asin" => recv.value.asin(),
                "acos" => recv.value.acos(),
                "atan" => recv.value.atan(),
                "floor" => recv.value.floor(),
                "ceil" => recv.value.ceil(),
                "round" => recv.value.round(),
                "to_radians" => recv.value.to_radians(),
                "to_degrees" => recv.value.to_degrees(),
                _ => unreachable!(),
            };
            if !val.is_finite() {
                return Err(self
                    .source
                    .err(span, format!("`.{method}()` evaluated to non-finite value")));
            }
            let model_expr = recv
                .model_expr
                .as_deref()
                .map(|a| format!("{model_fn}({a})"));
            return Ok(Value::Scalar(TrackedScalar {
                value: clean_zero(val),
                origin: self.formula_or_loop(expr_text, line),
                model_expr,
                refs_param: recv.refs_param,
            }));
        }

        let (b_val, b_model, b_refs) = if method == "powi" {
            match &args[0] {
                Value::Int { value, .. } => (*value as f64, Some(value.to_string()), false),
                _ => {
                    return Err(self
                        .source
                        .err(arg_exprs[0].span(), "`powi` exponent must be an integer"));
                }
            }
        } else {
            let b = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
            (b.value, b.model_expr, b.refs_param)
        };

        let val = match method {
            "min" => recv.value.min(b_val),
            "max" => recv.value.max(b_val),
            "atan2" => recv.value.atan2(b_val),
            "powf" | "pow" => recv.value.powf(b_val),
            "powi" => recv.value.powi(b_val as i32),
            _ => unreachable!(),
        };
        if !val.is_finite() {
            return Err(self
                .source
                .err(span, format!("`.{method}()` evaluated to non-finite value")));
        }
        let model_expr = match (recv.model_expr.as_deref(), b_model.as_deref()) {
            (Some(la), Some(rb)) => Some(format!("{model_fn}({la}, {rb})")),
            _ => None,
        };
        Ok(Value::Scalar(TrackedScalar {
            value: clean_zero(val),
            origin: self.formula_or_loop(expr_text, line),
            model_expr,
            refs_param: recv.refs_param || b_refs,
        }))
    }

    fn eval_length_method(
        &self,
        recv: TrackedScalar,
        method: &str,
        args: &[Value],
        m: &syn::ExprMethodCall,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity(method, args, 0, span, self.source)?;
        match method {
            "millimetres" | "value" => Ok(Value::Scalar(recv)),
            "to" => {
                let target_ty = m
                    .turbofish
                    .as_ref()
                    .and_then(|tf| tf.args.first())
                    .map(|arg| self.source.slice(arg.span()).trim().to_owned())
                    .unwrap_or_default();
                if target_ty.ends_with("Millimetre") {
                    Ok(Value::LengthMm(recv))
                } else {
                    Err(self
                        .source
                        .err(span, format!("unsupported length target `{target_ty}`")))
                }
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported method `.{method}` on `Length`"))),
        }
    }

    #[inline(never)]
    fn eval_placement_method(
        &self,
        mut p: Box<TrackedPlacement>,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity(method, args, 1, span, self.source)?;
        let deg = expect_into_deg(&args[0], arg_exprs[0].span(), self.source)?;
        match method {
            "turned" => {
                p.placement = p.placement.turned(deg.value);
                p.spin = deg;
            }
            "tilted" => {
                p.placement = p.placement.tilted(deg.value);
                p.tilt = deg;
            }
            "rolled" => {
                p.placement = p.placement.rolled(deg.value);
                p.roll = deg;
            }
            _ => {
                return Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on `Placement`"),
                ));
            }
        }
        Ok(Value::Placement(p))
    }

    fn eval_sweep_options_method(
        &self,
        mut opts: TrackedSweepOptions,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity(method, args, 1, span, self.source)?;
        match method {
            "twist_law" => {
                opts.twist_law = Some(expect_sweep_law(
                    &args[0],
                    arg_exprs[0].span(),
                    self.source,
                )?);
                return Ok(Value::SweepOptions(opts));
            }
            "scale_law" => {
                opts.scale_law = Some(expect_sweep_law(
                    &args[0],
                    arg_exprs[0].span(),
                    self.source,
                )?);
                return Ok(Value::SweepOptions(opts));
            }
            _ => {}
        }
        let val = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
        match method {
            "twist_degrees" => {
                let rad_val = clean_zero(val.value.to_radians());
                let expr_text = format!(
                    "({}) * PI / 180.0",
                    self.source.slice(arg_exprs[0].span()).trim()
                );
                let model_expr = val.model_expr.as_deref().map(|m| format!("to_rad({m})"));
                opts.twist_radians = TrackedScalar {
                    value: rad_val,
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: val.refs_param,
                };
                opts.has_twist = true;
            }
            "twist_radians" => {
                opts.twist_radians = val;
                opts.has_twist = true;
            }
            "end_scale" => {
                opts.end_scale = val;
                opts.has_end_scale = true;
            }
            _ => {
                return Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on `SweepOptions`"),
                ));
            }
        }
        Ok(Value::SweepOptions(opts))
    }

    fn eval_loft_section_method(
        &self,
        mut sec: TrackedLoftSection,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "plane" | "on" => {
                check_arity(method, args, 1, span, self.source)?;
                sec.plane = Some(expect_plane_ref(
                    &args[0],
                    arg_exprs[0].span(),
                    self.source,
                )?);
                Ok(Value::LoftSection(Box::new(sec)))
            }
            "at" => {
                check_arity(method, args, 1, span, self.source)?;
                sec.at = Some(expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?);
                Ok(Value::LoftSection(Box::new(sec)))
            }
            "arc" => {
                check_arity(method, args, 2, span, self.source)?;
                let after = expect_usize(&args[0], arg_exprs[0].span(), self.source)?;
                let through = expect_point2(&args[1], arg_exprs[1].span(), self.source)?;
                sec.arcs.push((after, through));
                Ok(Value::LoftSection(Box::new(sec)))
            }
            "hole" => {
                check_arity(method, args, 1, span, self.source)?;
                let hole = expect_point2_list(&args[0], arg_exprs[0].span(), self.source)?;
                sec.holes.push(hole);
                Ok(Value::LoftSection(Box::new(sec)))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `LoftSection`"),
            )),
        }
    }

    fn eval_assembly_method(
        &self,
        mut ta: TrackedAssembly,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        // Named units already have a definition. Keep a mount in the tree
        // so the definition cannot also be emitted as a separate root.
        let named_mount = method == "place_assembly" && matches!(args.first(), Some(Value::Str(_)));
        match method {
            "expect" | "unwrap" => {
                let expected = if method == "expect" { 1 } else { 0 };
                check_arity(method, args, expected, span, self.source)?;
                Ok(Value::Assembly(ta))
            }
            "place" | "place_assembly" if method == "place" || named_mount => {
                check_arity(
                    method,
                    args,
                    if named_mount { 2 } else { 3 },
                    span,
                    self.source,
                )?;
                let def = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::Placement(p) = &args[1] else {
                    return Err(self
                        .source
                        .err(arg_exprs[1].span(), "`.place(...)` expects a `Placement`"));
                };
                let quantity = if named_mount {
                    if !self
                        .assemblies
                        .iter()
                        .any(|unit| unit.assembly.name() == def)
                    {
                        return Err(self.source.err(
                            arg_exprs[0].span(),
                            format!("unknown assembly `{def}` in `.place_assembly(...)`"),
                        ));
                    }
                    1
                } else {
                    expect_u32(&args[2], arg_exprs[2].span(), self.source)?
                };
                ta.assembly = ta
                    .assembly
                    .place(&def, p.placement, quantity)
                    .map_err(|err| self.source.err(span, err))?;
                ta.occurrence_metas.push(FeatureMeta {
                    line,
                    fields: p.fields(active_loop),
                });
                Ok(Value::Assembly(ta))
            }
            "place_assembly" => {
                check_arity(method, args, 2, span, self.source)?;
                let sub_assembly = match &args[0] {
                    Value::Assembly(sub) => sub,
                    other => {
                        return Err(self.source.err(
                            arg_exprs[0].span(),
                            format!(
                                "`.place_assembly(...)` expects an `Assembly`, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                let Value::Placement(p) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.place_assembly(...)` expects a `Placement`",
                    ));
                };
                let before = ta.assembly.occurrences().len();
                let (product, sources) = ta
                    .assembly
                    .mount(&sub_assembly.assembly, p.placement)
                    .map_err(|err| self.source.err(span, err))?;
                ta.assembly = product;
                ta.fit_metas.extend(
                    sources
                        .into_iter()
                        .map(|index| sub_assembly.fit_metas[index].clone()),
                );
                ta.mate_metas.extend_from_slice(&sub_assembly.mate_metas);
                for occ in &ta.assembly.occurrences()[before..] {
                    ta.occurrence_metas.push(locked_placement_meta(
                        occ.placement,
                        line,
                        "composed by place_assembly",
                    ));
                }
                Ok(Value::Assembly(ta))
            }
            "fit" => {
                check_arity(method, args, 4, span, self.source)?;
                let a = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let declared = expect_mm_length(&args[2], arg_exprs[2].span(), self.source)?;
                let tolerance = expect_mm_length(&args[3], arg_exprs[3].span(), self.source)?;
                ta.assembly = ta
                    .assembly
                    .fit(&a, &b, mm(declared.value), mm(tolerance.value))
                    .map_err(|err| self.source.err(span, err))?;
                ta.fit_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[("declared", declared), ("tolerance", tolerance)],
                        active_loop,
                    ),
                });
                Ok(Value::Assembly(ta))
            }
            "mate" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::TopologyAnchor(parent) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.mate(...)` expects a `TopologyAnchor` for `parent`",
                    ));
                };
                let Value::TopologyAnchor(child) = &args[2] else {
                    return Err(self.source.err(
                        arg_exprs[2].span(),
                        "`.mate(...)` expects a `TopologyAnchor` for `child`",
                    ));
                };
                let Value::MateKind(kind) = &args[3] else {
                    return Err(self
                        .source
                        .err(arg_exprs[3].span(), "`.mate(...)` expects a `MateKind`"));
                };
                ta.assembly = ta
                    .assembly
                    .mate(
                        &id,
                        parent.anchor.clone(),
                        child.anchor.clone(),
                        kind.to_mate_kind(),
                    )
                    .map_err(|err| self.source.err(span, err))?;
                let mut fields = parent.fields("parent", active_loop);
                fields.extend(child.fields("child", active_loop));
                fields.extend(kind.fields(active_loop));
                ta.mate_metas.push(FeatureMeta { line, fields });
                Ok(Value::Assembly(ta))
            }
            "pattern_linear" => {
                check_arity(method, args, 6, span, self.source)?;
                let def = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::Placement(p) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.pattern_linear(...)` expects a `Placement`",
                    ));
                };
                let dir = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                let count = expect_u32(&args[3], arg_exprs[3].span(), self.source)?;
                let spacing = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let quantity_each = expect_u32(&args[5], arg_exprs[5].span(), self.source)?;
                let before = ta.assembly.occurrences().len();
                ta.assembly = ta
                    .assembly
                    .pattern_linear(
                        &def,
                        p.placement,
                        [dir[0].value, dir[1].value, dir[2].value],
                        count,
                        spacing.value,
                        quantity_each,
                    )
                    .map_err(|err| self.source.err(span, err))?;
                let added = &ta.assembly.occurrences()[before..];
                if added.len() == 1 {
                    ta.occurrence_metas.push(FeatureMeta {
                        line,
                        fields: p.fields(active_loop),
                    });
                } else {
                    let unit = cadio_model::Vector3::new(dir[0].value, dir[1].value, dir[2].value)
                        .normalized()
                        .ok_or_else(|| self.source.err(span, "invalid pattern direction"))?;
                    for (i, occ) in added.iter().enumerate() {
                        let mut meta = locked_placement_meta(
                            occ.placement,
                            line,
                            "expanded from pattern_linear",
                        );
                        placement::bind_linear(
                            &mut meta,
                            p,
                            &spacing,
                            [unit.x, unit.y, unit.z].map(|v| v * i as f64),
                        );
                        ta.occurrence_metas.push(meta);
                    }
                }
                Ok(Value::Assembly(ta))
            }
            "pattern_circular" => {
                check_arity(method, args, 7, span, self.source)?;
                let def = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::Placement(p) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.pattern_circular(...)` expects a `Placement`",
                    ));
                };
                let axis_origin = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                let axis_dir = expect_vec3(&args[3], arg_exprs[3].span(), self.source)?;
                let count = expect_u32(&args[4], arg_exprs[4].span(), self.source)?;
                let angle_degrees = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                let quantity_each = expect_u32(&args[6], arg_exprs[6].span(), self.source)?;
                let before = ta.assembly.occurrences().len();
                ta.assembly = ta
                    .assembly
                    .pattern_circular(
                        &def,
                        p.placement,
                        [
                            axis_origin[0].value,
                            axis_origin[1].value,
                            axis_origin[2].value,
                        ],
                        [axis_dir[0].value, axis_dir[1].value, axis_dir[2].value],
                        count,
                        angle_degrees.value,
                        quantity_each,
                    )
                    .map_err(|err| self.source.err(span, err))?;
                let added = &ta.assembly.occurrences()[before..];
                if added.len() == 1 {
                    ta.occurrence_metas.push(FeatureMeta {
                        line,
                        fields: p.fields(active_loop),
                    });
                } else {
                    let rotations = crate::assembly::circular_rotations(
                        axis_dir.each_ref().map(|v| v.value),
                        count,
                        angle_degrees.value,
                    )
                    .map_err(|e| self.source.err(span, e))?;
                    for (occ, rot) in added.iter().zip(rotations) {
                        let mut meta = locked_placement_meta(
                            occ.placement,
                            line,
                            "expanded from pattern_circular",
                        );
                        placement::bind_circular(&mut meta, p, &axis_origin, rot);
                        ta.occurrence_metas.push(meta);
                    }
                }
                Ok(Value::Assembly(ta))
            }
            _ => self.eval_assembly_advanced_method(ta, method, args, arg_exprs, line, span),
        }
    }

    fn eval_face_query_method(
        &self,
        tq: TrackedFaceQuery,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let next = match method {
            "all" => {
                check_arity(method, args, 0, span, self.source)?;
                TrackedFaceQuery::new(tq.query.all())
            }
            "top" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().top();
                tq.refine(q, Vec::new())
            }
            "bottom" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().bottom();
                tq.refine(q, Vec::new())
            }
            "front" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().front();
                tq.refine(q, Vec::new())
            }
            "back" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().back();
                tq.refine(q, Vec::new())
            }
            "left" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().left();
                tq.refine(q, Vec::new())
            }
            "right" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().right();
                tq.refine(q, Vec::new())
            }
            "sides" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().sides();
                tq.refine(q, Vec::new())
            }
            "bore" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().bore();
                tq.refine(q, Vec::new())
            }
            "boss" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().boss();
                tq.refine(q, Vec::new())
            }
            "not" => {
                check_arity(method, args, 0, span, self.source)?;
                tq.negate()
            }
            "max_axis" => {
                check_arity(method, args, 1, span, self.source)?;
                let axis = expect_axis(&args[0], arg_exprs[0].span(), self.source)?;
                let q = tq.query.clone().max_axis(axis);
                tq.refine(q, Vec::new())
            }
            "min_axis" => {
                check_arity(method, args, 1, span, self.source)?;
                let axis = expect_axis(&args[0], arg_exprs[0].span(), self.source)?;
                let q = tq.query.clone().min_axis(axis);
                tq.refine(q, Vec::new())
            }
            "coord_gt" => {
                check_arity(method, args, 2, span, self.source)?;
                let axis = expect_axis(&args[0], arg_exprs[0].span(), self.source)?;
                let val = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let q = tq.query.clone().coord_gt(axis, val.value);
                tq.refine(q, vec![("value".to_owned(), val)])
            }
            "coord_lt" => {
                check_arity(method, args, 2, span, self.source)?;
                let axis = expect_axis(&args[0], arg_exprs[0].span(), self.source)?;
                let val = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let q = tq.query.clone().coord_lt(axis, val.value);
                tq.refine(q, vec![("value".to_owned(), val)])
            }
            "surface_kind" => {
                check_arity(method, args, 1, span, self.source)?;
                let kind = expect_surface_kind(&args[0], arg_exprs[0].span(), self.source)?;
                let q = tq.query.clone().surface_kind(kind);
                tq.refine(q, Vec::new())
            }
            "created_by" => {
                check_arity(method, args, 1, span, self.source)?;
                let feature = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let q = tq.query.clone().created_by(feature);
                tq.refine(q, Vec::new())
            }
            "and" => {
                check_arity(method, args, 1, span, self.source)?;
                let other = expect_tracked_face_query(&args[0], arg_exprs[0].span(), self.source)?;
                tq.combine_and(other)
            }
            "or" => {
                check_arity(method, args, 1, span, self.source)?;
                let other = expect_tracked_face_query(&args[0], arg_exprs[0].span(), self.source)?;
                tq.combine_or(other)
            }
            "into_selector" => {
                check_arity(method, args, 0, span, self.source)?;
                tq
            }
            _ => {
                return Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on `FaceQuery`"),
                ));
            }
        };
        Ok(Value::FaceQuery(next))
    }

    fn eval_edge_query_method(
        &self,
        tq: TrackedEdgeQuery,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let next = match method {
            "all" => {
                check_arity(method, args, 0, span, self.source)?;
                TrackedEdgeQuery::new(tq.query.all())
            }
            "vertical" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().vertical();
                tq.refine(q, Vec::new())
            }
            "horizontal" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().horizontal();
                tq.refine(q, Vec::new())
            }
            "top_rim" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().top_rim();
                tq.refine(q, Vec::new())
            }
            "bottom_rim" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().bottom_rim();
                tq.refine(q, Vec::new())
            }
            "outer_rim" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().outer_rim();
                tq.refine(q, Vec::new())
            }
            "convex" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().convex();
                tq.refine(q, Vec::new())
            }
            "concave" => {
                check_arity(method, args, 0, span, self.source)?;
                let q = tq.query.clone().concave();
                tq.refine(q, Vec::new())
            }
            "not" => {
                check_arity(method, args, 0, span, self.source)?;
                tq.negate()
            }
            "sharp" => {
                check_arity(method, args, 1, span, self.source)?;
                let min_deg = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                let q = tq.query.clone().sharp(min_deg.value);
                tq.refine(q, vec![("min_deg".to_owned(), min_deg)])
            }
            "seam_of" => {
                check_arity(method, args, 1, span, self.source)?;
                let feature = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let q = tq.query.clone().seam_of(feature);
                tq.refine(q, Vec::new())
            }
            "on_faces" => {
                check_arity(method, args, 1, span, self.source)?;
                let faces = expect_tracked_face_query(&args[0], arg_exprs[0].span(), self.source)?;
                let q = tq.query.clone().on_faces(faces.query.into_selector());
                let added = faces
                    .fields
                    .into_iter()
                    .map(|(p, s)| (format!("faces.{p}"), s))
                    .collect();
                tq.refine(q, added)
            }
            "between" => {
                check_arity(method, args, 2, span, self.source)?;
                let a = expect_tracked_face_query(&args[0], arg_exprs[0].span(), self.source)?;
                let b = expect_tracked_face_query(&args[1], arg_exprs[1].span(), self.source)?;
                let q = tq
                    .query
                    .clone()
                    .between(a.query.into_selector(), b.query.into_selector());
                let mut added: Vec<(String, TrackedScalar)> = a
                    .fields
                    .into_iter()
                    .map(|(p, s)| (format!("a.{p}"), s))
                    .collect();
                added.extend(b.fields.into_iter().map(|(p, s)| (format!("b.{p}"), s)));
                tq.refine(q, added)
            }
            "and" => {
                check_arity(method, args, 1, span, self.source)?;
                let other = expect_tracked_edge_query(&args[0], arg_exprs[0].span(), self.source)?;
                tq.combine_and(other)
            }
            "or" => {
                check_arity(method, args, 1, span, self.source)?;
                let other = expect_tracked_edge_query(&args[0], arg_exprs[0].span(), self.source)?;
                tq.combine_or(other)
            }
            "into_selector" => {
                check_arity(method, args, 0, span, self.source)?;
                tq
            }
            _ => {
                return Err(self.source.err(
                    span,
                    format!("unsupported method `.{method}` on `EdgeQuery`"),
                ));
            }
        };
        Ok(Value::EdgeQuery(next))
    }
}
