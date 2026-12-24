//! Deterministic adaptive 2D Bézier curve flattening.
//!
//! Owned by `cadio-kernel` so exchange readers extract raw control points while
//! geometric approximation and chord-tolerance subdivision stay in the kernel.

use cadio_model::{Point2, Segment};

const MAX_BEZIER_DEPTH: usize = 12;
const MAX_ARC_CHORD_STEPS: usize = 4096;

/// Result of sampling a 2D closed segment loop (lines + circular arcs) into a polygon.
#[derive(Clone, Debug, PartialEq)]
pub struct SampledLoop2d {
    /// Sampled polygon vertices in loop order.
    pub points: Vec<[f64; 2]>,
    /// Number of circular arc segments approximated into chords.
    pub curved_arcs: usize,
    /// Worst-case sagitta (chord deviation) actually achieved across all sampled arcs.
    pub achieved_chord_tolerance: f64,
}

/// Sample a clockwise circle of `radius` centered at the origin into polygon vertices
/// meeting `chord_tol`, offset by half a step angle to avoid cardinal axis ray vertices.
pub fn sample_cw_circle_2d(radius: f64, chord_tol: f64) -> Vec<[f64; 2]> {
    let (steps, _) = arc_chord_steps(radius, std::f64::consts::TAU, chord_tol);
    let steps = steps.max(16);
    (0..steps)
        .map(|i| {
            let a = -std::f64::consts::TAU * ((i as f64 + 0.5) / steps as f64);
            [radius * a.cos(), radius * a.sin()]
        })
        .collect()
}

/// Sample a 2D loop of line and circular-arc segments into a polygon, subdividing each
/// arc to meet `chord_tol` and reporting the exact worst-case achieved sagitta.
pub fn sample_loop_to_polygon_2d(loop_: &[Segment], chord_tol: f64) -> SampledLoop2d {
    let mut points = Vec::new();
    let mut curved_arcs = 0usize;
    let mut achieved_chord_tolerance = 0.0f64;
    for &seg in loop_ {
        match seg {
            Segment::Line { from, .. } => points.push([from.x, from.y]),
            Segment::Arc {
                centre,
                radius,
                from,
                ..
            } => {
                curved_arcs += 1;
                let sweep = seg.sweep();
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let (steps, achieved_sagitta) = arc_chord_steps(radius, sweep.abs(), chord_tol);
                achieved_chord_tolerance = achieved_chord_tolerance.max(achieved_sagitta);
                for i in 0..steps {
                    let a = a0 + sweep * (i as f64 / steps as f64);
                    points.push([centre.x + radius * a.cos(), centre.y + radius * a.sin()]);
                }
            }
        }
    }
    SampledLoop2d {
        points,
        curved_arcs,
        achieved_chord_tolerance,
    }
}

fn arc_chord_steps(radius: f64, abs_sweep: f64, chord_tol: f64) -> (usize, f64) {
    if !radius.is_finite() || radius <= 0.0 || !chord_tol.is_finite() || chord_tol <= 0.0 {
        return (4, chord_tol.max(0.0));
    }
    let ratio = (chord_tol / radius).min(1.0);
    let max_angle = 2.0 * (1.0 - ratio).clamp(-1.0, 1.0).acos();
    let steps = if max_angle <= 1e-12 {
        MAX_ARC_CHORD_STEPS
    } else {
        ((abs_sweep / max_angle).ceil() as usize).clamp(4, MAX_ARC_CHORD_STEPS)
    };
    let half_step = abs_sweep / (2.0 * steps as f64);
    let achieved_sagitta = radius * (1.0 - half_step.cos());
    (steps, achieved_sagitta)
}

/// Result of adaptively flattening a 2D Bézier curve into a polyline.
#[derive(Clone, Debug, PartialEq)]
pub struct FlattenedCurve2d {
    /// Sampled polyline vertices in order (always starts at `p0` and ends at the curve endpoint).
    pub points: Vec<Point2>,
    /// Upper bound on the worst-case chord deviation actually achieved across all emitted chords.
    pub max_achieved_error: f64,
}

/// Adaptively flatten a 2D quadratic Bézier curve `(p0, q1, p2)` into a polyline
/// whose vertices stay within `chord_tol` of the exact curve (up to `MAX_BEZIER_DEPTH`),
/// returning both the sampled vertices and the worst-case achieved deviation bound.
///
/// Always starts with `p0` and ends with `p2`.
pub fn flatten_quadratic_bezier_2d(
    p0: Point2,
    q1: Point2,
    p2: Point2,
    chord_tol: f64,
) -> FlattenedCurve2d {
    // Exact degree elevation of quadratic Bézier (p0, q1, p2) to cubic (p0, c1, c2, p2).
    let c1 = Point2::new(
        p0.x + (2.0 / 3.0) * (q1.x - p0.x),
        p0.y + (2.0 / 3.0) * (q1.y - p0.y),
    );
    let c2 = Point2::new(
        p2.x + (2.0 / 3.0) * (q1.x - p2.x),
        p2.y + (2.0 / 3.0) * (q1.y - p2.y),
    );
    flatten_cubic_bezier_2d(p0, c1, c2, p2, chord_tol)
}

