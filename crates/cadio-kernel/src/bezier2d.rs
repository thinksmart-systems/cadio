//! Deterministic adaptive 2D Bézier curve flattening.
//!
//! Owned by `cadio-kernel` so exchange readers extract raw control points while
//! geometric approximation and chord-tolerance subdivision stay in the kernel.

use cadio_model::{Point2, Segment};

const MAX_BEZIER_DEPTH: usize = 12;
const MAX_ARC_CHORD_STEPS: usize = 4096;
const MAX_ELLIPSE_CHORD_STEPS: usize = 65_536;
const MAX_NURBS_FLATTEN_DEPTH: usize = 32;
const MAX_NURBS_FLATTEN_POINTS: usize = 65_536;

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

/// Center-parameterization of a 2D elliptical arc converted from SVG 1.1 endpoint form
/// (`rx`, `ry`, `x_axis_rotation_deg`, `large_arc`, `sweep`) per W3C SVG 1.1 Annex F.6.5/F.6.6.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgArcCenterParam {
    pub center: Point2,
    pub rx: f64,
    pub ry: f64,
    pub rot_rad: f64,
    pub start_rad: f64,
    pub sweep_rad: f64,
}

impl SvgArcCenterParam {
    /// Evaluate the point on this elliptical arc at parametric angle `theta` (radians).
    pub fn point_at(self, theta: f64) -> Point2 {
        let (sin_phi, cos_phi) = self.rot_rad.sin_cos();
        let (sin_t, cos_t) = theta.sin_cos();
        let lx = self.rx * cos_t;
        let ly = self.ry * sin_t;
        Point2::new(
            self.center.x + cos_phi * lx - sin_phi * ly,
            self.center.y + sin_phi * lx + cos_phi * ly,
        )
    }
}

/// Convert an SVG 1.1 endpoint-parameterized elliptical arc (`p0 -> p1`) into exact center
/// parameterization per W3C SVG 1.1 Annex F.6.5/F.6.6.
///
/// Returns `None` when the endpoints coincide or either radius is non-positive/non-finite
/// (in which case SVG specifies a degenerate straight segment).
pub fn svg_arc_to_center_param(
    p0: Point2,
    p1: Point2,
    rx_in: f64,
    ry_in: f64,
    x_rot_deg: f64,
    large_arc: bool,
    sweep: bool,
) -> Option<SvgArcCenterParam> {
    if !(rx_in.is_finite() && ry_in.is_finite() && x_rot_deg.is_finite()) {
        return None;
    }
    let mut rx = rx_in.abs();
    let mut ry = ry_in.abs();
    if rx <= 1e-12 || ry <= 1e-12 || p0.distance(p1) <= 1e-12 {
        return None;
    }

    let phi = x_rot_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();

    let dx2 = 0.5 * (p0.x - p1.x);
    let dy2 = 0.5 * (p0.y - p1.y);
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;

    // F.6.6.3: scale radii up uniformly if the ellipse is too small to span p0..p1.
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }

    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let denom = (rx2 * y1p2 + ry2 * x1p2).max(1e-24);
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let coef = (num / denom).sqrt() * if large_arc == sweep { -1.0 } else { 1.0 };

    let cxp = coef * (rx * y1p / ry);
    let cyp = coef * (-ry * x1p / rx);
    let mx = 0.5 * (p0.x + p1.x);
    let my = 0.5 * (p0.y + p1.y);
    let center = Point2::new(
        cos_phi * cxp - sin_phi * cyp + mx,
        sin_phi * cxp + cos_phi * cyp + my,
    );

    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;

    let start_rad = uy.atan2(ux);
    let mut sweep_rad = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    if !sweep && sweep_rad > 0.0 {
        sweep_rad -= std::f64::consts::TAU;
    } else if sweep && sweep_rad < 0.0 {
        sweep_rad += std::f64::consts::TAU;
    }

    Some(SvgArcCenterParam {
        center,
        rx,
        ry,
        rot_rad: phi,
        start_rad,
        sweep_rad,
    })
}

