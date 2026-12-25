//! `eval_rust_dsl` support for [`crate::sheet_metal::SheetMetal`], [`crate::sheet_metal::ReliefKind`],
//! and [`crate::sheet_metal::BendDirection`].

use cadio_model::{BendDirection, CornerReliefKind, ReliefEnd, SourceLocation};

use super::*;
use crate::sheet_metal::SheetMetal;

#[derive(Clone, Debug)]
pub(super) struct TrackedSheetMetal {
    pub(super) sheet: SheetMetal,
    pub(super) feature_metas: Vec<FeatureMeta>,
}

impl EvalCtx<'_> {
    pub(super) fn eval_sheet_metal_base_flange(
        &self,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity("SheetMetal::base_flange", args, 4, span, self.source)?;
        let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let width_t = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
        let height_t = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
        let thickness_t = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;

        let active_loop = self.active_loop();
        let mut fields = Vec::new();
        push_scalar_field("width_mm", &width_t, active_loop, &mut fields);
        push_scalar_field("height_mm", &height_t, active_loop, &mut fields);
        push_scalar_field("thickness_mm", &thickness_t, active_loop, &mut fields);

        let sheet = SheetMetal::base_flange_at(
            name,
            width_t.value,
            height_t.value,
            thickness_t.value,
            SourceLocation::new("src/lib.rs", line as u32),
        );
        Ok(Value::SheetMetal(TrackedSheetMetal {
            sheet,
            feature_metas: vec![FeatureMeta { line, fields }],
        }))
    }

    pub(super) fn eval_sheet_metal_base_polygon(
        &self,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        check_arity("SheetMetal::base_polygon", args, 3, span, self.source)?;
        let name = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let points_t = expect_point2_list(&args[1], arg_exprs[1].span(), self.source)?;
        let thickness_t = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;

        let active_loop = self.active_loop();
        let mut fields = Vec::new();
        push_scalar_field("thickness_mm", &thickness_t, active_loop, &mut fields);
        let points: Vec<[f64; 2]> = points_t.iter().map(|[x, y]| [x.value, y.value]).collect();

        let sheet = SheetMetal::base_polygon_at(
            name,
            points,
            thickness_t.value,
            SourceLocation::new("src/lib.rs", line as u32),
        );
        Ok(Value::SheetMetal(TrackedSheetMetal {
            sheet,
            feature_metas: vec![FeatureMeta { line, fields }],
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn eval_sheet_metal_method(
        &self,
        mut tracked: TrackedSheetMetal,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        let at = SourceLocation::new("src/lib.rs", line as u32);
        match method {
            "material" => {
                check_arity(method, args, 1, span, self.source)?;
                let mat = match &args[0] {
                    Value::Material(m) => m.clone(),
                    Value::Str(s) => s.clone(),
                    other => {
                        return Err(self.source.err(
                            arg_exprs[0].span(),
                            format!(
                                "expected `Material` or `&str`, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                tracked.sheet = tracked.sheet.material(mat);
                Ok(Value::SheetMetal(tracked))
            }
            "plane" => {
                check_arity(method, args, 1, span, self.source)?;
                let plane = match &args[0] {
                    Value::Str(s) => s.clone(),
                    Value::Plane(Plane::XY) => "xy".to_owned(),
                    Value::Plane(Plane::XZ) => "xz".to_owned(),
                    Value::Plane(Plane::YZ) => "yz".to_owned(),
                    other => {
                        return Err(self.source.err(
                            arg_exprs[0].span(),
                            format!(
                                "expected `Plane` or `&str`, found {}",
                                value_kind_name(other)
                            ),
                        ));
                    }
                };
                tracked.sheet = tracked.sheet.plane(plane);
                Ok(Value::SheetMetal(tracked))
            }
            "k_factor" => {
                check_arity(method, args, 1, span, self.source)?;
                let k = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                if let Some(base_meta) = tracked.feature_metas.first_mut() {
                    push_scalar_field("k_factor", &k, active_loop, &mut base_meta.fields);
                }
                tracked.sheet = tracked.sheet.k_factor(k.value);
                Ok(Value::SheetMetal(tracked))
            }
            "inside_radius" => {
                check_arity(method, args, 1, span, self.source)?;
                let r = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                if let Some(base_meta) = tracked.feature_metas.first_mut() {
                    push_scalar_field("inside_radius_mm", &r, active_loop, &mut base_meta.fields);
                }
                tracked.sheet = tracked.sheet.inside_radius(mm(r.value));
                Ok(Value::SheetMetal(tracked))
            }
            "edge_flange" | "edge_flange_down" => {
                check_arity(method, args, 4, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let edge = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let angle_t = expect_into_deg(&args[2], arg_exprs[2].span(), self.source)?;
                let length_t = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let dir = if method == "edge_flange_down" {
                    BendDirection::Down
                } else {
                    BendDirection::Up
                };
                let mut fields = Vec::new();
                push_scalar_field("angle_deg", &angle_t, active_loop, &mut fields);
                push_scalar_field("length_mm", &length_t, active_loop, &mut fields);
                tracked.sheet = tracked.sheet.edge_flange_at(
                    "base".to_owned(),
                    id,
                    edge,
                    angle_t.value,
                    length_t.value,
                    None,
                    None,
                    dir,
                    at,
                );
                tracked.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::SheetMetal(tracked))
            }
            "edge_flange_on" => {
                check_arity(method, args, 5, span, self.source)?;
                let parent = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let id = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let edge = expect_str(&args[2], arg_exprs[2].span(), self.source)?;
                let angle_t = expect_into_deg(&args[3], arg_exprs[3].span(), self.source)?;
                let length_t = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                let mut fields = Vec::new();
                push_scalar_field("angle_deg", &angle_t, active_loop, &mut fields);
                push_scalar_field("length_mm", &length_t, active_loop, &mut fields);
                tracked.sheet = tracked.sheet.edge_flange_at(
                    parent,
                    id,
                    edge,
                    angle_t.value,
                    length_t.value,
                    None,
                    None,
                    BendDirection::Up,
                    at,
                );
                tracked.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::SheetMetal(tracked))
            }
            "edge_flange_with" => {
                check_arity(method, args, 6, span, self.source)?;
                let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let edge = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
                let angle_t = expect_into_deg(&args[2], arg_exprs[2].span(), self.source)?;
                let length_t = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let radius_t = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                let k_t = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                let mut fields = Vec::new();
                push_scalar_field("angle_deg", &angle_t, active_loop, &mut fields);
                push_scalar_field("length_mm", &length_t, active_loop, &mut fields);
                push_scalar_field("inside_radius_mm", &radius_t, active_loop, &mut fields);
                push_scalar_field("k_factor", &k_t, active_loop, &mut fields);
                tracked.sheet = tracked.sheet.edge_flange_at(
                    "base".to_owned(),
                    id,
                    edge,
                    angle_t.value,
                    length_t.value,
                    Some(radius_t.value),
                    Some(k_t.value),
                    BendDirection::Up,
                    at,
                );
                tracked.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::SheetMetal(tracked))
            }
            "with_direction" => {
                check_arity(method, args, 1, span, self.source)?;
                let dir = expect_bend_direction(&args[0], arg_exprs[0].span(), self.source)?;
                tracked.sheet = tracked.sheet.with_direction(dir);
                Ok(Value::SheetMetal(tracked))
            }
            "with_inside_radius" => {
                check_arity(method, args, 1, span, self.source)?;
                let r = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                if let Some(meta) = tracked.feature_metas.last_mut() {
                    push_scalar_field("inside_radius_mm", &r, active_loop, &mut meta.fields);
                }
                tracked.sheet = tracked.sheet.with_inside_radius(mm(r.value));
                Ok(Value::SheetMetal(tracked))
            }
            "with_k_factor" => {
                check_arity(method, args, 1, span, self.source)?;
                let k = expect_scalar(&args[0], arg_exprs[0].span(), self.source)?;
                if let Some(meta) = tracked.feature_metas.last_mut() {
                    push_scalar_field("k_factor", &k, active_loop, &mut meta.fields);
                }
                tracked.sheet = tracked.sheet.with_k_factor(k.value);
                Ok(Value::SheetMetal(tracked))
            }
            "with_bend_allowance" => {
                check_arity(method, args, 1, span, self.source)?;
                let ba = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                tracked.sheet = tracked.sheet.with_bend_allowance(mm(ba.value));
                Ok(Value::SheetMetal(tracked))
            }
            "with_bend_deduction" => {
                check_arity(method, args, 1, span, self.source)?;
                let bd = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                tracked.sheet = tracked.sheet.with_bend_deduction(mm(bd.value));
                Ok(Value::SheetMetal(tracked))
            }
            "with_offsets" => {
                check_arity(method, args, 2, span, self.source)?;
                let start = expect_into_mm(&args[0], arg_exprs[0].span(), self.source)?;
                let end = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                if let Some(meta) = tracked.feature_metas.last_mut() {
                    push_scalar_field("start_offset_mm", &start, active_loop, &mut meta.fields);
                    push_scalar_field("end_offset_mm", &end, active_loop, &mut meta.fields);
                }
                tracked.sheet = tracked.sheet.with_offsets(mm(start.value), mm(end.value));
                Ok(Value::SheetMetal(tracked))
            }
            "corner_relief" => {
                check_arity(method, args, 1, span, self.source)?;
                let kind = expect_relief_kind(&args[0], arg_exprs[0].span(), self.source)?;
                tracked.sheet =
                    tracked
                        .sheet
                        .corner_relief_at(None, kind, None, None, ReliefEnd::Both, at);
                tracked.feature_metas.push(FeatureMeta {
                    line,
                    fields: Vec::new(),
                });
                Ok(Value::SheetMetal(tracked))
            }
            "corner_relief_sized" => {
                check_arity(method, args, 3, span, self.source)?;
                let kind = expect_relief_kind(&args[0], arg_exprs[0].span(), self.source)?;
                let w = expect_into_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let d = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
                let mut fields = Vec::new();
                push_scalar_field("width_mm", &w, active_loop, &mut fields);
                push_scalar_field("depth_mm", &d, active_loop, &mut fields);
                tracked.sheet = tracked.sheet.corner_relief_at(
                    None,
                    kind,
                    Some(w.value),
                    Some(d.value),
                    ReliefEnd::Both,
                    at,
                );
                tracked.feature_metas.push(FeatureMeta { line, fields });
                Ok(Value::SheetMetal(tracked))
            }
            "rule" => {
                check_arity(method, args, 1, span, self.source)?;
                let Value::Rule(rule) = &args[0] else {
                    return Err(self.source.err(
                        arg_exprs[0].span(),
                        format!("expected `Rule`, found {}", value_kind_name(&args[0])),
                    ));
                };
                tracked.sheet = tracked.sheet.rule(rule.clone());
                Ok(Value::SheetMetal(tracked))
            }
            "placed" => {
                check_arity(method, args, 1, span, self.source)?;
                let Value::Placement(tp) = &args[0] else {
                    return Err(self.source.err(
                        arg_exprs[0].span(),
                        format!("expected `Placement`, found {}", value_kind_name(&args[0])),
                    ));
                };
                tracked.sheet = tracked.sheet.placed(tp.placement);
                Ok(Value::SheetMetal(tracked))
            }
            "to_part" => {
                check_arity(method, args, 0, span, self.source)?;
                let tp = self.lower_sheet_metal_to_tracked_part(tracked, span)?;
                Ok(Value::Part(tp))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `SheetMetal`"),
            )),
        }
    }

    pub(super) fn lower_sheet_metal_to_tracked_part(
        &self,
        tracked: TrackedSheetMetal,
        span: Span,
    ) -> Result<TrackedPart, DslEvalError> {
        let part = tracked
            .sheet
            .to_part()
            .map_err(|err| self.source.err(span, err.to_string()))?;
        let mut feature_metas = tracked.feature_metas;
        let fallback_line = self.source.line_col(span).0;
        while feature_metas.len() < part.features().len() {
            feature_metas.push(FeatureMeta {
                line: fallback_line,
                fields: Vec::new(),
            });
        }
        feature_metas.truncate(part.features().len());
        Ok(TrackedPart {
            part,
            feature_metas,
            explicit_binds: Vec::new(),
            tracked_anchors: BTreeMap::new(),
        })
    }
}

fn expect_relief_kind(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<CornerReliefKind, DslEvalError> {
    match val {
        Value::ReliefKind(kind) => Ok(*kind),
        other => Err(source.err(
            span,
            format!(
                "expected `ReliefKind` (`Rectangular`, `Obround`, or `Tear`), found {}",
                value_kind_name(other)
            ),
        )),
    }
}

fn expect_bend_direction(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<BendDirection, DslEvalError> {
    match val {
        Value::BendDirection(dir) => Ok(*dir),
        other => Err(source.err(
            span,
            format!(
                "expected `BendDirection` (`Up` or `Down`), found {}",
                value_kind_name(other)
            ),
        )),
    }
}