/// Adaptively flatten a 2D cubic Bézier curve `(p0, p1, p2, p3)` into a polyline
/// using deterministic de Casteljau subdivision until both interior control points
/// lie within `chord_tol` of the chord `p0..p3` (or `MAX_BEZIER_DEPTH` is reached).
///
/// Always starts with `p0` and ends with `p3`, and reports the worst-case achieved
/// deviation bound across all leaf segments.
pub fn flatten_cubic_bezier_2d(
    p0: Point2,
    p1: Point2,
    p2: Point2,
    p3: Point2,
    chord_tol: f64,
) -> FlattenedCurve2d {
    let tol = if chord_tol.is_finite() && chord_tol > 0.0 {
        chord_tol
    } else {
        1e-3
    };
    let mut points = vec![p0];
    let mut max_achieved_error = 0.0f64;
    subdivide_cubic(p0, p1, p2, p3, tol, 0, &mut points, &mut max_achieved_error);
    FlattenedCurve2d {
        points,
        max_achieved_error,
    }
}

#[allow(clippy::too_many_arguments)]
fn subdivide_cubic(
    p0: Point2,
    p1: Point2,
    p2: Point2,
    p3: Point2,
    chord_tol: f64,
    depth: usize,
    pts: &mut Vec<Point2>,
    max_achieved_error: &mut f64,
) {
    let d1 = point_to_segment_distance(p1, p0, p3);
    let d2 = point_to_segment_distance(p2, p0, p3);
    let leaf_err = d1.max(d2);
    if leaf_err <= chord_tol || depth >= MAX_BEZIER_DEPTH {
        *max_achieved_error = max_achieved_error.max(leaf_err);
        pts.push(p3);
        return;
    }
    let m01 = midpoint(p0, p1);
    let m12 = midpoint(p1, p2);
    let m23 = midpoint(p2, p3);
    let m012 = midpoint(m01, m12);
    let m123 = midpoint(m12, m23);
    let mid = midpoint(m012, m123);
    subdivide_cubic(
        p0,
        m01,
        m012,
        mid,
        chord_tol,
        depth + 1,
        pts,
        max_achieved_error,
    );
    subdivide_cubic(
        mid,
        m123,
        m23,
        p3,
        chord_tol,
        depth + 1,
        pts,
        max_achieved_error,
    );
}

fn midpoint(a: Point2, b: Point2) -> Point2 {
    Point2::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y))
}

fn point_to_segment_distance(p: Point2, a: Point2, b: Point2) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-24 {
        return p.distance(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    let proj = Point2::new(a.x + t * dx, a.y + t * dy);
    p.distance(proj)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubic_and_quadratic_flattening_is_deterministic_and_preserves_endpoints() {
        let p0 = Point2::new(0.0, 0.0);
        let p1 = Point2::new(0.0, 15.0);
        let p2 = Point2::new(20.0, 15.0);
        let p3 = Point2::new(20.0, 0.0);

        let a = flatten_cubic_bezier_2d(p0, p1, p2, p3, 0.05);
        let b = flatten_cubic_bezier_2d(p0, p1, p2, p3, 0.05);
        assert_eq!(a, b);
        assert!(a.points.len() > 4);
        assert_eq!(a.points.first().copied(), Some(p0));
        assert_eq!(a.points.last().copied(), Some(p3));
        assert!(a.max_achieved_error <= 0.05);

        let q = flatten_quadratic_bezier_2d(p0, Point2::new(10.0, 12.0), p3, 0.05);
        assert!(q.points.len() > 4);
        assert_eq!(q.points.first().copied(), Some(p0));
        assert_eq!(q.points.last().copied(), Some(p3));
        assert!(q.max_achieved_error <= 0.05);

        // Huge curve that saturates MAX_BEZIER_DEPTH reports actual achieved error > chord_tol.
        let huge = flatten_cubic_bezier_2d(
            Point2::new(0.0, 0.0),
            Point2::new(0.0, 1.0e8),
            Point2::new(1.0e8, 1.0e8),
            Point2::new(1.0e8, 0.0),
            0.05,
        );
        assert!(
            huge.max_achieved_error > 0.05,
            "depth-capped curve must report achieved error > 0.05, got {}",
            huge.max_achieved_error
        );
    }

    #[test]
    fn arc_loop_sampling_honors_chord_tolerance_and_reports_achieved_sagitta() {
        let r = 5000.0;
        let centre = Point2::new(0.0, 0.0);
        let loop_ = vec![
            Segment::Arc {
                centre,
                radius: r,
                from: Point2::new(r, 0.0),
                to: Point2::new(-r, 0.0),
                turn: cadio_model::Turn::Cw,
            },
            Segment::Arc {
                centre,
                radius: r,
                from: Point2::new(-r, 0.0),
                to: Point2::new(r, 0.0),
                turn: cadio_model::Turn::Cw,
            },
        ];
        let sampled = sample_loop_to_polygon_2d(&loop_, 0.05);
        assert_eq!(sampled.curved_arcs, 2);
        assert!(sampled.points.len() > 512);
        assert!(sampled.achieved_chord_tolerance <= 0.05 + 1e-12);

        let circle = sample_cw_circle_2d(10.0, 0.05);
        assert!(circle.len() >= 16);
    }
}
