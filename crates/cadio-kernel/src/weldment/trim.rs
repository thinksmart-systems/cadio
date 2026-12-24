//! Planar miter and butt member trimming.

use std::collections::BTreeMap;

use cadio_model::commands::WeldMemberParams;
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Plane,
    Point2, Point3, Profile, Segment, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3,
    Vertex,
};

use crate::capability::{BooleanOperation, Limit};
use crate::classify::{PointLocation, classify_point};
use crate::error::KernelError;
use crate::extrude::extrude_on;
use crate::fuse::{FuseOptions, general_fuse_with_options, split_solid_by_sheet};

use super::shell_utils::{body_aabb, keep_shell_containing_anchor};

/// Build the exact closed manifold B-Rep [`Body`] for a structural weldment member
/// from `params` (effective spine, local frame, and 2D profile / annular arc reconstruction).
pub fn build_weld_member_body(
    params: &WeldMemberParams,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    params.validate().map_err(|_| KernelError::Degenerate {
        what: "invalid weld member parameters",
    })?;
    let start = Point3::new(params.start[0], params.start[1], params.start[2]);
    let end = Point3::new(params.end[0], params.end[1], params.end[2]);
    let spine = Vector3::from(end) - Vector3::from(start);
    let axis = spine.normalized().ok_or(KernelError::Degenerate {
        what: "weld member spine has zero length",
    })?;

    let eff_start = Vector3::from(start) - axis * params.extend_start_mm;
    let eff_end = Vector3::from(end) + axis * params.extend_end_mm;
    let total_len = (eff_end - eff_start).length();
    if !total_len.is_finite() || total_len <= 1e-6 {
        return Err(KernelError::Degenerate {
            what: "weld member effective length must be positive",
        });
    }
    let mid_v = (eff_start + eff_end) * 0.5;
    let mid = Point3::new(mid_v.x, mid_v.y, mid_v.z);
    let half = 0.5 * total_len;

    let (u_axis, _v_axis) = member_local_frame(axis, params.x_axis, params.roll_deg);
    let plane = Plane::new(mid, axis, u_axis);
    let model_profile = build_member_profile(params)?;

    extrude_on(
        &model_profile,
        plane,
        Limit::offset(half),
        Limit::offset(half),
        tolerance,
    )
}

fn build_member_profile(params: &WeldMemberParams) -> Result<Profile, KernelError> {
    if let (Some(ro), Some(ri)) = (params.circle_radius, params.inner_radius) {
        let inner_pts = [
            Point2::new(ri, 0.0),
            Point2::new(0.0, -ri),
            Point2::new(-ri, 0.0),
            Point2::new(0.0, ri),
        ];
        let d = ri * std::f64::consts::FRAC_1_SQRT_2;
        let inner_mids = [
            Point2::new(d, -d),
            Point2::new(-d, -d),
            Point2::new(-d, d),
            Point2::new(d, d),
        ];
        let mut hole = Vec::with_capacity(4);
        for i in 0..4 {
            let seg = Segment::arc_through(inner_pts[i], inner_mids[i], inner_pts[(i + 1) % 4])
                .map_err(|_| KernelError::Degenerate {
                    what: "invalid annular inner bore arc",
                })?;
            hole.push(seg);
        }
        return Ok(Profile::circle(ro).with_holes(vec![hole]));
    }
    if let Some(r) = params.circle_radius {
        return Ok(Profile::circle(r));
    }

    let pts = &params.points;
    let mut segments = Vec::with_capacity(pts.len());
    for i in 0..pts.len() {
        let from = Point2::new(pts[i][0], pts[i][1]);
        let to = Point2::new(pts[(i + 1) % pts.len()][0], pts[(i + 1) % pts.len()][1]);
        let seg = match params.arcs.iter().find(|a| a.after == i) {
            Some(arc) => {
                Segment::arc_through(from, Point2::new(arc.through[0], arc.through[1]), to)
                    .map_err(|_| KernelError::Degenerate {
                        what: "invalid weld member profile arc",
                    })?
            }
            None => Segment::Line { from, to },
        };
        segments.push(seg);
    }
    let mut prof = Profile::from_segments(segments);
    if !params.holes.is_empty() {
        let hole_loops: Vec<Vec<Segment>> = params
            .holes
            .iter()
            .map(|hole| {
                (0..hole.len())
                    .map(|i| {
                        let from = Point2::new(hole[i][0], hole[i][1]);
                        let to = Point2::new(
                            hole[(i + 1) % hole.len()][0],
                            hole[(i + 1) % hole.len()][1],
                        );
                        Segment::Line { from, to }
                    })
                    .collect()
            })
            .collect();
        prof = prof.with_holes(hole_loops);
    }
    Ok(prof)
}

/// Compute the exact bisecting miter plane `(origin, normal)` for two coplanar members meeting
/// at `vertex` along unit directions `dir_a` and `dir_b` (both pointing away from `vertex`, or
/// both pointing toward `vertex`).
///
/// The returned normal points toward the `dir_a` half-space (`normal.dot(dir_a) > 0`).
pub fn miter_bisecting_plane(
    vertex: Point3,
    dir_a: Vector3,
    dir_b: Vector3,
) -> Result<(Point3, Vector3), KernelError> {
    let ua = dir_a.normalized().ok_or(KernelError::Degenerate {
        what: "miter member direction A has zero length",
    })?;
    let ub = dir_b.normalized().ok_or(KernelError::Degenerate {
        what: "miter member direction B has zero length",
    })?;
    let dot = ua.dot(ub);
    if dot.abs() >= 1.0 - 1e-9 {
        return Err(KernelError::Degenerate {
            what: "collinear or opposing members have no unique miter bisecting plane",
        });
    }
    let normal = (ua - ub).normalized().ok_or(KernelError::Degenerate {
        what: "miter bisecting plane normal is degenerate",
    })?;
    Ok((vertex, normal))
}

