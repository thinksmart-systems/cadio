//! A blend whose radius varies along a straight edge: the canal surface a rolling ball sweeps.
//!
//! A blend whose radius is a **law** rather than a number: the radius is a function of the position
//! along the edge, and the blend is the envelope of the balls of that law — the set of points the
//! ball's own surface passes through as it rolls.
//!
//! On a straight edge between two perpendicular planes the ball is tangent to both faces, so its
//! centre sits a radius inside each of them: the spine is `c(u) = from + along·u + (inward₀ + inward₁)·r(u)`
//! with `r(u) = r₀ + (r₁ − r₀)u`, and that spine is straight only when the radius is constant. The
//! envelope condition is `(X − c(u)) · c'(u) = −r(u) r'(u)`: a characteristic circle in the plane
//! perpendicular to `c'(u)`, whose centre is `p_c(u) = c(u) − (r(u) r'/|c'|)·n_c` and whose radius is
//! `ρ(u) = r(u) √(1 − (r'/|c'|)²)` — a small circle of the ball, not its equator. `|c'| > |r'|` is what
//! makes that circle real, and the module refuses a law that breaks it.
//!
//! The surface is exact, not sampled: `c`, `p_c`, `ρ` and the two contact points `X₀ = c + r·one`,
//! `X₁ = c + r·two` are all affine in `u`, the two radial directions of the contact points in the
//! characteristic plane are the *same* for every `u`, and so is the weight `w = cos(φ/2)` of the arc's
//! middle control point. A degree (1, 2) rational patch whose rows are the arcs at `u = 0` and `u = 1`
//! therefore reproduces the canal surface pointwise on `[0, 1] × [0, 1]`: every point stands exactly
//! `r(u)` from the spine's centre, in the characteristic plane at that `u`, with the surface normal
//! along the ball's own radius. The contact lines are on the two faces and the surface is tangent to
//! each of them, so the blend meets the faces it rounds without a crease.

use cadio_model::nurbs::{NurbsCurve, NurbsSurface};
use cadio_model::{
    Body, BodyIndex, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face,
    Loop, NurbsCurve2, PCurve, Point2, Point3, Sense, SurfaceDef, SurfaceRef, Tolerance,
    TopologyJournal, Vector3, Vertex,
};

use crate::capability::Capability;
use crate::error::KernelError;
use crate::nurbs_ops::fit_cubic_curve;

/// What a blend of varying radius is on a straight right-angled edge.
#[derive(Clone, Debug)]
pub struct VariableBlend {
    /// The blend's own surface, as a patch of degree (1, 2): linear along the edge, an arc of the
    /// characteristic circle across it.
    pub surface: NurbsSurface,
    /// Where the blend meets each face: one line per face, from the start of the edge to its end.
    pub tangents: [(Point3, Point3); 2],
    /// The volume the blend takes off the corner.
    pub removed: f64,
}

/// A blend along the straight edge `from`–`to`, cutting back a right-angled corner whose faces have
/// outward normals `faces`, with radius `r0` at `from` and `r1` at `to`.
pub fn variable_blend(
    from: Point3,
    to: Point3,
    faces: [Vector3; 2],
    r0: f64,
    r1: f64,
) -> Result<VariableBlend, KernelError> {
    let refuse =
        |reason: &str| KernelError::unsupported(Capability::FilletVariableEdge, reason.to_owned());
    if !(r0.is_finite() && r1.is_finite()) || r0 <= 0.0 || r1 <= 0.0 {
        return Err(refuse(
            "the blend's radius must be a positive distance at both ends of the edge",
        ));
    }
    let along = Vector3::from(to) - Vector3::from(from);
    let length = along.length();
    if length <= 0.0 || !length.is_finite() {
        return Err(refuse("the edge has no length to blend"));
    }
    let edge = along * (1.0 / length);
    let one = faces[0]
        .normalized()
        .ok_or_else(|| refuse("a face has no normal"))?;
    let two = faces[1]
        .normalized()
        .ok_or_else(|| refuse("a face has no normal"))?;
    let square = one.dot(two).abs() <= 1e-9;
    if !square || one.dot(edge).abs() > 1e-9 || two.dot(edge).abs() > 1e-9 {
        return Err(refuse(
            "the blend of a varying radius is built for a straight edge between two perpendicular \
             faces; an edge at another angle, or one the faces do not both meet squarely, is not",
        ));
    }
    // Into the material: the faces' normals point out, so the centre is a radius the other way
    // along each.
    let inward = [one * -1.0, two * -1.0];
    let across = inward[0] + inward[1];
    let dr = r1 - r0;
    // The spine's own derivative: the ball drifts into the material as it grows, so the tangent is
    // the edge tilted by `dr` along the two inward normals.
    let dc = along + across * dr;
    let dc_len = dc.length();
    if !dc_len.is_finite() || dc_len <= 0.0 {
        return Err(refuse(
            "the centre line of the blend has no direction; a varying radius on this edge is not a \
             canal surface",
        ));
    }
    // The characteristic circle's own tilt: `r' / |c'|`, which no perpendicular corner can push to
    // one (there `|c'|² = L² + 2 r'²`), and which refuses a law the canal surface cannot carry.
    let tilt = dr / dc_len;
    if dr.abs() >= dc_len || 1.0 - tilt * tilt <= 0.0 {
        return Err(refuse(
            "a radius that varies faster than the ball travels tilts the characteristic circle past \
             its own diameter; the ball's envelope exists only while |r'| < |c'|",
        ));
    }
    let normal = dc * (1.0 / dc_len);
    let radius = |u: f64| r0 + dr * u;
    let spine = |u: f64| place(Vector3::from(from) + along * u + across * radius(u));
    // The characteristic circle's centre: back along the spine's tangent by `r r' / |c'|`.
    let characteristic = |u: f64| place(Vector3::from(spine(u)) - normal * (radius(u) * tilt));
    let circle = |u: f64| radius(u) * (1.0 - tilt * tilt).sqrt();
    // Where the ball touches a face, a radius along that face's own outward normal.
    let contact = |u: f64, face: Vector3| place(Vector3::from(spine(u)) + face * radius(u));

    // The arc's two radial directions in the characteristic plane, and the weight `cos(φ/2)` they
    // put on its middle control point. Neither depends on `u`.
    let radial = |face: Vector3| {
        (Vector3::from(contact(0.0, face)) - Vector3::from(characteristic(0.0)))
            .normalized()
            .ok_or_else(|| {
                refuse("the characteristic circle has no radius to carry an arc across the corner")
            })
    };
    let radial = [radial(one)?, radial(two)?];
    let cos_phi = radial[0].dot(radial[1]);
    let weight = (((1.0 + cos_phi) * 0.5).max(0.0)).sqrt();
    let bisector = (radial[0] + radial[1])
        .normalized()
        .filter(|_| weight > 0.0)
        .ok_or_else(|| {
            refuse(
                "the two contact radii of the characteristic circle are opposed, so the arc between \
                 them has no corner to round",
            )
        })?;

    let control: Vec<Vec<Point3>> = (0..2)
        .map(|row| {
            let u = row as f64;
            let middle = Vector3::from(characteristic(u)) + bisector * (circle(u) / weight);
            vec![contact(u, one), place(middle), contact(u, two)]
        })
        .collect();
    let surface = NurbsSurface {
        degree_u: 1,
        degree_v: 2,
        control,
        weights: vec![vec![1.0, weight, 1.0], vec![1.0, weight, 1.0]],
        knots_u: vec![0.0, 0.0, 1.0, 1.0],
        knots_v: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    };
    let tangents = [one, two].map(|face| (contact(0.0, face), contact(1.0, face)));
    Ok(VariableBlend {
        surface,
        tangents,
        removed: removed_volume(length, r0, r1),
    })
}

