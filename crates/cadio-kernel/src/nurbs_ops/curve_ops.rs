//! 2D and 3D NURBS curve operations: reversal, closest-point projection in native knot space,
//! trimming/splitting, and mixed-degree concatenation built on [`crate::nurbs_ops`].

use cadio_model::nurbs::NurbsCurve;
use cadio_model::{CurveDef, NurbsCurve2, Point2, Point3, Vector3};

use crate::error::KernelError;

use super::{elevate_curve_degree, fit_cubic_curve, insert_curve_knot, refused, split_curve};

/// Reverse the parameterization of a clamped 3D `NurbsCurve` without altering its geometry.
pub fn reverse_nurbs_curve(curve: &NurbsCurve) -> Result<NurbsCurve, KernelError> {
    let [u_min, u_max] = curve.domain();
    let mut control = curve.control.clone();
    control.reverse();
    let mut weights = curve.weights.clone();
    weights.reverse();
    let knots: Vec<f64> = curve
        .knots
        .iter()
        .rev()
        .map(|&k| u_min + u_max - k)
        .collect();
    NurbsCurve::new(curve.degree, control, weights, knots)
        .map_err(|_| refused("reversing a NURBS curve produced an invalid knot vector"))
}

/// Reverse the parameterization of a clamped 2D `NurbsCurve2` without altering its geometry.
pub fn reverse_nurbs_curve_2d(curve: &NurbsCurve2) -> Result<NurbsCurve2, KernelError> {
    let [u_min, u_max] = curve.domain();
    let mut control = curve.control.clone();
    control.reverse();
    let mut weights = curve.weights.clone();
    weights.reverse();
    let knots: Vec<f64> = curve
        .knots
        .iter()
        .rev()
        .map(|&k| u_min + u_max - k)
        .collect();
    NurbsCurve2::new(curve.degree, control, weights, knots)
        .map_err(|_| refused("reversing a 2D NURBS curve produced an invalid knot vector"))
}

/// Search every nonempty knot span `[a, b]` in `domain`, refining every local minimum inside each
/// span via golden-section search so short spans on nonuniform knot vectors are never skipped.
fn project_knot_spans(
    knots: &[f64],
    degree: usize,
    domain: [f64; 2],
    distance_at_u: impl Fn(f64) -> f64,
) -> f64 {
    let [u_min, u_max] = domain;
    let span = u_max - u_min;
    if !(span.is_finite() && span > 0.0) {
        return u_min;
    }
    let steps = (degree * 4).clamp(8, 32);
    let phi = 0.5 * (3.0 - 5.0_f64.sqrt());
    let mut best_u = u_min;
    let mut best_d = distance_at_u(u_min);
    let d_end = distance_at_u(u_max);
    if d_end < best_d {
        best_d = d_end;
        best_u = u_max;
    }

    let mut visited_span = false;
    let mut refine_span = |a: f64, b: f64| {
        let at = |i: usize| a + (b - a) * (i as f64 / steps as f64);
        let mut dists = [0.0_f64; 33];
        for i in 0..=steps {
            let u = at(i);
            let d = distance_at_u(u);
            dists[i] = d;
            if d < best_d {
                best_d = d;
                best_u = u;
            }
        }
        for i in 0..=steps {
            let le_left = i == 0 || dists[i] <= dists[i - 1];
            let le_right = i == steps || dists[i] <= dists[i + 1];
            if !(le_left && le_right) {
                continue;
            }
            let mut lo = at(i.saturating_sub(1));
            let mut hi = at((i + 1).min(steps));
            if hi <= lo {
                continue;
            }
            for _ in 0..64 {
                let m1 = lo + phi * (hi - lo);
                let m2 = hi - phi * (hi - lo);
                if distance_at_u(m1) < distance_at_u(m2) {
                    hi = m2;
                } else {
                    lo = m1;
                }
            }
            let u = 0.5 * (lo + hi);
            let d = distance_at_u(u);
            if d < best_d {
                best_d = d;
                best_u = u;
            }
        }
    };

    for pair in knots.windows(2) {
        let a = pair[0].max(u_min);
        let b = pair[1].min(u_max);
        if b > a && (b - a) > f64::EPSILON * span.max(1.0) {
            visited_span = true;
            refine_span(a, b);
        }
    }
    if !visited_span {
        refine_span(u_min, u_max);
    }
    best_u
}