/// Trim a structural member cleanly at a miter plane, retaining the side containing `keep_anchor`.
///
/// Guarantees a closed manifold solid passing [`crate::validate::validate`] with zero interference
/// across the miter plane.
pub fn trim_member_miter(
    member: &Body,
    plane_origin: Point3,
    plane_normal: Vector3,
    keep_anchor: Point3,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    trim_solid_by_plane(member, plane_origin, plane_normal, keep_anchor, tolerance)
}

/// Trim two coplanar structural members at their shared bisecting miter plane.
///
/// `dir_a` and `dir_b` point along each member away from `vertex`; `anchor_a` and `anchor_b`
/// are points inside the kept portions of `member_a` and `member_b` respectively.
#[allow(clippy::too_many_arguments)]
pub fn trim_miter_pair(
    member_a: &Body,
    member_b: &Body,
    vertex: Point3,
    dir_a: Vector3,
    dir_b: Vector3,
    anchor_a: Point3,
    anchor_b: Point3,
    tolerance: Tolerance,
) -> Result<(Body, Body), KernelError> {
    let (origin, normal) = miter_bisecting_plane(vertex, dir_a, dir_b)?;
    let trimmed_a = trim_member_miter(member_a, origin, normal, anchor_a, tolerance)?;
    let trimmed_b = trim_member_miter(member_b, origin, normal, anchor_b, tolerance)?;
    Ok((trimmed_a, trimmed_b))
}

/// Compute the required raw stock extensions `(extend_a_start, extend_a_end, extend_b_start, extend_b_end)`
/// for two mating structural members meeting at a miter corner, derived from their cross-section
/// bounding radii and the joint half-angle.
pub fn required_miter_stock_extensions(
    a: &WeldMemberParams,
    b: &WeldMemberParams,
) -> Option<([bool; 2], f64, [bool; 2], f64)> {
    let a0 = Point3::new(a.start[0], a.start[1], a.start[2]);
    let a1 = Point3::new(a.end[0], a.end[1], a.end[2]);
    let b0 = Point3::new(b.start[0], b.start[1], b.start[2]);
    let b1 = Point3::new(b.end[0], b.end[1], b.end[2]);

    let pairs = [
        (true, true, a0, a1, b0, b1, a0.distance(b0)),
        (true, false, a0, a1, b1, b0, a0.distance(b1)),
        (false, true, a1, a0, b0, b1, a1.distance(b0)),
        (false, false, a1, a0, b1, b0, a1.distance(b1)),
    ];
    let &(a_is_start, b_is_start, _a_near, a_far, _b_near, b_far, gap) =
        pairs.iter().min_by(|x, y| x.6.total_cmp(&y.6))?;

    let dir_a = (Vector3::from(a_far) - Vector3::from(_a_near)).normalized()?;
    let dir_b = (Vector3::from(b_far) - Vector3::from(_b_near)).normalized()?;
    let half_angle = 0.5 * dir_a.dot(dir_b).clamp(-1.0, 1.0).acos();
    let tan_half = half_angle.tan().max(0.05);

    let r_a = member_bounding_radius(a);
    let r_b = member_bounding_radius(b);
    let pad_a = (r_a * 1.5 / tan_half + 0.5 * gap + 5.0).max(r_a * 2.0 + 5.0);
    let pad_b = (r_b * 1.5 / tan_half + 0.5 * gap + 5.0).max(r_b * 2.0 + 5.0);

    Some((
        [a_is_start, !a_is_start],
        pad_a,
        [b_is_start, !b_is_start],
        pad_b,
    ))
}

fn member_bounding_radius(m: &WeldMemberParams) -> f64 {
    if let Some(r) = m.circle_radius {
        return r;
    }
    m.points
        .iter()
        .map(|p| p[0].hypot(p[1]))
        .fold(0.0_f64, f64::max)
}

/// Compute the 3D spine endpoints, local `+X` axis, and 2D triangular outline `(start, end, x_axis, points)`
/// for a structural gusset plate at `corner` extending `leg_a` along `dir_a` and `leg_b` along `dir_b`.
pub fn gusset_plate_spec(
    corner: [f64; 3],
    dir_a: [f64; 3],
    dir_b: [f64; 3],
    leg_a: f64,
    leg_b: f64,
    thickness: f64,
) -> ([f64; 3], [f64; 3], [f64; 3], Vec<[f64; 2]>) {
    let ua = Vector3::new(dir_a[0], dir_a[1], dir_a[2])
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    let ub = Vector3::new(dir_b[0], dir_b[1], dir_b[2])
        .normalized()
        .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
    let n = ua
        .cross(ub)
        .normalized()
        .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let v = n
        .cross(ua)
        .normalized()
        .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
    let half_t = 0.5 * thickness;
    let start = [
        corner[0] - n.x * half_t,
        corner[1] - n.y * half_t,
        corner[2] - n.z * half_t,
    ];
    let end = [
        corner[0] + n.x * half_t,
        corner[1] + n.y * half_t,
        corner[2] + n.z * half_t,
    ];
    let b_u = ub.dot(ua) * leg_b;
    let b_v = ub.dot(v) * leg_b;
    let points = vec![[0.0, 0.0], [leg_a, 0.0], [b_u, b_v]];
    (start, end, [ua.x, ua.y, ua.z], points)
}

