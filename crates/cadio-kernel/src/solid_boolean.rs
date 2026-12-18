//! Solid operand checks and topology-preserving face simplification.
//! All solid combinations use the same cellular decomposition.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, Coedge, CurveDef, EdgeId, Face, FaceId, Loop, Point2, Point3, Sense, SurfaceDef,
    Tolerance, Vector3, VertexId,
};

use crate::capability::{BooleanOperation, Capability};
use crate::csg::{self, Polygon};
use crate::error::KernelError;
use crate::spatial::{Aabb3, Bvh, orient2d};

/// Merge faces that lie on one surface and share an edge.
///
/// The cell decomposition leaves a coplanar neighbourhood as one face per cell — a plate's top
/// face with a rectangular hole in it is cells where a person sees one face with a hole. Joining
/// two of them across the edge they share is the decomposition run backwards: the seam stops being
/// an edge, the two loops become one, and each face's inner loops come along.
///
/// Separate seams can enclose holes. A pinched or ambiguous boundary
/// keeps the faces separate.
pub fn merge_faces(body: &Body, tolerance: Tolerance) -> Body {
    let mut body = merged(
        body.clone(),
        tolerance,
        &mut cadio_model::TopologyJournal::default(),
    );
    crate::pcurve::fill_pcurves(&mut body);
    body
}

/// The same merge, with the journal of what it did to identities.
///
/// The body is the same body: a journal is evidence, and evidence that changed the result would be a very
/// expensive way to find out that it had.
pub fn merge_faces_journalled(
    body: &Body,
    tolerance: Tolerance,
) -> (Body, cadio_model::TopologyJournal) {
    let mut journal = cadio_model::TopologyJournal::default();
    let mut body = merged(body.clone(), tolerance, &mut journal);
    crate::pcurve::fill_pcurves(&mut body);
    (body, journal)
}

fn merged(
    mut body: Body,
    tolerance: Tolerance,
    journal: &mut cadio_model::TopologyJournal,
) -> Body {
    // A body with no two faces on one surface meeting along an edge has nothing to join, and most
    // bodies are that: finding that out costs one walk over the coedges, not a mesh.
    if mergeable(
        &body,
        tolerance.linear(),
        &std::collections::BTreeSet::new(),
    )
    .is_none()
    {
        return body;
    }
    // A join is a topological edit that removes one seam, so it keeps the body a closed surface
    // exactly when the body was one. That is read off the coedges — every loop a chain, every edge
    // used once each way — instead of re-meshing the whole body once per joined pair.
    if !closed_surface(&body) {
        return body;
    }
    // A refused pair is named by identity, not by index: joining a pair removes a face, and every
    // index above it shifts, so an index-keyed refusal would block unrelated faces.
    let mut refused: BTreeSet<(FaceId, FaceId)> = BTreeSet::new();
    for _ in 0..4096 {
        let Some(pair) = mergeable(&body, tolerance.linear(), &refused) else {
            break;
        };
        let ids = (
            body.shells[pair.shell].faces[pair.one].face_id(),
            body.shells[pair.shell].faces[pair.other].face_id(),
        );
        // The join keeps the face at index `one`, so its id is what the pair became.
        if merge_pair(&mut body, &pair) {
            // The two faces became one: the journal says which, and the survivor is the id the result carries.
            journal.merged(
                vec![ids.0.as_entity(), ids.1.as_entity()],
                ids.0.as_entity(),
            );
            // A former pinch can disappear when another cell fills the gap.
            // Only refusals between unchanged faces still apply.
            refused.retain(|&(a, b)| a != ids.0 && b != ids.0);
            continue;
        }
        refused.insert(refused_pair(ids.0, ids.1));
    }
    // The vertices a merge leaves behind are dropped: no edge names them any more, so they say
    // nothing about the body. An identity that is gone is part of the history too.
    let with_vertices = body.clone();
    prune_vertices(&mut body);
    let kept: BTreeSet<VertexId> = body
        .vertices
        .iter()
        .map(cadio_model::Vertex::vertex_id)
        .collect();
    for vertex in &with_vertices.vertices {
        if !kept.contains(&vertex.vertex_id()) {
            journal.deleted(vertex.id);
        }
    }
    body
}

