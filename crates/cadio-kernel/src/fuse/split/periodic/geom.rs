//! Geometric predicates on a singly periodic cylindrical parameter chart `(u mod 2π, v)`.
//!
//! All distance checks use the true cylindrical surface metric `ds² = (R Δu)² + Δv²` so
//! angular and axial clearances are compared in consistent linear units regardless of radius.

use std::f64::consts::{PI, TAU};

use cadio_model::{CurveDef, Point2, Point3, Sense, SurfaceDef, Vector3};

use crate::pcurve;
use crate::spatial::orient2d;
use crate::surface_eval::SurfaceEval;

/// Sampled unwrapped polyline of a closed loop (either winding-`±2π` or zero-winding) on a cylinder.
#[derive(Debug, Clone)]
pub(super) struct RingUv {
    pub(super) points: Vec<Point2>,
    pub(super) winding: f64,
    pub(super) v_min: f64,
    pub(super) v_max: f64,
    pub(super) u_min: f64,
    pub(super) u_max: f64,
    pub(super) signed_area: f64,
}

impl RingUv {
    /// Build an unwrapped `(u, v)` polyline from a directed chain of `(curve, forward)` pieces.
    pub(super) fn from_chain(
        surface: &SurfaceDef,
        origin: Point3,
        axis: Vector3,
        radius: f64,
        pieces: &[(&CurveDef, bool)],
        ang_tol: f64,
    ) -> Option<Self> {
        if pieces.is_empty() || !(radius.is_finite() && radius > 0.0) {
            return None;
        }
        let mut points: Vec<Point2> = Vec::new();
        let mut prev_u: Option<f64> = None;

        for (piece_idx, &(curve, forward)) in pieces.iter().enumerate() {
            let ts = sample_parameters(curve, radius);
            let iter: Box<dyn Iterator<Item = f64>> = if forward {
                Box::new(ts.into_iter())
            } else {
                Box::new(ts.into_iter().rev())
            };
            for (step_idx, t) in iter.enumerate() {
                // Skip duplicate junction point between consecutive coedges in a chain.
                if piece_idx > 0 && step_idx == 0 {
                    continue;
                }
                let pt = curve.point_at(t);
                let (mut u, v) =
                    pcurve::parameters(surface, pt).map(|(u, _)| (u, (pt - origin).dot(axis)))?;
                if !u.is_finite() || !v.is_finite() {
                    return None;
                }
                if let Some(prev) = prev_u {
                    u = unwrap_near(u, prev);
                }
                prev_u = Some(u);
                points.push(Point2::new(u, v));
            }
        }
        if points.len() < 3 {
            return None;
        }

        let first = points[0];
        let last = *points.last()?;
        let raw_winding = last.x - first.x;
        let winding = if (raw_winding.abs() - TAU).abs() <= ang_tol * 10.0 {
            let exact = raw_winding.signum() * TAU;
            if let Some(end) = points.last_mut() {
                end.x = first.x + exact;
                end.y = first.y;
            }
            exact
        } else if raw_winding.abs() <= ang_tol * 10.0 {
            if let Some(end) = points.last_mut() {
                *end = first;
            }
            0.0
        } else {
            raw_winding
        };

        let (mut u_min, mut u_max) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut v_min, mut v_max) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in &points {
            u_min = u_min.min(p.x);
            u_max = u_max.max(p.x);
            v_min = v_min.min(p.y);
            v_max = v_max.max(p.y);
        }

        // Signed area in unwrapped `(u, v)` about `first` (meaningful for zero-winding loops).
        let mut area = 0.0;
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            area += (a.x - first.x) * (b.y - first.y) - (b.x - first.x) * (a.y - first.y);
        }

        Some(Self {
            points,
            winding,
            v_min,
            v_max,
            u_min,
            u_max,
            signed_area: 0.5 * area,
        })
    }

    pub(super) fn u_span(&self) -> f64 {
        self.u_max - self.u_min
    }

    pub(super) fn u_mid(&self) -> f64 {
        0.5 * (self.u_min + self.u_max)
    }

    pub(super) fn v_avg(&self) -> f64 {
        let count = self.points.len().saturating_sub(1).max(1);
        self.points.iter().take(count).map(|p| p.y).sum::<f64>() / count as f64
    }
}

/// Shift `u` by an integer multiple of `2π` to stand nearest `near`.
#[inline]
fn unwrap_near(u: f64, near: f64) -> f64 {
    u + ((near - u) / TAU).round() * TAU
}

