//! STEP basis curves: `TRIMMED_CURVE` (parameter & point bounds with `sense_agreement`),
//! `COMPOSITE_CURVE` (ordered segments with gap refusal and exact degree elevation),
//! `OFFSET_CURVE_3D`, and `SURFACE_CURVE` PCurve extraction with explicit fallback logging.

use super::basis_curves_bounds::*;
use super::*;

/// Outcome of decoding a single `PCURVE` targeted at a face's surface.
pub(super) enum PcurveDecode {
    /// The `PCURVE` targets a different surface (not an error or fallback for this face).
    OtherSurface,
    /// The `PCURVE` decoded and agreed with the 3D edge curve within tolerance.
    Matched(PCurve),
    /// The `PCURVE` targeted this surface but could not be decoded or diverged from the 3D curve.
    Fallback(String),
}

/// Extracted `TRIMMED_CURVE` parameter bounds, point refs, and sense agreement for 2D PCurves.
pub(super) type PcurveTrim = ([Option<f64>; 2], [Option<u64>; 2], bool);

impl Part21 {
    /// Resolve a `TRIMMED_CURVE` in 3D across `LINE`, `CIRCLE`, `ELLIPSE`, `PARABOLA`,
    /// `B_SPLINE_CURVE_WITH_KNOTS`, `RATIONAL_B_SPLINE_CURVE`, `POLYLINE`, `COMPOSITE_CURVE`,
    /// `OFFSET_CURVE_3D`, and nested `TRIMMED_CURVE`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_trimmed_curve_3d(
        &self,
        item_ref: u64,
        basis: u64,
        trims: [Option<f64>; 2],
        trim_points: [Option<u64>; 2],
        sense: bool,
        scale: f64,
        depth: usize,
    ) -> Result<CurveDef, StepError> {
        if depth > 8 {
            return Err(StepError::Unsupported(format!(
                "TRIMMED_CURVE #{item_ref}: cyclic or overly deep basis curve chain"
            )));
        }
        let inner = self.unwrap_curve_alias(basis)?;
        let Some(basis_curve) = self.curve_entity(inner).cloned() else {
            return Err(Self::missing(inner, "trimmed basis curve"));
        };
        let p0 = trim_points[0]
            .map(|r| self.point_at(r, scale))
            .transpose()?;
        let p1 = trim_points[1]
            .map(|r| self.point_at(r, scale))
            .transpose()?;

        match basis_curve {
            CurveEntity::Line { point, vector } => {
                let origin = self.point_at(point, scale)?;
                let (dir_ref, mag) = self
                    .vectors
                    .get(&vector)
                    .copied()
                    .ok_or_else(|| Self::missing(vector, "vector"))?;
                let dir = self.axis_at(dir_ref)?;
                let step_scale = mag / scale;
                let t0 = if let Some(pt) = p0 {
                    (pt - origin).dot(dir)
                } else {
                    trims[0].unwrap_or(0.0) * step_scale
                };
                let t1 = if let Some(pt) = p1 {
                    (pt - origin).dot(dir)
                } else {
                    trims[1].unwrap_or(1.0) * step_scale
                };
                if !t0.is_finite() || !t1.is_finite() {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on LINE #{inner} has non-finite trim parameter"
                    )));
                }
                let pt0 = p0.unwrap_or_else(|| origin + dir * t0);
                let pt1 = p1.unwrap_or_else(|| origin + dir * t1);
                // `sense = .T.` traverses along +dir (low -> high); `sense = .F.` traverses along
                // -dir (high -> low). When ISO 10303-42 already states trim_1 > trim_2 with .F.,
                // keep pt0 -> pt1; when trim_1 < trim_2 with .F., flip so curve runs opposite dir.
                let (from, to) = match (sense, t0 <= t1) {
                    (true, true) | (false, false) => (pt0, pt1),
                    (true, false) | (false, true) => (pt1, pt0),
                };
                let length = from.distance(to);
                if !(length.is_finite() && length > 1e-12) {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on LINE #{inner} has zero length"
                    )));
                }
                let line_dir = (to - from).normalized().unwrap_or(dir);
                Ok(CurveDef::Line {
                    origin: from,
                    direction: line_dir,
                    length,
                })
            }
            CurveEntity::Circle { placement, radius } => {
                let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                let radius = radius / scale;
                if !(radius.is_finite() && radius > 0.0) {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on CIRCLE #{inner} has non-positive radius"
                    )));
                }
                let y_axis = normal.cross(x_axis);
                let angle_scale = self.angle_scale();
                let from = p0.unwrap_or_else(|| {
                    let t = trims[0].map(|v| v * angle_scale).unwrap_or(0.0);
                    centre + (x_axis * t.cos() + y_axis * t.sin()) * radius
                });
                let to = p1.unwrap_or_else(|| {
                    let t = trims[1]
                        .map(|v| v * angle_scale)
                        .unwrap_or(std::f64::consts::TAU);
                    centre + (x_axis * t.cos() + y_axis * t.sin()) * radius
                });
                Ok(CurveDef::arc_between(
                    centre, normal, radius, from, to, sense,
                ))
            }
            CurveEntity::Ellipse {
                placement,
                major,
                minor,
            } => {
                let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                let (major, minor) = (major / scale, minor / scale);
                if !(major.is_finite() && minor.is_finite() && major > 0.0 && minor > 0.0) {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on ELLIPSE #{inner} has non-positive radii"
                    )));
                }
                let y_axis = normal.cross(x_axis);
                let angle_scale = self.angle_scale();
                let angle_of = |pt: Point3| {
                    let off = pt - centre;
                    (y_axis.dot(off) / minor).atan2(x_axis.dot(off) / major)
                };
                let t0 = trims[0]
                    .map(|v| v * angle_scale)
                    .or_else(|| p0.map(angle_of))
                    .unwrap_or(0.0);
                let t1 = trims[1]
                    .map(|v| v * angle_scale)
                    .or_else(|| p1.map(angle_of))
                    .unwrap_or(std::f64::consts::TAU);
                let span = if sense {
                    let mut delta = (t1 - t0).rem_euclid(std::f64::consts::TAU);
                    if delta <= 1e-9 {
                        delta = std::f64::consts::TAU;
                    }
                    delta
                } else {
                    let mut delta = (t0 - t1).rem_euclid(std::f64::consts::TAU);
                    if delta <= 1e-9 {
                        delta = std::f64::consts::TAU;
                    }
                    -delta
                };
                Ok(CurveDef::Ellipse {
                    centre,
                    normal,
                    x_axis,
                    major,
                    minor,
                    start: t0,
                    span,
                })
            }
            CurveEntity::Parabola {
                placement,
                focal_dist,
            } => {
                let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
                let y_axis = normal.cross(x_axis);
                let f = focal_dist / scale;
                if !(f.is_finite() && f > 0.0) {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on PARABOLA #{inner} has non-positive focal \
                         distance"
                    )));
                }
                let t0 = if let Some(pt) = p0 {
                    (pt - origin).dot(y_axis) / (2.0 * f)
                } else if let Some(v) = trims[0] {
                    (v / scale) / (2.0 * f)
                } else {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on PARABOLA #{inner} has no start trim"
                    )));
                };
                let t1 = if let Some(pt) = p1 {
                    (pt - origin).dot(y_axis) / (2.0 * f)
                } else if let Some(v) = trims[1] {
                    (v / scale) / (2.0 * f)
                } else {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on PARABOLA #{inner} has no end trim"
                    )));
                };
                let (t0, t1) = match (sense, t0 <= t1) {
                    (true, true) | (false, false) => (t0, t1),
                    (true, false) | (false, true) => (t1, t0),
                };
                self.parabola_nurbs(inner, placement, focal_dist, None, Some((t0, t1)), scale)
            }
            CurveEntity::Hyperbola {
                placement,
                semi_axis,
                semi_imag_axis,
            } => self.resolve_trimmed_hyperbola_3d(
                item_ref,
                inner,
                placement,
                semi_axis,
                semi_imag_axis,
                trims,
                [p0, p1],
                sense,
                scale,
            ),
            CurveEntity::Offset3d {
                basis: off_basis,
                distance,
                ref_direction,
            } => self.resolve_trimmed_offset_curve_3d(
                item_ref,
                inner,
                off_basis,
                distance,
                ref_direction,
                trims,
                [p0, p1],
                sense,
                scale,
                depth,
            ),
            CurveEntity::Nurbs { .. } => {
                let basis_nurbs = self.curve_ref_to_nurbs_depth(inner, scale, depth + 1)?;
                let trimmed =
                    cadio_kernel::nurbs_ops::trim_nurbs_curve(&basis_nurbs, trims, [p0, p1], sense)
                        .map_err(|e| {
                            StepError::Unsupported(format!("TRIMMED_CURVE #{item_ref}: {e}"))
                        })?;
                Ok(CurveDef::Nurbs(trimmed))
            }
            CurveEntity::Trimmed {
                basis: inner_basis,
                trims: inner_trims,
                trim_points: inner_trim_points,
                sense: inner_sense,
            } => self.resolve_nested_trimmed_curve_3d(
                item_ref,
                inner,
                inner_basis,
                inner_trims,
                inner_trim_points,
                inner_sense,
                trims,
                trim_points,
                sense,
                scale,
                depth,
            ),
            CurveEntity::CompositeCurve { segments } => self.resolve_trimmed_composite_curve_3d(
                item_ref,
                inner,
                &segments,
                trims,
                [p0, p1],
                sense,
                scale,
                depth,
            ),
            CurveEntity::Polyline { .. } => {
                let basis_nurbs = self.curve_ref_to_nurbs_depth(inner, scale, depth + 1)?;
                let [u_min, u_max] = self.step_curve_param_domain(inner, scale, depth + 1)?;
                let [b_min, b_max] = basis_nurbs.domain();
                let mapped_trims =
                    map_trim_domain(item_ref, inner, trims, [u_min, u_max], [b_min, b_max])?;
                let trimmed = cadio_kernel::nurbs_ops::trim_nurbs_curve(
                    &basis_nurbs,
                    mapped_trims,
                    [p0, p1],
                    sense,
                )
                .map_err(|e| StepError::Unsupported(format!("TRIMMED_CURVE #{item_ref}: {e}")))?;
                Ok(CurveDef::Nurbs(trimmed))
            }
            CurveEntity::Alias { .. } => unreachable!("aliases were unwrapped"),
        }
    }

    /// Resolve a nested `TRIMMED_CURVE` whose basis is itself a `TRIMMED_CURVE` by validating
    /// outer parameter bounds against the inner trimmed domain and composing directly onto the
    /// underlying basis curve so analytic (`CIRCLE`, `ELLIPSE`, `LINE`, `PARABOLA`), offset, and
    /// spline parameterizations are preserved exactly.
    #[allow(clippy::too_many_arguments)]
    fn resolve_nested_trimmed_curve_3d(
        &self,
        item_ref: u64,
        inner_ref: u64,
        inner_basis: u64,
        inner_trims: [Option<f64>; 2],
        inner_trim_points: [Option<u64>; 2],
        inner_sense: bool,
        trims: [Option<f64>; 2],
        trim_points: [Option<u64>; 2],
        sense: bool,
        scale: f64,
        depth: usize,
    ) -> Result<CurveDef, StepError> {
        let [base_lo, base_hi] = self.step_curve_param_domain(inner_basis, scale, depth + 1)?;
        let a0 = self.resolve_trim_bound_param(
            inner_basis,
            base_lo,
            base_hi,
            inner_trims[0],
            inner_trim_points[0],
            base_lo,
            scale,
            depth + 1,
        )?;
        let a1 = self.resolve_trim_bound_param(
            inner_basis,
            base_lo,
            base_hi,
            inner_trims[1],
            inner_trim_points[1],
            base_hi,
            scale,
            depth + 1,
        )?;
        let periodic = self.root_periodic_period(inner_basis, depth + 1);
        for v in trims.into_iter().flatten() {
            if !v.is_finite() {
                return Err(StepError::Unsupported(format!(
                    "TRIMMED_CURVE #{item_ref} on TRIMMED_CURVE #{inner_ref}: non-finite trim \
                     parameter"
                )));
            }
            if let Some(period) = periodic {
                let eps = period * 1e-6 + 1e-9;
                let (mut span, off) = if inner_sense {
                    ((a1 - a0).rem_euclid(period), (v - a0).rem_euclid(period))
                } else {
                    ((a0 - a1).rem_euclid(period), (a0 - v).rem_euclid(period))
                };
                if span <= 1e-9 {
                    span = period;
                }
                if off > span + eps && off < period - eps {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on TRIMMED_CURVE #{inner_ref}: trim parameter \
                         {v} outside inner periodic arc [{a0}, {a1}]"
                    )));
                }
            } else {
                let (lo, hi) = if a0 <= a1 { (a0, a1) } else { (a1, a0) };
                let eps = (hi - lo).max(1.0) * 1e-6 + 1e-9;
                if v < lo - eps || v > hi + eps {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on TRIMMED_CURVE #{inner_ref}: trim parameter \
                         {v} outside inner domain [{lo}, {hi}]"
                    )));
                }
            }
        }
        let (fallback_start_idx, fallback_end_idx) = if sense { (0, 1) } else { (1, 0) };
        let (t0, p0_ref) = if trims[0].is_some() || trim_points[0].is_some() {
            (trims[0], trim_points[0])
        } else {
            (
                inner_trims[fallback_start_idx],
                inner_trim_points[fallback_start_idx],
            )
        };
        let (t1, p1_ref) = if trims[1].is_some() || trim_points[1].is_some() {
            (trims[1], trim_points[1])
        } else {
            (
                inner_trims[fallback_end_idx],
                inner_trim_points[fallback_end_idx],
            )
        };
        let effective_sense = sense == inner_sense;
        self.resolve_trimmed_curve_3d(
            item_ref,
            inner_basis,
            [t0, t1],
            [p0_ref, p1_ref],
            effective_sense,
            scale,
            depth + 1,
        )
    }

    /// Return the native STEP parameter period if `curve_ref` ultimately wraps a periodic conic
    /// (`CIRCLE` or `ELLIPSE`).
    fn root_periodic_period(&self, mut curve_ref: u64, mut depth: usize) -> Option<f64> {
        while depth <= 8 {
            curve_ref = self.unwrap_curve_alias(curve_ref).ok()?;
            match self.curve_entity(curve_ref)? {
                CurveEntity::Circle { .. } | CurveEntity::Ellipse { .. } => {
                    return Some(std::f64::consts::TAU / self.angle_scale());
                }
                CurveEntity::Trimmed { basis, .. } | CurveEntity::Offset3d { basis, .. } => {
                    curve_ref = *basis;
                    depth += 1;
                }
                _ => return None,
            }
        }
        None
    }

    /// Resolve one trim endpoint (explicit `PARAMETER_VALUE` or `CARTESIAN_POINT`) in `basis`'s
    /// native STEP parameterization, using exact analytic inversions for `LINE`, `CIRCLE`, and
    /// `ELLIPSE`.
    #[allow(clippy::too_many_arguments)]
    fn resolve_trim_bound_param(
        &self,
        basis: u64,
        base_lo: f64,
        base_hi: f64,
        param: Option<f64>,
        pt_ref: Option<u64>,
        fallback: f64,
        scale: f64,
        depth: usize,
    ) -> Result<f64, StepError> {
        if let Some(v) = param {
            return Ok(v);
        }
        if let Some(pref) = pt_ref {
            let pt = self.point_at(pref, scale)?;
            let base_id = self.unwrap_curve_alias(basis)?;
            match self.curve_entity(base_id) {
                Some(CurveEntity::Line { point, vector }) => {
                    let origin = self.point_at(*point, scale)?;
                    let (dir_ref, mag) = self
                        .vectors
                        .get(vector)
                        .copied()
                        .ok_or_else(|| Self::missing(*vector, "vector"))?;
                    let dir = self.axis_at(dir_ref)?;
                    let step_scale = (mag / scale).max(1e-12);
                    return Ok((pt - origin).dot(dir) / step_scale);
                }
                Some(CurveEntity::Circle { placement, .. }) => {
                    let (centre, normal, x_axis) = self.frame_at(*placement, scale)?;
                    let y_axis = normal.cross(x_axis);
                    let off = pt - centre;
                    let ang = y_axis
                        .dot(off)
                        .atan2(x_axis.dot(off))
                        .rem_euclid(std::f64::consts::TAU);
                    return Ok(ang / self.angle_scale());
                }
                Some(CurveEntity::Ellipse {
                    placement,
                    major,
                    minor,
                }) => {
                    let (centre, normal, x_axis) = self.frame_at(*placement, scale)?;
                    let y_axis = normal.cross(x_axis);
                    let off = pt - centre;
                    let ang = (y_axis.dot(off) / (*minor / scale))
                        .atan2(x_axis.dot(off) / (*major / scale))
                        .rem_euclid(std::f64::consts::TAU);
                    return Ok(ang / self.angle_scale());
                }
                Some(CurveEntity::Hyperbola {
                    placement,
                    semi_axis,
                    semi_imag_axis,
                }) => {
                    let (origin, normal, x_axis) = self.frame_at(*placement, scale)?;
                    let y_axis = normal.cross(x_axis);
                    let (a, b) = (*semi_axis / scale, *semi_imag_axis / scale);
                    let (t, _) = hyperbola::invert_hyperbola_3d(origin, x_axis, y_axis, a, b, pt);
                    return Ok(t);
                }
                _ => {
                    if let Some(t) = self.invert_hyperbola_chain_point(base_id, pt, scale)? {
                        return Ok(t);
                    }
                    let bn = self.curve_ref_to_nurbs_depth(basis, scale, depth + 1)?;
                    let [bn_lo, bn_hi] = bn.domain();
                    let u = cadio_kernel::nurbs_ops::project_point_on_nurbs_curve(&bn, pt);
                    let frac = ((u - bn_lo) / (bn_hi - bn_lo).max(1e-12)).clamp(0.0, 1.0);
                    return Ok(base_lo + frac * (base_hi - base_lo));
                }
            }
        }
        Ok(fallback)
    }

    /// Resolve a `TRIMMED_CURVE` whose basis is an `OFFSET_CURVE_3D`, preserving the offset
    /// curve's inherited basis parameterization (`PARAMETER_VALUE` bounds in basis native units
    /// and `CARTESIAN_POINT` bounds on the offset curve itself).
    #[allow(clippy::too_many_arguments)]
    fn resolve_trimmed_offset_curve_3d(
        &self,
        item_ref: u64,
        offset_ref: u64,
        off_basis: u64,
        distance: f64,
        ref_direction: u64,
        trims: [Option<f64>; 2],
        points: [Option<Point3>; 2],
        sense: bool,
        scale: f64,
        depth: usize,
    ) -> Result<CurveDef, StepError> {
        let [p0, p1] = points;
        let base_id = self.unwrap_curve_alias(off_basis)?;
        let Some(base_entity) = self.curve_entity(base_id).cloned() else {
            return Err(Self::missing(base_id, "OFFSET_CURVE_3D basis curve"));
        };
        if let CurveEntity::Hyperbola {
            placement,
            semi_axis,
            semi_imag_axis,
        } = base_entity
        {
            return self.resolve_trimmed_offset_hyperbola_3d(
                item_ref,
                offset_ref,
                base_id,
                placement,
                semi_axis,
                semi_imag_axis,
                distance,
                ref_direction,
                trims,
                [p0, p1],
                sense,
                scale,
            );
        }
        let offset_def = self.resolve_offset_curve_3d(
            offset_ref,
            off_basis,
            distance,
            ref_direction,
            scale,
            depth + 1,
        )?;
        match (&base_entity, &offset_def) {
            (
                CurveEntity::Line { vector, .. },
                CurveDef::Line {
                    origin: off_origin,
                    direction: off_dir,
                    ..
                },
            ) => {
                let (_, mag) = self
                    .vectors
                    .get(vector)
                    .copied()
                    .ok_or_else(|| Self::missing(*vector, "vector"))?;
                let step_scale = mag / scale;
                let t0 = if let Some(pt) = p0 {
                    (pt - *off_origin).dot(*off_dir)
                } else {
                    trims[0].unwrap_or(0.0) * step_scale
                };
                let t1 = if let Some(pt) = p1 {
                    (pt - *off_origin).dot(*off_dir)
                } else {
                    trims[1].unwrap_or(1.0) * step_scale
                };
                if !t0.is_finite() || !t1.is_finite() {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on OFFSET_CURVE_3D #{offset_ref} has \
                         non-finite trim parameter"
                    )));
                }
                let pt0 = p0.unwrap_or_else(|| *off_origin + *off_dir * t0);
                let pt1 = p1.unwrap_or_else(|| *off_origin + *off_dir * t1);
                let (from, to) = match (sense, t0 <= t1) {
                    (true, true) | (false, false) => (pt0, pt1),
                    (true, false) | (false, true) => (pt1, pt0),
                };
                let length = from.distance(to);
                if !(length.is_finite() && length > 1e-12) {
                    return Err(StepError::Unsupported(format!(
                        "TRIMMED_CURVE #{item_ref} on OFFSET_CURVE_3D #{offset_ref} has zero \
                         length"
                    )));
                }
                let line_dir = (to - from).normalized().unwrap_or(*off_dir);
                Ok(CurveDef::Line {
                    origin: from,
                    direction: line_dir,
                    length,
                })
            }
            (
                CurveEntity::Circle { placement, .. },
                CurveDef::Circle {
                    centre,
                    normal,
                    radius: off_radius,
                    ..
                },
            ) => {
                let (_, _, x_axis) = self.frame_at(*placement, scale)?;
                let y_axis = normal.cross(x_axis);
                let angle_scale = self.angle_scale();
                let from = p0.unwrap_or_else(|| {
                    let t = trims[0].map(|v| v * angle_scale).unwrap_or(0.0);
                    *centre + (x_axis * t.cos() + y_axis * t.sin()) * *off_radius
                });
                let to = p1.unwrap_or_else(|| {
                    let t = trims[1]
                        .map(|v| v * angle_scale)
                        .unwrap_or(std::f64::consts::TAU);
                    *centre + (x_axis * t.cos() + y_axis * t.sin()) * *off_radius
                });
                Ok(CurveDef::arc_between(
                    *centre,
                    *normal,
                    *off_radius,
                    from,
                    to,
                    sense,
                ))
            }
            _ => {
                // For general offset curves fitted on `[0, 1]`: when pure PARAMETER_VALUE trims
                // target an analytic/parabolic basis, trim the basis curve first in its native
                // parameterization (preserving forward tangent for offset direction) then offset.
                if p0.is_none()
                    && p1.is_none()
                    && matches!(
                        base_entity,
                        CurveEntity::Circle { .. }
                            | CurveEntity::Ellipse { .. }
                            | CurveEntity::Parabola { .. }
                            | CurveEntity::Hyperbola { .. }
                            | CurveEntity::Trimmed { .. }
                    )
                {
                    let basis_trims = if sense { trims } else { [trims[1], trims[0]] };
                    let trimmed_basis = self.resolve_trimmed_curve_3d(
                        item_ref,
                        base_id,
                        basis_trims,
                        [None, None],
                        true,
                        scale,
                        depth + 1,
                    )?;
                    let ref_dir = self.axis_at(ref_direction)?;
                    let offset_sub = cadio_kernel::nurbs_ops::offset_curve_3d(
                        &trimmed_basis,
                        distance / scale,
                        ref_dir,
                    )
                    .map_err(|e| {
                        StepError::Unsupported(format!("OFFSET_CURVE_3D #{offset_ref}: {e}"))
                    })?;
                    return if sense {
                        Ok(offset_sub)
                    } else {
                        reverse_curve_def(&offset_sub, 1e-6)
                    };
                }

                // For NURBS / polyline / composite / trimmed bases (and point-trimmed general
                // offsets), map native basis parameters linearly into the offset spline's domain
                // and pass point trims directly on the offset curve.
                let basis_domain = self.step_curve_param_domain(base_id, scale, depth + 1)?;
                let offset_nurbs = curve_def_to_nurbs(&offset_def).map_err(|e| {
                    StepError::Unsupported(format!("OFFSET_CURVE_3D #{offset_ref}: {e}"))
                })?;
                let mapped_trims = map_trim_domain(
                    item_ref,
                    offset_ref,
                    trims,
                    basis_domain,
                    offset_nurbs.domain(),
                )?;
                let trimmed = cadio_kernel::nurbs_ops::trim_nurbs_curve(
                    &offset_nurbs,
                    mapped_trims,
                    [p0, p1],
                    sense,
                )
                .map_err(|e| StepError::Unsupported(format!("TRIMMED_CURVE #{item_ref}: {e}")))?;
                Ok(CurveDef::Nurbs(trimmed))
            }
        }
    }

    /// Resolve a `TRIMMED_CURVE` used inside an `EDGE_CURVE`, bounding the resolved curve to
    /// `[from, to]` vertex endpoints before applying edge orientation.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_edge_trimmed_curve(
        &self,
        edge_number: u64,
        curve_ref: u64,
        basis: u64,
        trims: [Option<f64>; 2],
        trim_points: [Option<u64>; 2],
        sense: bool,
        same_sense: bool,
        from: Point3,
        to: Point3,
        scale: f64,
        bounded_tol: f64,
    ) -> Result<(CurveDef, Option<f64>), StepError> {
        let raw =
            self.resolve_trimmed_curve_3d(curve_ref, basis, trims, trim_points, sense, scale, 0)?;
        bound_edge_curve_def(
            edge_number,
            curve_ref,
            "TRIMMED_CURVE",
            raw,
            same_sense,
            from,
            to,
            bounded_tol,
        )
    }

    /// Resolve an `OFFSET_CURVE_3D` used inside an `EDGE_CURVE`, bounding the resolved offset
    /// curve to `[from, to]` vertex endpoints before applying edge orientation.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_edge_offset_curve_3d(
        &self,
        edge_number: u64,
        curve_ref: u64,
        basis: u64,
        distance: f64,
        ref_direction: u64,
        same_sense: bool,
        from: Point3,
        to: Point3,
        scale: f64,
        bounded_tol: f64,
    ) -> Result<(CurveDef, Option<f64>), StepError> {
        let base_id = self.unwrap_curve_alias(basis)?;
        if let Some(CurveEntity::Hyperbola {
            placement,
            semi_axis,
            semi_imag_axis,
        }) = self.curve_entity(base_id).cloned()
        {
            let raw = self.resolve_edge_offset_hyperbola_3d(
                edge_number,
                curve_ref,
                base_id,
                placement,
                semi_axis,
                semi_imag_axis,
                distance,
                ref_direction,
                from,
                to,
                scale,
                bounded_tol,
            )?;
            return bound_edge_curve_def(
                edge_number,
                curve_ref,
                "OFFSET_CURVE_3D",
                raw,
                true,
                from,
                to,
                bounded_tol,
            );
        }
        let raw =
            self.resolve_offset_curve_3d(curve_ref, basis, distance, ref_direction, scale, 0)?;
        bound_edge_curve_def(
            edge_number,
            curve_ref,
            "OFFSET_CURVE_3D",
            raw,
            same_sense,
            from,
            to,
            bounded_tol,
        )
    }

    /// Resolve an `OFFSET_CURVE_3D` by displacing along `(ref_direction x T(u)).normalized() * d`
    /// per ISO 10303-42 §4.5.55.
    pub(super) fn resolve_offset_curve_3d(
        &self,
        number: u64,
        basis: u64,
        distance: f64,
        ref_direction: u64,
        scale: f64,
        depth: usize,
    ) -> Result<CurveDef, StepError> {
        if depth > 8 {
            return Err(StepError::Unsupported(format!(
                "OFFSET_CURVE_3D #{number}: cyclic or overly deep offset chain"
            )));
        }
        if !distance.is_finite() {
            return Err(StepError::Unsupported(format!(
                "OFFSET_CURVE_3D #{number} has non-finite offset distance"
            )));
        }
        let ref_dir = self.axis_at(ref_direction)?;
        let d = distance / scale;
        let inner = self.unwrap_curve_alias(basis)?;
        let basis_def = self.curve_entity_to_def_depth(inner, scale, depth + 1)?;
        cadio_kernel::nurbs_ops::offset_curve_3d(&basis_def, d, ref_dir)
            .map_err(|e| StepError::Unsupported(format!("OFFSET_CURVE_3D #{number}: {e}")))
    }

    /// Resolve a `COMPOSITE_CURVE` of ordered `COMPOSITE_CURVE_SEGMENT`s, validating endpoint
    /// continuity across consecutive segments and elevating mixed degrees exactly.
    pub(super) fn resolve_composite_curve(
        &self,
        number: u64,
        segment_refs: &[u64],
        scale: f64,
        depth: usize,
    ) -> Result<CurveDef, StepError> {
        if depth > 8 {
            return Err(StepError::Unsupported(format!(
                "COMPOSITE_CURVE #{number}: cyclic or overly deep composite curve chain"
            )));
        }
        if segment_refs.is_empty() {
            return Err(StepError::Unsupported(format!(
                "COMPOSITE_CURVE #{number} has no segments"
            )));
        }
        let resolved = self.resolve_composite_segments(number, segment_refs, scale, depth)?;
        let segments: Vec<_> = resolved.into_iter().map(|seg| seg.nurbs).collect();
        let merged = cadio_kernel::nurbs_ops::concatenate_nurbs_curves(&segments)
            .map_err(|e| StepError::Unsupported(format!("COMPOSITE_CURVE #{number}: {e}")))?;
        Ok(CurveDef::Nurbs(merged))
    }

    /// Follow `SURFACE_CURVE` / `SEAM_CURVE` / `INTERSECTION_CURVE` aliases to the underlying curve.
    pub(super) fn unwrap_curve_alias(&self, mut curve_ref: u64) -> Result<u64, StepError> {
        let mut seen = BTreeSet::new();
        while let Some(CurveEntity::Alias { inner }) = self.curve_entity(curve_ref) {
            if !seen.insert(*inner) || seen.len() > 8 {
                return Err(StepError::Unsupported(format!(
                    "CURVE #{curve_ref} has a cyclic SURFACE_CURVE wrapper chain"
                )));
            }
            curve_ref = *inner;
        }
        Ok(curve_ref)
    }

    /// Convert a referenced curve entity into a `CurveDef` (handling `Trimmed`, `CompositeCurve`,
    /// `Offset3d`, and analytic curves) with recursion depth protection.
    pub(super) fn curve_entity_to_def_depth(
        &self,
        curve_ref: u64,
        scale: f64,
        depth: usize,
    ) -> Result<CurveDef, StepError> {
        let current = self.unwrap_curve_alias(curve_ref)?;
        let entity = self
            .curve_entity(current)
            .cloned()
            .ok_or_else(|| Self::missing(current, "curve"))?;
        match entity {
            CurveEntity::Nurbs {
                degree,
                control,
                weights,
                multiplicities,
                knots,
            } => self.spline(
                degree,
                &control,
                weights.as_deref(),
                &multiplicities,
                &knots,
                scale,
            ),
            CurveEntity::Polyline { points } => self.polyline_nurbs(current, &points, scale),
            CurveEntity::CompositeCurve { segments } => {
                self.resolve_composite_curve(current, &segments, scale, depth)
            }
            CurveEntity::Line { point, vector } => {
                let origin = self.point_at(point, scale)?;
                let (dir_ref, mag) = self
                    .vectors
                    .get(&vector)
                    .copied()
                    .ok_or_else(|| Self::missing(vector, "vector"))?;
                Ok(CurveDef::Line {
                    origin,
                    direction: self.axis_at(dir_ref)?,
                    length: mag / scale,
                })
            }
            CurveEntity::Circle { placement, radius } => {
                let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                let r = radius / scale;
                let pt = centre + x_axis * r;
                Ok(CurveDef::arc_between(centre, normal, r, pt, pt, true))
            }
            CurveEntity::Ellipse {
                placement,
                major,
                minor,
            } => {
                let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                Ok(CurveDef::Ellipse {
                    centre,
                    normal,
                    x_axis,
                    major: major / scale,
                    minor: minor / scale,
                    start: 0.0,
                    span: std::f64::consts::TAU,
                })
            }
            CurveEntity::Trimmed {
                basis,
                trims,
                trim_points,
                sense,
            } => self.resolve_trimmed_curve_3d(
                current,
                basis,
                trims,
                trim_points,
                sense,
                scale,
                depth,
            ),
            CurveEntity::Offset3d {
                basis,
                distance,
                ref_direction,
            } => {
                self.resolve_offset_curve_3d(current, basis, distance, ref_direction, scale, depth)
            }
            CurveEntity::Parabola {
                placement,
                focal_dist,
            } => {
                let range =
                    self.infer_parabola_generator_range(current, placement, focal_dist, scale)?;
                self.parabola_nurbs(current, placement, focal_dist, None, Some(range), scale)
            }
            CurveEntity::Hyperbola {
                placement,
                semi_axis,
                semi_imag_axis,
            } => {
                let range = self.infer_hyperbola_generator_range(
                    current,
                    placement,
                    semi_axis,
                    semi_imag_axis,
                    scale,
                )?;
                self.hyperbola_nurbs(current, placement, semi_axis, semi_imag_axis, range, scale)
            }
            CurveEntity::Alias { .. } => unreachable!("aliases were unwrapped"),
        }
    }

    /// Convert a referenced curve entity into a `NurbsCurve` with recursion depth protection.
    pub(super) fn curve_ref_to_nurbs_depth(
        &self,
        curve_ref: u64,
        scale: f64,
        depth: usize,
    ) -> Result<cadio_model::NurbsCurve, StepError> {
        let def = self.curve_entity_to_def_depth(curve_ref, scale, depth)?;
        curve_def_to_nurbs(&def)
            .map_err(|e| StepError::Unsupported(format!("CURVE #{curve_ref}: {e}")))
    }

    /// Native ISO 10303-42 parameter domain `[u_min, u_max]` for a STEP curve entity:
    /// - `POLYLINE` of `n` distinct points: `[0, n - 1]`
    /// - `COMPOSITE_CURVE`: `[0, sum_i span_i]` accumulating each segment's native STEP span
    /// - `B_SPLINE_CURVE_WITH_KNOTS`: `[first_knot, last_knot]`
    /// - `CIRCLE` / `ELLIPSE`: `[0, TAU / angle_scale]`
    /// - `OFFSET_CURVE_3D`: inherits basis curve domain
    /// - `TRIMMED_CURVE`: inherited trimmed interval `[lo, hi]` on its basis curve
    pub(super) fn step_curve_param_domain(
        &self,
        curve_ref: u64,
        scale: f64,
        depth: usize,
    ) -> Result<[f64; 2], StepError> {
        if depth > 8 {
            return Err(StepError::Unsupported(format!(
                "CURVE #{curve_ref}: cyclic or overly deep parameter domain chain"
            )));
        }
        let id = self.unwrap_curve_alias(curve_ref)?;
        let entity = self
            .curve_entity(id)
            .cloned()
            .ok_or_else(|| Self::missing(id, "curve"))?;
        match entity {
            CurveEntity::Polyline { points } => {
                let mut distinct = Vec::with_capacity(points.len());
                for pt_ref in points {
                    let pt = self.point_at(pt_ref, scale)?;
                    if distinct
                        .last()
                        .is_none_or(|prev: &Point3| prev.distance(pt) > 1e-12)
                    {
                        distinct.push(pt);
                    }
                }
                if distinct.len() < 2 {
                    return Err(StepError::Unsupported(format!(
                        "POLYLINE #{id} must have at least 2 distinct points"
                    )));
                }
                Ok([0.0, (distinct.len() - 1) as f64])
            }
            CurveEntity::CompositeCurve { segments } => {
                let mut total = 0.0_f64;
                for seg_ref in segments {
                    let (_, parent_ref) = self
                        .composite_segments
                        .get(&seg_ref)
                        .copied()
                        .ok_or_else(|| Self::missing(seg_ref, "COMPOSITE_CURVE_SEGMENT"))?;
                    let [lo, hi] = self.step_curve_param_domain(parent_ref, scale, depth + 1)?;
                    let span = hi - lo;
                    if !(span.is_finite() && span > 1e-12) {
                        return Err(StepError::Unsupported(format!(
                            "COMPOSITE_CURVE #{id}: segment #{parent_ref} has degenerate domain"
                        )));
                    }
                    total += span;
                }
                Ok([0.0, total])
            }
            CurveEntity::Nurbs { .. } => {
                let nc = self.curve_ref_to_nurbs_depth(id, scale, depth + 1)?;
                Ok(nc.domain())
            }
            CurveEntity::Circle { .. } | CurveEntity::Ellipse { .. } => {
                Ok([0.0, std::f64::consts::TAU / self.angle_scale()])
            }
            CurveEntity::Line { .. } => Ok([0.0, 1.0]),
            CurveEntity::Offset3d { basis, .. } => {
                self.step_curve_param_domain(basis, scale, depth + 1)
            }
            CurveEntity::Trimmed {
                basis,
                trims,
                trim_points,
                sense,
            } => {
                let [base_lo, base_hi] = self.step_curve_param_domain(basis, scale, depth + 1)?;
                let u0 = self.resolve_trim_bound_param(
                    basis,
                    base_lo,
                    base_hi,
                    trims[0],
                    trim_points[0],
                    base_lo,
                    scale,
                    depth,
                )?;
                let u1 = self.resolve_trim_bound_param(
                    basis,
                    base_lo,
                    base_hi,
                    trims[1],
                    trim_points[1],
                    base_hi,
                    scale,
                    depth,
                )?;
                if let Some(period) = self.root_periodic_period(basis, depth + 1) {
                    let mut span = if sense {
                        (u1 - u0).rem_euclid(period)
                    } else {
                        (u0 - u1).rem_euclid(period)
                    };
                    if span <= 1e-9 {
                        span = period;
                    }
                    return Ok(if sense {
                        [u0, u0 + span]
                    } else {
                        [u0 - span, u0]
                    });
                }
                let (lo, hi) = if u0 <= u1 { (u0, u1) } else { (u1, u0) };
                if (hi - lo).abs() <= 1e-12 {
                    Ok([base_lo, base_hi])
                } else {
                    Ok([lo, hi])
                }
            }
            CurveEntity::Parabola { .. } => Ok([0.0, 1.0]),
            CurveEntity::Hyperbola {
                placement,
                semi_axis,
                semi_imag_axis,
            } => {
                let (lo, hi) = self.infer_hyperbola_generator_range(
                    id,
                    placement,
                    semi_axis,
                    semi_imag_axis,
                    scale,
                )?;
                Ok([lo, hi])
            }
            CurveEntity::Alias { .. } => unreachable!("aliases were unwrapped"),
        }
    }

    /// Extract matching `PCURVE`s for a `SURFACE_CURVE` / `SEAM_CURVE` / `INTERSECTION_CURVE`
    /// wrapper on `face_surface`, logging an explicit fallback warning whenever a PCurve targeting
    /// `face_surface` fails decoding or diverges from the 3D edge curve.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn extract_surface_pcurves(
        &self,
        curve_number: u64,
        face_surface: u64,
        surface_def: &SurfaceDef,
        edge_curve: &CurveDef,
        same_sense: bool,
        scale: f64,
        tolerance: f64,
        warnings: &mut Vec<String>,
    ) -> Result<Vec<PCurve>, StepError> {
        let mut matches = Vec::new();
        let Some(listed) = self.wrappers.get(&curve_number) else {
            return Ok(matches);
        };
        for &pcurve_id in listed {
            match self.pcurve_of_detailed(
                pcurve_id,
                (face_surface, surface_def),
                edge_curve,
                same_sense,
                scale,
                tolerance,
            )? {
                PcurveDecode::OtherSurface => {}
                PcurveDecode::Matched(pc) => matches.push(pc),
                PcurveDecode::Fallback(reason) => {
                    warnings.push(format!(
                        "SURFACE_CURVE #{curve_number} PCURVE #{pcurve_id} on surface \
                         #{face_surface}: {reason}; falling back to 3D edge curve"
                    ));
                }
            }
        }
        Ok(matches)
    }

    /// Decode a `PCURVE` for a face surface, supporting `TRIMMED_CURVE` (both parameter and 2D
    /// `CARTESIAN_POINT` trims, plus trimmed 2D rational/polynomial NURBS) and angle unit scaling.
    pub(super) fn pcurve_of_detailed(
        &self,
        number: u64,
        surface_ref: (u64, &SurfaceDef),
        curve: &CurveDef,
        same_sense: bool,
        scale: f64,
        tolerance: f64,
    ) -> Result<PcurveDecode, StepError> {
        let (surface_number, surface) = surface_ref;
        let [stated_surface, definition] = match self.pcurves.get(&number).copied() {
            Some(pair) => pair,
            None => return Ok(PcurveDecode::OtherSurface),
        };
        if stated_surface != surface_number {
            return Ok(PcurveDecode::OtherSurface);
        }
        let Some(items) = self.definitions.get(&definition) else {
            return Ok(PcurveDecode::Fallback(format!(
                "missing DEFINITIONAL_REPRESENTATION #{definition}"
            )));
        };
        let Some(item) = items.first().copied() else {
            return Ok(PcurveDecode::Fallback(format!(
                "empty DEFINITIONAL_REPRESENTATION #{definition}"
            )));
        };

        let mut basis = item;
        let mut trim_info: Option<PcurveTrim> = None;
        for _ in 0..8 {
            match self.curve_entity(basis) {
                Some(CurveEntity::Trimmed {
                    basis: inner,
                    trims,
                    trim_points,
                    sense,
                }) => {
                    trim_info = Some((*trims, *trim_points, *sense));
                    basis = *inner;
                }
                Some(CurveEntity::Alias { inner }) => basis = *inner,
                Some(_) => break,
                None => {
                    return Ok(PcurveDecode::Fallback(format!(
                        "missing 2D basis curve #{basis}"
                    )));
                }
            }
        }

        let angle_scale = self.angle_scale();
        let pt2 = |id: Option<u64>| -> Option<Point2> {
            let p = self.points.get(&id?)?;
            Some(Point2::new(p.x, p.y))
        };

        let candidate = match self.curve_entity(basis).cloned() {
            Some(CurveEntity::Line { point, vector }) => {
                let Some(origin) = self.points.get(&point) else {
                    return Ok(PcurveDecode::Fallback("missing 2D LINE origin".to_owned()));
                };
                let Some((reference, magnitude)) = self.vectors.get(&vector).copied() else {
                    return Ok(PcurveDecode::Fallback("missing 2D LINE vector".to_owned()));
                };
                let Some(direction) = self.directions.get(&reference).and_then(|d| {
                    let len = (d.x * d.x + d.y * d.y).sqrt();
                    (len.is_finite() && len > 1e-12).then(|| Vector2::new(d.x / len, d.y / len))
                }) else {
                    return Ok(PcurveDecode::Fallback(
                        "degenerate 2D LINE direction".to_owned(),
                    ));
                };
                let at =
                    |t: f64| Point2::new(origin.x + direction.x * t, origin.y + direction.y * t);
                let (p_from, p_to) = match trim_info {
                    Some((trims, trim_pts, sense)) => {
                        let q0 = pt2(trim_pts[0]);
                        let q1 = pt2(trim_pts[1]);
                        let t0 = trims[0].or_else(|| {
                            q0.map(|q| {
                                (q.x - origin.x) * direction.x + (q.y - origin.y) * direction.y
                            })
                        });
                        let t1 = trims[1].or_else(|| {
                            q1.map(|q| {
                                (q.x - origin.x) * direction.x + (q.y - origin.y) * direction.y
                            })
                        });
                        let (Some(t0), Some(t1)) = (t0, t1) else {
                            return Ok(PcurveDecode::Fallback(
                                "incomplete 2D LINE trim bounds".to_owned(),
                            ));
                        };
                        let a = q0.unwrap_or_else(|| at(t0));
                        let b = q1.unwrap_or_else(|| at(t1));
                        match (sense, t0 <= t1) {
                            (true, true) | (false, false) => (a, b),
                            (true, false) | (false, true) => (b, a),
                        }
                    }
                    None => (at(0.0), at(magnitude)),
                };
                PCurve::Line2 {
                    from: parameters::from_file(surface, p_from, scale)?,
                    to: parameters::from_file(surface, p_to, scale)?,
                }
            }
            Some(CurveEntity::Circle { placement, radius }) => {
                let Ok((centre, x_axis)) = self.frame2_at(placement) else {
                    return Ok(PcurveDecode::Fallback(
                        "missing 2D CIRCLE placement".to_owned(),
                    ));
                };
                let Ok(factor) = parameters::isotropic_factor(surface, scale) else {
                    return Ok(PcurveDecode::Fallback(
                        "non-isotropic surface for 2D CIRCLE pcurve".to_owned(),
                    ));
                };
                let base = x_axis.y.atan2(x_axis.x);
                let (start, span) =
                    pcurve_conic_run(trim_info, &pt2, centre, x_axis, radius, radius, angle_scale);
                PCurve::Circle2 {
                    centre: Point2::new(centre.x / factor, centre.y / factor),
                    radius: radius / factor,
                    start: base + start,
                    span,
                }
            }
            Some(CurveEntity::Ellipse {
                placement,
                major,
                minor,
            }) => {
                let Ok((centre, x_axis)) = self.frame2_at(placement) else {
                    return Ok(PcurveDecode::Fallback(
                        "missing 2D ELLIPSE placement".to_owned(),
                    ));
                };
                let Ok(factor) = parameters::isotropic_factor(surface, scale) else {
                    return Ok(PcurveDecode::Fallback(
                        "non-isotropic surface for 2D ELLIPSE pcurve".to_owned(),
                    ));
                };
                let (start, span) =
                    pcurve_conic_run(trim_info, &pt2, centre, x_axis, major, minor, angle_scale);
                PCurve::Ellipse2 {
                    centre: Point2::new(centre.x / factor, centre.y / factor),
                    x_axis,
                    major: major / factor,
                    minor: minor / factor,
                    start,
                    span,
                }
            }
            Some(CurveEntity::Hyperbola {
                placement,
                semi_axis,
                semi_imag_axis,
            }) => match self.decode_hyperbola_pcurve(
                basis,
                placement,
                semi_axis,
                semi_imag_axis,
                trim_info,
                surface_number,
                surface,
                curve,
                same_sense,
                scale,
            )? {
                Ok(pc) => pc,
                Err(fallback) => return Ok(fallback),
            },
            Some(CurveEntity::Nurbs {
                degree,
                control,
                weights,
                multiplicities,
                knots,
            }) => {
                let mut points = Vec::with_capacity(control.len());
                for id in &control {
                    let Some(point) = self.points.get(id) else {
                        return Ok(PcurveDecode::Fallback(
                            "missing 2D NURBS control point".to_owned(),
                        ));
                    };
                    points.push(parameters::from_file(
                        surface,
                        Point2::new(point.x, point.y),
                        scale,
                    )?);
                }
                let weights = match weights {
                    Some(stated) if stated.len() == points.len() => stated,
                    Some(_) => {
                        return Ok(PcurveDecode::Fallback(
                            "2D NURBS weights length mismatch".to_owned(),
                        ));
                    }
                    None => vec![1.0; points.len()],
                };
                let Some(expected_knots) = points
                    .len()
                    .checked_add(degree)
                    .and_then(|n| n.checked_add(1))
                else {
                    return Ok(PcurveDecode::Fallback(
                        "2D NURBS control point count and degree overflow".to_owned(),
                    ));
                };
                let Some(expanded) =
                    syntax::try_expand_knots(&multiplicities, &knots, expected_knots)
                else {
                    return Ok(PcurveDecode::Fallback(format!(
                        "2D NURBS knot multiplicities do not match {expected_knots} expected knots"
                    )));
                };
                let Ok(spline) = cadio_model::NurbsCurve2::new(degree, points, weights, expanded)
                else {
                    return Ok(PcurveDecode::Fallback(
                        "invalid 2D NURBS knot vector".to_owned(),
                    ));
                };
                let spline = if let Some((trims, trim_pts, sense)) = trim_info {
                    let q0 = pt2(trim_pts[0])
                        .map(|p| parameters::from_file(surface, p, scale))
                        .transpose()?;
                    let q1 = pt2(trim_pts[1])
                        .map(|p| parameters::from_file(surface, p, scale))
                        .transpose()?;
                    match cadio_kernel::nurbs_ops::trim_nurbs_curve_2d(
                        &spline,
                        trims,
                        [q0, q1],
                        sense,
                    ) {
                        Ok(trimmed) => trimmed,
                        Err(_) => {
                            return Ok(PcurveDecode::Fallback(
                                "un-trimmable 2D NURBS pcurve bounds".to_owned(),
                            ));
                        }
                    }
                } else {
                    spline
                };
                PCurve::Nurbs2(spline)
            }
            _ => {
                return Ok(PcurveDecode::Fallback(format!(
                    "unsupported 2D PCURVE basis #{basis}"
                )));
            }
        };

        let candidate = if same_sense {
            candidate
        } else {
            reverse_pcurve(&candidate)
        };
        if cadio_kernel::pcurve::agrees(surface, curve, &candidate, tolerance) {
            Ok(PcurveDecode::Matched(candidate))
        } else {
            Ok(PcurveDecode::Fallback(format!(
                "2D pcurve diverges from 3D edge curve beyond tolerance {tolerance:.6}"
            )))
        }
    }
}

