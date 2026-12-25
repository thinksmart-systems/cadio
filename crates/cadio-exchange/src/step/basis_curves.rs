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
            CurveEntity::Nurbs { .. }
            | CurveEntity::Polyline { .. }
            | CurveEntity::CompositeCurve { .. }
            | CurveEntity::Offset3d { .. }
            | CurveEntity::Trimmed { .. } => {
                let basis_nurbs = self.curve_ref_to_nurbs_depth(inner, scale, depth + 1)?;
                let trimmed = trim_nurbs_3d(item_ref, &basis_nurbs, trims, [p0, p1], sense)?;
                Ok(CurveDef::Nurbs(trimmed))
            }
            CurveEntity::Alias { .. } => unreachable!("aliases were unwrapped"),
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

    /// Resolve an `OFFSET_CURVE_3D` by displacing along `(T(u) x ref_direction).normalized() * d`.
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
        if d.abs() <= 1e-12 {
            return Ok(basis_def);
        }
        match basis_def {
            CurveDef::Line {
                origin,
                direction,
                length,
            } => {
                let offset_dir = direction.cross(ref_dir).normalized().ok_or_else(|| {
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
                let off_dir = tangent.cross(ref_dir).normalized().ok_or_else(|| {
                    StepError::Unsupported(format!(
                        "OFFSET_CURVE_3D #{number}: circle tangent parallel to ref_direction"
                    ))
                })?;
                let new_radius = radius + off_dir.dot(radial) * d;
                if !(new_radius.is_finite() && new_radius > 1e-9) {
                    return Err(StepError::Unsupported(format!(
                        "OFFSET_CURVE_3D #{number}: offset {d} collapses circle radius {radius} \
                         to {new_radius}"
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
                    let off = tan.cross(ref_dir).normalized()?;
                    let res = pt + off * d;
                    (res.x.is_finite() && res.y.is_finite() && res.z.is_finite()).then_some(res)
                };
                // Pre-check that the offset frame is well-defined everywhere on [0, 1].
                for i in 0..=16 {
                    let t = i as f64 / 16.0;
                    if eval_offset(t).is_none() {
                        return Err(StepError::Unsupported(format!(
                            "OFFSET_CURVE_3D #{number}: curve tangent is degenerate or parallel \
                             to ref_direction at t={t:.3}"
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
                let fitted = cadio_kernel::nurbs_ops::fit_cubic_curve(
                    |t| eval_offset(t).unwrap_or(p0),
                    tol,
                    64,
                )
                .map_err(|e| StepError::Unsupported(format!("OFFSET_CURVE_3D #{number}: {e}")))?;
                Ok(CurveDef::Nurbs(fitted))
            }
        }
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
            if !same_sense {
                nc = nurbs_reverse(&nc);
            }
            segments.push(nc);
        }
        // Validate G0 continuity between consecutive ordered segments before joining.
        let gap_tol = (0.05 / scale).clamp(1e-4, 0.5);
        for (idx, pair) in segments.windows(2).enumerate() {
            let end_a = pair[0].point_at(1.0);
            let start_b = pair[1].point_at(0.0);
            let gap = end_a.distance(start_b);
            if !gap.is_finite() || gap > gap_tol {
                return Err(StepError::Unsupported(format!(
                    "COMPOSITE_CURVE #{number}: gap of {gap:.6} between segment {idx} and \
                     segment {} exceeds continuity tolerance {gap_tol:.6}",
                    idx + 1
                )));
            }
        }
        let merged = concat_nurbs_general(&segments)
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
                    match trim_nurbs_2d(&spline, trims, [q0, q1], sense) {
                        Some(trimmed) => trimmed,
                        None => {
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

/// Locate the knot parameter on a 3D `NurbsCurve` closest to `target`.
fn project_point_on_nurbs_3d(curve: &cadio_model::NurbsCurve, target: Point3) -> f64 {
    let u_min = curve.knots.first().copied().unwrap_or(0.0);
    let u_max = curve.knots.last().copied().unwrap_or(1.0);
    let samples = (curve.control.len() * 16).clamp(64, 512);
    let mut best_t = 0.0_f64;
    let mut best_d2 = f64::INFINITY;
    for i in 0..=samples {
        let t = i as f64 / samples as f64;
        let d2 = curve.point_at(t).distance(target);
        if d2 < best_d2 {
            best_d2 = d2;
            best_t = t;
        }
    }
    // Golden-section refinement around `best_t`.
    let step = 1.0 / samples as f64;
    let mut lo = (best_t - step).max(0.0);
    let mut hi = (best_t + step).min(1.0);
    let phi = 0.5 * (3.0 - 5.0_f64.sqrt());
    for _ in 0..48 {
        let m1 = lo + phi * (hi - lo);
        let m2 = hi - phi * (hi - lo);
        if curve.point_at(m1).distance(target) < curve.point_at(m2).distance(target) {
            hi = m2;
        } else {
            lo = m1;
        }
    }
    let t = 0.5 * (lo + hi);
    u_min + t * (u_max - u_min)
}

/// Trim a 3D `NurbsCurve` between parameter and/or point bounds, honoring `sense`.
fn trim_nurbs_3d(
    item_ref: u64,
    curve: &cadio_model::NurbsCurve,
    trims: [Option<f64>; 2],
    points: [Option<Point3>; 2],
    sense: bool,
) -> Result<cadio_model::NurbsCurve, StepError> {
    let u_min = curve.knots.first().copied().unwrap_or(0.0);
    let u_max = curve.knots.last().copied().unwrap_or(1.0);
    let span = u_max - u_min;
    if !(span.is_finite() && span > 1e-12) {
        return Err(StepError::Unsupported(format!(
            "TRIMMED_CURVE #{item_ref}: basis NURBS has degenerate knot domain"
        )));
    }
    let u0 = match (trims[0], points[0]) {
        (Some(v), _) => v,
        (None, Some(pt)) => project_point_on_nurbs_3d(curve, pt),
        (None, None) => u_min,
    };
    let u1 = match (trims[1], points[1]) {
        (Some(v), _) => v,
        (None, Some(pt)) => project_point_on_nurbs_3d(curve, pt),
        (None, None) => u_max,
    };
    if !u0.is_finite() || !u1.is_finite() {
        return Err(StepError::Unsupported(format!(
            "TRIMMED_CURVE #{item_ref}: non-finite trim parameter"
        )));
    }
    let eps = span * 1e-6 + 1e-9;
    if u0 < u_min - eps || u0 > u_max + eps || u1 < u_min - eps || u1 > u_max + eps {
        return Err(StepError::Unsupported(format!(
            "TRIMMED_CURVE #{item_ref}: trim parameters ({u0}, {u1}) lie outside basis knot \
             domain [{u_min}, {u_max}]"
        )));
    }
    let (lo, hi) = if u0 <= u1 {
        (u0.clamp(u_min, u_max), u1.clamp(u_min, u_max))
    } else {
        (u1.clamp(u_min, u_max), u0.clamp(u_min, u_max))
    };
    if hi - lo <= 1e-12 * span.max(1.0) {
        return Err(StepError::Unsupported(format!(
            "TRIMMED_CURVE #{item_ref}: degenerate zero-length NURBS trim [{lo}, {hi}]"
        )));
    }
    let mut sub = curve.clone();
    if lo > u_min + 1e-12 * span {
        let (_, right) = cadio_kernel::nurbs_ops::split_curve(&sub, lo).map_err(|e| {
            StepError::Unsupported(format!("TRIMMED_CURVE #{item_ref} lower split failed: {e}"))
        })?;
        sub = right;
    }
    if hi < u_max - 1e-12 * span {
        let (left, _) = cadio_kernel::nurbs_ops::split_curve(&sub, hi).map_err(|e| {
            StepError::Unsupported(format!("TRIMMED_CURVE #{item_ref} upper split failed: {e}"))
        })?;
        sub = left;
    }
    if !sense {
        sub = nurbs_reverse(&sub);
    }
    Ok(sub)
}

/// Insert a single knot `u` into a 2D rational B-spline (Boehm's algorithm in homogeneous coords).
fn insert_knot_2d(curve: &cadio_model::NurbsCurve2, u: f64) -> Option<cadio_model::NurbsCurve2> {
    let p = curve.degree;
    let n = curve.control.len();
    let knots = &curve.knots;
    let mut k = p;
    for i in p..n {
        if knots[i] <= u && u < knots[i + 1] {
            k = i;
            break;
        }
    }
    if k < p || k >= n {
        return None;
    }
    let hw: Vec<[f64; 3]> = curve
        .control
        .iter()
        .zip(&curve.weights)
        .map(|(pt, &w)| [pt.x * w, pt.y * w, w])
        .collect();
    let mut new_hw = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let q = if i <= k - p {
            hw[i]
        } else if i > k {
            hw[i - 1]
        } else {
            let denom = knots[i + p] - knots[i];
            let alpha = if denom.abs() <= 1e-15 {
                0.0
            } else {
                (u - knots[i]) / denom
            };
            let a = hw[i - 1];
            let b = hw[i];
            [
                (1.0 - alpha) * a[0] + alpha * b[0],
                (1.0 - alpha) * a[1] + alpha * b[1],
                (1.0 - alpha) * a[2] + alpha * b[2],
            ]
        };
        new_hw.push(q);
    }
    let mut new_knots = Vec::with_capacity(knots.len() + 1);
    new_knots.extend_from_slice(&knots[..=k]);
    new_knots.push(u);
    new_knots.extend_from_slice(&knots[k + 1..]);
    let mut ctrl = Vec::with_capacity(new_hw.len());
    let mut weights = Vec::with_capacity(new_hw.len());
    for q in new_hw {
        if !(q[2].is_finite() && q[2] > 0.0) {
            return None;
        }
        ctrl.push(Point2::new(q[0] / q[2], q[1] / q[2]));
        weights.push(q[2]);
    }
    cadio_model::NurbsCurve2::new(p, ctrl, weights, new_knots).ok()
}

/// Split a 2D `NurbsCurve2` at interior parameter `u` into `(left, right)`.
fn split_nurbs_2d(
    curve: &cadio_model::NurbsCurve2,
    u: f64,
) -> Option<(cadio_model::NurbsCurve2, cadio_model::NurbsCurve2)> {
    let p = curve.degree;
    let mut work = curve.clone();
    let existing = work
        .knots
        .iter()
        .filter(|&&k| (k - u).abs() <= 1e-12)
        .count();
    let need = p.saturating_sub(existing);
    for _ in 0..need {
        work = insert_knot_2d(&work, u)?;
    }
    let first = work.knots.iter().position(|&k| (k - u).abs() <= 1e-12)?;
    let last = work.knots.iter().rposition(|&k| (k - u).abs() <= 1e-12)?;
    let split_ctrl = last - p;
    let mut left_knots = work.knots[..=last].to_vec();
    left_knots.push(u);
    let left_ctrl = work.control[..=split_ctrl].to_vec();
    let left_w = work.weights[..=split_ctrl].to_vec();

    let mut right_knots = vec![u];
    right_knots.extend_from_slice(&work.knots[first..]);
    let right_ctrl = work.control[split_ctrl..].to_vec();
    let right_w = work.weights[split_ctrl..].to_vec();

    let left = cadio_model::NurbsCurve2::new(p, left_ctrl, left_w, left_knots).ok()?;
    let right = cadio_model::NurbsCurve2::new(p, right_ctrl, right_w, right_knots).ok()?;
    Some((left, right))
}

/// Trim a 2D `NurbsCurve2` between parameter and/or 2D point bounds, honoring `sense`.
fn trim_nurbs_2d(
    curve: &cadio_model::NurbsCurve2,
    trims: [Option<f64>; 2],
    points: [Option<Point2>; 2],
    sense: bool,
) -> Option<cadio_model::NurbsCurve2> {
    let u_min = curve.knots.first().copied()?;
    let u_max = curve.knots.last().copied()?;
    let span = u_max - u_min;
    if !(span.is_finite() && span > 1e-12) {
        return None;
    }
    let project_2d = |target: Point2| {
        let samples = (curve.control.len() * 16).clamp(64, 256);
        let mut best_t = 0.0_f64;
        let mut best_d = f64::INFINITY;
        for i in 0..=samples {
            let t = i as f64 / samples as f64;
            let p = curve.point_at(t);
            let d = (p.x - target.x).hypot(p.y - target.y);
            if d < best_d {
                best_d = d;
                best_t = t;
            }
        }
        u_min + best_t * span
    };
    let u0 = trims[0]
        .or_else(|| points[0].map(project_2d))
        .unwrap_or(u_min);
    let u1 = trims[1]
        .or_else(|| points[1].map(project_2d))
        .unwrap_or(u_max);
    let eps = span * 1e-6 + 1e-9;
    if u0 < u_min - eps || u0 > u_max + eps || u1 < u_min - eps || u1 > u_max + eps {
        return None;
    }
    let (lo, hi) = if u0 <= u1 {
        (u0.clamp(u_min, u_max), u1.clamp(u_min, u_max))
    } else {
        (u1.clamp(u_min, u_max), u0.clamp(u_min, u_max))
    };
    if hi - lo <= 1e-12 * span.max(1.0) {
        return None;
    }
    let mut sub = curve.clone();
    if lo > u_min + 1e-12 * span {
        let (_, right) = split_nurbs_2d(&sub, lo)?;
        sub = right;
    }
    if hi < u_max - 1e-12 * span {
        let (left, _) = split_nurbs_2d(&sub, hi)?;
        sub = left;
    }
    if !sense && let PCurve::Nurbs2(rev) = reverse_pcurve(&PCurve::Nurbs2(sub.clone())) {
        sub = rev;
    }
    Some(sub)
}

/// Elevate a clamped rational 3D `NurbsCurve` by one degree exactly via Bezier decomposition.
fn elevate_nurbs_by_one(
    curve: &cadio_model::NurbsCurve,
) -> Result<cadio_model::NurbsCurve, String> {
    let p = curve.degree;
    let u_min = *curve.knots.first().ok_or("empty knot vector")?;
    let u_max = *curve.knots.last().ok_or("empty knot vector")?;
    // Collect distinct interior breakpoints so we split into exact single-span Bezier pieces.
    let mut breaks = Vec::new();
    for &k in &curve.knots {
        if k > u_min + 1e-12
            && k < u_max - 1e-12
            && breaks
                .last()
                .is_none_or(|&prev: &f64| (k - prev).abs() > 1e-12)
        {
            breaks.push(k);
        }
    }
    let mut spans = Vec::with_capacity(breaks.len() + 1);
    let mut rem = curve.clone();
    for br in breaks {
        let (left, right) = cadio_kernel::nurbs_ops::split_curve(&rem, br)
            .map_err(|e| format!("degree elevation split failed: {e}"))?;
        spans.push(left);
        rem = right;
    }
    spans.push(rem);

    let new_p = p + 1;
    let mut elevated_spans = Vec::with_capacity(spans.len());
    for span in &spans {
        if span.control.len() != p + 1 {
            return Err(format!(
                "expected Bezier span with {} control points, found {}",
                p + 1,
                span.control.len()
            ));
        }
        let hw: Vec<[f64; 4]> = span
            .control
            .iter()
            .zip(&span.weights)
            .map(|(pt, &w)| [pt.x * w, pt.y * w, pt.z * w, w])
            .collect();
        let mut ctrl = Vec::with_capacity(new_p + 1);
        let mut weights = Vec::with_capacity(new_p + 1);
        for i in 0..=new_p {
            let alpha = i as f64 / new_p as f64;
            let h = if i == 0 {
                hw[0]
            } else if i == new_p {
                hw[p]
            } else {
                let a = hw[i - 1];
                let b = hw[i];
                [
                    alpha * a[0] + (1.0 - alpha) * b[0],
                    alpha * a[1] + (1.0 - alpha) * b[1],
                    alpha * a[2] + (1.0 - alpha) * b[2],
                    alpha * a[3] + (1.0 - alpha) * b[3],
                ]
            };
            if !(h[3].is_finite() && h[3] > 0.0) {
                return Err("degree elevation produced non-positive weight".to_owned());
            }
            ctrl.push(Point3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3]));
            weights.push(h[3]);
        }
        let mut knots = vec![0.0; new_p + 1];
        knots.extend(std::iter::repeat_n(1.0, new_p + 1));
        elevated_spans.push(
            cadio_model::NurbsCurve::new(new_p, ctrl, weights, knots).map_err(|e| e.to_string())?,
        );
    }
    concat_same_degree_nurbs(&elevated_spans, new_p)
}

/// Concatenate arbitrary-degree clamped `NurbsCurve` segments by elevating all segments to the
/// highest degree before joining knots and control polygons.
pub(super) fn concat_nurbs_general(
    segments: &[cadio_model::NurbsCurve],
) -> Result<cadio_model::NurbsCurve, String> {
    if segments.is_empty() {
        return Err("empty composite curve".to_owned());
    }
    if segments.len() == 1 {
        return Ok(segments[0].clone());
    }
    let target_degree = segments.iter().map(|s| s.degree).max().unwrap_or(1);
    let mut elevated = Vec::with_capacity(segments.len());
    for seg in segments {
        let mut cur = seg.clone();
        while cur.degree < target_degree {
            cur = elevate_nurbs_by_one(&cur)?;
        }
        elevated.push(cur);
    }
    concat_same_degree_nurbs(&elevated, target_degree)
}

fn concat_same_degree_nurbs(
    segments: &[cadio_model::NurbsCurve],
    degree: usize,
) -> Result<cadio_model::NurbsCurve, String> {
    if segments.len() == 1 {
        return Ok(segments[0].clone());
    }
    let n_segs = segments.len();
    let mut control = Vec::new();
    let mut weights = Vec::new();
    let mut knots = Vec::new();
    for (idx, seg) in segments.iter().enumerate() {
        let start = idx as f64 / n_segs as f64;
        let end = (idx + 1) as f64 / n_segs as f64;
        let seg_knots = nurbs_normalize_domain(seg, start, end);
        if idx == 0 {
            control.extend_from_slice(&seg.control);
            weights.extend_from_slice(&seg.weights);
            knots.extend_from_slice(&seg_knots[..seg_knots.len() - 1]);
        } else {
            control.extend_from_slice(&seg.control[1..]);
            weights.extend_from_slice(&seg.weights[1..]);
            knots.extend_from_slice(&seg_knots[degree + 1..seg_knots.len() - 1]);
        }
    }
    knots.push(1.0);
    cadio_model::NurbsCurve::new(degree, control, weights, knots).map_err(|e| e.to_string())
}