/// Deterministically sample a rotated 2D elliptical arc into polyline vertices guaranteed
/// to stay within `chord_tol` (up to `MAX_ELLIPSE_CHORD_STEPS`), reporting the true worst-case
/// midpoint chord deviation achieved.
///
/// Always includes the exact start point and (unless `closed_full`) exact end point.
pub fn sample_ellipse_arc_2d(
    center: Point2,
    rx: f64,
    ry: f64,
    rot_rad: f64,
    start_rad: f64,
    sweep_rad: f64,
    chord_tol: f64,
) -> FlattenedCurve2d {
    let rx = rx.abs().max(1e-12);
    let ry = ry.abs().max(1e-12);
    let r_max = rx.max(ry);
    let abs_sweep = sweep_rad.abs();
    let tol = if chord_tol.is_finite() && chord_tol > 0.0 {
        chord_tol
    } else {
        1e-3
    };

    let ratio = (tol / r_max).clamp(0.0, 1.0);
    let max_angle = 2.0 * (1.0 - ratio).clamp(-1.0, 1.0).acos();
    let min_steps = if abs_sweep >= std::f64::consts::TAU - 1e-6 {
        16
    } else {
        2
    };
    let steps = if !max_angle.is_finite() || max_angle <= 1e-12 {
        MAX_ELLIPSE_CHORD_STEPS
    } else {
        ((abs_sweep / max_angle).ceil() as usize).clamp(min_steps, MAX_ELLIPSE_CHORD_STEPS)
    };

    let param = SvgArcCenterParam {
        center,
        rx,
        ry,
        rot_rad,
        start_rad,
        sweep_rad,
    };

    let mut points = Vec::with_capacity(steps + 1);
    let mut max_achieved_error = 0.0_f64;
    let mut prev = param.point_at(start_rad);
    points.push(prev);
    for i in 1..=steps {
        let t0 = start_rad + sweep_rad * ((i - 1) as f64 / steps as f64);
        let t1 = start_rad + sweep_rad * (i as f64 / steps as f64);
        let next = param.point_at(t1);
        let mid_curve = param.point_at(0.5 * (t0 + t1));
        let err = point_to_segment_distance(mid_curve, prev, next);
        max_achieved_error = max_achieved_error.max(err);
        points.push(next);
        prev = next;
    }

    FlattenedCurve2d {
        points,
        max_achieved_error,
    }
}

