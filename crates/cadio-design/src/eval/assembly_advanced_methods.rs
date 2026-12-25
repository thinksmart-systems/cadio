//! DSL evaluator support for Wave 3 Track 3B advanced mechanical mates (`gear_mate`,
//! `rack_and_pinion_mate`, `cam_follower_mate`, `limit_distance_mate`, `limit_angle_mate`),
//! `CamProfile`/`CamSegment` constructors, and `flexible(true)` sub-assembly mounts.

use cadio_model::{CamProfile, CamSegment};

use super::assembly_methods::{expect_axis_dir, expect_origin_mm};
use super::*;

impl EvalCtx<'_> {
    /// Intercept `CamProfile::*` constructor calls in `eval_rust_dsl`.
    pub(super) fn try_eval_advanced_assembly_call(
        &mut self,
        c: &syn::ExprCall,
    ) -> Result<Option<Value>, DslEvalError> {
        let syn::Expr::Path(path) = c.func.as_ref() else {
            return Ok(None);
        };
        let raw = path_string(&path.path);
        let short = strip_cam_prefix(&raw);
        if !matches!(
            short,
            "CamProfile::circle"
                | "CamProfile::ellipse"
                | "CamProfile::from_segments"
                | "CamProfile::nurbs"
        ) {
            return Ok(None);
        }

        let span = c.span();
        let mut args = Vec::with_capacity(c.args.len());
        for arg in &c.args {
            args.push(self.eval_expr(arg)?);
        }

        let profile = match short {
            "CamProfile::circle" => {
                check_arity(short, &args, 2, span, self.source)?;
                let center = expect_vec2_f64(&args[0], c.args[0].span(), self.source)?;
                let radius = expect_scalar(&args[1], c.args[1].span(), self.source)?.value;
                CamProfile::circle(center, radius)
            }
            "CamProfile::ellipse" => {
                check_arity(short, &args, 4, span, self.source)?;
                let center = expect_vec2_f64(&args[0], c.args[0].span(), self.source)?;
                let semi_major = expect_scalar(&args[1], c.args[1].span(), self.source)?.value;
                let semi_minor = expect_scalar(&args[2], c.args[2].span(), self.source)?.value;
                let rotation_deg = expect_scalar(&args[3], c.args[3].span(), self.source)?.value;
                CamProfile::ellipse(center, semi_major, semi_minor, rotation_deg)
            }
            "CamProfile::from_segments" => {
                check_arity(short, &args, 1, span, self.source)?;
                let segs = expect_cam_segments(&args[0], c.args[0].span(), self.source)?;
                CamProfile::from_segments(segs)
            }
            "CamProfile::nurbs" => {
                check_arity(short, &args, 4, span, self.source)?;
                let degree = expect_u32(&args[0], c.args[0].span(), self.source)? as usize;
                let control = expect_vec2_list(&args[1], c.args[1].span(), self.source)?;
                let weights = expect_f64_list(&args[2], c.args[2].span(), self.source)?;
                let knots = expect_f64_list(&args[3], c.args[3].span(), self.source)?;
                CamProfile::nurbs(degree, control, weights, knots)
            }
            _ => unreachable!(),
        };
        Ok(Some(Value::CamProfile(Box::new(profile))))
    }

    /// Evaluate struct literals for `MateKind::{Gear, RackAndPinion, CamFollower, LimitDistance,
    /// LimitAngle}`, `CamProfile::*`, and `CamSegment::*`.
    pub(super) fn try_eval_advanced_mate_struct(
        &self,
        name: &str,
        field_vals: &BTreeMap<String, (Value, Span)>,
        span: Span,
    ) -> Result<Option<Value>, DslEvalError> {
        let short_mate = strip_mate_prefix(name);
        match short_mate {
            "MateKind::Gear" => {
                let (rv, rspan) = field_vals
                    .get("ratio")
                    .ok_or_else(|| self.source.err(span, "MateKind::Gear missing `ratio`"))?;
                let ratio = expect_scalar(rv, *rspan, self.source)?;
                let reverse = match field_vals.get("reverse") {
                    Some((v, fspan)) => expect_bool(v, *fspan, self.source)?,
                    None => false,
                };
                return Ok(Some(Value::MateKind(TrackedMateKind::Gear {
                    ratio,
                    reverse,
                })));
            }
            "MateKind::RackAndPinion" => {
                let (pv, pspan) = field_vals.get("pitch_radius").ok_or_else(|| {
                    self.source
                        .err(span, "MateKind::RackAndPinion missing `pitch_radius`")
                })?;
                let pitch_radius = expect_scalar(pv, *pspan, self.source)?;
                let reverse = match field_vals.get("reverse") {
                    Some((v, fspan)) => expect_bool(v, *fspan, self.source)?,
                    None => false,
                };
                return Ok(Some(Value::MateKind(TrackedMateKind::RackAndPinion {
                    pitch_radius,
                    reverse,
                })));
            }
            "MateKind::CamFollower" => {
                let (pv, pspan) = field_vals.get("profile").ok_or_else(|| {
                    self.source
                        .err(span, "MateKind::CamFollower missing `profile`")
                })?;
                let Value::CamProfile(profile) = pv else {
                    return Err(self.source.err(
                        *pspan,
                        "MateKind::CamFollower `profile` expects `CamProfile`",
                    ));
                };
                let (rv, rspan) = field_vals.get("follower_radius").ok_or_else(|| {
                    self.source
                        .err(span, "MateKind::CamFollower missing `follower_radius`")
                })?;
                let follower_radius = expect_scalar(rv, *rspan, self.source)?;
                let contact_sense = match field_vals.get("contact_sense") {
                    Some((v, fspan)) => expect_scalar(v, *fspan, self.source)?,
                    None => TrackedScalar::implicit(1.0, "contact_sense", 1, None),
                };
                return Ok(Some(Value::MateKind(TrackedMateKind::CamFollower {
                    profile: profile.clone(),
                    follower_radius,
                    contact_sense,
                })));
            }
            "MateKind::LimitDistance" => {
                let (min_v, min_s) = field_vals.get("min").ok_or_else(|| {
                    self.source
                        .err(span, "MateKind::LimitDistance missing `min`")
                })?;
                let (max_v, max_s) = field_vals.get("max").ok_or_else(|| {
                    self.source
                        .err(span, "MateKind::LimitDistance missing `max`")
                })?;
                let min = expect_scalar(min_v, *min_s, self.source)?;
                let max = expect_scalar(max_v, *max_s, self.source)?;
                return Ok(Some(Value::MateKind(TrackedMateKind::LimitDistance {
                    min,
                    max,
                })));
            }
            "MateKind::LimitAngle" => {
                let (min_v, min_s) = field_vals.get("min_deg").ok_or_else(|| {
                    self.source
                        .err(span, "MateKind::LimitAngle missing `min_deg`")
                })?;
                let (max_v, max_s) = field_vals.get("max_deg").ok_or_else(|| {
                    self.source
                        .err(span, "MateKind::LimitAngle missing `max_deg`")
                })?;
                let min_deg = expect_scalar(min_v, *min_s, self.source)?;
                let max_deg = expect_scalar(max_v, *max_s, self.source)?;
                return Ok(Some(Value::MateKind(TrackedMateKind::LimitAngle {
                    min_deg,
                    max_deg,
                })));
            }
            _ => {}
        }

        let short_cam = strip_cam_prefix(name);
        match short_cam {
            "CamProfile::Circle" => {
                let center = match field_vals.get("center") {
                    Some((v, s)) => expect_vec2_f64(v, *s, self.source)?,
                    None => [0.0, 0.0],
                };
                let (rv, rs) = field_vals
                    .get("radius")
                    .ok_or_else(|| self.source.err(span, "CamProfile::Circle missing `radius`"))?;
                let radius = expect_scalar(rv, *rs, self.source)?.value;
                Ok(Some(Value::CamProfile(Box::new(CamProfile::Circle {
                    center,
                    radius,
                }))))
            }
            "CamProfile::Ellipse" => {
                let center = match field_vals.get("center") {
                    Some((v, s)) => expect_vec2_f64(v, *s, self.source)?,
                    None => [0.0, 0.0],
                };
                let (av, aspan) = field_vals.get("semi_major").ok_or_else(|| {
                    self.source
                        .err(span, "CamProfile::Ellipse missing `semi_major`")
                })?;
                let (bv, bspan) = field_vals.get("semi_minor").ok_or_else(|| {
                    self.source
                        .err(span, "CamProfile::Ellipse missing `semi_minor`")
                })?;
                let semi_major = expect_scalar(av, *aspan, self.source)?.value;
                let semi_minor = expect_scalar(bv, *bspan, self.source)?.value;
                let rotation_deg = match field_vals.get("rotation_deg") {
                    Some((v, s)) => expect_scalar(v, *s, self.source)?.value,
                    None => 0.0,
                };
                Ok(Some(Value::CamProfile(Box::new(CamProfile::Ellipse {
                    center,
                    semi_major,
                    semi_minor,
                    rotation_deg,
                }))))
            }
            "CamProfile::Profile" => {
                let (sv, sspan) = field_vals.get("segments").ok_or_else(|| {
                    self.source
                        .err(span, "CamProfile::Profile missing `segments`")
                })?;
                let segments = expect_cam_segments(sv, *sspan, self.source)?;
                Ok(Some(Value::CamProfile(Box::new(CamProfile::Profile {
                    segments,
                }))))
            }
            "CamProfile::NurbsCurve" => {
                let (dv, dspan) = field_vals.get("degree").ok_or_else(|| {
                    self.source
                        .err(span, "CamProfile::NurbsCurve missing `degree`")
                })?;
                let (cv, cspan) = field_vals.get("control").ok_or_else(|| {
                    self.source
                        .err(span, "CamProfile::NurbsCurve missing `control`")
                })?;
                let (wv, wspan) = field_vals.get("weights").ok_or_else(|| {
                    self.source
                        .err(span, "CamProfile::NurbsCurve missing `weights`")
                })?;
                let (kv, kspan) = field_vals.get("knots").ok_or_else(|| {
                    self.source
                        .err(span, "CamProfile::NurbsCurve missing `knots`")
                })?;
                Ok(Some(Value::CamProfile(Box::new(CamProfile::NurbsCurve {
                    degree: expect_u32(dv, *dspan, self.source)? as usize,
                    control: expect_vec2_list(cv, *cspan, self.source)?,
                    weights: expect_f64_list(wv, *wspan, self.source)?,
                    knots: expect_f64_list(kv, *kspan, self.source)?,
                }))))
            }
            "CamSegment::Line" => {
                let (sv, ss) = field_vals
                    .get("start")
                    .ok_or_else(|| self.source.err(span, "CamSegment::Line missing `start`"))?;
                let (ev, es) = field_vals
                    .get("end")
                    .ok_or_else(|| self.source.err(span, "CamSegment::Line missing `end`"))?;
                Ok(Some(Value::CamSegment(CamSegment::Line {
                    start: expect_vec2_f64(sv, *ss, self.source)?,
                    end: expect_vec2_f64(ev, *es, self.source)?,
                })))
            }
            "CamSegment::Arc" => {
                let (sv, ss) = field_vals
                    .get("start")
                    .ok_or_else(|| self.source.err(span, "CamSegment::Arc missing `start`"))?;
                let (tv, ts) = field_vals
                    .get("through")
                    .ok_or_else(|| self.source.err(span, "CamSegment::Arc missing `through`"))?;
                let (ev, es) = field_vals
                    .get("end")
                    .ok_or_else(|| self.source.err(span, "CamSegment::Arc missing `end`"))?;
                Ok(Some(Value::CamSegment(CamSegment::Arc {
                    start: expect_vec2_f64(sv, *ss, self.source)?,
                    through: expect_vec2_f64(tv, *ts, self.source)?,
                    end: expect_vec2_f64(ev, *es, self.source)?,
                })))
            }
            _ => Ok(None),
        }
    }

    /// Advanced fluent methods on `Assembly`.
    pub(super) fn eval_assembly_advanced_method(
        &self,
        mut ta: TrackedAssembly,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        match method {
            "place_flexible" => {
                check_arity(method, args, 3, span, self.source)?;
                let def = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                let Value::Placement(p) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.place_flexible(...)` expects a `Placement`",
                    ));
                };
                let quantity = expect_u32(&args[2], arg_exprs[2].span(), self.source)?;
                ta.assembly = ta
                    .assembly
                    .place_flexible(&def, p.placement, quantity)
                    .map_err(|err| self.source.err(span, err))?;
                ta.occurrence_metas.push(FeatureMeta {
                    line,
                    fields: p.fields(active_loop),
                });
                Ok(Value::Assembly(ta))
            }
            "place_assembly_flexible" => {
                check_arity(method, args, 2, span, self.source)?;
                let Value::Assembly(sub) = &args[0] else {
                    return Err(self.source.err(
                        arg_exprs[0].span(),
                        "`.place_assembly_flexible(...)` expects an `Assembly`",
                    ));
                };
                let Value::Placement(p) = &args[1] else {
                    return Err(self.source.err(
                        arg_exprs[1].span(),
                        "`.place_assembly_flexible(...)` expects a `Placement`",
                    ));
                };
                let before = ta.assembly.occurrences().len();
                let (product, sources) = ta
                    .assembly
                    .mount(&sub.assembly, p.placement)
                    .map_err(|err| self.source.err(span, err))?;
                ta.assembly = product;
                let after = ta.assembly.occurrences().len();
                for idx in before..after {
                    ta.assembly.mark_occurrence_flexible(idx);
                }
                ta.fit_metas.extend(
                    sources
                        .into_iter()
                        .map(|index| sub.fit_metas[index].clone()),
                );
                ta.mate_metas.extend_from_slice(&sub.mate_metas);
                for occ in &ta.assembly.occurrences()[before..] {
                    ta.occurrence_metas.push(locked_placement_meta(
                        occ.placement,
                        line,
                        "composed by place_assembly_flexible",
                    ));
                }
                Ok(Value::Assembly(ta))
            }
            "flexible" => {
                check_arity(method, args, 1, span, self.source)?;
                let enabled = expect_bool(&args[0], arg_exprs[0].span(), self.source)?;
                ta.assembly = ta.assembly.flexible(enabled);
                Ok(Value::Assembly(ta))
            }
            "ground" => {
                check_arity(method, args, 1, span, self.source)?;
                let entity = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
                ta.assembly = ta.assembly.ground(&entity);
                Ok(Value::Assembly(ta))
            }
            "gear_mate"
            | "rack_and_pinion_mate"
            | "cam_follower_mate"
            | "limit_distance_mate"
            | "limit_angle_mate" => {
                let (id, parent, child, kind) =
                    self.parse_advanced_mate_args(method, args, arg_exprs, span)?;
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
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `Assembly`"),
            )),
        }
    }

    /// Advanced methods on `AssemblyBuilder` inside `Assembly::build(...)`.
    pub(super) fn eval_adv_builder(
        &mut self,
        builder_idx: usize,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "gear_mate"
            | "rack_and_pinion_mate"
            | "cam_follower_mate"
            | "limit_distance_mate"
            | "limit_angle_mate" => {
                let (id, parent, child, kind) =
                    self.parse_advanced_mate_args(method, args, arg_exprs, span)?;
                self.push_builder_mate(builder_idx, id, &parent, &child, kind, line, span)?;
                Ok(Value::AssemblyBuilderRef(builder_idx))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `AssemblyBuilder`"),
            )),
        }
    }

    /// Advanced methods on `SubAssemblyRef` (`flexible(bool)`, `leaf_ids()`, `leaf_anchor(...)`).
    pub(super) fn eval_adv_sub(
        &mut self,
        sub: TrackedSubAssemblyRef,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        match method {
            "flexible" => {
                check_arity(method, args, 1, span, self.source)?;
                let enabled = expect_bool(&args[0], arg_exprs[0].span(), self.source)?;
                if let Some(ab) = self.active_assembly_builders.get_mut(sub.builder_idx) {
                    if enabled {
                        ab.rigid_sub_assemblies.retain(|r| r.name != sub.name);
                        ab.ta.assembly.mark_flexible_entities(&sub.leaf_ids);
                    } else {
                        ab.ta.assembly.unmark_flexible_entities(&sub.leaf_ids);
                    }
                }
                Ok(Value::SubAssemblyRef(sub))
            }
            "leaf_ids" => {
                check_arity(method, args, 0, span, self.source)?;
                Ok(Value::Array(
                    sub.leaf_ids.into_iter().map(Value::Str).collect(),
                ))
            }
            "leaf_anchor" => {
                check_arity(method, args, 3, span, self.source)?;
                let idx = expect_u32(&args[0], arg_exprs[0].span(), self.source)? as usize;
                let Some(entity_id) = sub.leaf_ids.get(idx).cloned() else {
                    return Err(self.source.err(
                        arg_exprs[0].span(),
                        format!("sub-assembly `{}` has no leaf at index {idx}", sub.name),
                    ));
                };
                let origin = expect_origin_mm(&args[1], arg_exprs[1].span(), self.source)?;
                let axis = expect_axis_dir(
                    &args[2],
                    arg_exprs[2].span(),
                    self.source,
                    line,
                    self.active_loop(),
                )?;
                let anchor = crate::anchor::Anchor::new(
                    "leaf",
                    [origin[0].value, origin[1].value, origin[2].value],
                    [axis[0].value, axis[1].value, axis[2].value],
                )
                .map_err(|err| self.source.err(span, err))?;
                let mk = |arr: [f64; 3], label: &str| {
                    [
                        TrackedScalar::implicit(arr[0], label, line, self.active_loop()),
                        TrackedScalar::implicit(arr[1], label, line, self.active_loop()),
                        TrackedScalar::implicit(arr[2], label, line, self.active_loop()),
                    ]
                };
                Ok(Value::TopologyAnchor(Box::new(
                    TrackedTopologyAnchor::from_tracked(
                        entity_id,
                        origin,
                        mk(anchor.normal, "anchor.normal"),
                        mk(anchor.ref_axis, "anchor.ref_axis"),
                        anchor.id,
                    ),
                )))
            }
            _ => Err(self.source.err(
                span,
                format!("unsupported method `.{method}` on `SubAssemblyRef`"),
            )),
        }
    }

    fn parse_advanced_mate_args(
        &self,
        method: &str,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        span: Span,
    ) -> Result<
        (
            String,
            TrackedTopologyAnchor,
            TrackedTopologyAnchor,
            TrackedMateKind,
        ),
        DslEvalError,
    > {
        let expected_arity = match method {
            "cam_follower_mate" => 6,
            _ => 5,
        };
        check_arity(method, args, expected_arity, span, self.source)?;
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let Value::TopologyAnchor(parent) = &args[1] else {
            return Err(self.source.err(
                arg_exprs[1].span(),
                format!("`.{method}(...)` expects an anchor for `parent`"),
            ));
        };
        let Value::TopologyAnchor(child) = &args[2] else {
            return Err(self.source.err(
                arg_exprs[2].span(),
                format!("`.{method}(...)` expects an anchor for `child`"),
            ));
        };
        let kind = match method {
            "gear_mate" => {
                let ratio = expect_scalar(&args[3], arg_exprs[3].span(), self.source)?;
                let reverse = expect_bool(&args[4], arg_exprs[4].span(), self.source)?;
                TrackedMateKind::Gear { ratio, reverse }
            }
            "rack_and_pinion_mate" => {
                let pitch_radius = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let reverse = expect_bool(&args[4], arg_exprs[4].span(), self.source)?;
                TrackedMateKind::RackAndPinion {
                    pitch_radius,
                    reverse,
                }
            }
            "cam_follower_mate" => {
                let Value::CamProfile(profile) = &args[3] else {
                    return Err(self.source.err(
                        arg_exprs[3].span(),
                        "`.cam_follower_mate(...)` expects a `CamProfile`",
                    ));
                };
                let follower_radius = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                let contact_sense = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
                TrackedMateKind::CamFollower {
                    profile: profile.clone(),
                    follower_radius,
                    contact_sense,
                }
            }
            "limit_distance_mate" => {
                let min = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
                let max = expect_into_mm(&args[4], arg_exprs[4].span(), self.source)?;
                TrackedMateKind::LimitDistance { min, max }
            }
            "limit_angle_mate" => {
                let min_deg = expect_into_deg(&args[3], arg_exprs[3].span(), self.source)?;
                let max_deg = expect_into_deg(&args[4], arg_exprs[4].span(), self.source)?;
                TrackedMateKind::LimitAngle { min_deg, max_deg }
            }
            _ => unreachable!(),
        };
        Ok((id, (**parent).clone(), (**child).clone(), kind))
    }
}

fn strip_cam_prefix(name: &str) -> &str {
    for prefix in [
        "cadio_model::mate_advanced::",
        "cadio_model::",
        "cadio_design::",
    ] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return rest;
        }
    }
    name
}

fn expect_vec2_f64(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<[f64; 2], DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(span, "expected `[f64; 2]`"));
    };
    if items.len() != 2 {
        return Err(source.err(
            span,
            format!("expected 2-element array, found {}", items.len()),
        ));
    }
    Ok([
        expect_scalar(&items[0], span, source)?.value,
        expect_scalar(&items[1], span, source)?.value,
    ])
}

fn expect_vec2_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<[f64; 2]>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(span, "expected `Vec<[f64; 2]>`"));
    };
    items
        .iter()
        .map(|item| expect_vec2_f64(item, span, source))
        .collect()
}

fn expect_f64_list(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<f64>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(span, "expected `Vec<f64>`"));
    };
    items
        .iter()
        .map(|item| Ok(expect_scalar(item, span, source)?.value))
        .collect()
}

fn expect_cam_segments(
    val: &Value,
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<Vec<CamSegment>, DslEvalError> {
    let Value::Array(items) = val else {
        return Err(source.err(span, "expected `Vec<CamSegment>`"));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Value::CamSegment(seg) = item else {
            return Err(source.err(span, "expected `CamSegment` element"));
        };
        out.push(seg.clone());
    }
    Ok(out)
}

impl TrackedMateKind {
    pub(super) fn advanced_to_mate_kind(&self) -> MateKind {
        match self {
            TrackedMateKind::Gear { ratio, reverse } => MateKind::Gear {
                ratio: ratio.value,
                reverse: *reverse,
            },
            TrackedMateKind::RackAndPinion {
                pitch_radius,
                reverse,
            } => MateKind::RackAndPinion {
                pitch_radius: pitch_radius.value,
                reverse: *reverse,
            },
            TrackedMateKind::CamFollower {
                profile,
                follower_radius,
                contact_sense,
            } => MateKind::CamFollower {
                profile: (**profile).clone(),
                follower_radius: follower_radius.value,
                contact_sense: contact_sense.value,
            },
            TrackedMateKind::LimitDistance { min, max } => MateKind::LimitDistance {
                min: min.value,
                max: max.value,
            },
            TrackedMateKind::LimitAngle { min_deg, max_deg } => MateKind::LimitAngle {
                min_deg: min_deg.value,
                max_deg: max_deg.value,
            },
            _ => unreachable!("non-advanced TrackedMateKind handled in eval.rs"),
        }
    }

    pub(super) fn advanced_fields(&self, active_loop: Option<usize>) -> Vec<FieldRecordEntry> {
        let entry = |json_key: String, scalar: &TrackedScalar| FieldRecordEntry {
            ownership: scalar.to_ownership(active_loop, &json_key),
            binding_expr: scalar.as_binding_expr(),
            json_key,
        };
        match self {
            TrackedMateKind::Gear { ratio, .. } => vec![entry("kind.ratio".to_owned(), ratio)],
            TrackedMateKind::RackAndPinion { pitch_radius, .. } => {
                vec![entry("kind.pitch_radius".to_owned(), pitch_radius)]
            }
            TrackedMateKind::CamFollower {
                follower_radius,
                contact_sense,
                ..
            } => vec![
                entry("kind.follower_radius".to_owned(), follower_radius),
                entry("kind.contact_sense".to_owned(), contact_sense),
            ],
            TrackedMateKind::LimitDistance { min, max } => vec![
                entry("kind.min".to_owned(), min),
                entry("kind.max".to_owned(), max),
            ],
            TrackedMateKind::LimitAngle { min_deg, max_deg } => vec![
                entry("kind.min_deg".to_owned(), min_deg),
                entry("kind.max_deg".to_owned(), max_deg),
            ],
            _ => Vec::new(),
        }
    }
}
