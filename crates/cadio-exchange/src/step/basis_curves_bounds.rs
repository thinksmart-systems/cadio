//! Edge-vertex bounding and STEP parameter-domain mapping helpers shared by `step::basis_curves`.

use super::*;

/// Linearly map STEP `PARAMETER_VALUE` trims from native basis domain `src` onto target NURBS
/// knot domain `dst`, refusing out-of-range or non-finite parameters.
pub(super) fn map_trim_domain(
    item_ref: u64,
    basis_ref: u64,
    trims: [Option<f64>; 2],
    src: [f64; 2],
    dst: [f64; 2],
) -> Result<[Option<f64>; 2], StepError> {
    let [u_min, u_max] = src;
    let [o_min, o_max] = dst;
    let u_span = u_max - u_min;
    let o_span = o_max - o_min;
    if !(u_span.is_finite() && u_span > 1e-12 && o_span.is_finite() && o_span > 1e-12) {
        return Err(StepError::Unsupported(format!(
            "TRIMMED_CURVE #{item_ref} on CURVE #{basis_ref}: degenerate parameter domain"
        )));
    }
    let map_one = |opt: Option<f64>| -> Result<Option<f64>, StepError> {
        let Some(v) = opt else { return Ok(None) };
        if !v.is_finite() {
            return Err(StepError::Unsupported(format!(
                "TRIMMED_CURVE #{item_ref} on CURVE #{basis_ref}: non-finite trim parameter"
            )));
        }
        let eps = u_span * 1e-6 + 1e-9;
        if v < u_min - eps || v > u_max + eps {
            return Err(StepError::Unsupported(format!(
                "TRIMMED_CURVE #{item_ref} on CURVE #{basis_ref}: trim parameter {v} outside \
                 basis domain [{u_min}, {u_max}]"
            )));
        }
        let frac = ((v - u_min) / u_span).clamp(0.0, 1.0);
        Ok(Some(o_min + frac * o_span))
    };
    Ok([map_one(trims[0])?, map_one(trims[1])?])
}