/// Locate the native knot parameter `u` in `curve.domain()` closest to `target`.
pub fn project_point_on_nurbs_curve(curve: &NurbsCurve, target: Point3) -> f64 {
    project_knot_spans(&curve.knots, curve.degree, curve.domain(), |u| {
        curve.point_at(u).distance(target)
    })
}

/// Locate the native knot parameter `u` in `curve.domain()` closest to a 2D `target` point.
pub fn project_point_on_nurbs_curve_2d(curve: &NurbsCurve2, target: Point2) -> f64 {
    let [u_min, u_max] = curve.domain();
    let span = u_max - u_min;
    if !(span.is_finite() && span > 0.0) {
        return u_min;
    }
    project_knot_spans(&curve.knots, curve.degree, [u_min, u_max], |u| {
        let t = ((u - u_min) / span).clamp(0.0, 1.0);
        let p = curve.point_at(t);
        (p.x - target.x).hypot(p.y - target.y)
    })
}

/// Trim a clamped 3D `NurbsCurve` between native knot parameters and/or 3D points, honoring `sense`.
pub fn trim_nurbs_curve(
    curve: &NurbsCurve,
    trims: [Option<f64>; 2],
    points: [Option<Point3>; 2],
    sense: bool,
) -> Result<NurbsCurve, KernelError> {
    let [u_min, u_max] = curve.domain();
    let span = u_max - u_min;
    if !(span.is_finite() && span > 1e-12) {
        return Err(refused("a NURBS curve with a degenerate knot domain"));
    }
    let u0 = match (trims[0], points[0]) {
        (Some(v), _) => v,
        (None, Some(pt)) => project_point_on_nurbs_curve(curve, pt),
        (None, None) => u_min,
    };
    let u1 = match (trims[1], points[1]) {
        (Some(v), _) => v,
        (None, Some(pt)) => project_point_on_nurbs_curve(curve, pt),
        (None, None) => u_max,
    };
    if !u0.is_finite() || !u1.is_finite() {
        return Err(refused("non-finite NURBS trim parameters"));
    }
    let eps = span * 1e-6 + 1e-9;
    if u0 < u_min - eps || u0 > u_max + eps || u1 < u_min - eps || u1 > u_max + eps {
        return Err(refused(
            "NURBS trim parameters outside the basis curve's knot domain",
        ));
    }
    let (lo, hi) = if u0 <= u1 {
        (u0.clamp(u_min, u_max), u1.clamp(u_min, u_max))
    } else {
        (u1.clamp(u_min, u_max), u0.clamp(u_min, u_max))
    };
    if hi - lo <= 1e-12 * span.max(1.0) {
        return Err(refused("a degenerate zero-length NURBS trim interval"));
    }
    let mut sub = curve.clone();
    if lo > u_min + 1e-12 * span {
        let (_, right) = split_curve(&sub, lo)?;
        sub = right;
    }
    if hi < u_max - 1e-12 * span {
        let (left, _) = split_curve(&sub, hi)?;
        sub = left;
    }
    if !sense {
        sub = reverse_nurbs_curve(&sub)?;
    }
    Ok(sub)
}

fn lift_2d_to_3d(curve: &NurbsCurve2) -> Result<NurbsCurve, KernelError> {
    let control = curve
        .control
        .iter()
        .map(|p| Point3::new(p.x, p.y, 0.0))
        .collect();
    NurbsCurve::new(
        curve.degree,
        control,
        curve.weights.clone(),
        curve.knots.clone(),
    )
    .map_err(|_| refused("a 2D NURBS curve that fails validation"))
}

fn project_3d_to_2d(curve: NurbsCurve) -> Result<NurbsCurve2, KernelError> {
    let control = curve
        .control
        .into_iter()
        .map(|p| Point2::new(p.x, p.y))
        .collect();
    NurbsCurve2::new(curve.degree, control, curve.weights, curve.knots)
        .map_err(|_| refused("a 2D NURBS operation produced an invalid curve"))
}