/// Compute `(start, span)` in local conic angle for a 2D `CIRCLE` or `ELLIPSE` `PCURVE`.
fn pcurve_conic_run(
    trim_info: Option<PcurveTrim>,
    pt2: &impl Fn(Option<u64>) -> Option<Point2>,
    centre: Point2,
    x_axis: Vector2,
    major: f64,
    minor: f64,
    angle_scale: f64,
) -> (f64, f64) {
    let Some((trims, trim_pts, sense)) = trim_info else {
        return (0.0, std::f64::consts::TAU);
    };
    let y_axis = Vector2::new(-x_axis.y, x_axis.x);
    let angle_of = |q: Point2| {
        let dx = q.x - centre.x;
        let dy = q.y - centre.y;
        let lx = dx * x_axis.x + dy * x_axis.y;
        let ly = dx * y_axis.x + dy * y_axis.y;
        (ly / minor).atan2(lx / major)
    };
    let low = trims[0]
        .map(|v| v * angle_scale)
        .or_else(|| pt2(trim_pts[0]).map(angle_of))
        .unwrap_or(0.0);
    let high = trims[1]
        .map(|v| v * angle_scale)
        .or_else(|| pt2(trim_pts[1]).map(angle_of))
        .unwrap_or(std::f64::consts::TAU);
    let delta = high - low;
    let span = if sense {
        if delta.abs() <= 1e-12 {
            std::f64::consts::TAU
        } else {
            delta
        }
    } else if delta.abs() <= 1e-12 {
        -std::f64::consts::TAU
    } else {
        -delta.abs()
    };
    (low, span)
}
