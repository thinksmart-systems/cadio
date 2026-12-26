//! `eval_rust_dsl` support for [`crate::Datum`], [`crate::Fcf`], [`PmiStandard`],
//! [`DatumGeometryKind`], [`MaterialCondition`], `Part::datum_feature`,
//! `Part::try_datum_feature`, `Part::feature_control_frame`, and `Part::try_feature_control_frame`.

use cadio_model::{DatumGeometryKind, MaterialCondition, PmiStandard};

use super::*;
use crate::pmi::{Datum, Fcf};

#[derive(Clone, Debug)]
pub(super) struct TrackedFcf {
    pub(super) fcf: Fcf,
    pub(super) tolerance: TrackedScalar,
    pub(super) unequal_outer: Option<TrackedScalar>,
}

fn expect_datum_char(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<char, DslEvalError> {
    match val {
        Value::Char(c) => Ok(*c),
        Value::Str(s) => {
            let mut chars = s.trim().chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Ok(c),
                _ => Err(source.err(span, format!("expected single datum letter, found `{s}`"))),
            }
        }
        other => Err(source.err(
            span,
            format!(
                "expected char or datum letter string, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_pmi_standard(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<PmiStandard, DslEvalError> {
    match val {
        Value::PmiStandard(std) => Ok(*std),
        Value::Str(s) => PmiStandard::parse(s)
            .ok_or_else(|| source.err(span, format!("unknown PmiStandard `{s}`"))),
        other => Err(source.err(
            span,
            format!("expected PmiStandard, found {}", value_kind_name(other)),
        )),
    }
}

fn expect_datum_kind(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<DatumGeometryKind, DslEvalError> {
    match val {
        Value::DatumGeometryKind(k) => Ok(*k),
        Value::Str(s) => DatumGeometryKind::parse(s)
            .ok_or_else(|| source.err(span, format!("unknown DatumGeometryKind `{s}`"))),
        other => Err(source.err(
            span,
            format!(
                "expected DatumGeometryKind, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_material_condition(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<MaterialCondition, DslEvalError> {
    match val {
        Value::MaterialCondition(mc) => Ok(*mc),
        Value::Str(s) => MaterialCondition::parse(s)
            .ok_or_else(|| source.err(span, format!("unknown MaterialCondition `{s}`"))),
        other => Err(source.err(
            span,
            format!(
                "expected MaterialCondition, found {}",
                value_kind_name(other)
            ),
        )),
    }
}

impl EvalCtx<'_> {
    pub(super) fn try_eval_pmi_path(&self, joined: &str) -> Option<Value> {
        let stripped = joined
            .strip_prefix("cadio_design::pmi::")
            .or_else(|| joined.strip_prefix("cadio_design::"))
            .or_else(|| joined.strip_prefix("cadio_model::pmi::"))
            .or_else(|| joined.strip_prefix("cadio_model::"))
            .unwrap_or(joined);
        match stripped {
            "PmiStandard::Iso1101" => Some(Value::PmiStandard(PmiStandard::Iso1101)),
            "PmiStandard::AsmeY14_5" => Some(Value::PmiStandard(PmiStandard::AsmeY14_5)),
            "PmiStandard::GbT1182" => Some(Value::PmiStandard(PmiStandard::GbT1182)),
            "DatumGeometryKind::Plane" => Some(Value::DatumGeometryKind(DatumGeometryKind::Plane)),
            "DatumGeometryKind::Axis" => Some(Value::DatumGeometryKind(DatumGeometryKind::Axis)),
            "DatumGeometryKind::CenterPlane" => {
                Some(Value::DatumGeometryKind(DatumGeometryKind::CenterPlane))
            }
            "MaterialCondition::Rfs" => Some(Value::MaterialCondition(MaterialCondition::Rfs)),
            "MaterialCondition::Mmc" => Some(Value::MaterialCondition(MaterialCondition::Mmc)),
            "MaterialCondition::Lmc" => Some(Value::MaterialCondition(MaterialCondition::Lmc)),
            _ => None,
        }
    }

    pub(super) fn try_eval_pmi_call(
        &mut self,
        c: &syn::ExprCall,
    ) -> Result<Option<Value>, DslEvalError> {
        let syn::Expr::Path(func_path) = c.func.as_ref() else {
            return Ok(None);
        };
        let fn_name = path_string(&func_path.path);
        let stripped = fn_name
            .strip_prefix("cadio_design::pmi::")
            .or_else(|| fn_name.strip_prefix("cadio_design::"))
            .unwrap_or(&fn_name);
        let is_pmi = matches!(
            stripped,
            "Datum::new"
                | "Datum::plane"
                | "Datum::axis"
                | "Datum::center_plane"
                | "Fcf::flatness"
                | "Fcf::cylindricity"
                | "Fcf::parallelism"
                | "Fcf::perpendicularity"
                | "Fcf::concentricity"
                | "Fcf::position"
                | "Fcf::circular_runout"
                | "Fcf::total_runout"
                | "Fcf::profile_of_surface"
        );
        if !is_pmi {
            return Ok(None);
        }

        let span = c.span();
        let mut args = Vec::with_capacity(c.args.len());
        for arg in &c.args {
            args.push(self.eval_expr(arg)?);
        }

        let val = match stripped {
            "Datum::new" => {
                check_arity(&fn_name, &args, 2, span, self.source)?;
                let label = expect_datum_char(&args[0], c.args[0].span(), self.source)?;
                let kind = expect_datum_kind(&args[1], c.args[1].span(), self.source)?;
                Value::PmiDatum(Box::new(Datum::new(label, kind)))
            }
            "Datum::plane" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let label = expect_datum_char(&args[0], c.args[0].span(), self.source)?;
                Value::PmiDatum(Box::new(Datum::plane(label)))
            }
            "Datum::axis" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let label = expect_datum_char(&args[0], c.args[0].span(), self.source)?;
                Value::PmiDatum(Box::new(Datum::axis(label)))
            }
            "Datum::center_plane" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let label = expect_datum_char(&args[0], c.args[0].span(), self.source)?;
                Value::PmiDatum(Box::new(Datum::center_plane(label)))
            }
            "Fcf::flatness"
            | "Fcf::cylindricity"
            | "Fcf::parallelism"
            | "Fcf::perpendicularity"
            | "Fcf::concentricity"
            | "Fcf::position"
            | "Fcf::circular_runout"
            | "Fcf::total_runout"
            | "Fcf::profile_of_surface" => {
                check_arity(&fn_name, &args, 1, span, self.source)?;
                let tol = expect_into_mm(&args[0], c.args[0].span(), self.source)?;
                let fcf = match stripped {
                    "Fcf::flatness" => Fcf::flatness(tol.value),
                    "Fcf::cylindricity" => Fcf::cylindricity(tol.value),
                    "Fcf::parallelism" => Fcf::parallelism(tol.value),
                    "Fcf::perpendicularity" => Fcf::perpendicularity(tol.value),
                    "Fcf::concentricity" => Fcf::concentricity(tol.value),
                    "Fcf::position" => Fcf::position(tol.value),
                    "Fcf::circular_runout" => Fcf::circular_runout(tol.value),
                    "Fcf::total_runout" => Fcf::total_runout(tol.value),
                    _ => Fcf::profile_of_surface(tol.value),
                };
                Value::PmiFcf(Box::new(TrackedFcf {
                    fcf,
                    tolerance: tol,
                    unequal_outer: None,
                }))
            }
            _ => unreachable!(),
        };
        Ok(Some(val))
    }

    pub(super) fn eval_pmi_datum_method(
        &self,
        mut datum: Datum,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "on_face" => {
                check_arity(method, args, 2, span, self.source)?;
                let body = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let face_id = expect_u64(&args[1], arg_exprs[1].span(), self.source)?;
                datum = datum.on_face(body, face_id);
                Ok(Value::PmiDatum(Box::new(datum)))
            }
            "on_anchor" => {
                check_arity(method, args, 2, span, self.source)?;
                let body = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let anchor_id = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                datum = datum.on_anchor(body, anchor_id);
                Ok(Value::PmiDatum(Box::new(datum)))
            }
            "on_faces" | "on_selector" => {
                check_arity(method, args, 2, span, self.source)?;
                let body = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let query = expect_tracked_face_query(&args[1], arg_exprs[1].span(), self.source)?;
                datum = datum.on_faces(body, query.query);
                Ok(Value::PmiDatum(Box::new(datum)))
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported method `.{method}` on `Datum`"))),
        }
    }

    pub(super) fn eval_pmi_fcf_method(
        &self,
        mut tf: TrackedFcf,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "standard" => {
                check_arity(method, args, 1, span, self.source)?;
                let std = expect_pmi_standard(&args[0], arg_exprs[0].span(), self.source)?;
                tf.fcf = tf.fcf.standard(std);
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "diameter_zone" => {
                check_arity(method, args, 0, span, self.source)?;
                tf.fcf = tf.fcf.diameter_zone();
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "planar_zone" => {
                check_arity(method, args, 0, span, self.source)?;
                tf.fcf = tf.fcf.planar_zone();
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "mmc" => {
                check_arity(method, args, 0, span, self.source)?;
                tf.fcf = tf.fcf.mmc();
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "lmc" => {
                check_arity(method, args, 0, span, self.source)?;
                tf.fcf = tf.fcf.lmc();
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "rfs" => {
                check_arity(method, args, 0, span, self.source)?;
                tf.fcf = tf.fcf.rfs();
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "material_condition" => {
                check_arity(method, args, 1, span, self.source)?;
                let mc = expect_material_condition(&args[0], arg_exprs[0].span(), self.source)?;
                tf.fcf = tf.fcf.material_condition(mc);
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "unequal_outer" => {
                check_arity(method, args, 1, span, self.source)?;
                let outer = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                tf.fcf = tf.fcf.unequal_outer(outer.value);
                tf.unequal_outer = Some(outer);
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "bilateral" => {
                check_arity(method, args, 1, span, self.source)?;
                let b = expect_bool(&args[0], arg_exprs[0].span(), self.source)?;
                tf.fcf = tf.fcf.bilateral(b);
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "datum" => {
                check_arity(method, args, 1, span, self.source)?;
                let lbl = expect_datum_char(&args[0], arg_exprs[0].span(), self.source)?;
                tf.fcf = tf.fcf.datum(lbl);
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "datum_mmc" => {
                check_arity(method, args, 1, span, self.source)?;
                let lbl = expect_datum_char(&args[0], arg_exprs[0].span(), self.source)?;
                tf.fcf = tf.fcf.datum_mmc(lbl);
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "datum_lmc" => {
                check_arity(method, args, 1, span, self.source)?;
                let lbl = expect_datum_char(&args[0], arg_exprs[0].span(), self.source)?;
                tf.fcf = tf.fcf.datum_lmc(lbl);
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "datum_ref" => {
                check_arity(method, args, 2, span, self.source)?;
                let lbl = expect_datum_char(&args[0], arg_exprs[0].span(), self.source)?;
                let mc = expect_material_condition(&args[1], arg_exprs[1].span(), self.source)?;
                tf.fcf = tf.fcf.datum_ref(lbl, mc);
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "on_face" => {
                check_arity(method, args, 2, span, self.source)?;
                let body = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let face_id = expect_u64(&args[1], arg_exprs[1].span(), self.source)?;
                tf.fcf = tf.fcf.on_face(body, face_id);
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "on_anchor" => {
                check_arity(method, args, 2, span, self.source)?;
                let body = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let anchor_id = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                tf.fcf = tf.fcf.on_anchor(body, anchor_id);
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            "on_faces" | "on_selector" => {
                check_arity(method, args, 2, span, self.source)?;
                let body = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let query = expect_tracked_face_query(&args[1], arg_exprs[1].span(), self.source)?;
                tf.fcf = tf.fcf.on_faces(body, query.query);
                Ok(Value::PmiFcf(Box::new(tf)))
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported method `.{method}` on `Fcf`"))),
        }
    }

    pub(super) fn eval_part_pmi_method(
        &self,
        mut tp: TrackedPart,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        match method {
            "datum_feature" | "try_datum_feature" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::PmiDatum(datum) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.datum_feature(...)` expects a `Datum`",
                    ));
                };
                tp.part = tp
                    .part
                    .try_datum_feature(&id, (**datum).clone())
                    .map_err(|err| self.source.err(span, err.to_string()))?;
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::Part(tp))
            }
            "feature_control_frame" | "try_feature_control_frame" => {
                check_arity(method, args, 2, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::PmiFcf(tf) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.feature_control_frame(...)` expects an `Fcf`",
                    ));
                };
                tp.part = tp
                    .part
                    .try_feature_control_frame(&id, tf.fcf.clone())
                    .map_err(|err| self.source.err(span, err.to_string()))?;
                let mut pairs = vec![("tolerance_mm", tf.tolerance.clone())];
                if let Some(outer) = &tf.unequal_outer {
                    pairs.push(("characteristic.unequal_outer_mm", outer.clone()));
                }
                tp.feature_metas.push(FeatureMeta {
                    line,
                    fields: self.scalar_fields(&pairs, active_loop),
                });
                Ok(Value::Part(tp))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported PMI method `.{method}` on `Part`"),
            )),
        }
    }
}