/// Insert knot `u` into a 2D rational `NurbsCurve2` `times` times via Kernel's Boehm insertion.
pub fn insert_knot_curve_2d(
    curve: &NurbsCurve2,
    u: f64,
    times: usize,
) -> Result<NurbsCurve2, KernelError> {
    let lifted = lift_2d_to_3d(curve)?;
    let inserted = insert_curve_knot(&lifted, u, times)?;
    project_3d_to_2d(inserted)
}

/// Split a 2D rational `NurbsCurve2` at interior parameter `u` into `(left, right)`.
pub fn split_curve_2d(
    curve: &NurbsCurve2,
    u: f64,
) -> Result<(NurbsCurve2, NurbsCurve2), KernelError> {
    let lifted = lift_2d_to_3d(curve)?;
    let (left, right) = split_curve(&lifted, u)?;
    Ok((project_3d_to_2d(left)?, project_3d_to_2d(right)?))
}

/// Trim a clamped 2D `NurbsCurve2` between native knot parameters and/or 2D points, honoring `sense`.
pub fn trim_nurbs_curve_2d(
    curve: &NurbsCurve2,
    trims: [Option<f64>; 2],
    points: [Option<Point2>; 2],
    sense: bool,
) -> Result<NurbsCurve2, KernelError> {
    let [u_min, u_max] = curve.domain();
    let span = u_max - u_min;
    if !(span.is_finite() && span > 1e-12) {
        return Err(refused("a 2D NURBS curve with a degenerate knot domain"));
    }
    let u0 = trims[0]
        .or_else(|| points[0].map(|pt| project_point_on_nurbs_curve_2d(curve, pt)))
        .unwrap_or(u_min);
    let u1 = trims[1]
        .or_else(|| points[1].map(|pt| project_point_on_nurbs_curve_2d(curve, pt)))
        .unwrap_or(u_max);
    if !u0.is_finite() || !u1.is_finite() {
        return Err(refused("non-finite 2D NURBS trim parameters"));
    }
    let eps = span * 1e-6 + 1e-9;
    if u0 < u_min - eps || u0 > u_max + eps || u1 < u_min - eps || u1 > u_max + eps {
        return Err(refused(
            "2D NURBS trim parameters outside the basis curve's knot domain",
        ));
    }
    let (lo, hi) = if u0 <= u1 {
        (u0.clamp(u_min, u_max), u1.clamp(u_min, u_max))
    } else {
        (u1.clamp(u_min, u_max), u0.clamp(u_min, u_max))
    };
    if hi - lo <= 1e-12 * span.max(1.0) {
        return Err(refused("a degenerate zero-length 2D NURBS trim interval"));
    }
    let mut sub = curve.clone();
    if lo > u_min + 1e-12 * span {
        let (_, right) = split_curve_2d(&sub, lo)?;
        sub = right;
    }
    if hi < u_max - 1e-12 * span {
        let (left, _) = split_curve_2d(&sub, hi)?;
        sub = left;
    }
    if !sense {
        sub = reverse_nurbs_curve_2d(&sub)?;
    }
    Ok(sub)
}

/// Linearly remap a 3D `NurbsCurve`'s knot vector so its active domain becomes
/// `[new_start, new_end]` without altering its geometry (preserving exterior knots on unclamped
/// splines via a pure affine transformation).
pub fn reparameterize_nurbs_curve(
    curve: &NurbsCurve,
    new_start: f64,
    new_end: f64,
) -> Result<NurbsCurve, KernelError> {
    let [u0, u1] = curve.domain();
    let old_span = u1 - u0;
    let new_span = new_end - new_start;
    if !(old_span.is_finite()
        && old_span > 0.0
        && new_span.is_finite()
        && new_span > 1e-12
        && new_start.is_finite()
        && new_end.is_finite())
    {
        return Err(refused(
            "reparameterizing a NURBS curve with a degenerate domain",
        ));
    }
    let eps = f64::EPSILON * old_span.max(1.0) * 8.0;
    let knots: Vec<f64> = curve
        .knots
        .iter()
        .map(|&k| {
            if (k - u0).abs() <= eps {
                new_start
            } else if (k - u1).abs() <= eps {
                new_end
            } else {
                new_start + ((k - u0) / old_span) * new_span
            }
        })
        .collect();
    NurbsCurve::new(
        curve.degree,
        curve.control.clone(),
        curve.weights.clone(),
        knots,
    )
    .map_err(|_| refused("reparameterizing a NURBS curve produced an invalid knot vector"))
}