/// Deterministically flatten a planar (XY) [`cadio_model::NurbsCurve`] into polyline vertices
/// by exact homogeneous knot insertion to piecewise rational Bézier spans followed by
/// weight-balanced rational De Casteljau subdivision bounded by the convex-hull distance of
/// every interior control point to the span chord.
///
/// Because every rational Bézier span with strictly positive weights lies inside the convex
/// hull of its Euclidean control points and distance to a line segment is convex, the reported
/// [`FlattenedCurve2d::max_achieved_error`] is a guaranteed upper bound on the true chord
/// deviation across the entire curve (including extreme weight ratios and cap-saturated spans).
pub fn flatten_nurbs_curve_2d(curve: &cadio_model::NurbsCurve, chord_tol: f64) -> FlattenedCurve2d {
    let tol = if chord_tol.is_finite() && chord_tol > 0.0 {
        chord_tol
    } else {
        1e-3
    };
    let [u0, u1] = curve.domain();
    let eval_2d = |u: f64| {
        let p = curve.point_at(u);
        Point2::new(p.x, p.y)
    };
    if !(u0.is_finite() && u1.is_finite()) || (u1 - u0).abs() <= 1e-15 {
        let p = eval_2d(u0);
        return FlattenedCurve2d {
            points: vec![p],
            max_achieved_error: 0.0,
        };
    }

    let Some(spans) = decompose_nurbs_to_rational_bezier_spans_2d(curve, u0, u1) else {
        return FlattenedCurve2d {
            points: vec![eval_2d(u0), eval_2d(u1)],
            max_achieved_error: f64::INFINITY,
        };
    };
    if spans.is_empty() {
        let p = eval_2d(u0);
        return FlattenedCurve2d {
            points: vec![p],
            max_achieved_error: 0.0,
        };
    }

    let mut stack: Vec<(Vec<[f64; 3]>, usize)> = Vec::with_capacity(spans.len());
    let first_start = homogeneous_to_point2(spans[0][0]);
    for span in spans.into_iter().rev() {
        stack.push((span, 0usize));
    }

    let mut points = Vec::with_capacity(stack.len() + 1);
    points.push(first_start);
    let mut max_achieved_error = 0.0_f64;

    while let Some((span, depth)) = stack.pop() {
        let p = span.len().saturating_sub(1);
        let p0 = homogeneous_to_point2(span[0]);
        let pp = homogeneous_to_point2(span[p]);

        // Convex-hull upper bound: for strictly positive weights, C(u) is a convex combination
        // of {Q_0, ..., Q_p}, so dist(C(u), seg(Q_0, Q_p)) <= max_{1 <= i < p} dist(Q_i, seg).
        let mut hull_err = 0.0_f64;
        for h in &span[1..p] {
            let q = homogeneous_to_point2(*h);
            if !(q.x.is_finite() && q.y.is_finite()) {
                hull_err = f64::INFINITY;
                break;
            }
            hull_err = hull_err.max(point_to_segment_distance(q, p0, pp));
        }

        let can_split = p >= 2
            && depth < MAX_NURBS_FLATTEN_DEPTH
            && points.len() + stack.len() + 2 <= MAX_NURBS_FLATTEN_POINTS;
        if hull_err > tol && can_split {
            let split_u = weight_balanced_split_param(&span);
            let (left, right) = de_casteljau_split_homogeneous_2d(&span, split_u);
            stack.push((right, depth + 1));
            stack.push((left, depth + 1));
        } else {
            max_achieved_error = max_achieved_error.max(hull_err);
            points.push(pp);
        }
    }

    FlattenedCurve2d {
        points,
        max_achieved_error,
    }
}

fn homogeneous_to_point2(h: [f64; 3]) -> Point2 {
    Point2::new(h[0] / h[2], h[1] / h[2])
}

fn normalize_homogeneous_span(span: &mut [[f64; 3]]) {
    let max_w = span.iter().map(|h| h[2]).fold(0.0_f64, f64::max);
    if max_w.is_finite() && max_w > 0.0 {
        let inv = 1.0 / max_w;
        for h in span.iter_mut() {
            h[0] *= inv;
            h[1] *= inv;
            h[2] *= inv;
        }
    }
}

/// Choose the exact rational shoulder-point split parameter `u* = r / (1 + r)` where
/// `r = (w_0 / w_p)^(1/p)` when endpoint weights are strongly imbalanced, balancing
/// `(1 - u*)^p * w_0 == (u*)^p * w_p` so extreme weight ratios converge in `O(log(L/tol))`.
fn weight_balanced_split_param(span: &[[f64; 3]]) -> f64 {
    let p = span.len().saturating_sub(1);
    if p == 0 {
        return 0.5;
    }
    let w0 = span[0][2];
    let wp = span[p][2];
    if w0 > 0.0 && wp > 0.0 {
        let r = (w0 / wp).powf(1.0 / (p as f64));
        if r.is_finite() && r > 0.0 && !(0.25..=4.0).contains(&r) {
            return (r / (1.0 + r)).clamp(1e-12, 1.0 - 1e-12);
        }
    }
    0.5
}