/// Compute rectangular plate (`PLATE` / `END_CAP`) spine endpoints and 2D profile loop
/// from a center, extrusion normal, width, height, and thickness.
pub fn rect_plate_spec(
    center: [f64; 3],
    normal: [f64; 3],
    width: f64,
    height: f64,
    thickness: f64,
) -> ([f64; 3], [f64; 3], Vec<[f64; 2]>) {
    let n = Vector3::new(normal[0], normal[1], normal[2])
        .normalized()
        .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let end = [
        center[0] + n.x * thickness,
        center[1] + n.y * thickness,
        center[2] + n.z * thickness,
    ];
    let hx = 0.5 * width;
    let hy = 0.5 * height;
    let points = vec![[-hx, -hy], [hx, -hy], [hx, hy], [-hx, hy]];
    (center, end, points)
}

/// Deterministic orthonormal cross-section frame `(u, v)` perpendicular to unit `axis`.
pub fn member_local_frame(
    axis: Vector3,
    explicit_x: Option<[f64; 3]>,
    roll_deg: f64,
) -> (Vector3, Vector3) {
    let base_u = if let Some(x) = explicit_x {
        let xv = Vector3::new(x[0], x[1], x[2]);
        let proj = xv - axis * xv.dot(axis);
        proj.normalized()
    } else {
        None
    };

    let u0 = base_u.unwrap_or_else(|| {
        if axis.z.abs() < 0.99 {
            let up = Vector3::new(0.0, 0.0, 1.0);
            let v_up = (up - axis * up.dot(axis))
                .normalized()
                .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            v_up.cross(axis)
                .normalized()
                .unwrap_or(Vector3::new(1.0, 0.0, 0.0))
        } else {
            let x = Vector3::new(1.0, 0.0, 0.0);
            let proj = x - axis * x.dot(axis);
            proj.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0))
        }
    });
    let v0 = axis
        .cross(u0)
        .normalized()
        .unwrap_or(Vector3::new(0.0, 1.0, 0.0));

    if roll_deg.abs() <= 1e-12 {
        return (u0, v0);
    }
    let (s, c) = roll_deg.to_radians().sin_cos();
    let u = (u0 * c + v0 * s).normalized().unwrap_or(u0);
    let v = axis.cross(u).normalized().unwrap_or(v0);
    (u, v)
}

/// Infer the shared miter corner `(vertex, dir_a, dir_b, anchor_a, anchor_b)` for two mating
/// structural members, shifting each keep-anchor into its solid cross-section material.
pub fn infer_miter_pair_anchors(
    a: &WeldMemberParams,
    b: &WeldMemberParams,
) -> Result<(Point3, Vector3, Vector3, Point3, Point3), KernelError> {
    let a0 = Point3::new(a.start[0], a.start[1], a.start[2]);
    let a1 = Point3::new(a.end[0], a.end[1], a.end[2]);
    let b0 = Point3::new(b.start[0], b.start[1], b.start[2]);
    let b1 = Point3::new(b.end[0], b.end[1], b.end[2]);

    let pairs = [
        (a0, a1, b0, b1, a0.distance(b0)),
        (a0, a1, b1, b0, a0.distance(b1)),
        (a1, a0, b0, b1, a1.distance(b0)),
        (a1, a0, b1, b0, a1.distance(b1)),
    ];
    let Some(&(a_near, a_far, b_near, b_far, _)) = pairs.iter().min_by(|x, y| x.4.total_cmp(&y.4))
    else {
        return Err(KernelError::Degenerate {
            what: "unable to determine miter corner between members",
        });
    };

    let vertex = Point3::new(
        0.5 * (a_near.x + b_near.x),
        0.5 * (a_near.y + b_near.y),
        0.5 * (a_near.z + b_near.z),
    );
    let dir_a = (Vector3::from(a_far) - Vector3::from(vertex))
        .normalized()
        .ok_or(KernelError::Degenerate {
            what: "degenerate member A direction for miter",
        })?;
    let dir_b = (Vector3::from(b_far) - Vector3::from(vertex))
        .normalized()
        .ok_or(KernelError::Degenerate {
            what: "degenerate member B direction for miter",
        })?;
    let anchor_a = member_solid_anchor(
        a,
        Point3::new(
            0.5 * (vertex.x + a_far.x),
            0.5 * (vertex.y + a_far.y),
            0.5 * (vertex.z + a_far.z),
        ),
    );
    let anchor_b = member_solid_anchor(
        b,
        Point3::new(
            0.5 * (vertex.x + b_far.x),
            0.5 * (vertex.y + b_far.y),
            0.5 * (vertex.z + b_far.z),
        ),
    );
    Ok((vertex, dir_a, dir_b, anchor_a, anchor_b))
}

