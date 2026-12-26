//! STEP basis curves: `TRIMMED_CURVE` (parameter & point bounds with `sense_agreement`),
//! `COMPOSITE_CURVE` (ordered segments with gap refusal and exact degree elevation),
//! `OFFSET_CURVE_3D`, and `SURFACE_CURVE` PCurve extraction with explicit fallback logging.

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
type PcurveTrim = ([Option<f64>; 2], [Option<u64>; 2], bool);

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
            CurveEntity::Polyline { .. }
            | CurveEntity::CompositeCurve { .. }
            | CurveEntity::Trimmed { .. } => {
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
                    let offset_sub =
                        offset_curve_def(offset_ref, trimmed_basis, distance / scale, ref_dir)?;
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

    /// Resolve a `TRIMMED_CURVE` used inside an `EDGE_CURVE`, honoring `edge.same_sense`
    /// and checking agreement with the edge's vertex endpoints.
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
        let oriented = if same_sense {
            raw
        } else {
            reverse_curve_def(&raw, bounded_tol)?
        };
        let d0 = oriented.point_at(0.0).distance(from);
        let d1 = oriented.point_at(1.0).distance(to);
        let max_err = d0.max(d1);
        if max_err <= bounded_tol {
            let needed = if max_err > 1e-6 { Some(max_err) } else { None };
            return Ok((oriented, needed));
        }
        // If vertices sit tightly on the trimmed NURBS curve slightly inside/outside the stated
        // parameter values, tighten to exact vertex endpoints via `bounded_spline`.
        if let CurveDef::Nurbs(nc) = oriented {
            let clamped = part21_geom::bounded_spline(nc, from, to, bounded_tol, edge_number)?;
            return Ok((CurveDef::Nurbs(clamped), None));
        }
        Err(StepError::Unsupported(format!(
            "EDGE_CURVE #{edge_number} TRIMMED_CURVE #{curve_ref} endpoints diverge from vertices \
             by {max_err:.6} (tolerance {bounded_tol:.6})"
        )))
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
        let raw =
            self.resolve_offset_curve_3d(curve_ref, basis, distance, ref_direction, scale, 0)?;
        match raw {
            CurveDef::Line {
                origin,
                direction,
                length,
            } => {
                let Some(dir_u) = direction.normalized() else {
                    return Err(StepError::Unsupported(format!(
                        "EDGE_CURVE #{edge_number} OFFSET_CURVE_3D #{curve_ref}: degenerate offset LINE direction"
                    )));
                };
                let mut max_residual = 0.0_f64;
                for end in [from, to] {
                    let rel = end - origin;
                    let perp = (rel - dir_u * rel.dot(dir_u)).length();
                    if perp > bounded_tol {
                        return Err(StepError::Unsupported(format!(
                            "EDGE_CURVE #{edge_number} OFFSET_CURVE_3D #{curve_ref}: vertex lies \
                             {perp:.6} off offset LINE (tolerance {bounded_tol:.6})"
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
                            "EDGE_CURVE #{edge_number} OFFSET_CURVE_3D #{curve_ref}: vertex lies \
                             {residual:.6} off offset CIRCLE (radius={radius}, tol={bounded_tol:.6})"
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
                            "EDGE_CURVE #{edge_number} OFFSET_CURVE_3D #{curve_ref}: vertex lies \
                             {residual:.6} off offset ELLIPSE (tol={bounded_tol:.6})"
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
                        StepError::Unsupported(format!("OFFSET_CURVE_3D #{curve_ref}: {e}"))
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
                        "EDGE_CURVE #{edge_number} OFFSET_CURVE_3D #{curve_ref}: endpoints \
                         diverge from vertices by {max_err:.6} (tolerance {bounded_tol:.6})"
                    )));
                }
                let needed = (max_err > 1e-6).then_some(max_err * 1.1);
                Ok((oriented, needed))
            }
        }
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
        offset_curve_def(number, basis_def, d, ref_dir)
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
        let mut segments = Vec::with_capacity(segment_refs.len());
        for &seg_ref in segment_refs {
            let (same_sense, parent_ref) = self
                .composite_segments
                .get(&seg_ref)
                .copied()
                .ok_or_else(|| Self::missing(seg_ref, "COMPOSITE_CURVE_SEGMENT"))?;
            let mut nc = self.curve_ref_to_nurbs_depth(parent_ref, scale, depth + 1)?;
            let [seg_lo, seg_hi] = self.step_curve_param_domain(parent_ref, scale, depth + 1)?;
            let seg_span = seg_hi - seg_lo;
            if seg_span.is_finite() && seg_span > 1e-12 {
                nc = cadio_kernel::nurbs_ops::reparameterize_nurbs_curve(&nc, 0.0, seg_span)
                    .map_err(|e| {
                        StepError::Unsupported(format!("COMPOSITE_CURVE #{number}: {e}"))
                    })?;
            }
            if !same_sense {
                nc = cadio_kernel::nurbs_ops::reverse_nurbs_curve(&nc).map_err(|e| {
                    StepError::Unsupported(format!("COMPOSITE_CURVE #{number}: {e}"))
                })?;
            }
            segments.push(nc);
        }
        // Validate G0 continuity between consecutive ordered segments using each NURBS segment's
        // native knot `domain()` (since `NurbsCurve::point_at` evaluates in native knot space).
        let gap_tol = (0.05 / scale).clamp(1e-4, 0.5);
        for (idx, pair) in segments.windows(2).enumerate() {
            let [_, end_u] = pair[0].domain();
            let [start_u, _] = pair[1].domain();
            let end_a = pair[0].point_at(end_u);
            let start_b = pair[1].point_at(start_u);
            let gap = end_a.distance(start_b);
            if !gap.is_finite() || gap > gap_tol {
                return Err(StepError::Unsupported(format!(
                    "COMPOSITE_CURVE #{number}: gap of {gap:.6} between segment {idx} and \
                     segment {} exceeds continuity tolerance {gap_tol:.6}",
                    idx + 1
                )));
            }
        }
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
    /// - `TRIMMED_CURVE`: native span of the trimmed curve (`[0, span]`)
    fn step_curve_param_domain(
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
            CurveEntity::Nurbs { knots, .. } => {
                let first = knots.first().copied().unwrap_or(0.0);
                let last = knots.last().copied().unwrap_or(1.0);
                Ok([first, last])
            }
            CurveEntity::Circle { .. } | CurveEntity::Ellipse { .. } => {
                Ok([0.0, std::f64::consts::TAU / self.angle_scale()])
            }
            CurveEntity::Line { .. } => Ok([0.0, 1.0]),
            CurveEntity::Offset3d { basis, .. } => {
                self.step_curve_param_domain(basis, scale, depth + 1)
            }
            CurveEntity::Trimmed { .. } => {
                let def = self.curve_entity_to_def_depth(id, scale, depth)?;
                let span = match &def {
                    CurveDef::Circle { span, .. } | CurveDef::Ellipse { span, .. } => {
                        span.abs() / self.angle_scale()
                    }
                    CurveDef::Line { length, .. } => self
                        .line_step_scale(id, scale)
                        .map(|s| length / s)
                        .unwrap_or(1.0),
                    CurveDef::Nurbs(nc) => {
                        let [a, b] = nc.domain();
                        b - a
                    }
                    CurveDef::CylinderSeam { .. } => 1.0,
                };
                Ok([0.0, span.max(1e-12)])
            }
            CurveEntity::Parabola { .. } => Ok([0.0, 1.0]),
            CurveEntity::Alias { .. } => unreachable!("aliases were unwrapped"),
        }
    }

    /// Resolve the STEP parameter-unit scale (`VECTOR` magnitude / `scale`) of a `LINE`-based curve.
    fn line_step_scale(&self, mut curve_ref: u64, scale: f64) -> Option<f64> {
        for _ in 0..8 {
            curve_ref = self.unwrap_curve_alias(curve_ref).ok()?;
            match self.curve_entity(curve_ref)? {
                CurveEntity::Line { vector, .. } => {
                    let (_, mag) = self.vectors.get(vector).copied()?;
                    let step_scale = mag / scale;
                    return (step_scale.is_finite() && step_scale > 1e-12).then_some(step_scale);
                }
                CurveEntity::Trimmed { basis, .. } | CurveEntity::Offset3d { basis, .. } => {
                    curve_ref = *basis;
                }
                _ => return None,
            }
        }
        None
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
                let Ok(spline) =
                    cadio_model::NurbsCurve2::new(degree, points, weights, expanded)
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

/// Linearly map STEP `PARAMETER_VALUE` trims from native basis domain `src` onto target NURBS
/// knot domain `dst`, refusing out-of-range or non-finite parameters.
fn map_trim_domain(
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

/// Finite-difference unit tangent on any `CurveDef` over `t in [0, 1]`.
fn curve_tangent(curve: &CurveDef, t: f64) -> Option<Vector3> {
    let h = 1e-6;
    let (a, b) = if t < h {
        (t, (t + h).min(1.0))
    } else if t > 1.0 - h {
        ((t - h).max(0.0), t)
    } else {
        (t - h, t + h)
    };
    let dt = b - a;
    if dt <= 0.0 {
        return None;
    }
    ((curve.point_at(b) - curve.point_at(a)) * (1.0 / dt)).normalized()
}

/// Apply a 3D offset `(ref_dir x T(u)).normalized() * d` (ISO 10303-42 §4.5.55) to a resolved
/// `CurveDef`.
fn offset_curve_def(
    number: u64,
    basis_def: CurveDef,
    d: f64,
    ref_dir: Vector3,
) -> Result<CurveDef, StepError> {
    if d.abs() <= 1e-12 {
        return Ok(basis_def);
    }
    match basis_def {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let offset_dir = ref_dir.cross(direction).normalized().ok_or_else(|| {
                StepError::Unsupported(format!(
                    "OFFSET_CURVE_3D #{number}: LINE direction is parallel to ref_direction"
                ))
            })?;
            Ok(CurveDef::Line {
                origin: origin + offset_dir * d,
                direction,
                length,
            })
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } if ref_dir.cross(normal).length() < 1e-6 => {
            let p0 = CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            }
            .point_at(0.0);
            let radial = (p0 - centre).normalized().ok_or_else(|| {
                StepError::Unsupported(format!(
                    "OFFSET_CURVE_3D #{number}: degenerate basis CIRCLE"
                ))
            })?;
            let sign_span = if span >= 0.0 { 1.0 } else { -1.0 };
            let tangent = normal.cross(radial) * sign_span;
            let off_dir = ref_dir.cross(tangent).normalized().ok_or_else(|| {
                StepError::Unsupported(format!(
                    "OFFSET_CURVE_3D #{number}: circle tangent parallel to ref_direction"
                ))
            })?;
            let new_radius = radius + off_dir.dot(radial) * d;
            if !(new_radius.is_finite() && new_radius > 1e-9) {
                return Err(StepError::Unsupported(format!(
                    "OFFSET_CURVE_3D #{number}: offset {d} collapses circle radius {radius} to \
                     {new_radius}"
                )));
            }
            Ok(CurveDef::Circle {
                centre,
                normal,
                radius: new_radius,
                start,
                span,
            })
        }
        other => {
            let eval_offset = |t: f64| -> Option<Point3> {
                let pt = other.point_at(t);
                let tan = curve_tangent(&other, t)?;
                let off = ref_dir.cross(tan).normalized()?;
                let res = pt + off * d;
                (res.x.is_finite() && res.y.is_finite() && res.z.is_finite()).then_some(res)
            };
            for i in 0..=16 {
                let t = i as f64 / 16.0;
                if eval_offset(t).is_none() {
                    return Err(StepError::Unsupported(format!(
                        "OFFSET_CURVE_3D #{number}: curve tangent is degenerate or parallel to \
                         ref_direction at t={t:.3}"
                    )));
                }
            }
            let p0 = eval_offset(0.0).ok_or_else(|| {
                StepError::Unsupported(format!(
                    "OFFSET_CURVE_3D #{number}: degenerate start offset point"
                ))
            })?;
            let p1 = eval_offset(1.0).ok_or_else(|| {
                StepError::Unsupported(format!(
                    "OFFSET_CURVE_3D #{number}: degenerate end offset point"
                ))
            })?;
            let chord = p0.distance(p1).max(1.0);
            let tol = (chord * 1e-5).clamp(1e-6, 1e-3);
            let fitted =
                cadio_kernel::nurbs_ops::fit_cubic_curve(|t| eval_offset(t).unwrap_or(p0), tol, 64)
                    .map_err(|e| {
                        StepError::Unsupported(format!("OFFSET_CURVE_3D #{number}: {e}"))
                    })?;
            Ok(CurveDef::Nurbs(fitted))
        }
    }
}