/// Whether the body's coedges state a closed surface: every loop a chain, every edge used once
/// each way.
///
/// This is the condition a join preserves, and the condition the tessellator's closedness proves;
/// reading it off the topology avoids meshing the whole body to learn it.
fn closed_surface(body: &Body) -> bool {
    let mut forward: BTreeMap<EdgeId, usize> = BTreeMap::new();
    let mut reversed: BTreeMap<EdgeId, usize> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                let count = loop_.coedges.len();
                if count == 0 {
                    return false;
                }
                for (index, coedge) in loop_.coedges.iter().enumerate() {
                    let next = &loop_.coedges[(index + 1) % count];
                    let (Some((_, end)), Some((start, _))) =
                        (coedge_ends(body, coedge), coedge_ends(body, next))
                    else {
                        return false;
                    };
                    if end != start {
                        return false;
                    }
                    match coedge.sense {
                        Sense::Forward => *forward.entry(coedge.edge_id()).or_default() += 1,
                        Sense::Reversed => *reversed.entry(coedge.edge_id()).or_default() += 1,
                    }
                }
            }
        }
    }
    !body.edges.is_empty()
        && body.edges.iter().all(|edge| {
            let eid = edge.edge_id();
            forward.get(&eid).copied() == Some(1) && reversed.get(&eid).copied() == Some(1)
        })
}

/// The vertex a coedge starts at and the one it ends at, as its edge and sense state them.
fn coedge_ends(body: &Body, coedge: &Coedge) -> Option<(VertexId, VertexId)> {
    let edge = body.edge_by_id(coedge.edge_id())?;
    let [v0, v1] = edge.vertex_ids();
    Some(match coedge.sense {
        Sense::Forward => (v0, v1),
        Sense::Reversed => (v1, v0),
    })
}

/// A pair of faces named in one order, so a refusal found from either side is the same key.
fn refused_pair(one: FaceId, other: FaceId) -> (FaceId, FaceId) {
    if one <= other {
        (one, other)
    } else {
        (other, one)
    }
}

/// The direction a face's surface calls outward, with the face's own sense applied.
fn outward_direction(body: &Body, face: &Face) -> Option<Vector3> {
    let direction = match body.surface(face.surface)? {
        SurfaceDef::Plane { normal, .. } => *normal,
        SurfaceDef::Cylinder { axis, .. } => *axis,
        _ => return None,
    };
    Some(match face.sense {
        Sense::Forward => direction,
        Sense::Reversed => direction * -1.0,
    })
}

/// A pair of faces that can become one, and the edge they share.
struct Mergeable {
    shell: usize,
    one: usize,
    other: usize,
    edge: EdgeId,
}

/// Find one pair of faces on one surface that share one edge and can be joined.
fn mergeable(body: &Body, linear: f64, refused: &BTreeSet<(FaceId, FaceId)>) -> Option<Mergeable> {
    for (shell_index, shell) in body.shells.iter().enumerate() {
        let mut users: BTreeMap<EdgeId, Vec<usize>> = BTreeMap::new();
        for (face_index, face) in shell.faces.iter().enumerate() {
            for coedge in face.loops.iter().flat_map(|loop_| loop_.coedges.iter()) {
                users.entry(coedge.edge_id()).or_default().push(face_index);
            }
        }
        for (edge, faces) in users {
            // An edge shared by exactly two faces is interior; one used once is a boundary, and
            // one used three times is not a manifold.
            let [one, other] = faces[..] else {
                continue;
            };
            if one == other || shell.faces[one].sense != shell.faces[other].sense {
                continue;
            }
            if refused.contains(&refused_pair(
                shell.faces[one].face_id(),
                shell.faces[other].face_id(),
            )) {
                continue;
            }
            let (Some(first), Some(second)) = (
                body.surface(shell.faces[one].surface),
                body.surface(shell.faces[other].surface),
            ) else {
                continue;
            };
            if !same_surface(first, second, linear) {
                continue;
            }
            // One surface has one outward side: two faces whose surfaces face opposite ways are
            // the two walls of a zero-thickness sheet, not two halves of one face.
            let (Some(one_way), Some(other_way)) = (
                outward_direction(body, &shell.faces[one]),
                outward_direction(body, &shell.faces[other]),
            ) else {
                continue;
            };
            if one_way.dot(other_way) <= 0.0 {
                continue;
            }
            return Some(Mergeable {
                shell: shell_index,
                one,
                other,
                edge,
            });
        }
    }
    None
}