/// The volume a varying blend takes off a right-angled corner.
///
/// The region is the one the rolling ball leaves behind: bounded by the two planar faces, by the
/// canal surface, and by the two bounding characteristic planes `(X − c(u)) · c'(u) = −r(u) r'(u)` at
/// `u = 0` and `u = 1`. Its ends are *tilted* by the radius law, so it is not a prism.
///
/// Cavalieri along the characteristic planes' own normal `n_c` settles it: `u` advances along `n_c` at
/// `dh/du = (L² + dr²) / |c'|`, and the slice at `u` is the corner between two tangent lines and the
/// characteristic circle, of area `A(u) = ρ(u)² (tan(φ/2) − φ/2)` with `tan(φ/2) = |c'| / L` and
/// `φ/2 = atan2(|c'|, L)`. With `ρ(u)² = r(u)² (L² + dr²) / |c'|²` and `∫ r(u)² du`
/// `= (r₀² + r₀r₁ + r₁²)/3`:
///
/// `V = ((L² + dr²)² / |c'|³) (|c'|/L − atan2(|c'|, L)) (r₀² + r₀ r₁ + r₁²)/3`,
///
/// where `|c'| = √(L² + 2 dr²)`. A constant law (`dr = 0`, `|c'| = L`) reduces this to the equal-radius
/// `L r² (1 − π/4)` identically. `length` is the edge's length between perpendicular faces.
pub fn removed_volume(length: f64, r0: f64, r1: f64) -> f64 {
    let dr = r1 - r0;
    let dc_len = (length * length + 2.0 * dr * dr).sqrt();
    let reach = length * length + dr * dr;
    let squares = (r0 * r0 + r0 * r1 + r1 * r1) / 3.0;
    reach * reach / dc_len.powi(3) * (dc_len / length - dc_len.atan2(length)) * squares
}

/// A point at the place a vector names.
fn place(point: Vector3) -> Point3 {
    Point3::new(point.x, point.y, point.z)
}

/// What a variable-radius solid edge fillet produced: the resulting B-Rep body and the history of
/// its topological identities.
#[derive(Debug, Clone, PartialEq)]
pub struct VariableFilletResult {
    pub body: Body,
    pub journal: TopologyJournal,
}

#[derive(Clone, Copy)]
struct SideFace {
    face: EntityId,
    surface: SurfaceRef,
    outward: Vector3,
    inward: Vector3,
    edge_sense: Sense,
}

#[derive(Clone, Copy)]
struct EndCap {
    face: EntityId,
    surface: SurfaceRef,
    origin: Point3,
    normal: Vector3,
    /// The two edges in this cap meeting the filleted vertex, one per side face `[side 0, side 1]`.
    side_edges: [EntityId; 2],
    /// The other vertex of each side edge `[side 0, side 1]`.
    other_vertices: [EntityId; 2],
}

struct CanalGeometry {
    surface_0: [Point3; 3],
    surface_1: [Point3; 3],
    weight: f64,
    u_min: f64,
    u_max: f64,
    extended: NurbsSurface,
    contact_points: [[Point3; 2]; 2],
    end_u_at_sides: [[f64; 2]; 2],
    end_curves_3d: [NurbsCurve; 2],
    end_pcurves_canal: [NurbsCurve2; 2],
    convex: bool,
    spine_0: Point3,
    spine_1: Point3,
}

fn refuse(reason: &'static str) -> KernelError {
    KernelError::unsupported(Capability::FilletVariableEdge, reason)
}

fn max_tol(a: Tolerance, b: Tolerance) -> Tolerance {
    Tolerance {
        linear: a.linear.max(b.linear),
        angular: a.angular.max(b.angular),
        resolution: a.resolution.max(b.resolution),
    }
}

