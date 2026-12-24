//! Deterministic adaptive 2D Bézier curve flattening.
//!
//! Owned by `cadio-kernel` so exchange readers extract raw control points while
//! geometric approximation and chord-tolerance subdivision stay in the kernel.

use cadio_model::Point2;

const MAX_BEZIER_DEPTH: usize = 12;

/// Adaptively flatten a 2D quadratic Bézier curve `(p0, q1, p2)` into a polyline
/// whose vertices stay within `chord_tol` of the exact curve.
///
/// Always starts with `p0` and ends with `p2`.
pub fn flatten_quadratic_bezier_2d(
    p0: Point2,
    q1: Point2,
    p2: Point2,
    chord_tol: f64,
) -> Vec<Point2> {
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
/// Always starts with `p0` and ends with `p3`.
pub fn flatten_cubic_bezier_2d(
    p0: Point2,
    p1: Point2,
    p2: Point2,
    p3: Point2,
    chord_tol: f64,
) -> Vec<Point2> {
    let tol = if chord_tol.is_finite() && chord_tol > 0.0 {
        chord_tol
    } else {
        1e-3
    };
    let mut pts = vec![p0];
    subdivide_cubic(p0, p1, p2, p3, tol, 0, &mut pts);
    pts
}

fn subdivide_cubic(
    p0: Point2,
    p1: Point2,
    p2: Point2,
    p3: Point2,
    chord_tol: f64,
    depth: usize,
    pts: &mut Vec<Point2>,
) {
    let d1 = point_to_segment_distance(p1, p0, p3);
    let d2 = point_to_segment_distance(p2, p0, p3);
    if d1.max(d2) <= chord_tol || depth >= MAX_BEZIER_DEPTH {
        pts.push(p3);
        return;
    }
    let m01 = midpoint(p0, p1);
    let m12 = midpoint(p1, p2);
    let m23 = midpoint(p2, p3);
    let m012 = midpoint(m01, m12);
    let m123 = midpoint(m12, m23);
    let mid = midpoint(m012, m123);
    subdivide_cubic(p0, m01, m012, mid, chord_tol, depth + 1, pts);
    subdivide_cubic(mid, m123, m23, p3, chord_tol, depth + 1, pts);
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
        assert!(a.len() > 4);
        assert_eq!(a.first().copied(), Some(p0));
        assert_eq!(a.last().copied(), Some(p3));

        let q = flatten_quadratic_bezier_2d(p0, Point2::new(10.0, 12.0), p3, 0.05);
        assert!(q.len() > 4);
        assert_eq!(q.first().copied(), Some(p0));
        assert_eq!(q.last().copied(), Some(p3));
    }
}