mod seam;

fn merge_pair(body: &mut Body, pair: &Mergeable) -> bool {
    let faces = &body.shells[pair.shell].faces;
    let Some(loops) = seam::join(body, &faces[pair.one], &faces[pair.other], pair.edge) else {
        return false;
    };
    let faces = &mut body.shells[pair.shell].faces;
    faces[pair.one].loops = loops;
    faces.remove(pair.other);
    let still_used: BTreeSet<EdgeId> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .flat_map(|face| face.loops.iter())
        .flat_map(|loop_| loop_.coedges.iter())
        .map(Coedge::edge_id)
        .collect();
    body.edges
        .retain(|edge| still_used.contains(&edge.edge_id()));
    true
}

/// Whether a planar loop is one simple ring: no side meets another except at the corner the two
/// sides share.
fn simple_ring(ring: &Polygon, normal: Vector3) -> bool {
    if ring.points.len() < 3 {
        return false;
    }
    let (u, v) = CurveDef::basis(normal);
    let flat: Vec<Point2> = ring
        .points
        .iter()
        .map(|point| {
            let d = *point - ring.points[0];
            Point2::new(d.dot(u), d.dot(v))
        })
        .collect();
    ring_is_simple(&flat)
}

/// Whether a loop in a planar chart is one simple ring.
fn ring_is_simple(flat: &[Point2]) -> bool {
    let count = flat.len();
    if count < 3 {
        return false;
    }
    // A corner that turns by nothing and comes back the way it went is a hairpin: the ring folds
    // back over its own side. A straight continuation is the opposite case and stays legal.
    for index in 0..count {
        let previous = flat[(index + count - 1) % count];
        let here = flat[index];
        let next = flat[(index + 1) % count];
        if orient2d(previous, here, next) == 0.0 {
            let back = (previous.x - here.x, previous.y - here.y);
            let forward = (next.x - here.x, next.y - here.y);
            if back.0 * forward.0 + back.1 * forward.1 >= 0.0 {
                return false;
            }
        }
    }
    // Two sides meet only where their boxes overlap, and the tree says which pairs those are.
    let boxes: Vec<(usize, Aabb3)> = (0..count)
        .map(|index| {
            let (from, to) = (flat[index], flat[(index + 1) % count]);
            (
                index,
                Aabb3::new(
                    Point3::new(from.x.min(to.x), from.y.min(to.y), 0.0),
                    Point3::new(from.x.max(to.x), from.y.max(to.y), 0.0),
                ),
            )
        })
        .collect();
    for (one, other) in Bvh::build(&boxes).self_overlap_pairs() {
        // Sides that share a corner meet there by definition.
        if other == one + 1 || (one == 0 && other == count - 1) {
            continue;
        }
        let (a, b) = (flat[one], flat[(one + 1) % count]);
        let (c, d) = (flat[other], flat[(other + 1) % count]);
        if segments_meet(a, b, c, d) {
            return false;
        }
    }
    true
}

/// Whether two closed segments meet: a crossing, a touch, or a collinear overlap.
fn segments_meet(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let (one, two) = (orient2d(a, b, c), orient2d(a, b, d));
    let (three, four) = (orient2d(c, d, a), orient2d(c, d, b));
    if ![one, two, three, four]
        .iter()
        .all(|value| value.is_finite())
    {
        // A side the arithmetic cannot place exactly is not a side this can vouch for.
        return true;
    }
    let straddles =
        |left: f64, right: f64| (left > 0.0 && right < 0.0) || (left < 0.0 && right > 0.0);
    (straddles(one, two) && straddles(three, four))
        || on_segment(a, b, c)
        || on_segment(a, b, d)
        || on_segment(c, d, a)
        || on_segment(c, d, b)
}

/// Whether a point lies on a segment, exactly.
fn on_segment(from: Point2, to: Point2, point: Point2) -> bool {
    orient2d(from, to, point) == 0.0
        && point.x >= from.x.min(to.x)
        && point.x <= from.x.max(to.x)
        && point.y >= from.y.min(to.y)
        && point.y <= from.y.max(to.y)
}

