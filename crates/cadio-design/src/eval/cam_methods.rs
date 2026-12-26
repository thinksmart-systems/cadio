//! `eval_rust_dsl` support for [`crate::CamSetup`], [`cadio_model::ToolSpec`],
//! [`cadio_model::CamWorkPlane`], [`cadio_model::RotaryConvention`], and `Part::cam_toolpath`.

use cadio_model::{CamWorkPlane, RotaryConvention, ToolSpec};

use super::*;
use crate::cam::CamSetup;

impl EvalCtx<'_> {
    pub(super) fn eval_cam_call(
        &self,
        fn_name: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Option<Value>, DslEvalError> {
        match fn_name {
            "ToolSpec::flat_end_mill"
            | "cadio_design::ToolSpec::flat_end_mill"
            | "cadio_model::ToolSpec::flat_end_mill" => {
                check_arity(fn_name, args, 6, span, self.source)?;
                let tn = expect_u64(&args[0], arg_exprs[0].span(), self.source)? as u16;
                let dia = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let flute = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let rpm = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let feed = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let plunge = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                let spec = ToolSpec::flat_end_mill(
                    tn,
                    dia.value,
                    flute.value,
                    rpm.value,
                    feed.value,
                    plunge.value,
                );
                spec.validate()
                    .map_err(|e| self.source.err(span, format!("invalid ToolSpec: {e}")))?;
                Ok(Some(Value::ToolSpec(Box::new(spec))))
            }
            "ToolSpec::ball_end_mill"
            | "cadio_design::ToolSpec::ball_end_mill"
            | "cadio_model::ToolSpec::ball_end_mill" => {
                check_arity(fn_name, args, 6, span, self.source)?;
                let tn = expect_u64(&args[0], arg_exprs[0].span(), self.source)? as u16;
                let dia = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let flute = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let rpm = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let feed = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let plunge = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                let spec = ToolSpec::ball_end_mill(
                    tn,
                    dia.value,
                    flute.value,
                    rpm.value,
                    feed.value,
                    plunge.value,
                );
                spec.validate()
                    .map_err(|e| self.source.err(span, format!("invalid ToolSpec: {e}")))?;
                Ok(Some(Value::ToolSpec(Box::new(spec))))
            }
            "ToolSpec::drill"
            | "cadio_design::ToolSpec::drill"
            | "cadio_model::ToolSpec::drill" => {
                check_arity(fn_name, args, 5, span, self.source)?;
                let tn = expect_u64(&args[0], arg_exprs[0].span(), self.source)? as u16;
                let dia = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let flute = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let rpm = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let plunge = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                let spec = ToolSpec::drill(tn, dia.value, flute.value, rpm.value, plunge.value);
                spec.validate()
                    .map_err(|e| self.source.err(span, format!("invalid ToolSpec: {e}")))?;
                Ok(Some(Value::ToolSpec(Box::new(spec))))
            }
            "CamWorkPlane::new"
            | "cadio_design::CamWorkPlane::new"
            | "cadio_model::CamWorkPlane::new" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let origin = expect_vec3(&args[0], arg_exprs[0].span(), self.source)?;
                let normal = expect_vec3(&args[1], arg_exprs[1].span(), self.source)?;
                let x_axis = expect_vec3(&args[2], arg_exprs[2].span(), self.source)?;
                let wp = CamWorkPlane::new(
                    [origin[0].value, origin[1].value, origin[2].value],
                    [normal[0].value, normal[1].value, normal[2].value],
                    [x_axis[0].value, x_axis[1].value, x_axis[2].value],
                );
                wp.to_plane()
                    .map_err(|e| self.source.err(span, format!("invalid CamWorkPlane: {e}")))?;
                Ok(Some(Value::CamWorkPlane(wp)))
            }
            "CamWorkPlane::from_plane"
            | "cadio_design::CamWorkPlane::from_plane"
            | "cadio_model::CamWorkPlane::from_plane" => {
                check_arity(fn_name, args, 1, span, self.source)?;
                let line = self.source.line_col(span).0;
                let p = expect_model_plane(
                    &args[0],
                    arg_exprs[0].span(),
                    line,
                    self.active_loop(),
                    self.source,
                )?;
                Ok(Some(Value::CamWorkPlane(CamWorkPlane::from_plane(p.plane))))
            }
            "CamSetup::facing"
            | "cadio_design::CamSetup::facing"
            | "cadio_design::cam::CamSetup::facing" => {
                check_arity(fn_name, args, 5, span, self.source)?;
                let tool = expect_tool_spec(&args[0], arg_exprs[0].span(), self.source)?;
                let z_top = expect_scalar(&args[1], arg_exprs[1].span(), self.source)?;
                let z_tgt = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let step = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let axial = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                Ok(Some(Value::CamSetup(Box::new(CamSetup::facing(
                    tool,
                    z_top.value,
                    z_tgt.value,
                    step.value,
                    axial.value,
                )))))
            }
            "CamSetup::pocket_25d"
            | "cadio_design::CamSetup::pocket_25d"
            | "cadio_design::cam::CamSetup::pocket_25d" => {
                check_arity(fn_name, args, 5, span, self.source)?;
                let tool = expect_tool_spec(&args[0], arg_exprs[0].span(), self.source)?;
                let face = expect_u64(&args[1], arg_exprs[1].span(), self.source)?;
                let step = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let axial = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let allow = expect_scalar(&args[4], arg_exprs[4].span(), self.source)?;
                Ok(Some(Value::CamSetup(Box::new(CamSetup::pocket_25d(
                    tool,
                    face,
                    step.value,
                    axial.value,
                    allow.value,
                )))))
            }
            "CamSetup::contour_25d"
            | "cadio_design::CamSetup::contour_25d"
            | "cadio_design::cam::CamSetup::contour_25d" => {
                check_arity(fn_name, args, 5, span, self.source)?;
                let tool = expect_tool_spec(&args[0], arg_exprs[0].span(), self.source)?;
                let face = expect_u64(&args[1], arg_exprs[1].span(), self.source)?;
                let depth = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let axial = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let climb = expect_bool(&args[4], arg_exprs[4].span(), self.source)?;
                Ok(Some(Value::CamSetup(Box::new(CamSetup::contour_25d(
                    tool,
                    face,
                    depth.value,
                    axial.value,
                    climb,
                )))))
            }
            "CamSetup::contour_edges_25d"
            | "cadio_design::CamSetup::contour_edges_25d"
            | "cadio_design::cam::CamSetup::contour_edges_25d" => {
                check_arity(fn_name, args, 5, span, self.source)?;
                let tool = expect_tool_spec(&args[0], arg_exprs[0].span(), self.source)?;
                let edges = expect_u64_list(&args[1], arg_exprs[1].span(), self.source)?;
                let depth = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let axial = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let climb = expect_bool(&args[4], arg_exprs[4].span(), self.source)?;
                Ok(Some(Value::CamSetup(Box::new(
                    CamSetup::contour_edges_25d(tool, edges, depth.value, axial.value, climb),
                ))))
            }
            "CamSetup::drill_cycle"
            | "cadio_design::CamSetup::drill_cycle"
            | "cadio_design::cam::CamSetup::drill_cycle" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let tool = expect_tool_spec(&args[0], arg_exprs[0].span(), self.source)?;
                let holes = expect_u64_list(&args[1], arg_exprs[1].span(), self.source)?;
                let peck = match &args[2] {
                    Value::Option(None) => None,
                    Value::Option(Some(inner)) => {
                        Some(expect_scalar(inner, arg_exprs[2].span(), self.source)?.value)
                    }
                    other => {
                        return Err(self.source.err(
                            arg_exprs[2].span(),
                            format!(
                                "expected `Option<f64>` for `peck_depth_mm`, got {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                let retract = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                Ok(Some(Value::CamSetup(Box::new(CamSetup::drill_cycle(
                    tool,
                    holes,
                    peck,
                    retract.value,
                )))))
            }
            "CamSetup::ball_end_3axis"
            | "cadio_design::CamSetup::ball_end_3axis"
            | "cadio_design::cam::CamSetup::ball_end_3axis" => {
                check_arity(fn_name, args, 4, span, self.source)?;
                let tool = expect_tool_spec(&args[0], arg_exprs[0].span(), self.source)?;
                let faces = expect_u64_list(&args[1], arg_exprs[1].span(), self.source)?;
                let scallop = expect_scalar(&args[2], arg_exprs[2].span(), self.source)?;
                let along = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                Ok(Some(Value::CamSetup(Box::new(CamSetup::ball_end_3axis(
                    tool,
                    faces,
                    scallop.value,
                    along.value,
                )))))
            }
            "CamSetup::indexed_5axis"
            | "cadio_design::CamSetup::indexed_5axis"
            | "cadio_design::cam::CamSetup::indexed_5axis" => {
                check_arity(fn_name, args, 3, span, self.source)?;
                let wp = expect_cam_work_plane(&args[0], arg_exprs[0].span(), self.source)?;
                let conv = expect_rotary_convention(&args[1], arg_exprs[1].span(), self.source)?;
                let sub = expect_cam_setup(&args[2], arg_exprs[2].span(), self.source)?;
                Ok(Some(Value::CamSetup(Box::new(CamSetup::indexed_5axis(
                    wp, conv, sub,
                )))))
            }
            _ => Ok(None),
        }
    }

    pub(super) fn eval_tool_spec_method(
        &self,
        mut spec: ToolSpec,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "clone" => {
                check_arity(method, args, 0, span, self.source)?;
                Ok(Value::ToolSpec(Box::new(spec)))
            }
            "with_corner_radius_mm" => {
                check_arity(method, args, 1, span, self.source)?;
                let r = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                spec = spec.with_corner_radius_mm(r.value);
                spec.validate()
                    .map_err(|e| self.source.err(span, format!("invalid ToolSpec: {e}")))?;
                Ok(Value::ToolSpec(Box::new(spec)))
            }
            "with_feed_mm_min" => {
                check_arity(method, args, 1, span, self.source)?;
                let f = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                spec = spec.with_feed_mm_min(f.value);
                spec.validate()
                    .map_err(|e| self.source.err(span, format!("invalid ToolSpec: {e}")))?;
                Ok(Value::ToolSpec(Box::new(spec)))
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported method `.{method}` on ToolSpec"))),
        }
    }

    pub(super) fn eval_cam_setup_method(
        &self,
        mut setup: CamSetup,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "named" => {
                check_arity(method, args, 1, span, self.source)?;
                let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                setup = setup.named(name);
                Ok(Value::CamSetup(Box::new(setup)))
            }
            "on_body" => {
                check_arity(method, args, 1, span, self.source)?;
                let body = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                setup = setup.on_body(body);
                Ok(Value::CamSetup(Box::new(setup)))
            }
            "safe_z_mm" => {
                check_arity(method, args, 1, span, self.source)?;
                let z = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                setup = setup.safe_z_mm(z.value);
                Ok(Value::CamSetup(Box::new(setup)))
            }
            "gouge_tolerance_mm" => {
                check_arity(method, args, 1, span, self.source)?;
                let tol = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                setup = setup.gouge_tolerance_mm(tol.value);
                Ok(Value::CamSetup(Box::new(setup)))
            }
            _ => Err(self
                .source
                .err(span, format!("unsupported method `.{method}` on CamSetup"))),
        }
    }

    pub(super) fn eval_part_cam_toolpath(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity("cam_toolpath", args, 2, span, self.source)?;
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let setup = expect_cam_setup(&args[1], arg_exprs[1].span(), self.source)?;
        self.ensure_feature_id_free(&tp.part, &id, span)?;
        tp.part = tp
            .part
            .try_cam_toolpath(&id, setup)
            .map_err(|err| self.source.err(span, err.to_string()))?;
        tp.feature_metas.push(FeatureMeta {
            line,
            fields: Vec::new(),
        });
        Ok(Value::Part(tp))
    }
}