/// Dense normalized parameters in `[0, 1]` ensuring no angular step can exceed `π/2`.
fn sample_parameters(curve: &CurveDef, radius: f64) -> Vec<f64> {
    let mut ts = match curve {
        CurveDef::Line { .. } => vec![0.0, 0.25, 0.5, 0.75, 1.0],
        CurveDef::Circle { span, .. } | CurveDef::Ellipse { span, .. } => {
            let steps = ((span.abs() / TAU * 64.0).ceil() as usize).clamp(16, 128);
            (0..=steps).map(|k| k as f64 / steps as f64).collect()
        }
        CurveDef::Nurbs(spline) => {
            let [low, high] = spline.domain();
            let width = (high - low).max(f64::MIN_POSITIVE);
            let mut spans = vec![0.0];
            for &knot in &spline.knots {
                let norm = ((knot - low) / width).clamp(0.0, 1.0);
                if spans.last().is_none_or(|&prev| norm - prev > 1e-12) {
                    spans.push(norm);
                }
            }
            if spans.last().is_none_or(|&prev| 1.0 - prev > 1e-12) {
                spans.push(1.0);
            }
            let per_span = (64 / spans.len().saturating_sub(1).max(1)).clamp(2, 8);
            let mut out = Vec::with_capacity(spans.len() * per_span + 1);
            out.push(0.0);
            for pair in spans.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                for k in 1..=per_span {
                    out.push(a + (b - a) * (k as f64 / per_span as f64));
                }
            }
            out
        }
        CurveDef::CylinderSeam { .. } => (0..=64).map(|k| k as f64 / 64.0).collect(),
    };

    // Subdivide any span whose 3D chord exceeds half the cylinder radius so unwrapping is exact.
    let max_chord = (radius * 0.5).max(1e-6);
    for _ in 0..4 {
        let mut refined = Vec::with_capacity(ts.len() * 2);
        let mut split_any = false;
        refined.push(ts[0]);
        for pair in ts.windows(2) {
            let (t0, t1) = (pair[0], pair[1]);
            let p0 = curve.point_at(t0);
            let p1 = curve.point_at(t1);
            if p0.distance(p1) > max_chord && refined.len() < 512 {
                refined.push(0.5 * (t0 + t1));
                split_any = true;
            }
            refined.push(t1);
        }
        ts = refined;
        if !split_any {
            break;
        }
    }
    ts
}

/// Exact distance between two 2D segments in cylinder-scaled coordinates `(R * u, v)`.
fn scaled_segment_distance(a0: Point2, a1: Point2, b0: Point2, b1: Point2, radius: f64) -> f64 {
    let scale = |p: Point2| Point2::new(p.x * radius, p.y);
    let (p0, p1) = (scale(a0), scale(a1));
    let (q0, q1) = (scale(b0), scale(b1));

    let o1 = orient2d(p0, p1, q0);
    let o2 = orient2d(p0, p1, q1);
    let o3 = orient2d(q0, q1, p0);
    let o4 = orient2d(q0, q1, p1);
    if o1 * o2 < 0.0 && o3 * o4 < 0.0 {
        return 0.0;
    }

    let pt_seg = |pt: Point2, s0: Point2, s1: Point2| -> f64 {
        let dx = s1.x - s0.x;
        let dy = s1.y - s0.y;
        let len_sq = dx * dx + dy * dy;
        let t = if len_sq <= f64::MIN_POSITIVE {
            0.0
        } else {
            (((pt.x - s0.x) * dx + (pt.y - s0.y) * dy) / len_sq).clamp(0.0, 1.0)
        };
        let proj = Point2::new(s0.x + dx * t, s0.y + dy * t);
        pt.distance(proj)
    };

    pt_seg(p0, q0, q1)
        .min(pt_seg(p1, q0, q1))
        .min(pt_seg(q0, p0, p1))
        .min(pt_seg(q1, p0, p1))
}

