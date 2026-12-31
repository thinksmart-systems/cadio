use super::*;

impl EvalCtx<'_> {
    pub(super) fn eval_torus(
        &self,
        mut tp: TrackedPart,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        if method == "torus_tube" {
            check_arity(method, args, 4, span, self.source)?;
            let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
            let major = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
            let outer_minor = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
            let inner_minor = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
            self.ensure_feature_id_free(&tp.part, &id, span)?;
            tp.part = tp
                .part
                .torus_tube(&id, major.value, outer_minor.value, inner_minor.value);
            tp.feature_metas.push(FeatureMeta {
                line,
                fields: self.scalar_fields(
                    &[
                        ("major_radius", major),
                        ("minor_radius", outer_minor),
                        ("inner_radius", inner_minor),
                    ],
                    active_loop,
                ),
            });
            return Ok(Value::Part(tp));
        }
        let named = method == "torus_named";
        check_arity(method, args, if named { 4 } else { 3 }, span, self.source)?;
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let (name, first) = if named {
            let name = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
            (Some(name), 2)
        } else {
            (None, 1)
        };
        let major = expect_into_mm(&args[first], arg_exprs[first].span(), self.source)?;
        let minor = expect_into_mm(&args[first + 1], arg_exprs[first + 1].span(), self.source)?;
        self.ensure_feature_id_free(&tp.part, &id, span)?;
        tp.part = match name {
            Some(name) => tp.part.torus_named(&id, &name, major.value, minor.value),
            None => tp.part.torus(&id, major.value, minor.value),
        };
        tp.feature_metas.push(FeatureMeta {
            line,
            fields: self.scalar_fields(
                &[("major_radius", major), ("minor_radius", minor)],
                active_loop,
            ),
        });
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_coil_spring(
        &self,
        mut tp: TrackedPart,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        use crate::standard::SpringEndStyle;
        let active_loop = self.active_loop();
        match method {
            "coil_spring" => {
                check_arity(method, args, 5, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let wire_d = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let mean_d = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let coils = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let free_l = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part =
                    tp.part
                        .coil_spring(&id, wire_d.value, mean_d.value, coils.value, free_l.value);
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[
                            ("wire_diameter", wire_d),
                            ("mean_diameter", mean_d),
                            ("active_coils", coils),
                            ("free_length", free_l),
                        ],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "coil_spring_compressed" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let wire_d = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let mean_d = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let coils = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let free_l = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                let travel = expect_into_mm(&args[5], arg_exprs[5].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.coil_spring_compressed(
                    &id,
                    wire_d.value,
                    mean_d.value,
                    coils.value,
                    free_l.value,
                    travel.value,
                );
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(
                        &[
                            ("wire_diameter", wire_d),
                            ("mean_diameter", mean_d),
                            ("active_coils", coils),
                            ("free_length", free_l),
                            ("travel", travel),
                        ],
                        active_loop,
                    ),
                });
                Ok(Value::Part(tp))
            }
            "coil_spring_full" => {
                check_arity(method, args, 10, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let wire_d = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let mean_d = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let coils = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let free_l = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                let comp_len = match &args[5] {
                    Value::Option(None) => None,
                    Value::Option(Some(inner)) => {
                        Some(expect_into_mm(inner, arg_exprs[5].span(), self.source)?)
                    }
                    other => {
                        return Err(self.source.err(
                            arg_exprs[5].span(),
                            format!(
                                "expected `Option<f64>` for `compressed_length`, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                let travel = expect_into_mm(&args[6], arg_exprs[6].span(), self.source)?;
                let right_handed = expect_bool(&args[7], arg_exprs[7].span(), self.source)?;
                let end_style = match &args[8] {
                    Value::StandardEnum(standard_methods::StandardEnumValue::SpringEndStyle(s)) => {
                        *s
                    }
                    Value::Str(s) => SpringEndStyle::parse(s).ok_or_else(|| {
                        self.source
                            .err(arg_exprs[8].span(), format!("unknown SpringEndStyle `{s}`"))
                    })?,
                    other => {
                        return Err(self.source.err(
                            arg_exprs[8].span(),
                            format!(
                                "expected `SpringEndStyle`, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                let name = expect_opt_str(&args[9], arg_exprs[9].span(), self.source)?;
                self.ensure_feature_id_free(&tp.part, &id, span)?;
                tp.part = tp.part.coil_spring_full(
                    &id,
                    wire_d.value,
                    mean_d.value,
                    coils.value,
                    free_l.value,
                    comp_len.as_ref().map(|s| s.value),
                    travel.value,
                    right_handed,
                    end_style,
                    name.as_deref(),
                );
                let mut fields = self.scalar_fields(
                    &[
                        ("wire_diameter", wire_d),
                        ("mean_diameter", mean_d),
                        ("active_coils", coils),
                        ("free_length", free_l),
                        ("travel", travel),
                    ],
                    active_loop,
                );
                if let Some(cl) = comp_len {
                    push_scalar_field("compressed_length", &cl, active_loop, &mut fields);
                }
                tp.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::Part(tp))
            }
            _ => unreachable!("unexpected coil spring method `{method}`"),
        }
    }
}
