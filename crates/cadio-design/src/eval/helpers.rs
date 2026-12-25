//! Helper functions, user-defined structs, typed units, `Material`, `Part::tube`, and `Part::build`.

use super::*;
use crate::material::Material;

pub(super) const MAX_CALL_DEPTH: usize = 64;

#[derive(Clone, Debug)]
pub(super) enum UserStructDef {
    Named(Vec<String>),
    Tuple(usize),
}

impl EvalCtx<'_> {
    pub(super) fn register_user_struct(
        &mut self,
        item: &syn::ItemStruct,
    ) -> Result<(), DslEvalError> {
        if !item.generics.params.is_empty() {
            return Err(self.source.err(
                item.generics.span(),
                "generic structs are not supported in cadio-design DSL",
            ));
        }
        let name = item.ident.to_string();
        let def = match &item.fields {
            syn::Fields::Named(named) => {
                let fields = named
                    .named
                    .iter()
                    .filter_map(|f| f.ident.as_ref().map(ToString::to_string))
                    .collect();
                UserStructDef::Named(fields)
            }
            syn::Fields::Unnamed(unnamed) => UserStructDef::Tuple(unnamed.unnamed.len()),
            syn::Fields::Unit => {
                return Err(self.source.err(
                    item.span(),
                    "unit structs are not supported in cadio-design DSL",
                ));
            }
        };
        self.user_structs.insert(name, def);
        Ok(())
    }

    pub(super) fn register_helper_fn(&mut self, func: &syn::ItemFn) -> Result<(), DslEvalError> {
        if let Some(async_tok) = func.sig.asyncness {
            return Err(self
                .source
                .err(async_tok.span, "async functions are not supported"));
        }
        if let Some(unsafe_tok) = func.sig.unsafety {
            return Err(self
                .source
                .err(unsafe_tok.span, "unsafe functions are not supported"));
        }
        if let Some(abi) = &func.sig.abi {
            return Err(self
                .source
                .err(abi.span(), "extern functions are not supported"));
        }
        if !func.sig.generics.params.is_empty() {
            return Err(self.source.err(
                func.sig.generics.span(),
                "generic functions are not supported",
            ));
        }
        self.helper_fns
            .insert(func.sig.ident.to_string(), func.clone());
        Ok(())
    }

    pub(super) fn eval_user_struct_literal(
        &self,
        name: &str,
        field_vals: BTreeMap<String, (Value, Span)>,
        span: Span,
    ) -> Result<Option<Value>, DslEvalError> {
        let Some(def) = self.user_structs.get(name) else {
            return Ok(None);
        };
        let UserStructDef::Named(expected_fields) = def else {
            return Err(self.source.err(
                span,
                format!("`{name}` is a tuple struct; construct it with `{name}(...)`"),
            ));
        };
        let mut fields = BTreeMap::new();
        for fname in expected_fields {
            let (val, _) = field_vals.get(fname).ok_or_else(|| {
                self.source
                    .err(span, format!("struct `{name}` missing field `{fname}`"))
            })?;
            fields.insert(fname.clone(), val.clone());
        }
        for (fname, (_, fspan)) in &field_vals {
            if !expected_fields.iter().any(|e| e == fname) {
                return Err(self.source.err(
                    *fspan,
                    format!("unknown field `{fname}` on struct `{name}`"),
                ));
            }
        }
        Ok(Some(Value::UserStruct {
            name: name.to_owned(),
            fields,
        }))
    }

    pub(super) fn eval_field_access(&mut self, f: &syn::ExprField) -> Result<Value, DslEvalError> {
        let base = self.eval_expr(&f.base)?;
        match (&base, &f.member) {
            (Value::UserStruct { name, fields }, syn::Member::Named(ident)) => {
                let field_name = ident.to_string();
                fields.get(&field_name).cloned().ok_or_else(|| {
                    self.source
                        .err(ident.span(), format!("no field `{field_name}` on `{name}`"))
                })
            }
            (Value::Tuple(items), syn::Member::Unnamed(index)) => {
                let idx = index.index as usize;
                items.get(idx).cloned().ok_or_else(|| {
                    self.source.err(
                        index.span,
                        format!("tuple index `{idx}` out of bounds (len {})", items.len()),
                    )
                })
            }
            (other, _) => Err(self.source.err(
                f.span(),
                format!("cannot access field on {}", value_kind_name(other)),
            )),
        }
    }

    pub(super) fn try_eval_user_call(
        &mut self,
        name: &str,
        args: Vec<Value>,
        span: Span,
    ) -> Result<Option<Value>, DslEvalError> {
        if let Some(UserStructDef::Tuple(arity)) = self.user_structs.get(name) {
            let arity = *arity;
            check_arity(name, &args, arity, span, self.source)?;
            return Ok(Some(Value::Tuple(args)));
        }
        let Some(helper) = self.helper_fns.get(name).cloned() else {
            return Ok(None);
        };
        if self.call_depth >= MAX_CALL_DEPTH {
            return Err(self.source.err(
                span,
                format!("helper function recursion depth exceeded ({MAX_CALL_DEPTH})"),
            ));
        }
        let expected = helper.sig.inputs.len();
        check_arity(name, &args, expected, span, self.source)?;

        let mut param_scope = BTreeMap::new();
        for (input, arg_val) in helper.sig.inputs.iter().zip(args) {
            let syn::FnArg::Typed(pat_type) = input else {
                return Err(self.source.err(
                    input.span(),
                    "`self` parameter is not supported in helper functions",
                ));
            };
            bind_param_pattern(&pat_type.pat, arg_val, &mut param_scope, self.source)?;
        }

        let top_consts = self.scopes.first().cloned().unwrap_or_default();
        let saved_scopes = std::mem::replace(&mut self.scopes, vec![top_consts, param_scope]);
        let saved_return = self.pending_return.take();
        self.call_depth += 1;
        let eval_res = self.eval_block(&helper.block);
        self.call_depth -= 1;
        let returned = self.pending_return.take();
        self.pending_return = saved_return;
        self.scopes = saved_scopes;

        let val = eval_res?;
        Ok(Some(returned.unwrap_or(val)))
    }

    pub(super) fn eval_if_expr(&mut self, expr_if: &syn::ExprIf) -> Result<Value, DslEvalError> {
        let cond_val = self.eval_expr(&expr_if.cond)?;
        let cond = expect_bool(&cond_val, expr_if.cond.span(), self.source)?;
        if cond {
            self.eval_block(&expr_if.then_branch)
        } else if let Some((_, else_branch)) = &expr_if.else_branch {
            self.eval_expr(else_branch)
        } else {
            Ok(Value::Unit)
        }
    }

    pub(super) fn eval_part_build(&mut self, c: &syn::ExprCall) -> Result<Value, DslEvalError> {
        let span = c.span();
        if c.args.len() != 2 {
            return Err(self
                .source
                .err(span, "`Part::build(name, |p| ...)` expects 2 arguments"));
        }
        let name_val = self.eval_expr(&c.args[0])?;
        let name = expect_str(&name_val, c.args[0].span(), self.source)?;
        DocumentId::new(&name).map_err(|err| {
            self.source.err(
                c.args[0].span(),
                format!("invalid part name `{name}`: {err}"),
            )
        })?;
        let syn::Expr::Closure(closure) = &c.args[1] else {
            return Err(self.source.err(
                c.args[1].span(),
                "`Part::build` second argument must be a closure `|p| { ... }`",
            ));
        };
        if closure.inputs.len() != 1 {
            return Err(self.source.err(
                closure.inputs.span(),
                "`Part::build` closure must take 1 builder parameter",
            ));
        }
        let param_name = match &closure.inputs[0] {
            syn::Pat::Ident(pi) => pi.ident.to_string(),
            syn::Pat::Type(pt) => match pt.pat.as_ref() {
                syn::Pat::Ident(pi) => pi.ident.to_string(),
                other => {
                    return Err(self.source.err(
                        other.span(),
                        "builder parameter must be a simple identifier",
                    ));
                }
            },
            other => {
                return Err(self.source.err(
                    other.span(),
                    "builder parameter must be a simple identifier",
                ));
            }
        };

        let builder_idx = self.active_part_builders.len();
        self.active_part_builders.push(Some(TrackedPart {
            part: Part::new(name),
            feature_metas: Vec::new(),
            explicit_binds: Vec::new(),
            tracked_anchors: BTreeMap::new(),
        }));
        self.push_scope();
        self.insert_var(
            param_name,
            VarBinding {
                value: Value::PartBuilderRef(builder_idx),
                mutable: true,
            },
        );
        let saved_return = self.pending_return.take();
        let body_res = self.eval_expr(&closure.body);
        let _closure_return = self.pending_return.take();
        self.pending_return = saved_return;
        self.pop_scope();
        let tp = self.active_part_builders.pop().flatten();
        body_res?;
        let tp = tp.ok_or_else(|| {
            self.source
                .err(span, "internal error: missing active `PartBuilder`")
        })?;
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_part_builder_method(
        &mut self,
        builder_idx: usize,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let tp = self
            .active_part_builders
            .get_mut(builder_idx)
            .and_then(Option::take)
            .ok_or_else(|| {
                self.source
                    .err(span, "`PartBuilder` used outside `Part::build(...)`")
            })?;
        let prev_features = tp.part.features().len();
        let res = self.eval_part_method(tp, method, args, arg_exprs, line, span);
        match res {
            Ok(Value::Part(updated)) => {
                let created_body = updated.part.features().len() > prev_features;
                let created_id = if created_body {
                    updated
                        .part
                        .features()
                        .last()
                        .map(|f| f.id.feature().to_owned())
                } else {
                    None
                };
                if let Some(slot) = self.active_part_builders.get_mut(builder_idx) {
                    *slot = Some(updated);
                }
                if let Some(id) = created_id
                    && !matches!(method, "hide" | "set_constraints")
                {
                    Ok(Value::BodyRef(id))
                } else {
                    Ok(Value::PartBuilderRef(builder_idx))
                }
            }
            Ok(other) => Err(self.source.err(
                span,
                format!(
                    "unexpected return value `{}` from `PartBuilder::{method}`",
                    value_kind_name(&other)
                ),
            )),
            Err(err) => Err(err),
        }
    }

    pub(super) fn eval_tube(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        check_arity("tube", args, 4, span, self.source)?;
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let od = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
        let id_inner = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
        let height = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
        let od_id = format!("{id}__od");
        let id_id = format!("{id}__id");
        self.ensure_feature_id_free(&tp.part, &od_id, span)?;
        self.ensure_feature_id_free(&tp.part, &id_id, span)?;
        self.ensure_feature_id_free(&tp.part, &id, span)?;

        tp.part = tp.part.tube(&id, od.value, id_inner.value, height.value);

        let inner_height = TrackedScalar {
            value: clean_zero(height.value + 2.0),
            origin: self.formula_or_loop(format!("({}) + 2.0", fmt_rust_float(height.value)), line),
            model_expr: height.model_expr.as_deref().map(|h| format!("({h}) + 2.0")),
            refs_param: height.refs_param,
        };
        tp.feature_metas.push(FeatureMeta {
            line,
            fields: self.scalar_fields(&[("radius", od), ("height", height)], active_loop),
        });
        tp.feature_metas.push(FeatureMeta {
            line,
            fields: self.scalar_fields(
                &[("radius", id_inner), ("height", inner_height)],
                active_loop,
            ),
        });
        tp.feature_metas.push(FeatureMeta {
            line,
            fields: Vec::new(),
        });
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_material(
        &self,
        mut tp: TrackedPart,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let (entity, material) = if method == "with_material" || args.len() == 1 {
            check_arity(method, args, 1, span, self.source)?;
            let mat = expect_material(&args[0], arg_exprs[0].span(), self.source)?;
            let last = tp.part.last_body_feature_id().ok_or_else(|| {
                self.source.err(
                    span,
                    "1-arg `.material(...)` / `.with_material(...)` requires a prior body feature",
                )
            })?;
            (last, mat)
        } else {
            check_arity(method, args, 2, span, self.source)?;
            let entity = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
            let mat = expect_material(&args[1], arg_exprs[1].span(), self.source)?;
            if !cadio_model::document::is_valid_anchor_feature_id(&entity) {
                return Err(self
                    .source
                    .err(span, format!("invalid material entity id `{entity}`")));
            }
            (entity, mat)
        };
        if !cadio_model::document::is_valid_material_name(&material) {
            return Err(self
                .source
                .err(span, format!("invalid material name `{material}`")));
        }
        tp.part = tp.part.material(&entity, &material);
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_angle_method(
        &self,
        recv: TrackedScalar,
        method: &str,
        args: &[Value],
        full_span: Span,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity(method, args, 0, span, self.source)?;
        let line = self.source.line_col(span).0;
        let expr_text = self.source.slice(full_span).trim().to_owned();
        match method {
            "to_degrees" | "value" => Ok(Value::Scalar(recv)),
            "to_radians" => {
                let rad = clean_zero(recv.value.to_radians());
                let model_expr = recv.model_expr.as_deref().map(|a| format!("to_rad({a})"));
                Ok(Value::Scalar(TrackedScalar {
                    value: rad,
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: recv.refs_param,
                }))
            }
            "sin" | "cos" | "tan" => {
                let rad = recv.value.to_radians();
                let val = match method {
                    "sin" => rad.sin(),
                    "cos" => rad.cos(),
                    "tan" => rad.tan(),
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
                    .map(|a| format!("{method}(to_rad({a}))"));
                Ok(Value::Scalar(TrackedScalar {
                    value: clean_zero(val),
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: recv.refs_param,
                }))
            }
            "abs" => {
                let model_expr = recv.model_expr.as_deref().map(|a| format!("abs({a})"));
                Ok(Value::AngleDeg(TrackedScalar {
                    value: clean_zero(recv.value.abs()),
                    origin: self.formula_or_loop(expr_text, line),
                    model_expr,
                    refs_param: recv.refs_param,
                }))
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported method `.{method}` on `Angle`"))),
        }
    }
}

fn bind_param_pattern(
    pat: &syn::Pat,
    val: Value,
    scope: &mut BTreeMap<String, VarBinding>,
    source: &SourceIndex<'_>,
) -> Result<(), DslEvalError> {
    match pat {
        syn::Pat::Wild(_) => Ok(()),
        syn::Pat::Paren(p) => bind_param_pattern(&p.pat, val, scope, source),
        syn::Pat::Type(pt) => bind_param_pattern(&pt.pat, val, scope, source),
        syn::Pat::Ident(pi) => {
            scope.insert(
                pi.ident.to_string(),
                VarBinding {
                    value: val,
                    mutable: pi.mutability.is_some(),
                },
            );
            Ok(())
        }
        syn::Pat::Tuple(pt) => {
            let Value::Tuple(items) = val else {
                return Err(source.err(pt.span(), "tuple parameter requires a tuple argument"));
            };
            if pt.elems.len() != items.len() {
                return Err(source.err(
                    pt.span(),
                    format!(
                        "tuple parameter expects {} element(s), found {}",
                        pt.elems.len(),
                        items.len()
                    ),
                ));
            }
            for (elem_pat, item_val) in pt.elems.iter().zip(items) {
                bind_param_pattern(elem_pat, item_val, scope, source)?;
            }
            Ok(())
        }
        other => Err(source.err(other.span(), "unsupported parameter pattern in helper fn")),
    }
}

pub(super) fn parse_material_path(joined: &str) -> Option<Material> {
    let variant = joined
        .strip_prefix("cadio_design::material::Material::")
        .or_else(|| joined.strip_prefix("cadio_design::Material::"))
        .or_else(|| joined.strip_prefix("Material::"))?;
    Material::from_variant_name(variant)
}

pub(super) fn expect_material(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<String, DslEvalError> {
    match val {
        Value::Material(s) | Value::Str(s) => Ok(s.clone()),
        other => Err(source.err(
            span,
            format!(
                "expected `Material` or `&str`, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

pub(super) fn expect_into_deg(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<TrackedScalar, DslEvalError> {
    match val {
        Value::AngleDeg(s) => Ok(s.clone()),
        _ => expect_scalar(val, span, source),
    }
}

pub(super) fn eval_comparison(
    op: &syn::BinOp,
    lhs: &Value,
    rhs: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Value, DslEvalError> {
    let cmp_f64 = |a: f64, b: f64| match op {
        syn::BinOp::Eq(_) => a == b,
        syn::BinOp::Ne(_) => a != b,
        syn::BinOp::Lt(_) => a < b,
        syn::BinOp::Le(_) => a <= b,
        syn::BinOp::Gt(_) => a > b,
        syn::BinOp::Ge(_) => a >= b,
        _ => unreachable!(),
    };
    let result = match (lhs, rhs) {
        (Value::Int { value: l, .. }, Value::Int { value: r, .. }) => match op {
            syn::BinOp::Eq(_) => l == r,
            syn::BinOp::Ne(_) => l != r,
            syn::BinOp::Lt(_) => l < r,
            syn::BinOp::Le(_) => l <= r,
            syn::BinOp::Gt(_) => l > r,
            syn::BinOp::Ge(_) => l >= r,
            _ => unreachable!(),
        },
        (Value::Scalar(l), Value::Scalar(r))
        | (Value::LengthMm(l), Value::LengthMm(r))
        | (Value::AngleDeg(l), Value::AngleDeg(r)) => cmp_f64(l.value, r.value),
        (Value::Bool(l), Value::Bool(r)) => match op {
            syn::BinOp::Eq(_) => l == r,
            syn::BinOp::Ne(_) => l != r,
            _ => {
                return Err(source.err(span, "booleans only support `==` and `!=` comparisons"));
            }
        },
        (Value::Str(l), Value::Str(r)) => match op {
            syn::BinOp::Eq(_) => l == r,
            syn::BinOp::Ne(_) => l != r,
            syn::BinOp::Lt(_) => l < r,
            syn::BinOp::Le(_) => l <= r,
            syn::BinOp::Gt(_) => l > r,
            syn::BinOp::Ge(_) => l >= r,
            _ => unreachable!(),
        },
        _ => {
            return Err(source.err(
                span,
                format!(
                    "cannot compare {} with {}",
                    value_kind_name(lhs),
                    value_kind_name(rhs)
                ),
            ));
        }
    };
    Ok(Value::Bool(result))
}

impl EvalCtx<'_> {
    pub(super) fn eval_sweep(
        &self,
        mut tp: TrackedPart,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        let expected = if method == "sweep" { 3 } else { 4 };
        check_arity(method, args, expected, span, self.source)?;
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let spine_in = expect_sweep_spine_input(&args[2], arg_exprs[2].span(), self.source)?;
        let opts = if method == "sweep_with" {
            let Value::SweepOptions(o) = &args[3] else {
                return Err(self.source.err(
                    arg_exprs[3].span(),
                    "`.sweep_with(...)` expects `SweepOptions`",
                ));
            };
            o.clone()
        } else {
            TrackedSweepOptions::default_at(line, active_loop)
        };
        let (path_val, spine_val, mut fields) = match &spine_in {
            TrackedSweepSpine::Curve(c) => {
                let mut f = Vec::new();
                c.push_fields("spine", active_loop, &mut f);
                (None, Some(Box::new(c.to_sweep_curve())), f)
            }
            TrackedSweepSpine::Path(p) => {
                let mut f = Vec::new();
                p.push_fields("path", active_loop, &mut f);
                (Some(p.to_sweep_path()), None, f)
            }
        };
        let twist_radians = if opts.twist_radians.value == 0.0 && !opts.has_twist {
            None
        } else {
            push_scalar_field(
                "twist_radians",
                &opts.twist_radians,
                active_loop,
                &mut fields,
            );
            Some(opts.twist_radians.value)
        };
        if opts.has_end_scale || (opts.end_scale.value - 1.0).abs() > f64::EPSILON {
            push_scalar_field("end_scale", &opts.end_scale, active_loop, &mut fields);
        }

        let (profile_opt, source_opt, inner_radius_opt, profile_input) = match &args[1] {
            Value::CircleProfile(radius) | Value::AnnulusProfile { outer: radius, .. } => {
                let inner_opt = match &args[1] {
                    Value::AnnulusProfile { inner, .. } => {
                        push_scalar_field("inner_radius", inner, active_loop, &mut fields);
                        Some(inner.value)
                    }
                    _ => None,
                };
                let neg_radius = TrackedScalar {
                    value: clean_zero(-radius.value),
                    origin: self.formula_or_loop("-radius".to_owned(), line),
                    model_expr: radius.model_expr.as_deref().map(|e| format!("-({e})")),
                    refs_param: radius.refs_param,
                };
                let diag_val = clean_zero(radius.value * std::f64::consts::FRAC_1_SQRT_2);
                let pos_diag = TrackedScalar {
                    value: diag_val,
                    origin: self.formula_or_loop("radius / sqrt(2)".to_owned(), line),
                    model_expr: radius
                        .model_expr
                        .as_deref()
                        .map(|e| format!("(({e}) / sqrt(2))")),
                    refs_param: radius.refs_param,
                };
                let neg_diag = TrackedScalar {
                    value: clean_zero(-diag_val),
                    origin: self.formula_or_loop("-(radius / sqrt(2))".to_owned(), line),
                    model_expr: radius
                        .model_expr
                        .as_deref()
                        .map(|e| format!("-((({e}) / sqrt(2)))")),
                    refs_param: radius.refs_param,
                };
                for (path, scalar) in [
                    ("source.params.points[0][0]", radius),
                    ("source.params.points[1][1]", radius),
                    ("source.params.points[2][0]", &neg_radius),
                    ("source.params.points[3][1]", &neg_radius),
                    ("source.params.arcs[0].through[0]", &pos_diag),
                    ("source.params.arcs[0].through[1]", &pos_diag),
                    ("source.params.arcs[1].through[0]", &neg_diag),
                    ("source.params.arcs[1].through[1]", &pos_diag),
                    ("source.params.arcs[2].through[0]", &neg_diag),
                    ("source.params.arcs[2].through[1]", &neg_diag),
                    ("source.params.arcs[3].through[0]", &pos_diag),
                    ("source.params.arcs[3].through[1]", &neg_diag),
                ] {
                    push_scalar_field(path, scalar, active_loop, &mut fields);
                }
                let recipe = crate::part::circle_sweep_source_recipe(radius.value);
                let input = match inner_opt {
                    Some(inner_radius) => crate::part::SweepProfileInput::Annulus {
                        outer_radius: radius.value,
                        inner_radius,
                    },
                    None => crate::part::SweepProfileInput::Circle {
                        radius: radius.value,
                    },
                };
                (None, Some(recipe), inner_opt, input)
            }
            Value::OutlineProfile(tracked) => {
                for (path, scalar) in &tracked.fields {
                    push_scalar_field(path, scalar, active_loop, &mut fields);
                }
                let params = tracked.profile.to_create_profile_params(0.5, 0.5);
                let recipe = cadio_model::commands::SweepSourceRecipe {
                    command: cadio_model::commands::CREATE_PROFILE.to_owned(),
                    params: serde_json::to_value(params).unwrap_or(serde_json::Value::Null),
                };
                let input = crate::part::SweepProfileInput::Outline {
                    points: tracked.profile.points().to_vec(),
                    arcs: tracked.profile.arcs().to_vec(),
                    holes: tracked.profile.holes().to_vec(),
                };
                (None, Some(recipe), None, input)
            }
            _ => {
                let profile = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                (
                    Some(profile.clone()),
                    None,
                    None,
                    crate::part::SweepProfileInput::Feature(profile),
                )
            }
        };

        let cmd = Command::Sweep(SweepParams {
            profile: profile_opt,
            source: source_opt,
            path: path_val,
            spine: spine_val,
            twist_radians,
            end_scale: opts.end_scale.value,
            twist_law: opts.twist_law.clone(),
            scale_law: opts.scale_law.clone(),
            inner_radius: inner_radius_opt,
            ..Default::default()
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = match (profile_input, spine_in) {
            (crate::part::SweepProfileInput::Feature(prof), TrackedSweepSpine::Curve(c)) => tp
                .part
                .sweep_with(&id, prof.as_str(), c.to_sweep_curve(), opts.to_options()),
            (crate::part::SweepProfileInput::Feature(prof), TrackedSweepSpine::Path(p)) => tp
                .part
                .sweep_with(&id, prof.as_str(), p.to_sweep_path(), opts.to_options()),
            (crate::part::SweepProfileInput::Circle { radius }, TrackedSweepSpine::Curve(c)) => {
                tp.part.sweep_with(
                    &id,
                    crate::outline::Profile::circle(radius),
                    c.to_sweep_curve(),
                    opts.to_options(),
                )
            }
            (crate::part::SweepProfileInput::Circle { radius }, TrackedSweepSpine::Path(p)) => {
                tp.part.sweep_with(
                    &id,
                    crate::outline::Profile::circle(radius),
                    p.to_sweep_path(),
                    opts.to_options(),
                )
            }
            (
                crate::part::SweepProfileInput::Annulus {
                    outer_radius,
                    inner_radius,
                },
                TrackedSweepSpine::Curve(c),
            ) => tp.part.sweep_with(
                &id,
                crate::outline::Profile::annulus(outer_radius, inner_radius),
                c.to_sweep_curve(),
                opts.to_options(),
            ),
            (
                crate::part::SweepProfileInput::Annulus {
                    outer_radius,
                    inner_radius,
                },
                TrackedSweepSpine::Path(p),
            ) => tp.part.sweep_with(
                &id,
                crate::outline::Profile::annulus(outer_radius, inner_radius),
                p.to_sweep_path(),
                opts.to_options(),
            ),
            (
                outline @ crate::part::SweepProfileInput::Outline { .. },
                TrackedSweepSpine::Curve(c),
            ) => tp
                .part
                .sweep_with(&id, outline, c.to_sweep_curve(), opts.to_options()),
            (
                outline @ crate::part::SweepProfileInput::Outline { .. },
                TrackedSweepSpine::Path(p),
            ) => tp
                .part
                .sweep_with(&id, outline, p.to_sweep_path(), opts.to_options()),
        };
        tp.feature_metas.push(FeatureMeta { line, fields });
        Ok(Value::Part(tp))
    }
}