/// Automatically infer the bisecting miter plane and solid keep-anchors for `member_a` and
/// `member_b`, trimming `member_a` (and `member_b` when `trim_both` is true).
#[allow(clippy::too_many_arguments)]
pub fn trim_miter_pair_from_members(
    member_a: &Body,
    params_a: &WeldMemberParams,
    member_b: &Body,
    params_b: &WeldMemberParams,
    explicit_anchor_a: Option<Point3>,
    trim_both: bool,
    tolerance: Tolerance,
) -> Result<(Body, Option<Body>), KernelError> {
    let (vertex, dir_a, dir_b, anchor_a, anchor_b) = infer_miter_pair_anchors(params_a, params_b)?;
    let keep_a = explicit_anchor_a.unwrap_or(anchor_a);
    let (origin, normal) = miter_bisecting_plane(vertex, dir_a, dir_b)?;
    let trimmed_a = trim_member_miter(member_a, origin, normal, keep_a, tolerance)?;
    let trimmed_b = if trim_both {
        Some(trim_member_miter(
            member_b, origin, normal, anchor_b, tolerance,
        )?)
    } else {
        None
    };
    Ok((trimmed_a, trimmed_b))
}

/// Infer a solid `keep_anchor` on the positive side of `(plane_origin, plane_normal)` for a
/// structural member or arbitrary solid body.
pub fn infer_member_keep_anchor(
    body: &Body,
    plane_origin: Point3,
    plane_normal: Vector3,
    meta: Option<&WeldMemberParams>,
) -> Result<Point3, KernelError> {
    let unit_n = plane_normal.normalized().ok_or(KernelError::Degenerate {
        what: "trim plane normal must be finite and non-zero",
    })?;
    if let Some(m) = meta {
        let s = Point3::new(m.start[0], m.start[1], m.start[2]);
        let e = Point3::new(m.end[0], m.end[1], m.end[2]);
        let ds = (Vector3::from(s) - Vector3::from(plane_origin)).dot(unit_n);
        let de = (Vector3::from(e) - Vector3::from(plane_origin)).dot(unit_n);
        if ds > de && ds > 1e-6 {
            return Ok(member_solid_anchor(m, s));
        }
        if de > 1e-6 {
            return Ok(member_solid_anchor(m, e));
        }
    }
    body.vertices
        .iter()
        .max_by(|a, b| {
            let da = (Vector3::from(a.point) - Vector3::from(plane_origin)).dot(unit_n);
            let db = (Vector3::from(b.point) - Vector3::from(plane_origin)).dot(unit_n);
            da.total_cmp(&db)
        })
        .map(|v| v.point)
        .ok_or(KernelError::Degenerate {
            what: "body has no vertices to infer keep_anchor",
        })
}

/// Infer a solid `keep_anchor` near the far end of `member` away from `target` for saddle coping.
pub fn infer_cope_keep_anchor(
    member: &WeldMemberParams,
    target: &Body,
) -> Result<Point3, KernelError> {
    let m0 = Point3::new(member.start[0], member.start[1], member.start[2]);
    let m1 = Point3::new(member.end[0], member.end[1], member.end[2]);
    if target.vertices.is_empty() {
        return Err(KernelError::Degenerate {
            what: "target body has no vertices",
        });
    }
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for v in &target.vertices {
        min[0] = min[0].min(v.point.x);
        min[1] = min[1].min(v.point.y);
        min[2] = min[2].min(v.point.z);
        max[0] = max[0].max(v.point.x);
        max[1] = max[1].max(v.point.y);
        max[2] = max[2].max(v.point.z);
    }
    let target_center = Point3::new(
        0.5 * (min[0] + max[0]),
        0.5 * (min[1] + max[1]),
        0.5 * (min[2] + max[2]),
    );
    let (near, far) = if m0.distance(target_center) <= m1.distance(target_center) {
        (m0, m1)
    } else {
        (m1, m0)
    };
    let dir = (Vector3::from(far) - Vector3::from(near))
        .normalized()
        .ok_or(KernelError::Degenerate {
            what: "degenerate member spine for cope",
        })?;
    let len = near.distance(far);
    let p = Vector3::from(near) + dir * (len * 0.85);
    Ok(member_solid_anchor(member, Point3::new(p.x, p.y, p.z)))
}

/// Shift a centerline point into the solid cross-section material of a structural member
/// (critical for hollow tubes where the centerline itself lies in the interior void bore).
fn member_solid_anchor(member: &WeldMemberParams, centerline_pt: Point3) -> Point3 {
    let spine = Vector3::new(
        member.end[0] - member.start[0],
        member.end[1] - member.start[1],
        member.end[2] - member.start[2],
    );
    let Some(axis) = spine.normalized() else {
        return centerline_pt;
    };
    let (u, v) = member_local_frame(axis, member.x_axis, member.roll_deg);
    let (ox, oy) = profile_interior_offset_2d(member);
    let p = Vector3::from(centerline_pt) + u * ox + v * oy;
    Point3::new(p.x, p.y, p.z)
}