/// Clamp the start (`u0`) end of a potentially unclamped rational `NurbsCurve` using exact
/// homogeneous Boehm knot insertion so the active geometry on `[u0, u1]` is unchanged.
fn clamp_left_nurbs_curve(curve: &NurbsCurve) -> Result<NurbsCurve, KernelError> {
    let p = curve.degree;
    let [u0, u1] = curve.domain();
    let eps = 1e-12 * (u1 - u0).abs().max(1.0);
    if (0..=p).all(|i| (curve.knots[i] - u0).abs() <= eps) {
        return Ok(curve.clone());
    }
    let mut knots = curve.knots.clone();
    let mut ctrl: Vec<[f64; 4]> = curve
        .control
        .iter()
        .zip(&curve.weights)
        .map(|(pt, &w)| [pt.x * w, pt.y * w, pt.z * w, w])
        .collect();
    let count_u0 = |ks: &[f64]| ks.iter().filter(|&&k| (k - u0).abs() <= eps).count();
    let times = p.saturating_sub(count_u0(&knots));
    for _ in 0..times {
        let existing = count_u0(&knots);
        let mut span = p;
        while span + 1 < ctrl.len() && knots[span + 1] <= u0 + eps {
            span += 1;
        }
        let last = ctrl.len() - 1;
        let mut next_knots = knots.clone();
        next_knots.insert(span + 1, u0);
        let mut next = vec![[0.0; 4]; ctrl.len() + 1];
        for (i, slot) in next.iter_mut().enumerate().take(span - p + 1) {
            *slot = ctrl[i];
        }
        let tail = span.saturating_sub(existing) + 1;
        next[tail..=(last + 1)].copy_from_slice(&ctrl[(tail - 1)..=last]);
        for i in (span - p + 1)..tail {
            let denom = knots[i + p] - knots[i];
            let alpha = if denom > 0.0 {
                (u0 - knots[i]) / denom
            } else {
                0.0
            };
            for axis in 0..4 {
                next[i][axis] = alpha * ctrl[i][axis] + (1.0 - alpha) * ctrl[i - 1][axis];
            }
        }
        knots = next_knots;
        ctrl = next;
    }
    let first_u0 = knots
        .iter()
        .position(|&k| (k - u0).abs() <= eps)
        .ok_or_else(|| refused("unclamped NURBS curve missing domain start knot"))?;
    let drop = first_u0.saturating_sub(1);
    let kept = &ctrl[drop..];
    let mut clamped_knots = Vec::with_capacity(kept.len() + p + 1);
    clamped_knots.push(u0);
    clamped_knots.extend_from_slice(&knots[first_u0..]);
    let mut points = Vec::with_capacity(kept.len());
    let mut weights = Vec::with_capacity(kept.len());
    for h in kept {
        if !(h[3].is_finite() && h[3] > 0.0) {
            return Err(refused(
                "clamping a NURBS curve produced a non-positive weight",
            ));
        }
        points.push(Point3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3]));
        weights.push(h[3]);
    }
    NurbsCurve::new(p, points, weights, clamped_knots)
        .map_err(|_| refused("clamping a NURBS curve produced an invalid knot vector"))
}

/// Convert a potentially unclamped 3D `NurbsCurve` into an equivalent clamped `NurbsCurve` on the
/// same active domain `[u0, u1]` without altering its geometry.
pub fn clamp_nurbs_curve(curve: &NurbsCurve) -> Result<NurbsCurve, KernelError> {
    let left_clamped = clamp_left_nurbs_curve(curve)?;
    let reversed = reverse_nurbs_curve(&left_clamped)?;
    let both_clamped_rev = clamp_left_nurbs_curve(&reversed)?;
    reverse_nurbs_curve(&both_clamped_rev)
}