fn expect_tool_spec(
    val: &Value,
    span: Span,
    source: &SourceIndex,
) -> Result<ToolSpec, DslEvalError> {
    match val {
        Value::ToolSpec(spec) => Ok((**spec).clone()),
        other => Err(source.err(
            span,
            format!("expected `ToolSpec`, got {}", value_kind_name(other)),
        )),
    }
}

fn expect_cam_work_plane(
    val: &Value,
    span: Span,
    source: &SourceIndex,
) -> Result<CamWorkPlane, DslEvalError> {
    match val {
        Value::CamWorkPlane(wp) => Ok(*wp),
        Value::ModelPlane(mp) => Ok(CamWorkPlane::from_plane(mp.plane)),
        other => Err(source.err(
            span,
            format!("expected `CamWorkPlane`, got {}", value_kind_name(other)),
        )),
    }
}

fn expect_rotary_convention(
    val: &Value,
    span: Span,
    source: &SourceIndex,
) -> Result<RotaryConvention, DslEvalError> {
    match val {
        Value::RotaryConvention(rc) => Ok(*rc),
        other => Err(source.err(
            span,
            format!(
                "expected `RotaryConvention`, got {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_cam_setup(
    val: &Value,
    span: Span,
    source: &SourceIndex,
) -> Result<CamSetup, DslEvalError> {
    match val {
        Value::CamSetup(s) => Ok((**s).clone()),
        other => Err(source.err(
            span,
            format!("expected `CamSetup`, got {}", value_kind_name(other)),
        )),
    }
}