fn profile_interior_offset_2d(member: &WeldMemberParams) -> (f64, f64) {
    if let (Some(ro), Some(ri)) = (member.circle_radius, member.inner_radius) {
        return (0.5 * (ro + ri), 0.0);
    }
    if member.circle_radius.is_some() {
        return (0.0, 0.0);
    }
    if let Some(hole) = member.holes.first()
        && !member.points.is_empty()
        && !hole.is_empty()
    {
        let outer_max_x = member
            .points
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max);
        let inner_max_x = hole.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        if outer_max_x.is_finite() && inner_max_x.is_finite() && outer_max_x > inner_max_x {
            return (0.5 * (outer_max_x + inner_max_x), 0.0);
        }
    }
    if member.points.len() >= 3 {
        if point_in_polygon_2d(0.0, 0.0, &member.points) {
            return (0.0, 0.0);
        }
        // Fallback for non-origin-containing open sections (e.g. angle iron / C-channel):
        // sample slightly inward from the first edge midpoint along the CCW left normal.
        let p0 = member.points[0];
        let p1 = member.points[1];
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let len = dx.hypot(dy);
        if len > 1e-9 {
            let mx = 0.5 * (p0[0] + p1[0]);
            let my = 0.5 * (p0[1] + p1[1]);
            let nx = -dy / len;
            let ny = dx / len;
            for step in [0.5, 0.25, 0.1, 1.0] {
                let cx = mx + nx * step;
                let cy = my + ny * step;
                if point_in_polygon_2d(cx, cy, &member.points) {
                    return (cx, cy);
                }
            }
        }
    }
    (0.0, 0.0)
}