/// Concatenate arbitrary-degree `NurbsCurve` segments into one clamped `NurbsCurve` on `[0, 1]`,
/// clamping any unclamped ends, elevating lower-degree segments via [`elevate_curve_degree`], and
/// weighting each segment's knot share strictly in proportion to its own knot span.
pub fn concatenate_nurbs_curves(segments: &[NurbsCurve]) -> Result<NurbsCurve, KernelError> {
    if segments.is_empty() {
        return Err(refused("concatenating an empty list of NURBS curves"));
    }
    if segments.len() == 1 {
        let clamped = clamp_nurbs_curve(&segments[0])?;
        let [u0, u1] = clamped.domain();
        if u0.abs() <= 1e-12 && (u1 - 1.0).abs() <= 1e-12 {
            return Ok(clamped);
        }
        return reparameterize_nurbs_curve(&clamped, 0.0, 1.0);
    }
    let target_degree = segments.iter().map(|s| s.degree).max().unwrap_or(1);
    let mut elevated = Vec::with_capacity(segments.len());
    let mut spans = Vec::with_capacity(segments.len());
    let mut total_span = 0.0_f64;
    for seg in segments {
        let clamped = clamp_nurbs_curve(seg)?;
        let [u0, u1] = clamped.domain();
        let span = u1 - u0;
        if !(span.is_finite() && span > 0.0) {
            return Err(refused("a composite segment with a degenerate knot domain"));
        }
        let delta = target_degree.saturating_sub(clamped.degree);
        let cur = if delta == 0 {
            clamped
        } else {
            elevate_curve_degree(&clamped, delta)?
        };
        elevated.push(cur);
        spans.push(span);
        total_span += span;
    }

    let mut control = Vec::new();
    let mut weights = Vec::new();
    let mut knots = Vec::new();
    let mut cursor = 0.0_f64;
    for (idx, (seg, span)) in elevated.iter().zip(spans).enumerate() {
        let [u0, _] = seg.domain();
        let start = cursor / total_span;
        cursor += span;
        let end = if idx + 1 == elevated.len() {
            1.0
        } else {
            cursor / total_span
        };
        let seg_knots: Vec<f64> = seg
            .knots
            .iter()
            .map(|&k| (start + ((k - u0) / span) * (end - start)).clamp(start, end))
            .collect();
        if idx == 0 {
            control.extend_from_slice(&seg.control);
            weights.extend_from_slice(&seg.weights);
            knots.extend_from_slice(&seg_knots[..seg_knots.len() - 1]);
        } else {
            // Preserve rational homogeneity across the join by scaling the incoming segment's
            // weights so its start weight matches the outgoing segment's end weight.
            let w_prev = weights.last().copied().unwrap_or(1.0);
            let w_first = seg.weights.first().copied().unwrap_or(1.0);
            let w_scale = if w_first > 0.0 && w_prev > 0.0 {
                w_prev / w_first
            } else {
                1.0
            };
            control.extend_from_slice(&seg.control[1..]);
            weights.extend(seg.weights[1..].iter().map(|&w| w * w_scale));
            knots.extend_from_slice(&seg_knots[target_degree + 1..seg_knots.len() - 1]);
        }
    }
    knots.push(1.0);
    NurbsCurve::new(target_degree, control, weights, knots)
        .map_err(|_| refused("concatenating NURBS segments produced an invalid spline"))
}

/// Finite-difference unit tangent on any [`CurveDef`] over normalized `t in [0, 1]`.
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

