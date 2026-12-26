//! 2D and 3D NURBS curve operations: reversal, closest-point projection in native knot space,
//! trimming/splitting, and mixed-degree concatenation built on [`crate::nurbs_ops`].

use cadio_model::nurbs::NurbsCurve;
use cadio_model::{NurbsCurve2, Point2, Point3};

use crate::error::KernelError;

use super::{elevate_curve_degree, insert_curve_knot, refused, split_curve};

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

/// Locate the native knot parameter `u` in `curve.domain()` closest to `target`.
pub fn project_point_on_nurbs_curve(curve: &NurbsCurve, target: Point3) -> f64 {
    let [u_min, u_max] = curve.domain();
    let span = u_max - u_min;
    if !(span.is_finite() && span > 0.0) {
        return u_min;
    }
    let samples = (curve.control.len() * 16).clamp(64, 512);
    let mut best_u = u_min;
    let mut best_d = f64::INFINITY;
    for i in 0..=samples {
        let u = u_min + (i as f64 / samples as f64) * span;
        let d = curve.point_at(u).distance(target);
        if d < best_d {
            best_d = d;
            best_u = u;
        }
    }
    let step = span / samples as f64;
    let mut lo = (best_u - step).max(u_min);
    let mut hi = (best_u + step).min(u_max);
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
    0.5 * (lo + hi)
}

/// Locate the native knot parameter `u` in `curve.domain()` closest to a 2D `target` point.
pub fn project_point_on_nurbs_curve_2d(curve: &NurbsCurve2, target: Point2) -> f64 {
    let [u_min, u_max] = curve.domain();
    let span = u_max - u_min;
    if !(span.is_finite() && span > 0.0) {
        return u_min;
    }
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
    let step = 1.0 / samples as f64;
    let mut lo = (best_t - step).max(0.0);
    let mut hi = (best_t + step).min(1.0);
    let phi = 0.5 * (3.0 - 5.0_f64.sqrt());
    for _ in 0..48 {
        let m1 = lo + phi * (hi - lo);
        let m2 = hi - phi * (hi - lo);
        let p1 = curve.point_at(m1);
        let p2 = curve.point_at(m2);
        if (p1.x - target.x).hypot(p1.y - target.y) < (p2.x - target.x).hypot(p2.y - target.y) {
            hi = m2;
        } else {
            lo = m1;
        }
    }
    u_min + 0.5 * (lo + hi) * span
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

/// Linearly remap a clamped 3D `NurbsCurve`'s knot vector onto `[new_start, new_end]` without
/// altering its geometry.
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
    let knots: Vec<f64> = curve
        .knots
        .iter()
        .map(|&k| (new_start + ((k - u0) / old_span) * new_span).clamp(new_start, new_end))
        .collect();
    NurbsCurve::new(
        curve.degree,
        curve.control.clone(),
        curve.weights.clone(),
        knots,
    )
    .map_err(|_| refused("reparameterizing a NURBS curve produced an invalid knot vector"))
}

/// Concatenate arbitrary-degree clamped `NurbsCurve` segments into one clamped `NurbsCurve` on
/// `[0, 1]`, elevating lower-degree segments via [`elevate_curve_degree`] and weighting each
/// segment's knot share strictly in proportion to its own knot span.
pub fn concatenate_nurbs_curves(segments: &[NurbsCurve]) -> Result<NurbsCurve, KernelError> {
    if segments.is_empty() {
        return Err(refused("concatenating an empty list of NURBS curves"));
    }
    if segments.len() == 1 {
        let [u0, u1] = segments[0].domain();
        if u0.abs() <= 1e-12 && (u1 - 1.0).abs() <= 1e-12 {
            return Ok(segments[0].clone());
        }
        return reparameterize_nurbs_curve(&segments[0], 0.0, 1.0);
    }
    let target_degree = segments.iter().map(|s| s.degree).max().unwrap_or(1);
    let mut elevated = Vec::with_capacity(segments.len());
    let mut spans = Vec::with_capacity(segments.len());
    let mut total_span = 0.0_f64;
    for seg in segments {
        let [u0, u1] = seg.domain();
        let span = u1 - u0;
        if !(span.is_finite() && span > 0.0) {
            return Err(refused("a composite segment with a degenerate knot domain"));
        }
        let delta = target_degree.saturating_sub(seg.degree);
        let cur = if delta == 0 {
            seg.clone()
        } else {
            elevate_curve_degree(seg, delta)?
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