fn point_in_polygon_2d(x: f64, y: f64, poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.saturating_sub(1);
    for i in 0..n {
        let xi = poly[i][0];
        let yi = poly[i][1];
        let xj = poly[j][0];
        let yj = poly[j][1];
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Trim a secondary structural member flush against a primary member's planar outer face,
/// retaining the side containing `keep_anchor`.
pub fn trim_member_butt(
    member: &Body,
    plane_origin: Point3,
    plane_normal: Vector3,
    keep_anchor: Point3,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    trim_solid_by_plane(member, plane_origin, plane_normal, keep_anchor, tolerance)
}

/// Infer the planar butt-trim plane `(plane_origin, plane_normal, is_start_end)` where a
/// secondary member (`member_start -> member_end`) meets a planar outer face of `target`.
///
/// Casts a ray from `ray_origin` (or a default point 75% along the member away from `target`)
/// back toward the mating end and selects the closest planar face of `target` facing toward the
/// retained portion of the member.
pub fn infer_butt_plane(
    member_start: Point3,
    member_end: Point3,
    target: &Body,
    ray_origin: Option<Point3>,
    tolerance: Tolerance,
) -> Result<(Point3, Vector3, bool), KernelError> {
    let target_aabb = body_aabb(target, tolerance).ok_or(KernelError::Degenerate {
        what: "target body has no measurable bounding box for butt trim",
    })?;
    let target_center = Point3::new(
        0.5 * (target_aabb.min.x + target_aabb.max.x),
        0.5 * (target_aabb.min.y + target_aabb.max.y),
        0.5 * (target_aabb.min.z + target_aabb.max.z),
    );

    let (near, far, is_start_end) =
        if member_start.distance(target_center) <= member_end.distance(target_center) {
            (member_start, member_end, true)
        } else {
            (member_end, member_start, false)
        };
    let dir_away = (Vector3::from(far) - Vector3::from(near))
        .normalized()
        .ok_or(KernelError::Degenerate {
            what: "degenerate member spine for butt trim",
        })?;
    let len = near.distance(far);
    let origin_pt = ray_origin.unwrap_or_else(|| {
        let p = Vector3::from(near) + dir_away * (len * 0.75);
        Point3::new(p.x, p.y, p.z)
    });

    // Cast ray from `origin_pt` toward `near` (along `-dir_away`) against planar faces of `target`
    // facing toward the retained half (`outward_n.dot(dir_away) > 0.1`).
    let ray_origin_v = Vector3::from(origin_pt);
    let ray_dir = dir_away * -1.0;
    let vertex_map: BTreeMap<EntityId, Point3> =
        target.vertices.iter().map(|v| (v.id, v.point)).collect();
    let edge_map: BTreeMap<EntityId, [EntityId; 2]> =
        target.edges.iter().map(|e| (e.id, e.vertices)).collect();

    let mut best_hit: Option<(f64, Point3, Vector3)> = None;
    for shell in &target.shells {
        for face in &shell.faces {
            let Some(SurfaceDef::Plane { origin, normal }) = target.surface(face.surface) else {
                continue;
            };
            let Some(unit_n) = normal.normalized() else {
                continue;
            };
            let outward_n = match face.sense {
                Sense::Forward => unit_n,
                Sense::Reversed => unit_n * -1.0,
            };
            let denom = outward_n.dot(ray_dir);
            if denom >= -0.1 {
                // Face does not face toward the retained side of `member`.
                continue;
            }
            let t = (Vector3::from(*origin) - ray_origin_v).dot(outward_n) / denom;
            if !t.is_finite() || t <= 1e-6 || t >= len * 1.5 {
                continue;
            }
            let hit = ray_origin_v + ray_dir * t;
            // Check hit point lies within face AABB (padded slightly for grazing contact).
            if !point_in_face_aabb(hit, face, &edge_map, &vertex_map, 2.0) {
                continue;
            }
            if best_hit.as_ref().is_none_or(|(best_t, _, _)| t < *best_t) {
                best_hit = Some((t, *origin, outward_n));
            }
        }
    }

    let (_, plane_origin, plane_normal) = best_hit.ok_or(KernelError::Degenerate {
        what: "no planar outer face on target intersects member spine for butt trim",
    })?;
    Ok((plane_origin, plane_normal, is_start_end))
}

/// Automatically infer the mating planar butt face on `target` and trim `member` flush against it.
///
/// Returns `(trimmed_body, is_start_end)` where `is_start_end` indicates whether the trimmed end
/// is `member_start` (`true`) or `member_end` (`false`).
pub fn trim_member_butt_to_body(
    member: &Body,
    member_start: Point3,
    member_end: Point3,
    target: &Body,
    keep_anchor: Option<Point3>,
    tolerance: Tolerance,
) -> Result<(Body, bool), KernelError> {
    let (plane_origin, plane_normal, is_start_end) =
        infer_butt_plane(member_start, member_end, target, keep_anchor, tolerance)?;
    let anchor = match keep_anchor {
        Some(a) => a,
        None => {
            let (near, far) = if is_start_end {
                (member_start, member_end)
            } else {
                (member_end, member_start)
            };
            let dir_away = (Vector3::from(far) - Vector3::from(near))
                .normalized()
                .ok_or(KernelError::Degenerate {
                    what: "degenerate member spine for butt trim",
                })?;
            let p75 = Vector3::from(near) + dir_away * (near.distance(far) * 0.75);
            let candidate = Point3::new(p75.x, p75.y, p75.z);
            let signed = (Vector3::from(candidate) - Vector3::from(plane_origin)).dot(plane_normal);
            if signed > tolerance.linear()
                && matches!(
                    classify_point(member, candidate, tolerance),
                    Ok(PointLocation::Inside)
                )
            {
                candidate
            } else {
                member
                    .vertices
                    .iter()
                    .max_by(|a, b| {
                        let da = (Vector3::from(a.point) - Vector3::from(plane_origin))
                            .dot(plane_normal);
                        let db = (Vector3::from(b.point) - Vector3::from(plane_origin))
                            .dot(plane_normal);
                        da.total_cmp(&db)
                    })
                    .map(|v| v.point)
                    .ok_or(KernelError::Degenerate {
                        what: "member has no vertices to infer keep_anchor for butt trim",
                    })?
            }
        }
    };
    let trimmed = trim_member_butt(member, plane_origin, plane_normal, anchor, tolerance)?;
    Ok((trimmed, is_start_end))
}

fn point_in_face_aabb(
    pt: Vector3,
    face: &Face,
    edge_map: &BTreeMap<EntityId, [EntityId; 2]>,
    vertex_map: &BTreeMap<EntityId, Point3>,
    pad: f64,
) -> bool {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut any = false;
    for lp in &face.loops {
        for ce in &lp.coedges {
            if let Some(&[v0, v1]) = edge_map.get(&ce.edge) {
                for vid in [v0, v1] {
                    if let Some(&p) = vertex_map.get(&vid) {
                        any = true;
                        min[0] = min[0].min(p.x);
                        min[1] = min[1].min(p.y);
                        min[2] = min[2].min(p.z);
                        max[0] = max[0].max(p.x);
                        max[1] = max[1].max(p.y);
                        max[2] = max[2].max(p.z);
                    }
                }
            }
        }
    }
    if !any {
        return false;
    }
    pt.x >= min[0] - pad
        && pt.x <= max[0] + pad
        && pt.y >= min[1] - pad
        && pt.y <= max[1] + pad
        && pt.z >= min[2] - pad
        && pt.z <= max[2] + pad
}

fn trim_solid_by_plane(
    member: &Body,
    plane_origin: Point3,
    plane_normal: Vector3,
    keep_anchor: Point3,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if member.kind != BodyKind::Solid || member.shells.iter().all(|s| s.faces.is_empty()) {
        return Err(KernelError::Degenerate {
            what: "member to trim must be a non-empty solid body",
        });
    }
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "tolerance must be finite and positive",
        });
    }
    let unit_n = plane_normal.normalized().ok_or(KernelError::Degenerate {
        what: "trim plane normal must be finite and non-zero",
    })?;

    let anchor_signed = (Vector3::from(keep_anchor) - Vector3::from(plane_origin)).dot(unit_n);
    if !anchor_signed.is_finite() || anchor_signed.abs() <= tolerance.linear() {
        return Err(KernelError::Degenerate {
            what: "keep_anchor lies on the trim plane and cannot disambiguate the kept half-space",
        });
    }
    let keep_normal = if anchor_signed > 0.0 {
        unit_n
    } else {
        unit_n * -1.0
    };

    let aabb = body_aabb(member, tolerance).ok_or(KernelError::Degenerate {
        what: "member has no measurable bounding box",
    })?;

    // Project all 8 AABB corners onto `keep_normal` relative to `plane_origin`.
    let corners = aabb_corners(aabb.min, aabb.max);
    let mut min_signed = f64::INFINITY;
    let mut max_signed = f64::NEG_INFINITY;
    for c in corners {
        let d = (Vector3::from(c) - Vector3::from(plane_origin)).dot(keep_normal);
        min_signed = min_signed.min(d);
        max_signed = max_signed.max(d);
    }

    if max_signed <= tolerance.linear() {
        return Err(KernelError::Degenerate {
            what: "trim plane removes the entire member",
        });
    }
    if min_signed >= -tolerance.linear() {
        crate::validate::validate(member).map_err(|error| KernelError::InvalidTopology {
            check: error.check(),
        })?;
        return Ok(member.clone());
    }

    let center = Point3::new(
        0.5 * (aabb.min.x + aabb.max.x),
        0.5 * (aabb.min.y + aabb.max.y),
        0.5 * (aabb.min.z + aabb.max.z),
    );
    let diag = aabb.min.distance(aabb.max).max(1.0);
    let half_extent = diag * 2.5;

    // Project AABB center onto the trim plane so the sheet/cutter tightly straddles the member.
    let center_offset = (Vector3::from(center) - Vector3::from(plane_origin)).dot(keep_normal);
    let plane_center = Vector3::from(center) - keep_normal * center_offset;
    let plane_center_pt = Point3::new(plane_center.x, plane_center.y, plane_center.z);

    // Strategy A: split_solid_by_sheet with an oversized planar sheet oriented toward `keep_normal`.
    let sheet = build_planar_sheet(plane_center_pt, keep_normal, half_extent, tolerance);
    if let Ok(split_res) = split_solid_by_sheet(member, &sheet, true, false, tolerance)
        && let Ok(kept) = keep_shell_containing_anchor(&split_res.body, keep_anchor, tolerance)
    {
        return Ok(kept);
    }

    // Strategy B: half-space box boolean removal on the discarded side (`-keep_normal`).
    let discard_dir = keep_normal * -1.0;
    let (u_axis, _v_axis) = cadio_model::CurveDef::basis(discard_dir);
    let box_center = plane_center + discard_dir * half_extent;
    let cutter_plane = Plane::new(
        Point3::new(box_center.x, box_center.y, box_center.z),
        discard_dir,
        u_axis,
    );
    let cutter = extrude_on(
        &Profile::rectangle(half_extent * 2.0, half_extent * 2.0),
        cutter_plane,
        Limit::offset(half_extent),
        Limit::offset(half_extent),
        tolerance,
    )?;

    let fuse_res = general_fuse_with_options(
        member,
        &cutter,
        BooleanOperation::Removal,
        FuseOptions::default(),
        tolerance,
    )?;
    keep_shell_containing_anchor(&fuse_res.body, keep_anchor, tolerance)
}