/// Bound a resolved `TRIMMED_CURVE` or `OFFSET_CURVE_3D` `CurveDef` to `[from, to]` edge vertices
/// before applying `same_sense`, verifying that both vertices lie on the supporting curve within
/// `bounded_tol`.
#[allow(clippy::too_many_arguments)]
pub(super) fn bound_edge_curve_def(
    edge_number: u64,
    curve_ref: u64,
    kind_label: &str,
    raw: CurveDef,
    same_sense: bool,
    from: Point3,
    to: Point3,
    bounded_tol: f64,
) -> Result<(CurveDef, Option<f64>), StepError> {
    match raw {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let Some(dir_u) = direction.normalized() else {
                return Err(StepError::Unsupported(format!(
                    "EDGE_CURVE #{edge_number} {kind_label} #{curve_ref}: degenerate LINE direction"
                )));
            };
            let mut max_residual = 0.0_f64;
            for end in [from, to] {
                let rel = end - origin;
                let perp = (rel - dir_u * rel.dot(dir_u)).length();
                if perp > bounded_tol {
                    return Err(StepError::Unsupported(format!(
                        "EDGE_CURVE #{edge_number} {kind_label} #{curve_ref}: vertex lies \
                         {perp:.6} off LINE (tolerance {bounded_tol:.6})"
                    )));
                }
                max_residual = max_residual.max(perp);
            }
            let def = if let Some(seg_dir) = (to - from).normalized() {
                CurveDef::Line {
                    origin: from,
                    direction: seg_dir,
                    length: from.distance(to),
                }
            } else if same_sense {
                CurveDef::Line {
                    origin,
                    direction: dir_u,
                    length,
                }
            } else {
                CurveDef::Line {
                    origin: origin + dir_u * length,
                    direction: dir_u * -1.0,
                    length,
                }
            };
            let needed = (max_residual > 1e-6).then_some(max_residual * 1.1);
            Ok((def, needed))
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            span,
            ..
        } => {
            let base_normal = if span >= 0.0 { normal } else { normal * -1.0 };
            let arc_normal = if same_sense {
                base_normal
            } else {
                base_normal * -1.0
            };
            let mut max_residual = 0.0_f64;
            for end in [from, to] {
                let rel = end - centre;
                let plane_err = rel.dot(arc_normal).abs();
                let radial_err = (rel.length() - radius).abs();
                let residual = plane_err.max(radial_err);
                if residual > bounded_tol {
                    return Err(StepError::Unsupported(format!(
                        "EDGE_CURVE #{edge_number} {kind_label} #{curve_ref}: vertex lies \
                         {residual:.6} off CIRCLE (radius={radius}, tol={bounded_tol:.6})"
                    )));
                }
                max_residual = max_residual.max(residual);
            }
            let def = CurveDef::arc_between(centre, arc_normal, radius, from, to, true);
            let needed = (max_residual > 1e-6).then_some(max_residual * 1.1);
            Ok((def, needed))
        }
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            span,
            ..
        } => {
            let base_normal = if span >= 0.0 { normal } else { normal * -1.0 };
            let arc_normal = if same_sense {
                base_normal
            } else {
                base_normal * -1.0
            };
            let y_axis = arc_normal.cross(x_axis);
            let angle = |pt: Point3| {
                let offset = pt - centre;
                (y_axis.dot(offset) / minor).atan2(x_axis.dot(offset) / major)
            };
            let mut max_residual = 0.0_f64;
            for end in [from, to] {
                let theta = angle(end);
                let on_ellipse =
                    centre + x_axis * (major * theta.cos()) + y_axis * (minor * theta.sin());
                let residual = end.distance(on_ellipse);
                if residual > bounded_tol {
                    return Err(StepError::Unsupported(format!(
                        "EDGE_CURVE #{edge_number} {kind_label} #{curve_ref}: vertex lies \
                         {residual:.6} off ELLIPSE (tol={bounded_tol:.6})"
                    )));
                }
                max_residual = max_residual.max(residual);
            }
            let start = angle(from);
            let mut arc_span = angle(to) - start;
            if from.distance(to) <= minor.abs().max(1.0) * 1e-9 {
                arc_span = std::f64::consts::TAU;
            }
            while arc_span <= 0.0 {
                arc_span += std::f64::consts::TAU;
            }
            let needed = (max_residual > 1e-6).then_some(max_residual * 1.1);
            Ok((
                CurveDef::Ellipse {
                    centre,
                    normal: arc_normal,
                    x_axis,
                    major,
                    minor,
                    start,
                    span: arc_span,
                },
                needed,
            ))
        }
        CurveDef::Nurbs(nc) => {
            let oriented = if same_sense {
                nc
            } else {
                cadio_kernel::nurbs_ops::reverse_nurbs_curve(&nc).map_err(|e| {
                    StepError::Unsupported(format!("{kind_label} #{curve_ref}: {e}"))
                })?
            };
            let clamped =
                part21_geom::bounded_spline(oriented, from, to, bounded_tol, edge_number)?;
            Ok((CurveDef::Nurbs(clamped), None))
        }
        other => {
            let oriented = if same_sense {
                other
            } else {
                reverse_curve_def(&other, bounded_tol)?
            };
            let max_err = oriented
                .point_at(0.0)
                .distance(from)
                .max(oriented.point_at(1.0).distance(to));
            if max_err > bounded_tol {
                return Err(StepError::Unsupported(format!(
                    "EDGE_CURVE #{edge_number} {kind_label} #{curve_ref}: endpoints diverge from \
                     vertices by {max_err:.6} (tolerance {bounded_tol:.6})"
                )));
            }
            let needed = (max_err > 1e-6).then_some(max_err * 1.1);
            Ok((oriented, needed))
        }
    }
}

/// One resolved segment inside a `COMPOSITE_CURVE`, retaining both its native `CurveDef` (so
/// conic angular parameterization is preserved during parameter trims) and its oriented NURBS
/// representation on `[0, span]`.
pub(super) struct ResolvedCompositeSegment {
    pub(super) parent_ref: u64,
    pub(super) same_sense: bool,
    pub(super) native_def: CurveDef,
    pub(super) param_map: hyperbola::CompositeParamMap,
    pub(super) nurbs: cadio_model::NurbsCurve,
    pub(super) span: f64,
}

