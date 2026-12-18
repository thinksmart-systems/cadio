//! 2D sketch pattern, 3D-to-sketch projection, trim, and mirror operations.

use super::*;

/// Generate `count - 1` linearly stepped copies of `points` along `direction` by `spacing`.
pub fn pattern_points_linear(
    points: &[Point2],
    direction: [f64; 2],
    count: usize,
    spacing: f64,
) -> Result<Vec<Vec<Point2>>, String> {
    if count < 2 {
        return Err("linear sketch pattern requires `count` of at least 2".to_owned());
    }
    if !spacing.is_finite() || spacing.abs() <= 1e-9 {
        return Err("linear sketch pattern `spacing` must be finite and non-zero".to_owned());
    }
    if !direction[0].is_finite() || !direction[1].is_finite() {
        return Err("linear sketch pattern `direction` must be finite".to_owned());
    }
    let dir = normalized(Point2::new(direction[0], direction[1]))
        .ok_or_else(|| "linear sketch pattern `direction` must be non-zero".to_owned())?;
    let mut out = Vec::with_capacity(count - 1);
    for step in 1..count {
        let offset = scale(dir, spacing * step as f64);
        let shifted = points
            .iter()
            .map(|&p| Point2::new(clean_zero(p.x + offset.x), clean_zero(p.y + offset.y)))
            .collect();
        out.push(shifted);
    }
    Ok(out)
}

/// Generate `count - 1` circularly stepped copies of `points` rotated around `center`.
pub fn pattern_points_circular(
    points: &[Point2],
    center: [f64; 2],
    count: usize,
    angle_degrees: f64,
) -> Result<Vec<Vec<Point2>>, String> {
    if count < 2 {
        return Err("circular sketch pattern requires `count` of at least 2".to_owned());
    }
    if !center[0].is_finite() || !center[1].is_finite() {
        return Err("circular sketch pattern `center` must be finite".to_owned());
    }
    if !angle_degrees.is_finite() || angle_degrees.abs() <= 1e-9 {
        return Err(
            "circular sketch pattern `angle_degrees` must be finite and non-zero".to_owned(),
        );
    }
    let step_deg = if (angle_degrees.abs() - 360.0).abs() <= 1e-6 {
        angle_degrees / (count as f64)
    } else {
        angle_degrees / ((count - 1) as f64)
    };
    let mut out = Vec::with_capacity(count - 1);
    for step in 1..count {
        let theta = (step_deg * step as f64).to_radians();
        let (s, c) = theta.sin_cos();
        let rotated = points
            .iter()
            .map(|&p| {
                let dx = p.x - center[0];
                let dy = p.y - center[1];
                Point2::new(
                    clean_zero(center[0] + dx * c - dy * s),
                    clean_zero(center[1] + dx * s + dy * c),
                )
            })
            .collect();
        out.push(rotated);
    }
    Ok(out)
}

/// Projected 3D geometry reference in sketch plane `(u, v)` coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProjectedReference {
    ProjectedSegment {
        #[schemars(with = "Point2Schema")]
        a: Point2,
        #[schemars(with = "Point2Schema")]
        b: Point2,
    },
    ProjectedCircle {
        #[schemars(with = "Point2Schema")]
        center: Point2,
        radius: f64,
    },
}