/// Whether two closed cylinder loops are strictly disjoint with clearance `> margin` everywhere
/// in the cylindrical surface metric `(R * du, dv)`.
pub(super) fn rings_strictly_disjoint(a: &RingUv, b: &RingUv, margin: f64, radius: f64) -> bool {
    if a.v_max + margin < b.v_min || b.v_max + margin < a.v_min {
        return true;
    }
    for sa in a.points.windows(2) {
        let (p0, p1) = (sa[0], sa[1]);
        let a_lo = p0.y.min(p1.y);
        let a_hi = p0.y.max(p1.y);
        let a_mid_u = 0.5 * (p0.x + p1.x);
        for sb in b.points.windows(2) {
            let (q0, q1) = (sb[0], sb[1]);
            if a_hi + margin < q0.y.min(q1.y) || q0.y.max(q1.y) + margin < a_lo {
                continue;
            }
            let b_mid_u = 0.5 * (q0.x + q1.x);
            let shift = ((a_mid_u - b_mid_u) / TAU).round() * TAU;
            let sq0 = Point2::new(q0.x + shift, q0.y);
            let sq1 = Point2::new(q1.x + shift, q1.y);
            if scaled_segment_distance(p0, p1, sq0, sq1, radius) <= margin {
                return false;
            }
            // If either segment spans a wide angular step, check adjacent periods too.
            if (p1.x - p0.x).abs() + (q1.x - q0.x).abs() > PI {
                for extra in [-TAU, TAU] {
                    let eq0 = Point2::new(sq0.x + extra, sq0.y);
                    let eq1 = Point2::new(sq1.x + extra, sq1.y);
                    if scaled_segment_distance(p0, p1, eq0, eq1, radius) <= margin {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// All axial heights `v` where `ring` crosses the meridian `u (mod 2π)`.
fn meridian_crossings(ring: &RingUv, u: f64) -> Vec<f64> {
    let mut hits = Vec::new();
    for seg in ring.points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let x = unwrap_near(u, 0.5 * (a.x + b.x));
        if (a.x > x) != (b.x > x) {
            let t = (x - a.x) / (b.x - a.x);
            hits.push(a.y + (b.y - a.y) * t);
        }
    }
    hits
}

/// Count how many times the vertical upward ray `(u, v) -> (u, +∞)` crosses `ring`.
fn vertical_ray_crossings_above(ring: &RingUv, pt: Point2) -> usize {
    meridian_crossings(ring, pt.x)
        .into_iter()
        .filter(|&v_hit| v_hit > pt.y)
        .count()
}

/// Whether a winding-`±2π` rim `low` lies strictly below another winding-`±2π` rim `high`
/// across the entire cylinder circumference (per-generator ordering, not just scalar bbox).
pub(super) fn winding_rim_strictly_below(
    low: &RingUv,
    high: &RingUv,
    margin: f64,
    radius: f64,
) -> bool {
    if low.v_max + margin < high.v_min {
        return true;
    }
    if high.v_max + margin < low.v_min {
        return false;
    }
    if !rings_strictly_disjoint(low, high, margin, radius) {
        return false;
    }
    // Disjoint winding-1 loops on `S¹ × ℝ` are globally ordered; verify at 8 spread samples.
    let count = low.points.len().saturating_sub(1);
    if count == 0 {
        return false;
    }
    let probes = 8.min(count);
    for k in 0..probes {
        let idx = (k * count) / probes;
        let pt = low.points[idx];
        // Offset longitude slightly by an irrational sliver so we never sit on a sample vertex.
        let test = Point2::new(pt.x + 1e-11, pt.y);
        if vertical_ray_crossings_above(high, test).is_multiple_of(2) {
            return false;
        }
    }
    true
}

/// Whether a zero-winding loop `hole` lies strictly inside the band `[low, high]`.
pub(super) fn hole_strictly_in_band(
    hole: &RingUv,
    low: &RingUv,
    high: &RingUv,
    margin: f64,
    radius: f64,
) -> bool {
    if hole.v_min > low.v_max + margin && hole.v_max < high.v_min - margin {
        return true;
    }
    if hole.v_max + margin < low.v_min || hole.v_min > high.v_max + margin {
        return false;
    }
    if !rings_strictly_disjoint(hole, low, margin, radius)
        || !rings_strictly_disjoint(hole, high, margin, radius)
    {
        return false;
    }
    let pt = Point2::new(hole.points[0].x + 1e-11, hole.points[0].y);
    vertical_ray_crossings_above(low, pt).is_multiple_of(2)
        && !vertical_ray_crossings_above(high, pt).is_multiple_of(2)
}

/// Whether `pt` lies inside a zero-winding loop `ring` (in periodic cylinder coordinates).
pub(super) fn point_in_zero_winding_ring(pt: Point2, ring: &RingUv) -> bool {
    if pt.y < ring.v_min || pt.y > ring.v_max {
        return false;
    }
    let shifted_u = unwrap_near(pt.x, ring.u_mid());
    if shifted_u < ring.u_min || shifted_u > ring.u_max {
        return false;
    }
    let test = Point2::new(shifted_u + 1e-11, pt.y);
    !vertical_ray_crossings_above(ring, test).is_multiple_of(2)
}

/// Whether two zero-winding loops in the same band are mutually disjoint and non-nested.
pub(super) fn holes_mutually_disjoint(a: &RingUv, b: &RingUv, margin: f64, radius: f64) -> bool {
    if !rings_strictly_disjoint(a, b, margin, radius) {
        return false;
    }
    !point_in_zero_winding_ring(a.points[0], b) && !point_in_zero_winding_ring(b.points[0], a)
}

/// Minimum cylinder-surface distance from `pt` to any segment of `ring`.
fn distance_to_ring(pt: Point2, ring: &RingUv, radius: f64) -> f64 {
    let mut best = f64::INFINITY;
    for seg in ring.points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let x = unwrap_near(pt.x, 0.5 * (a.x + b.x));
        let q = Point2::new(x, pt.y);
        let d = scaled_segment_distance(q, q, a, b, radius);
        if d < best {
            best = d;
        }
    }
    best
}

/// Choose a 3D interior probe strictly inside band `[low, high]` and outside all `holes`,
/// maximizing clearance from both bounding rims and every hole boundary.
pub(super) fn band_interior_probe(
    surface: &SurfaceDef,
    low: &RingUv,
    high: &RingUv,
    holes: &[&RingUv],
    radius: f64,
) -> Option<Point3> {
    const LONGITUDES: usize = 36;
    let mut best: Option<(Point2, f64)> = None;

    for i in 0..LONGITUDES {
        let u = (i as f64 + 0.371_9) * (TAU / LONGITUDES as f64);
        let mut vs = meridian_crossings(low, u);
        vs.extend(meridian_crossings(high, u));
        for hole in holes {
            vs.extend(meridian_crossings(hole, u));
        }
        vs.sort_by(f64::total_cmp);
        for pair in vs.windows(2) {
            let gap = pair[1] - pair[0];
            if gap <= 1e-12 {
                continue;
            }
            let cand = Point2::new(u, 0.5 * (pair[0] + pair[1]));
            if !vertical_ray_crossings_above(low, cand).is_multiple_of(2)
                || vertical_ray_crossings_above(high, cand).is_multiple_of(2)
            {
                continue;
            }
            if holes
                .iter()
                .any(|hole| point_in_zero_winding_ring(cand, hole))
            {
                continue;
            }
            let mut clearance =
                distance_to_ring(cand, low, radius).min(distance_to_ring(cand, high, radius));
            for hole in holes {
                clearance = clearance.min(distance_to_ring(cand, hole, radius));
            }
            if best.is_none_or(|(_, best_d)| clearance > best_d) {
                best = Some((cand, clearance));
            }
        }
    }

    let (uv, _) = best?;
    Some(surface.eval(uv.x, uv.y).point)
}

/// Choose a 3D interior probe strictly inside a zero-winding disk loop on `surface`.
pub(super) fn disk_interior_probe(
    surface: &SurfaceDef,
    disk: &RingUv,
    radius: f64,
) -> Option<Point3> {
    let span_u = disk.u_span();
    if span_u <= 1e-12 {
        return None;
    }
    const SLICES: usize = 9;
    let mut best: Option<(Point2, f64)> = None;
    for i in 0..SLICES {
        let u = disk.u_min + span_u * ((i as f64 + 0.5) / SLICES as f64);
        let mut vs = meridian_crossings(disk, u);
        vs.sort_by(f64::total_cmp);
        for pair in vs.windows(2) {
            if pair[1] - pair[0] <= 1e-12 {
                continue;
            }
            let cand = Point2::new(u, 0.5 * (pair[0] + pair[1]));
            if !point_in_zero_winding_ring(cand, disk) {
                continue;
            }
            let clearance = distance_to_ring(cand, disk, radius);
            if best.is_none_or(|(_, best_d)| clearance > best_d) {
                best = Some((cand, clearance));
            }
        }
    }
    let (uv, _) = best?;
    Some(surface.eval(uv.x, uv.y).point)
}

/// Canonical sense for a closed single-edge loop given its unwrapped direction and face sense.
#[inline]
pub(super) fn canonical_sense(positive: bool) -> Sense {
    if positive {
        Sense::Forward
    } else {
        Sense::Reversed
    }
}