impl Part21 {
    /// Resolve all ordered `COMPOSITE_CURVE_SEGMENT`s for `COMPOSITE_CURVE #{number}` and verify
    /// G0 endpoint continuity across consecutive segments.
    pub(super) fn resolve_composite_segments(
        &self,
        number: u64,
        segment_refs: &[u64],
        scale: f64,
        depth: usize,
    ) -> Result<Vec<ResolvedCompositeSegment>, StepError> {
        let mut resolved = Vec::with_capacity(segment_refs.len());
        for &seg_ref in segment_refs {
            let (same_sense, parent_ref) = self
                .composite_segments
                .get(&seg_ref)
                .copied()
                .ok_or_else(|| Self::missing(seg_ref, "COMPOSITE_CURVE_SEGMENT"))?;
            let native_def = self.curve_entity_to_def_depth(parent_ref, scale, depth + 1)?;
            let param_map =
                self.composite_segment_param_map(parent_ref, &native_def, scale, depth + 1)?;
            let mut nc = curve_def_to_nurbs(&native_def)
                .map_err(|e| StepError::Unsupported(format!("CURVE #{parent_ref}: {e}")))?;
            let [seg_lo, seg_hi] = self.step_curve_param_domain(parent_ref, scale, depth + 1)?;
            let seg_span = seg_hi - seg_lo;
            if !(seg_span.is_finite() && seg_span > 1e-12) {
                return Err(StepError::Unsupported(format!(
                    "COMPOSITE_CURVE #{number}: segment #{parent_ref} has degenerate domain"
                )));
            }
            nc = cadio_kernel::nurbs_ops::reparameterize_nurbs_curve(&nc, 0.0, seg_span)
                .map_err(|e| StepError::Unsupported(format!("COMPOSITE_CURVE #{number}: {e}")))?;
            if !same_sense {
                nc = cadio_kernel::nurbs_ops::reverse_nurbs_curve(&nc).map_err(|e| {
                    StepError::Unsupported(format!("COMPOSITE_CURVE #{number}: {e}"))
                })?;
            }
            resolved.push(ResolvedCompositeSegment {
                parent_ref,
                same_sense,
                native_def,
                param_map,
                nurbs: nc,
                span: seg_span,
            });
        }
        // Validate G0 continuity between consecutive ordered segments using each NURBS segment's
        // native knot `domain()` (since `NurbsCurve::point_at` evaluates in native knot space).
        let gap_tol = (0.05 / scale).clamp(1e-4, 0.5);
        for (idx, pair) in resolved.windows(2).enumerate() {
            let [_, end_u] = pair[0].nurbs.domain();
            let [start_u, _] = pair[1].nurbs.domain();
            let end_a = pair[0].nurbs.point_at(end_u);
            let start_b = pair[1].nurbs.point_at(start_u);
            let gap = end_a.distance(start_b);
            if !gap.is_finite() || gap > gap_tol {
                return Err(StepError::Unsupported(format!(
                    "COMPOSITE_CURVE #{number}: gap of {gap:.6} between segment {idx} and \
                     segment {} exceeds continuity tolerance {gap_tol:.6}",
                    idx + 1
                )));
            }
        }
        Ok(resolved)
    }

    /// Map a STEP composite parameter `v` in `[0, total_span]` to the exact knot parameter in
    /// `[0, 1]` on the concatenated composite NURBS, resolving circular/elliptical segments in
    /// their exact native angular parameterization before projecting onto the owning segment's
    /// rational NURBS sub-span.
    fn map_composite_param_to_unit_nurbs(
        &self,
        item_ref: u64,
        composite_ref: u64,
        resolved: &[ResolvedCompositeSegment],
        v: f64,
        scale: f64,
        depth: usize,
    ) -> Result<f64, StepError> {
        let total_span: f64 = resolved.iter().map(|s| s.span).sum();
        if !(total_span.is_finite() && total_span > 1e-12) {
            return Err(StepError::Unsupported(format!(
                "TRIMMED_CURVE #{item_ref} on COMPOSITE_CURVE #{composite_ref}: degenerate domain"
            )));
        }
        if !v.is_finite() {
            return Err(StepError::Unsupported(format!(
                "TRIMMED_CURVE #{item_ref} on COMPOSITE_CURVE #{composite_ref}: non-finite trim \
                 parameter"
            )));
        }
        let eps = total_span * 1e-6 + 1e-9;
        if v < -eps || v > total_span + eps {
            return Err(StepError::Unsupported(format!(
                "TRIMMED_CURVE #{item_ref} on COMPOSITE_CURVE #{composite_ref}: trim parameter \
                 {v} outside basis domain [0, {total_span}]"
            )));
        }
        let v_clamped = v.clamp(0.0, total_span);
        let mut cursor = 0.0_f64;
        for (idx, seg) in resolved.iter().enumerate() {
            let next = cursor + seg.span;
            let is_last = idx + 1 == resolved.len();
            if v_clamped <= next + 1e-12 || is_last {
                let local = (v_clamped - cursor).clamp(0.0, seg.span);
                let frac = (local / seg.span).clamp(0.0, 1.0);
                let k_lo = cursor / total_span;
                let k_hi = if is_last { 1.0 } else { next / total_span };
                let seg_frac = if frac <= 1e-12 {
                    0.0
                } else if frac >= 1.0 - 1e-12 {
                    1.0
                } else {
                    match &seg.param_map {
                        hyperbola::CompositeParamMap::AngularConic => {
                            let eval_t = if seg.same_sense { frac } else { 1.0 - frac };
                            let pt = seg.native_def.point_at(eval_t);
                            let [s_lo, s_hi] = seg.nurbs.domain();
                            let u_seg = cadio_kernel::nurbs_ops::project_point_on_nurbs_curve(
                                &seg.nurbs, pt,
                            );
                            ((u_seg - s_lo) / (s_hi - s_lo).max(1e-12)).clamp(0.0, 1.0)
                        }
                        hyperbola::CompositeParamMap::Hyperbola { t_start, t_end } => {
                            let eval_t = if seg.same_sense { frac } else { 1.0 - frac };
                            let t = t_start + eval_t * (t_end - t_start);
                            let u_native =
                                hyperbola::hyperbola_param_to_nurbs_frac(*t_start, *t_end, t);
                            if seg.same_sense {
                                u_native
                            } else {
                                1.0 - u_native
                            }
                        }
                        hyperbola::CompositeParamMap::OffsetHyperbola {
                            origin,
                            x_axis,
                            y_axis,
                            a,
                            b,
                            d,
                            ref_dir,
                            t_start,
                            t_end,
                        } => {
                            let eval_t = if seg.same_sense { frac } else { 1.0 - frac };
                            let t = t_start + eval_t * (t_end - t_start);
                            if let Some(pt) = hyperbola::eval_offset_hyperbola_3d(
                                *origin, *x_axis, *y_axis, *a, *b, *d, *ref_dir, t,
                            ) {
                                let [s_lo, s_hi] = seg.nurbs.domain();
                                let u_seg = cadio_kernel::nurbs_ops::project_point_on_nurbs_curve(
                                    &seg.nurbs, pt,
                                );
                                ((u_seg - s_lo) / (s_hi - s_lo).max(1e-12)).clamp(0.0, 1.0)
                            } else {
                                frac
                            }
                        }
                        hyperbola::CompositeParamMap::Linear => {
                            let parent_id = self.unwrap_curve_alias(seg.parent_ref)?;
                            if let Some(CurveEntity::CompositeCurve { segments: sub_segs }) =
                                self.curve_entity(parent_id).cloned()
                                && depth < 8
                            {
                                let sub_resolved = self.resolve_composite_segments(
                                    parent_id,
                                    &sub_segs,
                                    scale,
                                    depth + 1,
                                )?;
                                let sub_v = if seg.same_sense {
                                    local
                                } else {
                                    seg.span - local
                                };
                                let sub_u = self.map_composite_param_to_unit_nurbs(
                                    item_ref,
                                    parent_id,
                                    &sub_resolved,
                                    sub_v,
                                    scale,
                                    depth + 1,
                                )?;
                                if seg.same_sense { sub_u } else { 1.0 - sub_u }
                            } else {
                                frac
                            }
                        }
                    }
                };
                return Ok((k_lo + seg_frac * (k_hi - k_lo)).clamp(0.0, 1.0));
            }
            cursor = next;
        }
        Ok(1.0)
    }

