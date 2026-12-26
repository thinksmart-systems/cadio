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