/// Apply a variable-radius rolling-ball fillet to a straight `edge` of a solid `body`, with radius
/// `r0` at the edge's start vertex and `r1` at its end vertex.
///
/// Supports arbitrary dihedral angles `α ∈ (0, π)` on both convex and concave straight edges
/// between two planar faces, bounded at each end by a planar end-cap face. When `r0 != r1`, the
/// characteristic circles tilt out of the perpendicular plane, so the canal surface is extended
/// slightly beyond `[0, 1]` and intersected with each end-cap plane to produce exact 3D
/// `CurveDef::Nurbs` curves and synchronized 2D `PCurve::Nurbs2` trims.
pub fn fillet_edge_variable(
    body: &Body,
    edge: EntityId,
    r0: f64,
    r1: f64,
    tolerance: Tolerance,
) -> Result<VariableFilletResult, KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(refuse(
            "a variable-radius fillet rebuilds a closed solid boundary, and this body is not a solid",
        ));
    }
    if !(r0.is_finite() && r1.is_finite()) || r0 <= 0.0 || r1 <= 0.0 {
        return Err(refuse(
            "the fillet radius must be a positive finite distance at both ends of the edge",
        ));
    }
    if !(tolerance.linear.is_finite() && tolerance.linear > 0.0)
        || !(tolerance.angular.is_finite() && tolerance.angular > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "a variable-radius fillet needs positive finite linear and angular tolerances",
        });
    }

    let op_tol = max_tol(tolerance, body.tolerance);
    let reach = op_tol.linear;
    let index = body.index();

    let target_edge = body.edge(edge).ok_or(KernelError::Degenerate {
        what: "the variable-radius fillet names an edge this body does not have",
    })?;
    let target_curve = body
        .curve(target_edge.curve)
        .ok_or_else(|| refuse("an edge without a curve cannot be filleted"))?;
    if !matches!(target_curve, CurveDef::Line { .. }) {
        return Err(refuse(
            "variable-radius solid filleting only supports straight edges",
        ));
    }
    let [v0_id, v1_id] = target_edge.vertices;
    if v0_id == v1_id {
        return Err(refuse(
            "a closed edge has no start and end vertices for a variable-radius fillet",
        ));
    }
    let v0 = body
        .vertex(v0_id)
        .ok_or_else(|| refuse("the edge names a start vertex the body does not have"))?;
    let v1 = body
        .vertex(v1_id)
        .ok_or_else(|| refuse("the edge names an end vertex the body does not have"))?;
    if target_curve.point_at(0.0).distance(v0.point) > reach
        || target_curve.point_at(1.0).distance(v1.point) > reach
    {
        return Err(refuse(
            "the edge curve does not match its start and end vertices",
        ));
    }

    let along = v1.point - v0.point;
    let length = along.length();
    if !(length.is_finite() && length > reach) {
        return Err(refuse("an edge of no length cannot be filleted"));
    }
    let edge_dir = along * (1.0 / length);

    let sides = collect_side_faces(body, &index, edge, edge_dir, v0.point, v1.point)?;
    let caps = [
        collect_end_cap(body, &index, v0_id, edge, &sides, edge_dir)?,
        collect_end_cap(body, &index, v1_id, edge, &sides, edge_dir)?,
    ];
    if caps[0].face == caps[1].face {
        return Err(refuse(
            "both ends of the edge meet the same face, which is not a valid fillet span",
        ));
    }

    let canal = build_canal_geometry(
        body, v0.point, v1.point, along, edge_dir, &sides, &caps, r0, r1, op_tol,
    )?;

    validate_trim_bounds(body, &sides, &caps, &canal, op_tol)?;

    assemble_filleted_body(body, edge, [v0_id, v1_id], &sides, &caps, &canal, op_tol)
}

fn plane_of_face(body: &Body, face: &Face) -> Result<(Point3, Vector3), KernelError> {
    let Some(surface) = body.surface(face.surface) else {
        return Err(refuse("a face beside the edge has no surface"));
    };
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let n = match face.sense {
                Sense::Forward => *normal,
                Sense::Reversed => *normal * -1.0,
            };
            let unit = n
                .normalized()
                .ok_or_else(|| refuse("a planar face has a degenerate normal"))?;
            Ok((*origin, unit))
        }
        _ => Err(refuse(
            "variable-radius solid filleting only supports edges between planar faces",
        )),
    }
}

fn find_face(body: &Body, id: EntityId) -> Option<&Face> {
    body.shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .find(|face| face.id == id)
}

fn find_face_mut(body: &mut Body, id: EntityId) -> Option<&mut Face> {
    body.shells
        .iter_mut()
        .flat_map(|shell| shell.faces.iter_mut())
        .find(|face| face.id == id)
}

fn collect_side_faces(
    body: &Body,
    index: &BodyIndex,
    edge_id: EntityId,
    edge_dir: Vector3,
    p0: Point3,
    p1: Point3,
) -> Result<[SideFace; 2], KernelError> {
    let face_ids = index.faces_of_edge(edge_id);
    if face_ids.len() != 2 {
        return Err(refuse("a solid edge must be shared by exactly two faces"));
    }
    let mut sides = Vec::with_capacity(2);
    for &face_id in face_ids {
        let face = find_face(body, face_id).ok_or(KernelError::Degenerate {
            what: "the edge references a face that does not exist",
        })?;
        let (_, outward) = plane_of_face(body, face)?;
        if outward.dot(edge_dir).abs() > 1e-7 {
            return Err(refuse(
                "an adjacent planar face is not perpendicular to the edge normal plane",
            ));
        }
        let inward = inward_of_face(body, face, outward, edge_dir, p0, p1).ok_or_else(|| {
            refuse("could not determine the interior side of an adjacent planar face")
        })?;
        let edge_sense = face
            .loops
            .iter()
            .flat_map(|l| l.coedges.iter())
            .find(|c| c.edge == edge_id)
            .map(|c| c.sense)
            .ok_or_else(|| refuse("adjacent face does not reference the filleted edge"))?;
        sides.push(SideFace {
            face: face_id,
            surface: face.surface,
            outward,
            inward,
            edge_sense,
        });
    }
    if sides[1].face.value() < sides[0].face.value() {
        sides.swap(0, 1);
    }
    Ok([sides[0], sides[1]])
}

