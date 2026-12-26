//! Edge-vertex bounding, parameter-domain mapping, and ISO 10303-42 §4.5.55 3D offset evaluation
//! helpers shared by `step::basis_curves`.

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
pub(super) fn offset_curve_def(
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