fn vec3_is_finite(v: [f64; 3]) -> bool {
    v[0].is_finite() && v[1].is_finite() && v[2].is_finite()
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(v: [f64; 3], s: f64) -> [f64; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize3(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = dot3(v, v).sqrt();
    if !len.is_finite() || len <= 1e-12 {
        None
    } else {
        Some([v[0] / len, v[1] / len, v[2] / len])
    }
}

fn plane_frame_axes(u_axis: [f64; 3], v_axis: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let u = normalize3(u_axis).unwrap_or([1.0, 0.0, 0.0]);
    let v = normalize3(sub3(v_axis, scale3(u, dot3(v_axis, u))))
        .or_else(|| normalize3(v_axis))
        .unwrap_or([0.0, 1.0, 0.0]);
    (u, v)
}

fn project_point_with_axes(origin: [f64; 3], u: [f64; 3], v: [f64; 3], p: [f64; 3]) -> Point2 {
    let d = sub3(p, origin);
    Point2::new(clean_zero(dot3(d, u)), clean_zero(dot3(d, v)))
}

/// Project a 3D line segment `[p0, p1]` onto the sketch plane defined by `(origin, u_axis, v_axis)`.
pub fn project_3d_line_to_sketch(
    origin: [f64; 3],
    u_axis: [f64; 3],
    v_axis: [f64; 3],
    p0: [f64; 3],
    p1: [f64; 3],
) -> ProjectedReference {
    let (u, v) = plane_frame_axes(u_axis, v_axis);
    ProjectedReference::ProjectedSegment {
        a: project_point_with_axes(origin, u, v, p0),
        b: project_point_with_axes(origin, u, v, p1),
    }
}

/// Project a 3D circle onto the sketch plane when its axis is coplanar/parallel to the plane normal,
/// returning `ProjectedReference::ProjectedCircle` ready for `ArcTarget::ProjectedCircle`.
pub fn project_3d_circle_to_sketch(
    origin: [f64; 3],
    u_axis: [f64; 3],
    v_axis: [f64; 3],
    center: [f64; 3],
    axis: [f64; 3],
    radius: f64,
) -> Option<ProjectedReference> {
    if !radius.is_finite()
        || radius <= 0.0
        || !vec3_is_finite(origin)
        || !vec3_is_finite(u_axis)
        || !vec3_is_finite(v_axis)
        || !vec3_is_finite(center)
        || !vec3_is_finite(axis)
    {
        return None;
    }
    let u = normalize3(u_axis)?;
    let v = normalize3(sub3(v_axis, scale3(u, dot3(v_axis, u))))?;
    let plane_normal = normalize3(cross3(u, v))?;
    let circle_axis = normalize3(axis)?;
    if dot3(circle_axis, plane_normal).abs() < 0.999 {
        return None;
    }
    let projected_center = project_point_with_axes(origin, u, v, center);
    point_is_finite(projected_center).then_some(ProjectedReference::ProjectedCircle {
        center: projected_center,
        radius,
    })
}

/// Trim the portion of segment `(seg_a, seg_b)` closest to `pick` between adjacent intersections
/// with `cutters`, returning the surviving 2D sub-segments in order.
pub fn trim_segment_at_intersections(
    seg_a: Point2,
    seg_b: Point2,
    cutters: &[(Point2, Point2)],
    pick: Point2,
) -> Vec<(Point2, Point2)> {
    if !point_is_finite(seg_a) || !point_is_finite(seg_b) || !point_is_finite(pick) {
        return Vec::new();
    }
    let d1 = sub(seg_b, seg_a);
    let len_sq = dot(d1, d1);
    if !len_sq.is_finite() || len_sq <= 1e-12 {
        return Vec::new();
    }

    let mut cuts: Vec<f64> = Vec::new();
    for &(c0, c1) in cutters {
        if !point_is_finite(c0) || !point_is_finite(c1) {
            continue;
        }
        let d2 = sub(c1, c0);
        let denom = cross(d1, d2);
        if denom.abs() <= 1e-12 {
            continue;
        }
        let delta = sub(c0, seg_a);
        let t = cross(delta, d2) / denom;
        let s = cross(delta, d1) / denom;
        if (-1e-9..=1.0 + 1e-9).contains(&s) && (1e-6..=1.0 - 1e-6).contains(&t) {
            cuts.push(t);
        }
    }
    cuts.sort_by(|a, b| a.total_cmp(b));
    cuts.dedup_by(|a, b| (*a - *b).abs() <= 1e-6);

    if cuts.is_empty() {
        return vec![(seg_a, seg_b)];
    }

    let t_pick = (dot(sub(pick, seg_a), d1) / len_sq).clamp(0.0, 1.0);
    let mut bounds = Vec::with_capacity(cuts.len() + 2);
    bounds.push(0.0);
    bounds.extend(cuts);
    bounds.push(1.0);

    let trim_idx = bounds
        .windows(2)
        .position(|w| t_pick <= w[1] + 1e-12)
        .unwrap_or(bounds.len() - 2);
    let t_lo = bounds[trim_idx];
    let t_hi = bounds[trim_idx + 1];

    let clean_pt = |p: Point2| Point2::new(clean_zero(p.x), clean_zero(p.y));
    let mut out = Vec::new();
    if t_lo > 1e-6 {
        out.push((clean_pt(seg_a), clean_pt(add(seg_a, scale(d1, t_lo)))));
    }
    if t_hi < 1.0 - 1e-6 {
        out.push((clean_pt(add(seg_a, scale(d1, t_hi))), clean_pt(seg_b)));
    }
    out
}

/// Mirror 2D `points` across the infinite line passing through `a` and `b`.
pub fn mirror_points_across_line(points: &[Point2], a: Point2, b: Point2) -> Vec<Point2> {
    if !point_is_finite(a) || !point_is_finite(b) {
        return points.to_vec();
    }
    let Some(dir) = normalized(sub(b, a)) else {
        return points.to_vec();
    };
    points
        .iter()
        .map(|&p| {
            if !point_is_finite(p) {
                return p;
            }
            let proj = add(a, scale(dir, dot(sub(p, a), dir)));
            let reflected = sub(scale(proj, 2.0), p);
            Point2::new(clean_zero(reflected.x), clean_zero(reflected.y))
        })
        .collect()
}