    /// Resolve a `TRIMMED_CURVE` whose basis is a `COMPOSITE_CURVE`, resolving each explicit
    /// `PARAMETER_VALUE` trim in its owning segment's native parameterization before trimming the
    /// concatenated composite spline.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_trimmed_composite_curve_3d(
        &self,
        item_ref: u64,
        composite_ref: u64,
        segment_refs: &[u64],
        trims: [Option<f64>; 2],
        points: [Option<Point3>; 2],
        sense: bool,
        scale: f64,
        depth: usize,
    ) -> Result<CurveDef, StepError> {
        if depth > 8 {
            return Err(StepError::Unsupported(format!(
                "COMPOSITE_CURVE #{composite_ref}: cyclic or overly deep composite curve chain"
            )));
        }
        if segment_refs.is_empty() {
            return Err(StepError::Unsupported(format!(
                "COMPOSITE_CURVE #{composite_ref} has no segments"
            )));
        }
        let resolved =
            self.resolve_composite_segments(composite_ref, segment_refs, scale, depth)?;
        let nurbs_segments: Vec<_> = resolved.iter().map(|seg| seg.nurbs.clone()).collect();
        let basis_nurbs = cadio_kernel::nurbs_ops::concatenate_nurbs_curves(&nurbs_segments)
            .map_err(|e| {
                StepError::Unsupported(format!("COMPOSITE_CURVE #{composite_ref}: {e}"))
            })?;
        let map_opt = |opt: Option<f64>| -> Result<Option<f64>, StepError> {
            let Some(v) = opt else { return Ok(None) };
            let u = self.map_composite_param_to_unit_nurbs(
                item_ref,
                composite_ref,
                &resolved,
                v,
                scale,
                depth,
            )?;
            Ok(Some(u))
        };
        let mapped_trims = [map_opt(trims[0])?, map_opt(trims[1])?];
        let trimmed =
            cadio_kernel::nurbs_ops::trim_nurbs_curve(&basis_nurbs, mapped_trims, points, sense)
                .map_err(|e| StepError::Unsupported(format!("TRIMMED_CURVE #{item_ref}: {e}")))?;
        Ok(CurveDef::Nurbs(trimmed))
    }
}