fn collect_end_cap(
    body: &Body,
    index: &BodyIndex,
    vertex_id: EntityId,
    target_edge: EntityId,
    sides: &[SideFace; 2],
    edge_dir: Vector3,
) -> Result<EndCap, KernelError> {
    let mut cap_face_id: Option<EntityId> = None;
    for &e_id in index.edges_of_vertex(vertex_id) {
        for &face_id in index.faces_of_edge(e_id) {
            if face_id == sides[0].face || face_id == sides[1].face {
                continue;
            }
            if let Some(existing) = cap_face_id
                && existing != face_id
            {
                return Err(refuse(
                    "a vertex with more than three incident faces is outside this variable-radius fillet closure",
                ));
            }
            cap_face_id = Some(face_id);
        }
    }
    let cap_id = cap_face_id.ok_or_else(|| refuse("an end of the edge has no end-cap face"))?;
    let cap_face = find_face(body, cap_id).ok_or(KernelError::Degenerate {
        what: "end-cap face missing from body",
    })?;
    let (origin, normal) = plane_of_face(body, cap_face)?;
    if normal.dot(edge_dir).abs() <= 1e-7 {
        return Err(refuse("an end-cap plane is parallel to the filleted edge"));
    }

    let mut side_edges = [None, None];
    let mut other_vertices = [None, None];
    for &e_id in index.edges_of_vertex(vertex_id) {
        if e_id == target_edge {
            continue;
        }
        let e = body
            .edge(e_id)
            .ok_or_else(|| refuse("incident edge missing"))?;
        let curve = body
            .curve(e.curve)
            .ok_or_else(|| refuse("incident edge has no curve"))?;
        if !matches!(curve, CurveDef::Line { .. }) {
            return Err(refuse(
                "end-cap boundary edges meeting the filleted edge must be straight lines",
            ));
        }
        let other_v = if e.vertices[0] == vertex_id {
            e.vertices[1]
        } else if e.vertices[1] == vertex_id {
            e.vertices[0]
        } else {
            return Err(refuse("incident edge does not reference the vertex"));
        };
        let e_faces = index.faces_of_edge(e_id);
        for side_idx in 0..2 {
            if e_faces.contains(&sides[side_idx].face) && e_faces.contains(&cap_id) {
                if side_edges[side_idx].is_some() {
                    return Err(refuse(
                        "multiple edges connect the same side face and end-cap at this vertex",
                    ));
                }
                side_edges[side_idx] = Some(e_id);
                other_vertices[side_idx] = Some(other_v);
            }
        }
    }

    let (Some(e0), Some(e1)) = (side_edges[0], side_edges[1]) else {
        return Err(refuse(
            "end-cap face does not share straight boundary edges with both adjacent faces",
        ));
    };
    let (Some(ov0), Some(ov1)) = (other_vertices[0], other_vertices[1]) else {
        return Err(refuse("missing opposite vertex on end-cap edge"));
    };
    Ok(EndCap {
        face: cap_id,
        surface: cap_face.surface,
        origin,
        normal,
        side_edges: [e0, e1],
        other_vertices: [ov0, ov1],
    })
}

fn face_loops_2d(
    body: &Body,
    face: &Face,
    origin: Point3,
    u_axis: Vector3,
    v_axis: Vector3,
) -> Vec<Vec<Point2>> {
    face.loops
        .iter()
        .map(|loop_| {
            crate::tessellate::ring_of_loop(body, loop_, body.tolerance)
                .into_iter()
                .map(|p| {
                    let d = p - origin;
                    Point2::new(d.dot(u_axis), d.dot(v_axis))
                })
                .collect()
        })
        .collect()
}