/// The vertices no edge names any more, which a merge leaves behind.
fn prune_vertices(body: &mut Body) {
    let used: BTreeSet<VertexId> = body
        .edges
        .iter()
        .flat_map(cadio_model::Edge::vertex_ids)
        .collect();
    body.vertices
        .retain(|vertex| used.contains(&vertex.vertex_id()));
}

/// Whether two surfaces are one surface, within a tolerance.
fn same_surface(one: &SurfaceDef, other: &SurfaceDef, linear: f64) -> bool {
    let parallel = |a: Vector3, b: Vector3| {
        let dot = a.x * b.x + a.y * b.y + a.z * b.z;
        let lengths =
            (a.x * a.x + a.y * a.y + a.z * a.z).sqrt() * (b.x * b.x + b.y * b.y + b.z * b.z).sqrt();
        lengths > 0.0 && (dot.abs() / lengths - 1.0).abs() <= 1e-9
    };
    let axis_apart = |point: Point3, from: Point3, along: Vector3| {
        let len = (along.x * along.x + along.y * along.y + along.z * along.z).sqrt();
        if len <= 0.0 {
            return f64::INFINITY;
        }
        let unit = Vector3::new(along.x / len, along.y / len, along.z / len);
        let d = Vector3::new(point.x - from.x, point.y - from.y, point.z - from.z);
        let t = d.x * unit.x + d.y * unit.y + d.z * unit.z;
        let off = Vector3::new(
            point.x - (from.x + unit.x * t),
            point.y - (from.y + unit.y * t),
            point.z - (from.z + unit.z * t),
        );
        (off.x * off.x + off.y * off.y + off.z * off.z).sqrt()
    };
    let plane_apart = |point: Point3, from: Point3, normal: Vector3| {
        let len = (normal.x * normal.x + normal.y * normal.y + normal.z * normal.z).sqrt();
        if len <= 0.0 {
            return f64::INFINITY;
        }
        let d = Vector3::new(point.x - from.x, point.y - from.y, point.z - from.z);
        ((d.x * normal.x + d.y * normal.y + d.z * normal.z) / len).abs()
    };
    match (one, other) {
        (
            SurfaceDef::Plane {
                origin: one_origin,
                normal: one_normal,
            },
            SurfaceDef::Plane {
                origin: other_origin,
                normal: other_normal,
            },
        ) => {
            parallel(*one_normal, *other_normal)
                && plane_apart(*other_origin, *one_origin, *one_normal) <= linear
        }
        (
            SurfaceDef::Cylinder {
                origin: one_origin,
                axis: one_axis,
                radius: one_radius,
            },
            SurfaceDef::Cylinder {
                origin: other_origin,
                axis: other_axis,
                radius: other_radius,
            },
        ) => {
            parallel(*one_axis, *other_axis)
                && (one_radius - other_radius).abs() <= linear
                && axis_apart(*other_origin, *one_origin, *one_axis) <= linear
        }
        _ => false,
    }
}

/// Combine two closed solids through the cellular pipeline.
/// Empty, degenerate, or non-solid (`Sheet`/`Wire`) operands and empty intersections are
/// refused with typed [`KernelError`].
pub fn combine_bodies(
    a: &Body,
    b: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    for body in [a, b] {
        if body.kind != cadio_model::BodyKind::Solid {
            return Err(KernelError::unsupported(
                Capability::Boolean(operation),
                format!(
                    "a solid boolean takes two solids, and this body is a {}",
                    crate::fuse::body_kind_name(body.kind)
                ),
            ));
        }
    }
    crate::fuse::general_fuse(a, b, operation, tolerance).map(|result| result.body)
}

