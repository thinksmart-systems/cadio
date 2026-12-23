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
}