fn point_in_loops_2d(loops: &[Vec<Point2>], pt: Point2) -> bool {
    let mut inside = false;
    for ring in loops {
        if ring.len() < 3 {
            continue;
        }
        let n = ring.len();
        for i in 0..n {
            let a = ring[i];
            let b = ring[(i + 1) % n];
            let crosses = (a.y > pt.y) != (b.y > pt.y);
            if crosses {
                let x_hit = a.x + (pt.y - a.y) * (b.x - a.x) / (b.y - a.y);
                if pt.x < x_hit {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

fn inward_of_face(
    body: &Body,
    face: &Face,
    outward: Vector3,
    along: Vector3,
    from: Point3,
    to: Point3,
) -> Option<Vector3> {
    let perp = outward.cross(along).normalized()?;
    let mid = from.midpoint(to);
    let loops = face_loops_2d(body, face, mid, along, perp);
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for ring in &loops {
        for p in ring {
            min_v = min_v.min(p.y);
            max_v = max_v.max(p.y);
        }
    }
    let extent = if min_v.is_finite() && max_v.is_finite() {
        (max_v - min_v).abs()
    } else {
        0.0
    };
    let slack = body.tolerance.linear.max(1e-12);
    let step = (extent * 1e-3).clamp(slack * 32.0, from.distance(to).max(1.0) * 0.1);
    let pos_in = point_in_loops_2d(&loops, Point2::new(0.0, step));
    let neg_in = point_in_loops_2d(&loops, Point2::new(0.0, -step));
    match (pos_in, neg_in) {
        (true, false) => Some(perp),
        (false, true) => Some(perp * -1.0),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_canal_geometry(
    body: &Body,
    p0: Point3,
    p1: Point3,
    along: Vector3,
    edge_dir: Vector3,
    sides: &[SideFace; 2],
    caps: &[EndCap; 2],
    r0: f64,
    r1: f64,
    op_tol: Tolerance,
) -> Result<CanalGeometry, KernelError> {
    let convex = sides[0].inward.dot(sides[1].outward) < 0.0;
    let sign = if convex { -1.0 } else { 1.0 };

    let u_basis = sides[0].inward;
    let v_basis = edge_dir.cross(u_basis);
    let one = sides[0].outward;
    let two = sides[1].outward;
    let mat = [
        [one.dot(u_basis), one.dot(v_basis)],
        [two.dot(u_basis), two.dot(v_basis)],
    ];
    let det = mat[0][0] * mat[1][1] - mat[0][1] * mat[1][0];
    if det.abs() <= 1e-12 {
        return Err(refuse(
            "the two faces beside the edge are parallel, so there is no corner to fillet",
        ));
    }
    let alpha = (sign * mat[1][1] - mat[0][1] * sign) / det;
    let beta = (mat[0][0] * sign - sign * mat[1][0]) / det;
    let offset_unit = u_basis * alpha + v_basis * beta;

    let dr = r1 - r0;
    let dc = along + offset_unit * dr;
    let dc_len = dc.length();
    if !dc_len.is_finite() || dc_len <= 0.0 {
        return Err(refuse(
            "the rolling-ball spine has zero velocity along the edge",
        ));
    }
    let tilt = dr / dc_len;
    if dr.abs() >= dc_len || 1.0 - tilt * tilt <= 0.0 {
        return Err(refuse(
            "the radius varies faster than the rolling ball travels (|r'| >= |c'|)",
        ));
    }
    let n_c = dc * (1.0 / dc_len);
    let rho_factor = (1.0 - tilt * tilt).sqrt();

    let radius_at = |u: f64| r0 + dr * u;
    let spine_at = |u: f64| place(Vector3::from(p0) + along * u + offset_unit * radius_at(u));
    let char_center_at = |u: f64| place(Vector3::from(spine_at(u)) - n_c * (radius_at(u) * tilt));
    let contact_at = |u: f64, face_outward: Vector3| {
        place(Vector3::from(spine_at(u)) - face_outward * (sign * radius_at(u)))
    };

    let rad_0 = (Vector3::from(contact_at(0.0, one)) - Vector3::from(char_center_at(0.0)))
        .normalized()
        .ok_or_else(|| refuse("degenerate characteristic circle at side 0"))?;
    let rad_1 = (Vector3::from(contact_at(0.0, two)) - Vector3::from(char_center_at(0.0)))
        .normalized()
        .ok_or_else(|| refuse("degenerate characteristic circle at side 1"))?;
    let cos_phi = rad_0.dot(rad_1).clamp(-1.0, 1.0);
    let weight = ((1.0 + cos_phi) * 0.5).max(0.0).sqrt();
    let bisector = (rad_0 + rad_1)
        .normalized()
        .filter(|_| weight > 1e-12)
        .ok_or_else(|| refuse("the characteristic circle arc spans 180 degrees or collapses"))?;

    let row_at = |u: f64| -> [Point3; 3] {
        let r_u = radius_at(u);
        let rho = r_u * rho_factor;
        let middle = Vector3::from(char_center_at(u)) + bisector * (rho / weight);
        [contact_at(u, one), place(middle), contact_at(u, two)]
    };
    let surface_0 = row_at(0.0);
    let surface_1 = row_at(1.0);

    let eval_arc = |row: &[Point3; 3], v: f64| -> Point3 {
        let b0 = (1.0 - v) * (1.0 - v);
        let b1 = 2.0 * v * (1.0 - v) * weight;
        let b2 = v * v;
        let w = b0 + b1 + b2;
        Point3::new(
            (row[0].x * b0 + row[1].x * b1 + row[2].x * b2) / w,
            (row[0].y * b0 + row[1].y * b1 + row[2].y * b2) / w,
            (row[0].z * b0 + row[1].z * b1 + row[2].z * b2) / w,
        )
    };

    // Solve for u_k(v) where the extended canal surface S(u, v) = (1 - u)*S_0(v) + u*S_1(v)
    // intersects end-cap plane k: n_k . (P - o_k) = 0.
    let solve_u = |cap: &EndCap, v: f64| -> Result<f64, KernelError> {
        let q0 = eval_arc(&surface_0, v);
        let q1 = eval_arc(&surface_1, v);
        let f0 = (q0 - cap.origin).dot(cap.normal);
        let f1 = (q1 - cap.origin).dot(cap.normal);
        let denom = f0 - f1;
        if denom.abs() <= 1e-12 * p0.distance(p1).max(1.0) {
            return Err(refuse(
                "a ruling of the variable-radius canal surface is parallel to an end-cap plane",
            ));
        }
        Ok(f0 / denom)
    };

    let mut u_min_req = 0.0_f64;
    let mut u_max_req = 1.0_f64;
    for step in 0..=32 {
        let v = step as f64 / 32.0;
        let u0 = solve_u(&caps[0], v)?;
        let u1 = solve_u(&caps[1], v)?;
        if u1 <= u0 + 1e-9 {
            return Err(refuse(
                "the two end-cap intersection curves cross each other on the canal surface",
            ));
        }
        if radius_at(u0) <= op_tol.linear || radius_at(u1) <= op_tol.linear {
            return Err(refuse(
                "the variable-radius fillet shrinks to zero before reaching an end-cap plane",
            ));
        }
        u_min_req = u_min_req.min(u0);
        u_max_req = u_max_req.max(u1);
    }

    let span_u = (u_max_req - u_min_req).max(1.0);
    let mut u_min = u_min_req.min(0.0) - 0.05 * span_u;
    let mut u_max = u_max_req.max(1.0) + 0.05 * span_u;
    // Ensure r(u) stays strictly positive on [u_min, u_max].
    if dr > 0.0 {
        let u_zero = -r0 / dr;
        if u_min <= u_zero {
            u_min = 0.5 * (u_min_req + u_zero);
        }
    } else if dr < 0.0 {
        let u_zero = -r0 / dr;
        if u_max >= u_zero {
            u_max = 0.5 * (u_max_req + u_zero);
        }
    }
    if u_min >= u_min_req - 1e-9 || u_max <= u_max_req + 1e-9 {
        return Err(refuse(
            "the canal surface cannot be extended past the end-cap plane with positive radius",
        ));
    }

    let row_min = row_at(u_min);
    let row_max = row_at(u_max);
    let extended = NurbsSurface {
        degree_u: 1,
        degree_v: 2,
        control: vec![row_min.to_vec(), row_max.to_vec()],
        weights: vec![vec![1.0, weight, 1.0], vec![1.0, weight, 1.0]],
        knots_u: vec![u_min, u_min, u_max, u_max],
        knots_v: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    };

    let fit_tol = (op_tol.linear * 0.05).clamp(1e-11, 1e-5);
    let u0_at_0 = solve_u(&caps[0], 0.0)?;
    let u0_at_1 = solve_u(&caps[0], 1.0)?;
    let u1_at_0 = solve_u(&caps[1], 0.0)?;
    let u1_at_1 = solve_u(&caps[1], 1.0)?;

    let contact_points = [
        [contact_at(u0_at_0, one), contact_at(u0_at_1, two)],
        [contact_at(u1_at_0, one), contact_at(u1_at_1, two)],
    ];

    let fit_end = |cap: &EndCap| -> Result<(NurbsCurve, NurbsCurve2), KernelError> {
        let eval_3d = |v: f64| -> Point3 {
            let q0 = eval_arc(&surface_0, v);
            let q1 = eval_arc(&surface_1, v);
            let f0 = (q0 - cap.origin).dot(cap.normal);
            let f1 = (q1 - cap.origin).dot(cap.normal);
            let u = f0 / (f0 - f1);
            q0 + (q1 - q0) * u
        };
        let curve_3d = fit_cubic_curve(eval_3d, fit_tol, 64)?;
        let eval_uv = |v: f64| -> Point3 {
            let q0 = eval_arc(&surface_0, v);
            let q1 = eval_arc(&surface_1, v);
            let f0 = (q0 - cap.origin).dot(cap.normal);
            let f1 = (q1 - cap.origin).dot(cap.normal);
            let u = f0 / (f0 - f1);
            Point3::new(u, v, 0.0)
        };
        let uv_tol = (fit_tol / dc_len.max(1.0)).clamp(1e-12, 1e-5);
        let curve_uv = fit_cubic_curve(eval_uv, uv_tol, 64)?;
        let pcurve = NurbsCurve2 {
            degree: curve_uv.degree,
            control: curve_uv
                .control
                .into_iter()
                .map(|p| Point2::new(p.x, p.y))
                .collect(),
            weights: curve_uv.weights,
            knots: curve_uv.knots,
        };
        Ok((curve_3d, pcurve))
    };

    let (c0_3d, c0_uv) = fit_end(&caps[0])?;
    let (c1_3d, c1_uv) = fit_end(&caps[1])?;
    let _ = body; // used by callers; kept for signature clarity

    Ok(CanalGeometry {
        surface_0,
        surface_1,
        weight,
        u_min,
        u_max,
        extended,
        contact_points,
        end_u_at_sides: [[u0_at_0, u0_at_1], [u1_at_0, u1_at_1]],
        end_curves_3d: [c0_3d, c1_3d],
        end_pcurves_canal: [c0_uv, c1_uv],
        convex,
        spine_0: spine_at(0.0),
        spine_1: spine_at(1.0),
    })
}

fn validate_trim_bounds(
    body: &Body,
    sides: &[SideFace; 2],
    caps: &[EndCap; 2],
    canal: &CanalGeometry,
    op_tol: Tolerance,
) -> Result<(), KernelError> {
    let reach = op_tol.linear;
    for (k, cap) in caps.iter().enumerate() {
        let cap_edge_len = canal.contact_points[k][0].distance(canal.contact_points[k][1]);
        if cap_edge_len <= reach {
            return Err(refuse("fillet end-cap intersection curve is degenerate"));
        }
        let v_id = body
            .edge(cap.side_edges[0])
            .and_then(|e| {
                e.vertices
                    .iter()
                    .copied()
                    .find(|&v| v != cap.other_vertices[0])
            })
            .ok_or_else(|| refuse("missing end vertex"))?;
        let v_pt = body
            .vertex(v_id)
            .ok_or_else(|| refuse("missing end vertex"))?
            .point;

        for j in 0..2 {
            let other_pt = body
                .vertex(cap.other_vertices[j])
                .ok_or_else(|| refuse("missing opposite vertex on end-cap edge"))?
                .point;
            let seg = other_pt - v_pt;
            let seg_len = seg.length();
            let seg_dir = seg
                .normalized()
                .ok_or_else(|| refuse("degenerate end-cap boundary edge"))?;
            let trim_pt = canal.contact_points[k][j];
            let d = (trim_pt - v_pt).dot(seg_dir);
            let off_line = (trim_pt - (v_pt + seg_dir * d)).length();
            if off_line > reach * 16.0 || d <= reach || seg_len - d <= reach {
                return Err(refuse(
                    "fillet radius exceeds adjacent face width or clips an opposite boundary",
                ));
            }
        }
    }

    for (j, side) in sides.iter().enumerate() {
        if canal.contact_points[0][j].distance(canal.contact_points[1][j]) <= reach {
            return Err(refuse("fillet contact line collapses to zero length"));
        }
        let face = find_face(body, side.face).ok_or_else(|| refuse("missing side face"))?;
        let (u_ax, v_ax) = CurveDef::basis(side.outward);
        let origin = canal.contact_points[0][j];
        let loops_2d = face_loops_2d(body, face, origin, u_ax, v_ax);
        let mid_pt = canal.contact_points[0][j].midpoint(canal.contact_points[1][j]);
        let mid_2d = Point2::new((mid_pt - origin).dot(u_ax), (mid_pt - origin).dot(v_ax));
        if !point_in_loops_2d(&loops_2d, mid_2d) {
            return Err(refuse(
                "fillet contact line falls outside the adjacent face boundary",
            ));
        }
    }

    // For a convex fillet, the end-cap trim curve must cut inside the end-cap face.
    if canal.convex {
        for (k, cap) in caps.iter().enumerate() {
            let face = find_face(body, cap.face).ok_or_else(|| refuse("missing end-cap face"))?;
            let (u_ax, v_ax) = CurveDef::basis(cap.normal);
            let loops_2d = face_loops_2d(body, face, cap.origin, u_ax, v_ax);
            let mid_pt = canal.end_curves_3d[k].point_at(0.5);
            let mid_2d = Point2::new(
                (mid_pt - cap.origin).dot(u_ax),
                (mid_pt - cap.origin).dot(v_ax),
            );
            if !point_in_loops_2d(&loops_2d, mid_2d) {
                return Err(refuse(
                    "fillet end-cap trim curve falls outside the end-cap face",
                ));
            }
        }
    }

    let _ = (&canal.surface_0, &canal.surface_1, canal.weight);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn assemble_filleted_body(
    body: &Body,
    target_edge: EntityId,
    end_vertices: [EntityId; 2],
    sides: &[SideFace; 2],
    caps: &[EndCap; 2],
    canal: &CanalGeometry,
    op_tol: Tolerance,
) -> Result<VariableFilletResult, KernelError> {
    let mut out = body.clone();
    out.sweep = None;
    out.tolerance = max_tol(out.tolerance, op_tol);

    let max_existing = out
        .id
        .value()
        .max(
            out.shells
                .iter()
                .flat_map(|s| s.faces.iter())
                .map(|f| f.id.value())
                .max()
                .unwrap_or(0),
        )
        .max(out.edges.iter().map(|e| e.id.value()).max().unwrap_or(0))
        .max(out.vertices.iter().map(|v| v.id.value()).max().unwrap_or(0));
    let mut builder = Builder::starting_at(max_existing + 1).journalled();

    // Mint 4 new corner vertices: v_new[end k][side j].
    let v_new = [[builder.id(), builder.id()], [builder.id(), builder.id()]];
    let e_contact = [builder.id(), builder.id()];
    let e_cap = [builder.id(), builder.id()];
    let fillet_face_id = builder.id();

    // Determine edge/vertex tolerances respecting tol(V) >= tol(E) >= tol(F).
    let side_face_tols = [
        find_face(&out, sides[0].face)
            .map(|f| f.tolerance)
            .unwrap_or(op_tol),
        find_face(&out, sides[1].face)
            .map(|f| f.tolerance)
            .unwrap_or(op_tol),
    ];
    let cap_face_tols = [
        find_face(&out, caps[0].face)
            .map(|f| f.tolerance)
            .unwrap_or(op_tol),
        find_face(&out, caps[1].face)
            .map(|f| f.tolerance)
            .unwrap_or(op_tol),
    ];
    let fillet_face_tol = op_tol;
    let contact_edge_tol = [
        max_tol(op_tol, side_face_tols[0]),
        max_tol(op_tol, side_face_tols[1]),
    ];
    let cap_edge_tol = [
        max_tol(op_tol, cap_face_tols[0]),
        max_tol(op_tol, cap_face_tols[1]),
    ];

    // Remove deleted vertices [v0, v1] and add the 4 new vertices.
    out.vertices
        .retain(|v| v.id != end_vertices[0] && v.id != end_vertices[1]);
    for k in 0..2 {
        for j in 0..2 {
            let v_tol = max_tol(contact_edge_tol[j], cap_edge_tol[k]);
            out.vertices.push(Vertex {
                id: v_new[k][j],
                point: canal.contact_points[k][j],
                tolerance: v_tol,
            });
        }
    }

    // Add canal surface.
    let canal_surf_ref = SurfaceRef(out.surfaces.len());
    out.surfaces
        .push(SurfaceDef::Nurbs(Box::new(canal.extended.clone())));

    // Shorten the 4 existing end-cap side edges in place.
    for (k, cap) in caps.iter().enumerate() {
        for j in 0..2 {
            let e_id = cap.side_edges[j];
            let new_v = v_new[k][j];
            let edge_mut = out
                .edges
                .iter_mut()
                .find(|e| e.id == e_id)
                .ok_or_else(|| refuse("end-cap side edge missing during assembly"))?;
            if edge_mut.vertices[0] == end_vertices[k] {
                edge_mut.vertices[0] = new_v;
            } else {
                edge_mut.vertices[1] = new_v;
            }
            let [va, vb] = edge_mut.vertices;
            edge_mut.tolerance = max_tol(
                edge_mut.tolerance,
                max_tol(contact_edge_tol[j], cap_edge_tol[k]),
            );
            let e_tol = edge_mut.tolerance;

            let pa = out
                .vertex(va)
                .ok_or_else(|| refuse("vertex missing"))?
                .point;
            let pb = out
                .vertex(vb)
                .ok_or_else(|| refuse("vertex missing"))?
                .point;
            let new_line = CurveDef::line(pa, pb);
            let new_curve_ref = CurveRef(out.curves.len());
            out.curves.push(new_line.clone());
            if let Some(edge_mut) = out.edges.iter_mut().find(|e| e.id == e_id) {
                edge_mut.curve = new_curve_ref;
            }

            // Bump other vertex tolerance if needed.
            let other_v = cap.other_vertices[j];
            if let Some(ov) = out.vertices.iter_mut().find(|v| v.id == other_v) {
                ov.tolerance = max_tol(ov.tolerance, e_tol);
            }
            if let Some(nv) = out.vertices.iter_mut().find(|v| v.id == new_v) {
                nv.tolerance = max_tol(nv.tolerance, e_tol);
            }

            // Update pcurves on side face j and cap face k for this shortened edge.
            let side_surf = out.surfaces[sides[j].surface.0].clone();
            let cap_surf = out.surfaces[cap.surface.0].clone();
            if let Some(face_j) = find_face_mut(&mut out, sides[j].face) {
                for loop_ in &mut face_j.loops {
                    for c in &mut loop_.coedges {
                        if c.edge == e_id {
                            c.pcurve = crate::pcurve::curve_on(&side_surf, &new_line);
                        }
                    }
                }
            }
            if let Some(face_k) = find_face_mut(&mut out, cap.face) {
                for loop_ in &mut face_k.loops {
                    for c in &mut loop_.coedges {
                        if c.edge == e_id {
                            c.pcurve = crate::pcurve::curve_on(&cap_surf, &new_line);
                        }
                    }
                }
            }
        }
    }

    // Remove the filleted edge.
    out.edges.retain(|e| e.id != target_edge);

    // Add the 2 contact line edges and 2 end-cap NURBS edges.
    let mut contact_curves = Vec::with_capacity(2);
    for j in 0..2 {
        let curve = CurveDef::line(canal.contact_points[0][j], canal.contact_points[1][j]);
        let curve_ref = CurveRef(out.curves.len());
        out.curves.push(curve.clone());
        out.edges.push(Edge {
            id: e_contact[j],
            curve: curve_ref,
            vertices: [v_new[0][j], v_new[1][j]],
            tolerance: contact_edge_tol[j],
        });
        contact_curves.push(curve);
    }

    let mut cap_curves = Vec::with_capacity(2);
    for k in 0..2 {
        let curve = CurveDef::Nurbs(canal.end_curves_3d[k].clone());
        let curve_ref = CurveRef(out.curves.len());
        out.curves.push(curve.clone());
        out.edges.push(Edge {
            id: e_cap[k],
            curve: curve_ref,
            vertices: [v_new[k][0], v_new[k][1]],
            tolerance: cap_edge_tol[k],
        });
        cap_curves.push(curve);
    }

    // Replace target_edge with e_contact[j] on both side faces.
    for j in 0..2 {
        let side_surf = out.surfaces[sides[j].surface.0].clone();
        let pcurve = crate::pcurve::curve_on(&side_surf, &contact_curves[j]);
        let face_j =
            find_face_mut(&mut out, sides[j].face).ok_or_else(|| refuse("side face missing"))?;
        for loop_ in &mut face_j.loops {
            for c in &mut loop_.coedges {
                if c.edge == target_edge {
                    c.edge = e_contact[j];
                    c.pcurve = pcurve.clone();
                }
            }
        }
    }

    // Insert e_cap[k] between side_edges[0] and side_edges[1] in cap face k.
    for (k, cap) in caps.iter().enumerate() {
        let cap_surf = out.surfaces[cap.surface.0].clone();
        let pcurve = crate::pcurve::curve_on(&cap_surf, &cap_curves[k]);
        let face_k =
            find_face_mut(&mut out, cap.face).ok_or_else(|| refuse("end-cap face missing"))?;
        let mut inserted = false;
        for loop_ in &mut face_k.loops {
            let n = loop_.coedges.len();
            if n < 2 {
                continue;
            }
            for i in 0..n {
                let next_i = (i + 1) % n;
                let a = loop_.coedges[i].edge;
                let b = loop_.coedges[next_i].edge;
                if a == cap.side_edges[0] && b == cap.side_edges[1] {
                    loop_.coedges.insert(
                        i + 1,
                        Coedge {
                            edge: e_cap[k],
                            sense: Sense::Forward,
                            pcurve: pcurve.clone(),
                        },
                    );
                    inserted = true;
                    break;
                } else if a == cap.side_edges[1] && b == cap.side_edges[0] {
                    loop_.coedges.insert(
                        i + 1,
                        Coedge {
                            edge: e_cap[k],
                            sense: Sense::Reversed,
                            pcurve: pcurve.clone(),
                        },
                    );
                    inserted = true;
                    break;
                }
            }
            if inserted {
                break;
            }
        }
        if !inserted {
            return Err(refuse(
                "could not locate adjacent end-cap edges in end-cap loop",
            ));
        }
    }

    // Build the fillet face loop: orientation must use each edge opposite to its neighbour.
    let canal_pcurves_contact = [
        PCurve::Line2 {
            from: Point2::new(canal.end_u_at_sides[0][0], 0.0),
            to: Point2::new(canal.end_u_at_sides[1][0], 0.0),
        },
        PCurve::Line2 {
            from: Point2::new(canal.end_u_at_sides[0][1], 1.0),
            to: Point2::new(canal.end_u_at_sides[1][1], 1.0),
        },
    ];
    let canal_pcurves_cap = [
        PCurve::Nurbs2(canal.end_pcurves_canal[0].clone()),
        PCurve::Nurbs2(canal.end_pcurves_canal[1].clone()),
    ];

    let fillet_coedges = if sides[0].edge_sense == Sense::Reversed {
        vec![
            Coedge {
                edge: e_contact[0],
                sense: Sense::Forward,
                pcurve: Some(canal_pcurves_contact[0].clone()),
            },
            Coedge {
                edge: e_cap[1],
                sense: Sense::Forward,
                pcurve: Some(canal_pcurves_cap[1].clone()),
            },
            Coedge {
                edge: e_contact[1],
                sense: Sense::Reversed,
                pcurve: Some(canal_pcurves_contact[1].clone()),
            },
            Coedge {
                edge: e_cap[0],
                sense: Sense::Reversed,
                pcurve: Some(canal_pcurves_cap[0].clone()),
            },
        ]
    } else {
        vec![
            Coedge {
                edge: e_cap[0],
                sense: Sense::Forward,
                pcurve: Some(canal_pcurves_cap[0].clone()),
            },
            Coedge {
                edge: e_contact[1],
                sense: Sense::Forward,
                pcurve: Some(canal_pcurves_contact[1].clone()),
            },
            Coedge {
                edge: e_cap[1],
                sense: Sense::Reversed,
                pcurve: Some(canal_pcurves_cap[1].clone()),
            },
            Coedge {
                edge: e_contact[0],
                sense: Sense::Reversed,
                pcurve: Some(canal_pcurves_contact[0].clone()),
            },
        ]
    };

    // Determine outward normal sense of the canal surface.
    let (mid_pt, du, dv) = crate::nurbs::evaluate(&canal.extended, 0.5, 0.5);
    let mid_spine = canal.spine_0.midpoint(canal.spine_1);
    let radial = mid_pt - mid_spine;
    let du_x_dv_outward = du.cross(dv).dot(radial) > 0.0;
    let fillet_sense = if du_x_dv_outward == canal.convex {
        Sense::Forward
    } else {
        Sense::Reversed
    };

    let fillet_face = Face {
        id: fillet_face_id,
        surface: canal_surf_ref,
        sense: fillet_sense,
        loops: vec![Loop {
            coedges: fillet_coedges,
            split: None,
            internal: false,
        }],
        domain: Some(Domain::new(canal.u_min, canal.u_max, 0.0, 1.0)),
        tolerance: fillet_face_tol,
    };

    // Recompute domain on modified planar faces that carry a domain.
    for face_id in [sides[0].face, sides[1].face, caps[0].face, caps[1].face] {
        if let Some(face) = find_face_mut(&mut out, face_id)
            && face.domain.is_some()
        {
            let mut u0 = f64::INFINITY;
            let mut u1 = f64::NEG_INFINITY;
            let mut v0 = f64::INFINITY;
            let mut v1 = f64::NEG_INFINITY;
            for loop_ in &face.loops {
                for c in &loop_.coedges {
                    for step in 0..=8 {
                        if let Some(pt) = c.pcurve_at(step as f64 / 8.0) {
                            u0 = u0.min(pt.x);
                            u1 = u1.max(pt.x);
                            v0 = v0.min(pt.y);
                            v1 = v1.max(pt.y);
                        }
                    }
                }
            }
            if u0.is_finite() && u1.is_finite() && v0.is_finite() && v1.is_finite() {
                face.domain = Some(Domain::new(u0, u1, v0, v1));
            }
        }
    }

    let shell_idx = out
        .shells
        .iter()
        .position(|s| s.faces.iter().any(|f| f.id == sides[0].face))
        .ok_or_else(|| refuse("side face missing from shells"))?;
    out.shells[shell_idx].faces.push(fillet_face);

    let mut journal = builder.take_journal().unwrap_or_default();
    journal.deleted(end_vertices[0]);
    journal.deleted(end_vertices[1]);
    journal.deleted(target_edge);

    if let Err(err) = crate::validate::validate(&out) {
        return Err(KernelError::InvalidTopology { check: err.check() });
    }

    Ok(VariableFilletResult { body: out, journal })
}