fn aabb_corners(min: Point3, max: Point3) -> [Point3; 8] {
    [
        Point3::new(min.x, min.y, min.z),
        Point3::new(max.x, min.y, min.z),
        Point3::new(min.x, max.y, min.z),
        Point3::new(max.x, max.y, min.z),
        Point3::new(min.x, min.y, max.z),
        Point3::new(max.x, min.y, max.z),
        Point3::new(min.x, max.y, max.z),
        Point3::new(max.x, max.y, max.z),
    ]
}

fn build_planar_sheet(
    origin: Point3,
    normal: Vector3,
    half_extent: f64,
    tolerance: Tolerance,
) -> Body {
    let (u_axis, v_axis) = cadio_model::CurveDef::basis(normal);
    let o = Vector3::from(origin);
    let corners = [
        o - u_axis * half_extent - v_axis * half_extent,
        o + u_axis * half_extent - v_axis * half_extent,
        o + u_axis * half_extent + v_axis * half_extent,
        o - u_axis * half_extent + v_axis * half_extent,
    ];

    let mut builder = Builder::new();
    let body_id = builder.id();
    let face_id = builder.id();
    let vertices: Vec<Vertex> = corners
        .iter()
        .map(|c| Vertex {
            id: builder.id(),
            point: Point3::new(c.x, c.y, c.z),
            tolerance,
        })
        .collect();

    let mut curves = Vec::with_capacity(4);
    let mut edges = Vec::with_capacity(4);
    let mut coedges = Vec::with_capacity(4);

    for i in 0..4 {
        let next = (i + 1) % 4;
        let start = vertices[i].point;
        let end = vertices[next].point;
        let dir = Vector3::from(end) - Vector3::from(start);
        let len = dir.length();
        let unit_dir = dir * (1.0 / len);
        let curve_ref = CurveRef(curves.len());
        curves.push(CurveDef::Line {
            origin: start,
            direction: unit_dir,
            length: len,
        });
        let edge_id = builder.id();
        edges.push(Edge {
            id: edge_id,
            vertices: [vertices[i].id, vertices[next].id],
            curve: curve_ref,
            tolerance,
        });
        coedges.push(Coedge {
            edge: edge_id,
            sense: Sense::Forward,
            pcurve: None,
        });
    }

    let surface = SurfaceDef::Plane { origin, normal };

    let face = Face {
        id: face_id,
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop::outer(coedges)],
        domain: Some(Domain::new(
            -half_extent,
            half_extent,
            -half_extent,
            half_extent,
        )),
        tolerance,
    };

    let mut body = Body {
        id: body_id,
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell::new(vec![face])],
        edges,
        vertices,
        surfaces: vec![surface],
        curves,
        tolerance,
    };
    crate::pcurve::fill_pcurves(&mut body);
    body
}

