//! Planar miter and butt member trimming.

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, Face, Loop, Plane, Point3,
    Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

use crate::capability::{BooleanOperation, Limit};
use crate::error::KernelError;
use crate::extrude::extrude_on;
use crate::fuse::{FuseOptions, general_fuse_with_options, split_solid_by_sheet};

use super::shell_utils::{body_aabb, keep_shell_containing_anchor};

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