/// Offset a 3D [`CurveDef`] along `(ref_direction × tangent(u)).normalized() * distance`,
/// matching ISO 10303-42 §4.5.55 `OFFSET_CURVE_3D`.
///
/// Analytic `Line` and coplanar `Circle` curves return exact analytic [`CurveDef`]s; general
/// curves are fitted with a tolerance-bounded cubic B-spline via [`fit_cubic_curve`].
pub fn offset_curve_3d(
    basis: &CurveDef,
    distance: f64,
    ref_direction: Vector3,
) -> Result<CurveDef, KernelError> {
    if !distance.is_finite() {
        return Err(refused("non-finite 3D curve offset distance"));
    }
    let Some(ref_dir) = ref_direction.normalized() else {
        return Err(refused("degenerate 3D curve offset reference direction"));
    };
    if distance.abs() <= 1e-12 {
        return Ok(basis.clone());
    }
    match basis {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let offset_dir = ref_dir.cross(*direction).normalized().ok_or_else(|| {
                refused("3D offset line direction parallel to reference direction")
            })?;
            Ok(CurveDef::Line {
                origin: *origin + offset_dir * distance,
                direction: *direction,
                length: *length,
            })
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } if ref_dir.cross(*normal).length() < 1e-6 => {
            let p0 = basis.point_at(0.0);
            let radial = (p0 - *centre)
                .normalized()
                .ok_or_else(|| refused("degenerate basis circle for 3D offset"))?;
            let sign_span = if *span >= 0.0 { 1.0 } else { -1.0 };
            let tangent = normal.cross(radial) * sign_span;
            let off_dir = ref_dir.cross(tangent).normalized().ok_or_else(|| {
                refused("3D offset circle tangent parallel to reference direction")
            })?;
            let new_radius = *radius + off_dir.dot(radial) * distance;
            if !(new_radius.is_finite() && new_radius > 1e-9) {
                return Err(refused("3D offset collapses circle radius to non-positive"));
            }
            Ok(CurveDef::Circle {
                centre: *centre,
                normal: *normal,
                radius: new_radius,
                start: *start,
                span: *span,
            })
        }
        other => {
            let eval_offset = |t: f64| -> Option<Point3> {
                let pt = other.point_at(t);
                let tan = curve_tangent(other, t)?;
                let off = ref_dir.cross(tan).normalized()?;
                let res = pt + off * distance;
                (res.x.is_finite() && res.y.is_finite() && res.z.is_finite()).then_some(res)
            };
            for i in 0..=16 {
                let t = i as f64 / 16.0;
                if eval_offset(t).is_none() {
                    return Err(refused(
                        "3D offset curve tangent is degenerate or parallel to reference direction",
                    ));
                }
            }
            let p0 = eval_offset(0.0)
                .ok_or_else(|| refused("degenerate start point on 3D offset curve"))?;
            let p1 = eval_offset(1.0)
                .ok_or_else(|| refused("degenerate end point on 3D offset curve"))?;
            let chord = p0.distance(p1).max(1.0);
            let tol = (chord * 1e-5).clamp(1e-6, 1e-3);
            let fitted = fit_cubic_curve(|t| eval_offset(t).unwrap_or(p0), tol, 64)?;
            Ok(CurveDef::Nurbs(fitted))
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "unit tests fail fast")]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use cadio_model::nurbs::NurbsCurve;
    use cadio_model::{CurveDef, Point3, Vector3};

    use super::offset_curve_3d;

    #[test]
    fn offset_curve_3d_line_and_coplanar_circle_follow_cross_product_sign() {
        let line = CurveDef::Line {
            origin: Point3::new(0.0, 0.0, 0.0),
            direction: Vector3::new(1.0, 0.0, 0.0),
            length: 10.0,
        };
        // +Z x +X = +Y -> offset +3 along +Y.
        let shifted =
            offset_curve_3d(&line, 3.0, Vector3::new(0.0, 0.0, 1.0)).expect("line offset");
        assert!(shifted.point_at(0.0).distance(Point3::new(0.0, 3.0, 0.0)) < 1e-12);
        assert!(shifted.point_at(1.0).distance(Point3::new(10.0, 3.0, 0.0)) < 1e-12);

        // CCW circle in XY with normal +Z: at (R, 0, 0) tangent is +Y; +Z x +Y = -X (inward).
        let circle = CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: 10.0,
            start: 0.0,
            span: FRAC_PI_2,
        };
        let inward = offset_curve_3d(&circle, 2.0, Vector3::new(0.0, 0.0, 1.0)).expect("inward");
        assert!(matches!(inward, CurveDef::Circle { radius, .. } if (radius - 8.0).abs() < 1e-12));
        let outward = offset_curve_3d(&circle, -2.0, Vector3::new(0.0, 0.0, 1.0)).expect("outward");
        assert!(
            matches!(outward, CurveDef::Circle { radius, .. } if (radius - 12.0).abs() < 1e-12)
        );
    }

    #[test]
    fn offset_curve_3d_fits_spline_and_refuses_degenerate_inputs() {
        let spline = NurbsCurve::new(
            2,
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(5.0, 5.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
            ],
            vec![1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .expect("quadratic spline");
        let basis = CurveDef::Nurbs(spline);
        let offset =
            offset_curve_3d(&basis, 1.5, Vector3::new(0.0, 0.0, 1.0)).expect("spline offset");
        // At t = 0.5, curve point is (5, 2.5, 0) with horizontal tangent +X, so +Z x +X = +Y.
        assert!(
            offset.point_at(0.5).distance(Point3::new(5.0, 4.0, 0.0)) < 1e-3,
            "mid={:?}",
            offset.point_at(0.5)
        );

        let parallel_line = CurveDef::Line {
            origin: Point3::new(0.0, 0.0, 0.0),
            direction: Vector3::new(0.0, 0.0, 1.0),
            length: 5.0,
        };
        assert!(offset_curve_3d(&parallel_line, 1.0, Vector3::new(0.0, 0.0, 1.0)).is_err());
        assert!(offset_curve_3d(&basis, f64::NAN, Vector3::new(0.0, 0.0, 1.0)).is_err());
        assert!(offset_curve_3d(&basis, 1.0, Vector3::ZERO).is_err());
    }

    #[test]
    fn project_and_trim_search_every_nonuniform_knot_span_3d_and_2d() {
        use cadio_model::{NurbsCurve2, Point2};

        use super::{
            project_point_on_nurbs_curve, project_point_on_nurbs_curve_2d, trim_nurbs_curve,
            trim_nurbs_curve_2d,
        };

        let knots = vec![0.0, 0.0, 0.5001, 0.5002, 0.5003, 1.0, 1.0];
        let weights = vec![1.0; 5];

        let curve3 = NurbsCurve::new(
            1,
            vec![
                Point3::new(0.0, 99.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(0.0, 100.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(20.0, 0.0, 0.0),
            ],
            weights.clone(),
            knots.clone(),
        )
        .expect("nonuniform 3D polyline spline");
        let target3 = Point3::new(0.0, 100.0, 0.0);
        let u3 = project_point_on_nurbs_curve(&curve3, target3);
        assert!((u3 - 0.5002).abs() < 1e-10, "3D u={u3}");
        assert!(curve3.point_at(u3).distance(target3) < 1e-9);
        let trimmed3 = trim_nurbs_curve(
            &curve3,
            [None, None],
            [Some(target3), Some(Point3::new(20.0, 0.0, 0.0))],
            true,
        )
        .expect("trim 3D spline from tiny span vertex");
        let [t3_lo, t3_hi] = trimmed3.domain();
        assert!(trimmed3.point_at(t3_lo).distance(target3) < 1e-9);
        assert!(
            trimmed3
                .point_at(t3_hi)
                .distance(Point3::new(20.0, 0.0, 0.0))
                < 1e-9
        );

        let curve2 = NurbsCurve2::new(
            1,
            vec![
                Point2::new(0.0, 99.0),
                Point2::new(10.0, 0.0),
                Point2::new(0.0, 100.0),
                Point2::new(10.0, 0.0),
                Point2::new(20.0, 0.0),
            ],
            weights,
            knots,
        )
        .expect("nonuniform 2D polyline spline");
        let target2 = Point2::new(0.0, 100.0);
        let u2 = project_point_on_nurbs_curve_2d(&curve2, target2);
        assert!((u2 - 0.5002).abs() < 1e-10, "2D u={u2}");
        let trimmed2 = trim_nurbs_curve_2d(
            &curve2,
            [None, None],
            [Some(target2), Some(Point2::new(20.0, 0.0))],
            true,
        )
        .expect("trim 2D spline from tiny span vertex");
        let p2_start = trimmed2.point_at(0.0);
        let p2_end = trimmed2.point_at(1.0);
        assert!((p2_start.x - 0.0).hypot(p2_start.y - 100.0) < 1e-9);
        assert!((p2_end.x - 20.0).hypot(p2_end.y - 0.0) < 1e-9);
    }

    #[test]
    fn unclamped_nurbs_reparameterize_clamp_and_concatenate_preserve_exact_geometry() {
        use super::{clamp_nurbs_curve, concatenate_nurbs_curves, reparameterize_nurbs_curve};

        // Unclamped uniform quadratic B-spline on active domain [0, 2] with exterior knots -2,-1,3,4.
        let quad = NurbsCurve::new(
            2,
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(2.0, 4.0, 0.0),
                Point3::new(6.0, 4.0, 0.0),
                Point3::new(8.0, 0.0, 0.0),
            ],
            vec![1.0, 1.5, 0.8, 1.0],
            vec![-2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0],
        )
        .expect("unclamped rational quadratic");
        assert_eq!(quad.domain(), [0.0, 2.0]);

        let rep = reparameterize_nurbs_curve(&quad, 0.0, 1.0).expect("reparameterize unclamped");
        assert_eq!(rep.domain(), [0.0, 1.0]);
        for i in 0..=20 {
            let t = i as f64 / 20.0;
            let p_orig = quad.point_at(2.0 * t);
            let p_rep = rep.point_at(t);
            assert!(
                p_orig.distance(p_rep) < 1e-11,
                "reparameterized unclamped quadratic diverged at t={t}: {p_orig:?} vs {p_rep:?}"
            );
        }

        let clamped = clamp_nurbs_curve(&quad).expect("clamp unclamped quadratic");
        assert_eq!(clamped.domain(), [0.0, 2.0]);
        assert!((clamped.knots[0] - 0.0).abs() < 1e-12);
        assert!((*clamped.knots.last().expect("last knot") - 2.0).abs() < 1e-12);
        for i in 0..=20 {
            let u = 2.0 * (i as f64 / 20.0);
            assert!(
                quad.point_at(u).distance(clamped.point_at(u)) < 1e-11,
                "clamped quadratic diverged at u={u}"
            );
        }

        // Unclamped rational cubic on [0, 1] with knots [-3,-2,-1,0,1,2,3,4].
        let cubic = NurbsCurve::new(
            3,
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(3.0, 5.0, 1.0),
                Point3::new(7.0, 5.0, 2.0),
                Point3::new(10.0, 0.0, 0.0),
            ],
            vec![1.0, 1.4, 0.9, 1.2],
            vec![-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0],
        )
        .expect("unclamped rational cubic");
        let cubic_clamped = clamp_nurbs_curve(&cubic).expect("clamp unclamped cubic");
        for i in 0..=20 {
            let u = i as f64 / 20.0;
            assert!(
                cubic.point_at(u).distance(cubic_clamped.point_at(u)) < 1e-11,
                "clamped cubic diverged at u={u}"
            );
        }

        // Multi-segment concatenation with an unclamped quadratic + linear continuation.
        let join_pt = quad.point_at(2.0);
        let tail_line = NurbsCurve::new(
            1,
            vec![join_pt, Point3::new(join_pt.x + 5.0, join_pt.y, 0.0)],
            vec![1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("tail line");
        let combined =
            concatenate_nurbs_curves(&[quad.clone(), tail_line]).expect("concat unclamped + line");
        // Spans are 2.0 and 1.0 -> combined [0, 2/3] is quad, [2/3, 1] is line.
        for i in 0..=10 {
            let frac = i as f64 / 10.0;
            let u_comb = frac * (2.0 / 3.0);
            assert!(
                quad.point_at(2.0 * frac)
                    .distance(combined.point_at(u_comb))
                    < 1e-10,
                "combined unclamped segment diverged at frac={frac}"
            );
        }
        assert!(
            combined
                .point_at(1.0)
                .distance(Point3::new(join_pt.x + 5.0, join_pt.y, 0.0))
                < 1e-10
        );
    }
}