/// Reconstruct a canonical profile specification string (e.g. `"SHS 40x40x3"`, `"CHS 48.3x3.2"`)
/// from the member's stored dimensions, vertices, and holes so parameterized members reflect
/// updated `#[param]` values in cut-list and BOM reporting.
pub fn infer_profile_spec(params: &WeldMemberParams) -> String {
    let spec = params.profile_spec.as_str();
    if spec.starts_with("BAR D")
        && let Some(r) = params.circle_radius
        && params.inner_radius.is_none()
    {
        return format!("BAR D{}", fmt_profile_dim(2.0 * r));
    }
    if spec.starts_with("CHS ")
        && let (Some(ro), Some(ri)) = (params.circle_radius, params.inner_radius)
    {
        return format!(
            "CHS {}x{}",
            fmt_profile_dim(2.0 * ro),
            fmt_profile_dim(ro - ri)
        );
    }
    if (spec.starts_with("SHS ") || spec.starts_with("RHS "))
        && let Some(hole) = params.holes.first()
        && !hole.is_empty()
    {
        let prefix = if spec.starts_with("SHS ") {
            "SHS"
        } else {
            "RHS"
        };
        let pts = &params.points;
        let (w, h, r) = if pts.len() == 4 {
            (2.0 * pts[1][0], 2.0 * pts[2][1], 0.0)
        } else if pts.len() == 8 {
            let hx = pts[2][0];
            let hy = pts[4][1];
            let cx = pts[1][0];
            (2.0 * hx, 2.0 * hy, (hx - cx).max(0.0))
        } else {
            return params.profile_spec.clone();
        };
        let ihx = hole.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        let t = 0.5 * w - ihx;
        if w > 0.0 && h > 0.0 && t > 0.0 {
            return if r > 1e-9 {
                format!(
                    "{prefix} {}x{}x{} R{}",
                    fmt_profile_dim(w),
                    fmt_profile_dim(h),
                    fmt_profile_dim(t),
                    fmt_profile_dim(r)
                )
            } else {
                format!(
                    "{prefix} {}x{}x{}",
                    fmt_profile_dim(w),
                    fmt_profile_dim(h),
                    fmt_profile_dim(t)
                )
            };
        }
    }
    if spec.starts_with("L ") && params.points.len() == 6 {
        let pts = &params.points;
        let a = pts[1][0] - pts[0][0];
        let b = pts[4][1] - pts[0][1];
        let t = pts[2][1] - pts[1][1];
        if a > 0.0 && b > 0.0 && t > 0.0 {
            return format!(
                "L {}x{}x{}",
                fmt_profile_dim(a),
                fmt_profile_dim(b),
                fmt_profile_dim(t)
            );
        }
    }
    if spec.starts_with("C ") && params.points.len() == 8 {
        let pts = &params.points;
        let h = pts[6][1] - pts[0][1];
        let w = pts[1][0] - pts[0][0];
        let tw = pts[3][0] - pts[0][0];
        let tf = pts[2][1] - pts[1][1];
        if h > 0.0 && w > 0.0 && tw > 0.0 && tf > 0.0 {
            return format!(
                "C {}x{}x{}x{}",
                fmt_profile_dim(h),
                fmt_profile_dim(w),
                fmt_profile_dim(tw),
                fmt_profile_dim(tf)
            );
        }
    }
    if spec.starts_with("I ") && params.points.len() == 12 {
        let pts = &params.points;
        let h = pts[6][1] - pts[0][1];
        let w = pts[1][0] - pts[0][0];
        let tw = pts[3][0] - pts[9][0];
        let tf = pts[2][1] - pts[1][1];
        if h > 0.0 && w > 0.0 && tw > 0.0 && tf > 0.0 {
            return format!(
                "I {}x{}x{}x{}",
                fmt_profile_dim(h),
                fmt_profile_dim(w),
                fmt_profile_dim(tw),
                fmt_profile_dim(tf)
            );
        }
    }
    if spec.starts_with("GUSSET ") && params.points.len() == 3 {
        let pts = &params.points;
        let leg1 = (pts[1][0] - pts[0][0]).hypot(pts[1][1] - pts[0][1]);
        let leg2 = (pts[2][0] - pts[0][0]).hypot(pts[2][1] - pts[0][1]);
        let t = [
            params.end[0] - params.start[0],
            params.end[1] - params.start[1],
            params.end[2] - params.start[2],
        ];
        let thick = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        if leg1 > 0.0 && leg2 > 0.0 && thick > 0.0 {
            return format!(
                "GUSSET {}x{}x{}",
                fmt_profile_dim(leg1),
                fmt_profile_dim(leg2),
                fmt_profile_dim(thick)
            );
        }
    }
    if (spec.starts_with("PLATE ") || spec.starts_with("END_CAP ")) && params.points.len() == 4 {
        let prefix = if spec.starts_with("END_CAP ") {
            "END_CAP"
        } else {
            "PLATE"
        };
        let pts = &params.points;
        let w = (pts[1][0] - pts[0][0]).hypot(pts[1][1] - pts[0][1]);
        let h = (pts[2][0] - pts[1][0]).hypot(pts[2][1] - pts[1][1]);
        let t = [
            params.end[0] - params.start[0],
            params.end[1] - params.start[1],
            params.end[2] - params.start[2],
        ];
        let thick = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        if w > 0.0 && h > 0.0 && thick > 0.0 {
            return format!(
                "{prefix} {}x{}x{}",
                fmt_profile_dim(w),
                fmt_profile_dim(h),
                fmt_profile_dim(thick)
            );
        }
    }
    params.profile_spec.clone()
}

fn fmt_profile_dim(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 1e-9 {
        format!("{}", rounded.round() as i64)
    } else {
        let s = format!("{rounded:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}