/// Split a homogeneous rational Bézier polygon at parameter `u in (0, 1)` via exact
/// De Casteljau subdivision and normalize each child's homogeneous scale to prevent underflow.
fn de_casteljau_split_homogeneous_2d(span: &[[f64; 3]], u: f64) -> (Vec<[f64; 3]>, Vec<[f64; 3]>) {
    let n = span.len();
    let mut work = span.to_vec();
    let mut left = Vec::with_capacity(n);
    let mut right = vec![[0.0; 3]; n];
    let om = 1.0 - u;
    left.push(work[0]);
    right[n - 1] = work[n - 1];
    for r in 1..n {
        for i in 0..(n - r) {
            work[i] = [
                om * work[i][0] + u * work[i + 1][0],
                om * work[i][1] + u * work[i + 1][1],
                om * work[i][2] + u * work[i + 1][2],
            ];
        }
        left.push(work[0]);
        right[n - 1 - r] = work[n - 1 - r];
    }
    normalize_homogeneous_span(&mut left);
    normalize_homogeneous_span(&mut right);
    (left, right)
}

/// Decompose a planar NURBS curve over `[u0, u1]` into exact piecewise homogeneous rational
/// Bézier spans via Boehm knot insertion until every active knot breakpoint has multiplicity
/// at least `degree`.
fn decompose_nurbs_to_rational_bezier_spans_2d(
    curve: &cadio_model::NurbsCurve,
    u0: f64,
    u1: f64,
) -> Option<Vec<Vec<[f64; 3]>>> {
    let p = curve.degree;
    let n = curve.control.len();
    if p == 0
        || n <= p
        || curve.weights.len() != n
        || curve.knots.len() != n + p + 1
        || !curve
            .control
            .iter()
            .all(|pt| pt.x.is_finite() && pt.y.is_finite())
        || !curve.weights.iter().all(|w| w.is_finite() && *w > 0.0)
        || !curve.knots.iter().all(|k| k.is_finite())
        || !curve.knots.windows(2).all(|w| w[0] <= w[1] + 1e-12)
    {
        return None;
    }

    let mut knots = curve.knots.clone();
    let mut ctrl: Vec<[f64; 3]> = curve
        .control
        .iter()
        .zip(curve.weights.iter())
        .map(|(pt, &w)| [pt.x * w, pt.y * w, w])
        .collect();

    // Collect every distinct breakpoint in [u0, u1], including endpoints for unclamped splines.
    let mut breaks = vec![u0];
    for &k in &curve.knots[p..=n] {
        if let Some(&prev) = breaks.last()
            && k > prev + 1e-12
            && k < u1 - 1e-12
        {
            breaks.push(k);
        }
    }
    breaks.push(u1);

    for u in breaks {
        let mult = knots.iter().filter(|&&k| (k - u).abs() <= 1e-12).count();
        // An interior knot with multiplicity > degree creates a C^-1 jump discontinuity between
        // disconnected spans; refuse to collapse it into a single continuous polyline.
        if u > u0 + 1e-12 && u < u1 - 1e-12 && mult > p {
            return None;
        }
        let insertions = p.saturating_sub(mult);
        for _ in 0..insertions {
            let cur_n = ctrl.len();
            // For the right domain boundary `u == u1`, locate the last active span `U[k] < u <= U[k+1]`;
            // otherwise locate `U[k] <= u < U[k+1]`.
            let k_opt = if (u - u1).abs() <= 1e-12 {
                (p..cur_n).rfind(|&idx| knots[idx] < u - 1e-12 && u <= knots[idx + 1] + 1e-12)
            } else {
                (p..cur_n).rfind(|&idx| knots[idx] <= u + 1e-12 && u < knots[idx + 1] - 1e-12)
            };
            let k = k_opt?;

            let mut next_ctrl = Vec::with_capacity(cur_n + 1);
            next_ctrl.extend_from_slice(&ctrl[..=(k - p)]);
            for i in (k - p + 1)..=k {
                let denom = knots[i + p] - knots[i];
                let alpha = if denom.abs() <= 1e-15 {
                    0.0
                } else {
                    ((u - knots[i]) / denom).clamp(0.0, 1.0)
                };
                let om = 1.0 - alpha;
                next_ctrl.push([
                    om * ctrl[i - 1][0] + alpha * ctrl[i][0],
                    om * ctrl[i - 1][1] + alpha * ctrl[i][1],
                    om * ctrl[i - 1][2] + alpha * ctrl[i][2],
                ]);
            }
            next_ctrl.extend_from_slice(&ctrl[k..]);
            ctrl = next_ctrl;
            knots.insert(k + 1, u);
        }
    }

    let final_n = ctrl.len();
    let mut spans: Vec<Vec<[f64; 3]>> = Vec::new();
    for k in p..final_n {
        if knots[k] >= u0 - 1e-12 && knots[k + 1] <= u1 + 1e-12 && knots[k + 1] - knots[k] > 1e-12 {
            let mut span = ctrl[(k - p)..=k].to_vec();
            normalize_homogeneous_span(&mut span);
            if let Some(prev) = spans.last()
                && let (Some(&prev_end_h), Some(&next_start_h)) = (prev.last(), span.first())
            {
                let prev_end = homogeneous_to_point2(prev_end_h);
                let next_start = homogeneous_to_point2(next_start_h);
                if !(prev_end.x.is_finite()
                    && prev_end.y.is_finite()
                    && next_start.x.is_finite()
                    && next_start.y.is_finite())
                    || prev_end.distance(next_start) > 1e-6
                {
                    return None;
                }
            }
            spans.push(span);
        }
    }
    Some(spans)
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

    #[test]
    fn svg_arc_center_conversion_matches_w3c_endpoints_flags_and_scaling() {
        let p0 = Point2::new(10.0, 0.0);
        let p1 = Point2::new(0.0, 10.0);
        let arc = svg_arc_to_center_param(p0, p1, 10.0, 10.0, 0.0, false, true)
            .expect("quarter circle arc");
        assert!(arc.center.distance(Point2::new(0.0, 0.0)) < 1e-9);
        assert!((arc.rx - 10.0).abs() < 1e-9);
        assert!((arc.ry - 10.0).abs() < 1e-9);
        assert!(arc.point_at(arc.start_rad).distance(p0) < 1e-9);
        assert!(arc.point_at(arc.start_rad + arc.sweep_rad).distance(p1) < 1e-9);
        let mid = arc.point_at(arc.start_rad + 0.5 * arc.sweep_rad);
        let expected_mid = Point2::new(
            10.0 * std::f64::consts::FRAC_1_SQRT_2,
            10.0 * std::f64::consts::FRAC_1_SQRT_2,
        );
        assert!(mid.distance(expected_mid) < 1e-9);

        // Verify all 4 (large_arc, sweep) combinations on a rotated ellipse preserve endpoints.
        let e0 = Point2::new(0.0, 0.0);
        let e1 = Point2::new(20.0, 10.0);
        for large_arc in [false, true] {
            for sweep in [false, true] {
                let param = svg_arc_to_center_param(e0, e1, 18.0, 11.0, 30.0, large_arc, sweep)
                    .expect("rotated elliptical arc");
                assert!(param.point_at(param.start_rad).distance(e0) < 1e-8);
                assert!(
                    param
                        .point_at(param.start_rad + param.sweep_rad)
                        .distance(e1)
                        < 1e-8
                );
                if large_arc {
                    assert!(param.sweep_rad.abs() >= std::f64::consts::PI - 1e-9);
                } else {
                    assert!(param.sweep_rad.abs() <= std::f64::consts::PI + 1e-9);
                }
                if sweep {
                    assert!(param.sweep_rad > 0.0);
                } else {
                    assert!(param.sweep_rad < 0.0);
                }
            }
        }

        // Undersized radii are uniformly scaled per SVG 1.1 Annex F.6.6.3.
        let scaled = svg_arc_to_center_param(
            Point2::new(0.0, 0.0),
            Point2::new(20.0, 0.0),
            2.0,
            1.0,
            0.0,
            false,
            true,
        )
        .expect("scaled arc");
        assert!((scaled.rx - 10.0).abs() < 1e-9);
        assert!((scaled.ry - 5.0).abs() < 1e-9);
        assert!(
            scaled
                .point_at(scaled.start_rad)
                .distance(Point2::new(0.0, 0.0))
                < 1e-9
        );
        assert!(
            scaled
                .point_at(scaled.start_rad + scaled.sweep_rad)
                .distance(Point2::new(20.0, 0.0))
                < 1e-9
        );

        // Degenerate zero-radius or coincident endpoints return None.
        assert!(svg_arc_to_center_param(p0, p1, 0.0, 10.0, 0.0, false, true).is_none());
        assert!(svg_arc_to_center_param(p0, p0, 10.0, 10.0, 0.0, false, true).is_none());
    }

    #[test]
    fn sample_ellipse_arc_honors_chord_tolerance_on_large_ellipses() {
        let a = sample_ellipse_arc_2d(
            Point2::new(0.0, 0.0),
            5000.0,
            2500.0,
            0.25,
            0.0,
            std::f64::consts::TAU,
            0.05,
        );
        let b = sample_ellipse_arc_2d(
            Point2::new(0.0, 0.0),
            5000.0,
            2500.0,
            0.25,
            0.0,
            std::f64::consts::TAU,
            0.05,
        );
        assert_eq!(a, b, "ellipse sampling must be deterministic");
        assert!(
            a.points.len() > 512,
            "large r=5000 ellipse at 0.05mm tol must exceed old 256-step cap, got {} pts",
            a.points.len()
        );
        assert!(
            a.max_achieved_error <= 0.05 + 1e-12,
            "max chord deviation must stay within 0.05mm, got {}",
            a.max_achieved_error
        );
    }

    #[test]
    fn flatten_nurbs_curve_2d_bounds_large_cubic_spline_and_reports_cap_saturation() {
        let curve = cadio_model::NurbsCurve::new(
            3,
            vec![
                cadio_model::Point3::new(0.0, 0.0, 0.0),
                cadio_model::Point3::new(0.0, 10_000.0, 0.0),
                cadio_model::Point3::new(10_000.0, 10_000.0, 0.0),
                cadio_model::Point3::new(10_000.0, 0.0, 0.0),
            ],
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .expect("clamped cubic NURBS");
        let a = flatten_nurbs_curve_2d(&curve, 0.05);
        let b = flatten_nurbs_curve_2d(&curve, 0.05);
        assert_eq!(a, b, "NURBS flattening must be deterministic");
        assert!(
            a.points.len() > 256,
            "10,000 mm cubic spline at 0.05 mm tol must exceed old 256-sample cap, got {}",
            a.points.len()
        );
        assert!(
            a.max_achieved_error <= 0.05,
            "10,000 mm cubic spline must meet 0.05 mm chord tol, got {}",
            a.max_achieved_error
        );
        assert_eq!(a.points.first().copied(), Some(Point2::new(0.0, 0.0)));
        assert_eq!(a.points.last().copied(), Some(Point2::new(10_000.0, 0.0)));

        // Astronomical scale saturates resource cap and reports honest error > tol.
        let huge = cadio_model::NurbsCurve::new(
            3,
            vec![
                cadio_model::Point3::new(0.0, 0.0, 0.0),
                cadio_model::Point3::new(0.0, 1.0e12, 0.0),
                cadio_model::Point3::new(1.0e12, 1.0e12, 0.0),
                cadio_model::Point3::new(1.0e12, 0.0, 0.0),
            ],
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .expect("huge cubic NURBS");
        let sat = flatten_nurbs_curve_2d(&huge, 0.05);
        assert!(
            sat.max_achieved_error > 0.05,
            "saturated NURBS flattening must report achieved error > 0.05, got {}",
            sat.max_achieved_error
        );
    }

    #[test]
    fn flatten_nurbs_curve_2d_bounds_extreme_weight_rational_and_unclamped_nurbs() {
        // Extreme weight ratio [1e-12, 1e-12, 1.0]: curve spikes to y ≈ 10 mm near t = 1e-6.
        // Quarter-point sampling (0.25/0.50/0.75) misses the spike completely; convex-hull
        // rational De Casteljau subdivision must capture it within 0.01 mm chord tolerance.
        let extreme = cadio_model::NurbsCurve::new(
            2,
            vec![
                cadio_model::Point3::new(0.0, 0.0, 0.0),
                cadio_model::Point3::new(0.0, 1.0e7, 0.0),
                cadio_model::Point3::new(1.0, 0.0, 0.0),
            ],
            vec![1.0e-12, 1.0e-12, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .expect("extreme-weight rational NURBS");
        let flat = flatten_nurbs_curve_2d(&extreme, 0.01);
        assert!(
            flat.max_achieved_error <= 0.01,
            "extreme-weight rational NURBS must meet 0.01 mm bound, got {}",
            flat.max_achieved_error
        );
        let max_y = flat
            .points
            .iter()
            .map(|p| p.y)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            max_y > 9.98 && max_y < 10.02,
            "flattened polyline must trace the ~10 mm peak near t=1e-6, got max_y={max_y}"
        );
        // Verify dense-sampled true deviation around the spike and across [0, 1] is <= 0.01 mm.
        let dist_to_polyline = |pt: Point2| -> f64 {
            flat.points
                .windows(2)
                .map(|w| point_to_segment_distance(pt, w[0], w[1]))
                .fold(f64::INFINITY, f64::min)
        };
        for i in 0..=200 {
            let t_spike = 1.0e-4 * (i as f64 / 200.0);
            let p_spike = extreme.point_at(t_spike);
            let err_spike = dist_to_polyline(Point2::new(p_spike.x, p_spike.y));
            assert!(
                err_spike <= 0.01 + 1e-9,
                "true deviation at t={t_spike} exceeded 0.01 mm: {err_spike}"
            );
            let t_full = i as f64 / 200.0;
            let p_full = extreme.point_at(t_full);
            let err_full = dist_to_polyline(Point2::new(p_full.x, p_full.y));
            assert!(
                err_full <= 0.01 + 1e-9,
                "true deviation at t={t_full} exceeded 0.01 mm: {err_full}"
            );
        }

        // Unclamped uniform quadratic B-spline over domain [2.0, 4.0] must match endpoints & tol.
        let unclamped = cadio_model::NurbsCurve::new(
            2,
            vec![
                cadio_model::Point3::new(0.0, 0.0, 0.0),
                cadio_model::Point3::new(10.0, 25.0, 0.0),
                cadio_model::Point3::new(30.0, 25.0, 0.0),
                cadio_model::Point3::new(40.0, 0.0, 0.0),
            ],
            vec![1.0, 2.0, 0.5, 1.0],
            vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
        )
        .expect("unclamped rational B-spline");
        let [u0, u1] = unclamped.domain();
        let uflat = flatten_nurbs_curve_2d(&unclamped, 0.02);
        assert!(uflat.max_achieved_error <= 0.02);
        let start = unclamped.point_at(u0);
        let end = unclamped.point_at(u1);
        assert!(
            uflat
                .points
                .first()
                .expect("start")
                .distance(Point2::new(start.x, start.y))
                < 1e-9
        );
        assert!(
            uflat
                .points
                .last()
                .expect("end")
                .distance(Point2::new(end.x, end.y))
                < 1e-9
        );

        // Disconnected C^-1 spline (internal knot multiplicity == degree + 1) must be rejected
        // rather than silently fabricating a diagonal bridge between disjoint spans.
        let disconnected = cadio_model::NurbsCurve {
            degree: 1,
            control: vec![
                cadio_model::Point3::new(0.0, 0.0, 0.0),
                cadio_model::Point3::new(1.0, 0.0, 0.0),
                cadio_model::Point3::new(10.0, 10.0, 0.0),
                cadio_model::Point3::new(11.0, 10.0, 0.0),
            ],
            weights: vec![1.0; 4],
            knots: vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0],
        };
        let dflat = flatten_nurbs_curve_2d(&disconnected, 0.01);
        assert!(
            !dflat.max_achieved_error.is_finite(),
            "disconnected C^-1 NURBS must report infinite error instead of fabricating a bridge"
        );
    }
}