pub(crate) fn boundary_error(body: &Body, a: &Body, b: &Body, tolerance: Tolerance) -> String {
    // Name the edge that does not close and the faces that name it, and say whether the pair
    // touches without enclosing anything: that is the case this closure cannot decide, and it
    // is a different sentence from "the result is not a manifold".
    let mut users: BTreeMap<EdgeId, Vec<FaceId>> = BTreeMap::new();
    for face in body.shells.iter().flat_map(|shell| shell.faces.iter()) {
        for coedge in face.loops.iter().flat_map(|loop_| loop_.coedges.iter()) {
            users
                .entry(coedge.edge_id())
                .or_default()
                .push(face.face_id());
        }
    }
    let open = users
        .iter()
        .find(|(_, faces)| faces.len() != 2)
        .map(|(edge, faces)| {
            let named: Vec<String> = faces.iter().map(|id| id.value().to_string()).collect();
            format!(
                "edge {} is named by {} faces ({})",
                edge.value(),
                faces.len(),
                named.join(", ")
            )
        });
    let contact = if is_planar_linear_body(a) && is_planar_linear_body(b) {
        touching_axis(a, b, tolerance.linear())
    } else {
        None
    };
    match (open, contact) {
        (Some(open), Some(axis)) => format!(
            "{open}: the two bodies touch with no volume between them ({axis} within \
                 {:.1e}), and a tangent contact is outside this closure",
            tolerance.linear()
        ),
        (Some(open), None) => format!(
            "{open}: the result is not a closed manifold, which coincident or tangent faces \
                 are outside this closure to build"
        ),
        (None, _) => "the result is not a closed manifold: coincident or tangent faces are \
                          outside this closure"
            .to_owned(),
    }
}

/// Deterministic manifold closure check using `BTreeMap<EdgeId, usize>` coedge counts.
///
/// A body with coedges is open if any referenced edge is used fewer than twice. A body with
/// no coedges/edges is closed only when every face lies on a closed full-period surface
/// (`Torus`, `Sphere`, `Revolution`, or multi-patch `Nurbs`).
pub(crate) fn is_closed_manifold(body: &Body) -> bool {
    let face_count: usize = body.shells.iter().map(|shell| shell.faces.len()).sum();
    if face_count == 0 {
        return false;
    }
    let mut edge_uses: BTreeMap<EdgeId, usize> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    *edge_uses.entry(coedge.edge_id()).or_insert(0) += 1;
                }
            }
        }
    }
    if edge_uses.is_empty() {
        return body.shells.iter().flat_map(|s| &s.faces).all(|face| {
            matches!(
                body.surface(face.surface),
                Some(
                    SurfaceDef::Torus { .. }
                        | SurfaceDef::Sphere { .. }
                        | SurfaceDef::Revolution { .. }
                )
            ) || (face_count >= 2
                && matches!(body.surface(face.surface), Some(SurfaceDef::Nurbs(_))))
        });
    }
    edge_uses.values().all(|&uses| uses >= 2)
}

/// Vertex bounds describe a solid's extent only when its faces and edges are linear.
fn is_planar_linear_body(body: &Body) -> bool {
    let mut has_faces = false;
    for face in body.shells.iter().flat_map(|shell| shell.faces.iter()) {
        has_faces = true;
        if !matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. })) {
            return false;
        }
        for coedge in face.loops.iter().flat_map(|loop_| loop_.coedges.iter()) {
            let Some(edge) = body.edge(coedge.edge) else {
                return false;
            };
            let Some(curve) = body.curve(edge.curve) else {
                return false;
            };
            if !matches!(curve, CurveDef::Line { .. }) {
                return false;
            }
        }
    }
    has_faces
}

/// The axis along which two bodies share no volume, when they touch: their boxes meet with no
/// thickness on it.
fn touching_axis(a: &Body, b: &Body, linear: f64) -> Option<&'static str> {
    let box_of = |body: &Body| -> Option<([f64; 3], [f64; 3])> {
        let first = body.vertices.first()?.point;
        let (mut low, mut high) = (first, first);
        for vertex in &body.vertices {
            let p = vertex.point;
            low = cadio_model::Point3::new(low.x.min(p.x), low.y.min(p.y), low.z.min(p.z));
            high = cadio_model::Point3::new(high.x.max(p.x), high.y.max(p.y), high.z.max(p.z));
        }
        Some(([low.x, low.y, low.z], [high.x, high.y, high.z]))
    };
    let ((la, ha), (lb, hb)) = (box_of(a)?, box_of(b)?);
    ["x", "y", "z"]
        .into_iter()
        .enumerate()
        .find_map(|(axis, name)| {
            let overlap = ha[axis].min(hb[axis]) - la[axis].max(lb[axis]);
            (overlap.abs() <= linear).then_some(name)
        })
}
