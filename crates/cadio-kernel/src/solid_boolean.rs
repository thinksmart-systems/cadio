//! A boolean of two solids whose faces are planes.
//!
//! The clipping lives in `csg`; this layer reads a `Body` into polygons, asks the other body's
//! tree which parts are inside, and welds the surviving polygons back into a body with shared
//! vertices and edges. The closure is stated rather than implied: planar faces only, and a
//! result that is not a manifold is refused instead of returned.

use std::collections::BTreeMap;

use cadio_model::{
    Body, Builder, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point2, Point3, Sense,
    Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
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
/// Only a pair that shares **one** edge is joined. A pair that shares a second edge as well would
/// have to become one face whose boundary walks that second edge twice — a pinch — and a loop here
/// is a simple ring, so those two stay two faces. That is the one case this keeps undone, and the
/// face count says so rather than a shape nobody can read.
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
    if mergeable(&body, tolerance.linear, &std::collections::BTreeSet::new()).is_none() {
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
    let mut refused: std::collections::BTreeSet<(EntityId, EntityId)> =
        std::collections::BTreeSet::new();
    for _ in 0..4096 {
        let Some(pair) = mergeable(&body, tolerance.linear, &refused) else {
            break;
        };
        let ids = (
            body.shells[pair.shell].faces[pair.one].id,
            body.shells[pair.shell].faces[pair.other].id,
        );
        // The join keeps the face at index `one`, so its id is what the pair became.
        if merge_pair(&mut body, &pair) {
            // The two faces became one: the journal says which, and the survivor is the id the result carries.
            journal.merged(vec![ids.0, ids.1], ids.0);
            continue;
        }
        refused.insert(refused_pair(ids.0, ids.1));
    }
    // The vertices a merge leaves behind are dropped: no edge names them any more, so they say
    // nothing about the body. An identity that is gone is part of the history too.
    let with_vertices = body.clone();
    prune_vertices(&mut body);
    let kept: std::collections::BTreeSet<u64> = body
        .vertices
        .iter()
        .map(|vertex| vertex.id.value())
        .collect();
    for vertex in &with_vertices.vertices {
        if !kept.contains(&vertex.id.value()) {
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
    let mut forward: BTreeMap<EntityId, usize> = BTreeMap::new();
    let mut reversed: BTreeMap<EntityId, usize> = BTreeMap::new();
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
                        Sense::Forward => *forward.entry(coedge.edge).or_default() += 1,
                        Sense::Reversed => *reversed.entry(coedge.edge).or_default() += 1,
                    }
                }
            }
        }
    }
    !body.edges.is_empty()
        && body.edges.iter().all(|edge| {
            forward.get(&edge.id).copied() == Some(1) && reversed.get(&edge.id).copied() == Some(1)
        })
}

/// The vertex a coedge starts at and the one it ends at, as its edge and sense state them.
fn coedge_ends(body: &Body, coedge: &Coedge) -> Option<(EntityId, EntityId)> {
    let edge = body.edge(coedge.edge)?;
    Some(match coedge.sense {
        Sense::Forward => (edge.vertices[0], edge.vertices[1]),
        Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
    })
}

/// A pair of faces named in one order, so a refusal found from either side is the same key.
fn refused_pair(one: EntityId, other: EntityId) -> (EntityId, EntityId) {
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
    edge: EntityId,
}

/// Find one pair of faces on one surface that share one edge and can be joined.
fn mergeable(
    body: &Body,
    linear: f64,
    refused: &std::collections::BTreeSet<(EntityId, EntityId)>,
) -> Option<Mergeable> {
    for (shell_index, shell) in body.shells.iter().enumerate() {
        let mut users: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
        for (face_index, face) in shell.faces.iter().enumerate() {
            for coedge in face.loops.iter().flat_map(|loop_| loop_.coedges.iter()) {
                users.entry(coedge.edge).or_default().push(face_index);
            }
        }
        let edges_of = |index: usize| -> std::collections::BTreeSet<EntityId> {
            shell.faces[index]
                .loops
                .iter()
                .flat_map(|loop_| loop_.coedges.iter())
                .map(|coedge| coedge.edge)
                .collect()
        };
        for (edge, faces) in users {
            // An edge shared by exactly two faces is interior; one used once is a boundary, and
            // one used three times is not a manifold.
            let [one, other] = faces[..] else {
                continue;
            };
            if one == other || shell.faces[one].sense != shell.faces[other].sense {
                continue;
            }
            if refused.contains(&refused_pair(shell.faces[one].id, shell.faces[other].id)) {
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
            // One shared edge joins into one ring; two would pinch the ring.
            if edges_of(one).intersection(&edges_of(other)).count() != 1 {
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

/// Join the pair across the edge they share.
fn merge_pair(body: &mut Body, pair: &Mergeable) -> bool {
    let (one_loop, other_loop) = {
        let shell = &body.shells[pair.shell];
        let one = shell
            .faces
            .get(pair.one)
            .and_then(|face| face.loops.first());
        let other = shell
            .faces
            .get(pair.other)
            .and_then(|face| face.loops.first());
        match (one, other) {
            (Some(one), Some(other)) => (one.coedges.clone(), other.coedges.clone()),
            _ => return false,
        }
    };
    let (Some(one_at), Some(other_at)) = (
        one_loop.iter().position(|coedge| coedge.edge == pair.edge),
        other_loop
            .iter()
            .position(|coedge| coedge.edge == pair.edge),
    ) else {
        return false;
    };
    // The seam must run opposite ways on the two faces: the same way would walk it as a fold.
    if one_loop[one_at].sense == other_loop[other_at].sense {
        return false;
    }
    // Walk the second face from the far side of the seam all the way round, then the first the
    // same way: the seam is the only coedge left out, and it is what the two loops shared.
    let mut joined = Vec::with_capacity(one_loop.len() + other_loop.len() - 2);
    let count = other_loop.len();
    for step in 1..count {
        joined.push(other_loop[(other_at + step) % count].clone());
    }
    let count = one_loop.len();
    for step in 1..count {
        joined.push(one_loop[(one_at + step) % count].clone());
    }
    // A ring states each edge once; a walk that repeats one is not a face.
    let mut seen: std::collections::BTreeSet<EntityId> = std::collections::BTreeSet::new();
    if !joined.iter().all(|coedge| seen.insert(coedge.edge)) {
        return false;
    }
    // A joined face names no vertex twice: a repeat is a pinch, and the join is judged locally
    // rather than by meshing the whole body.
    let mut corners: Vec<EntityId> = Vec::with_capacity(joined.len());
    let mut points: Vec<Point3> = Vec::with_capacity(joined.len());
    for coedge in &joined {
        let Some(edge) = body.edge(coedge.edge) else {
            return false;
        };
        let corner = match coedge.sense {
            Sense::Forward => edge.vertices[0],
            Sense::Reversed => edge.vertices[1],
        };
        let Some(vertex) = body.vertex(corner) else {
            return false;
        };
        corners.push(corner);
        points.push(vertex.point);
    }
    let mut seen_corners: std::collections::BTreeSet<EntityId> = std::collections::BTreeSet::new();
    if !corners.iter().all(|corner| seen_corners.insert(*corner)) {
        return false;
    }
    // A joined planar face must also be one simple ring that keeps the face's outward winding.
    // A cylindrical rim is not planar — and a circular edge is a curve whose planar chart footprint
    // is a point — so there the topological checks above are the local check: two faces of a valid
    // body are disjoint, so gluing them along one seam cannot cross the ring. Neither path meshes
    // the body.
    let accepted = {
        let face = &body.shells[pair.shell].faces[pair.one];
        match body.surface(face.surface) {
            Some(SurfaceDef::Plane { normal, .. }) => {
                let outward = match face.sense {
                    Sense::Forward => *normal,
                    Sense::Reversed => *normal * -1.0,
                };
                let ring = Polygon {
                    points: points.clone(),
                };
                let facing = csg::orientation(&ring, outward);
                simple_ring(&ring, outward) && facing.is_finite() && facing > 0.0
            }
            Some(SurfaceDef::Cylinder { .. }) => true,
            _ => false,
        }
    };
    if !accepted {
        return false;
    }
    let shell = &mut body.shells[pair.shell];
    let mut faces = std::mem::take(&mut shell.faces);
    let second = faces.remove(pair.other);
    let one = if pair.one > pair.other {
        pair.one - 1
    } else {
        pair.one
    };
    let same_param_frame =
        body.surfaces.get(faces[one].surface.0) == body.surfaces.get(second.surface.0);
    let transferred_count = other_loop.len() - 1;
    if !same_param_frame {
        for coedge in joined.iter_mut().take(transferred_count) {
            coedge.pcurve = None;
        }
    }
    faces[one].loops[0].coedges = joined;
    // The second face's inner loops are holes of the joined face, not holes of nothing.
    faces[one]
        .loops
        .extend(second.loops.into_iter().skip(1).map(|mut loop_| {
            if !same_param_frame {
                for coedge in &mut loop_.coedges {
                    coedge.pcurve = None;
                }
            }
            loop_
        }));
    shell.faces = faces;
    let still_used: std::collections::BTreeSet<EntityId> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .flat_map(|face| face.loops.iter())
        .flat_map(|loop_| loop_.coedges.iter())
        .map(|coedge| coedge.edge)
        .collect();
    body.edges.retain(|edge| still_used.contains(&edge.id));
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
    let used: std::collections::BTreeSet<EntityId> =
        body.edges.iter().flat_map(|edge| edge.vertices).collect();
    body.vertices.retain(|vertex| used.contains(&vertex.id));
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

/// One shell per connected piece of the result./// One shell per connected piece of the result.
///
/// A removal whose tool crosses the kept body completely leaves two solids, and two solids are two
/// shells: keeping them in one shell would make the Euler check read a handle where there is a gap,
/// and would tell a reader the result is one piece. Faces that share an edge are one piece.
fn split_shells(mut body: Body) -> Body {
    let mut shells = Vec::with_capacity(body.shells.len());
    for mut shell in body.shells.drain(..) {
        if shell.faces.len() <= 1 {
            shells.push(shell);
            continue;
        }
        let count = shell.faces.len();
        let mut parent: Vec<usize> = (0..count).collect();
        fn root(parent: &mut [usize], index: usize) -> usize {
            let mut current = index;
            while parent[current] != current {
                current = parent[current];
            }
            let mut walk = index;
            while parent[walk] != current {
                let next = parent[walk];
                parent[walk] = current;
                walk = next;
            }
            current
        }
        // The face each edge is used by, so two faces that meet at an edge land in one piece.
        let mut users: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
        for (index, face) in shell.faces.iter().enumerate() {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    users.entry(coedge.edge).or_default().push(index);
                }
            }
        }
        for indices in users.values() {
            for pair in indices.windows(2) {
                let (one, other) = (root(&mut parent, pair[0]), root(&mut parent, pair[1]));
                if one != other {
                    parent[other] = one;
                }
            }
        }
        let mut pieces: BTreeMap<usize, Vec<Face>> = BTreeMap::new();
        let mut faces = std::mem::take(&mut shell.faces);
        for (index, face) in faces.drain(..).enumerate() {
            let group = root(&mut parent, index);
            pieces.entry(group).or_default().push(face);
        }
        shells.extend(pieces.into_values().map(|faces| Shell { faces }));
    }
    body.shells = shells;
    body
}

/// A body-to-body boolean: routes all-planar solids through the exact planar cell
/// decomposition fast-path, and routes curved or mixed-surface solids through [`crate::fuse::general_fuse`].
///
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
                    match body.kind {
                        cadio_model::BodyKind::Solid => "solid",
                        cadio_model::BodyKind::Sheet => "sheet",
                        cadio_model::BodyKind::Wire => "wire",
                        cadio_model::BodyKind::NonManifold => "non-manifold",
                    }
                ),
            ));
        }
        if body.shells.iter().all(|shell| shell.faces.is_empty()) {
            return Err(KernelError::unsupported(
                Capability::Boolean(operation),
                "a solid with no face bounds nothing",
            ));
        }
    }
    if !(is_planar_linear_body(a) && is_planar_linear_body(b)) {
        for body in [a, b] {
            if !is_closed_manifold(body) {
                return Err(KernelError::unsupported(
                    Capability::Boolean(operation),
                    "an operand has an open boundary or degenerate topology and cannot bound a closed solid",
                ));
            }
        }
        return combine_curved_bodies(a, b, operation, tolerance);
    }
    // Cells that lie on one surface and share an edge are one face: the decomposition splits
    // them, and a caller reading a face count wants the faces a person sees.
    // The decomposition's cells are the model; a reader that wants the faces a person sees asks
    // `merge::faces` for them (display, measurement, export), so a later boolean still sees the
    // cells it was built from.
    let mut body = split_shells(assemble(a, b, operation, tolerance)?);
    crate::pcurve::fill_pcurves(&mut body);
    if body
        .shells
        .first()
        .is_none_or(|shell| shell.faces.is_empty())
    {
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            "the operation leaves nothing: the two bodies do not overlap in the way asked for",
        ));
    }
    // A result that is not closed is not a solid; saying so beats returning one that looks like
    // one, and the validator's own check names what is wrong.
    let triangles = crate::tessellate::tessellate(&body, tolerance)?;
    if !crate::tessellate::is_closed(&triangles) {
        // Name the edge that does not close and the faces that name it, and say whether the pair
        // touches without enclosing anything: that is the case this closure cannot decide, and it
        // is a different sentence from "the result is not a manifold".
        let mut users: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        for face in body.shells.iter().flat_map(|shell| shell.faces.iter()) {
            for coedge in face.loops.iter().flat_map(|loop_| loop_.coedges.iter()) {
                users.entry(coedge.edge).or_default().push(face.id);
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
        let why = match (open, touching_axis(a, b, tolerance.linear)) {
            (Some(open), Some(axis)) => format!(
                "{open}: the two bodies touch with no volume between them ({axis} within \
                 {:.1e}), and a tangent contact is outside this closure",
                tolerance.linear
            ),
            (Some(open), None) => format!(
                "{open}: the result is not a closed manifold, which coincident or tangent faces \
                 are outside this closure to build"
            ),
            (None, _) => "the result is not a closed manifold: coincident or tangent faces are \
                          outside this closure"
                .to_owned(),
        };
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            why,
        ));
    }
    crate::validate::validate(&body).map_err(|error| {
        KernelError::unsupported(
            Capability::Boolean(operation),
            match error.check() {
                "Euler characteristic" => {
                    "the result's faces do not close a solid: a handle or a pinch is outside \
                     this closure"
                }
                other => other,
            },
        )
    })?;
    Ok(body)
}

/// Deterministic manifold closure check using `BTreeMap<EntityId, usize>` coedge counts.
///
/// A body with coedges is open if any referenced edge is used fewer than twice. A body with
/// no coedges/edges is closed only when every face lies on a closed full-period surface
/// (`Torus`, `Sphere`, `Revolution`, or multi-patch `Nurbs`).
pub(crate) fn is_closed_manifold(body: &Body) -> bool {
    let face_count: usize = body.shells.iter().map(|shell| shell.faces.len()).sum();
    if face_count == 0 {
        return false;
    }
    let mut edge_uses: BTreeMap<EntityId, usize> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    *edge_uses.entry(coedge.edge).or_insert(0) += 1;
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

/// Whether every face and coedge actually evaluated in `body.shells` lies on a plane with straight
/// line edges, matching what the planar [`assemble`] fast-path accepts.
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

/// Route curved or mixed-surface solid operands through the analytic cylinder-on-plate closure
/// when strictly applicable, and through [`crate::fuse::general_fuse`] for all general curved,
/// mixed, NURBS-edge planar, or multi-step solids.
fn combine_curved_bodies(
    a: &Body,
    b: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if matches!(
        operation,
        BooleanOperation::Union | BooleanOperation::Removal
    ) {
        match crate::boolean::combine_cylinder_closure(a, b, operation, tolerance) {
            Ok(body) => return Ok(body),
            Err(KernelError::Unsupported { .. }) => {}
            Err(other) => return Err(other),
        }
    }
    crate::fuse::general_fuse(a, b, operation, tolerance).map(|res| res.body)
}

/// The body a boolean assembles: subdivide, classify, keep, weld.
///
/// Cellular subdivision, classification, and assembly make a **concave** solid ordinary: a cell
/// is classified by a ray cast against the whole other body, not by a tree whose leaves assume
/// what is behind a face.
#[doc(hidden)]
pub fn assemble(
    a: &Body,
    b: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let polygons_a = polygons_of(a, operation)?;
    let polygons_b = polygons_of(b, operation)?;
    // Each body's face planes, with the box of the faces on each, under one index: a piece finds
    // the planes that can reach it instead of meeting every plane of the other body.
    let cutters_a = Cutters::of(&polygons_a, tolerance.linear);
    let cutters_b = Cutters::of(&polygons_b, tolerance.linear);

    // Subdivide each body's faces by the other body's nearby face planes: what is left are cells
    // that lie wholly inside or wholly outside the other body.
    let a_cells = subdivide(polygons_a.clone(), &cutters_b, tolerance.linear);
    let b_cells = subdivide(polygons_b.clone(), &cutters_a, tolerance.linear);
    // Every vertex either body's cells produced, including the cells that will be discarded:
    // a kept cell's edge may need a vertex that only a discarded cell has, and without it the
    // welded mesh has a T-junction and no closure.
    let mut every_vertex: Vec<Point3> = Vec::new();
    for cell in a_cells.iter().chain(b_cells.iter()) {
        every_vertex.extend(cell.points.iter().copied());
    }
    // The faces themselves, with their planes and boxes: a cell or a ray asks this index which
    // faces can reach it, so parity casts and coincident-face tests never touch a far face.
    let facets_a = Facets::of(polygons_a, tolerance.linear);
    let facets_b = Facets::of(polygons_b, tolerance.linear);

    let coincident = |operation: BooleanOperation| {
        KernelError::unsupported(
            Capability::Boolean(operation),
            "a cell lies on the other body's surface and the operation cannot decide which side \
             keeps it: a coincident face is a union's to drop, and a cut or an intersection \
             meeting the kept body face to face is outside this closure",
        )
    };

    // Whether a cell and the surface it lies on face the same way: the same way means both are
    // the outer boundary there, and opposite means the other body's material is behind it. The
    // comparison is an exact orientation when the two are near-coplanar, where a rounded dot
    // product could name the wrong side.
    let same_way = |cell: &Polygon, other: Vector3| -> bool { csg::orientation(cell, other) > 0.0 };

    // Union decides a coincident cell: keep it when the two surfaces face the same way (a
    // boundary both bodies share), drop it when they face each other (a seam inside the result).
    // A cut and an intersection keep the refusal, in words that say so.
    let decide =
        |operation: BooleanOperation, side: Side, cell: &Polygon, tool: bool| -> Option<bool> {
            Some(match (operation, side) {
                (BooleanOperation::Union, Side::Inside) => false,
                (BooleanOperation::Union, Side::Outside) => true,
                (BooleanOperation::Union, Side::On(other)) => same_way(cell, other),
                (BooleanOperation::Removal, Side::Inside) => tool,
                (BooleanOperation::Removal, Side::Outside) => !tool,
                (BooleanOperation::Intersection, Side::Inside) => true,
                (BooleanOperation::Intersection, Side::Outside) => false,
                (_, Side::On(_)) => return None,
            })
        };

    let mut kept: Vec<Polygon> = Vec::new();
    for cell in a_cells {
        let side =
            classify(&facets_b, &cell, tolerance.linear).ok_or_else(|| coincident(operation))?;
        let Some(keep) = decide(operation, side, &cell, false) else {
            return Err(coincident(operation));
        };
        if keep {
            kept.push(cell);
        }
    }
    for cell in b_cells {
        let side =
            classify(&facets_a, &cell, tolerance.linear).ok_or_else(|| coincident(operation))?;
        let Some(keep) = decide(operation, side, &cell, true) else {
            return Err(coincident(operation));
        };
        if keep {
            // The tool's inside becomes the cavity: its faces turn to face the material.
            kept.push(if operation == BooleanOperation::Removal {
                flipped(cell)
            } else {
                cell
            });
        }
    }

    body_from_polygons(kept, &every_vertex, tolerance)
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

/// One body's faces, each with the plane it lies in and the box it occupies, under one BVH.
///
/// A boolean asks two questions of the other body — which planes can cut a piece, and which faces
/// a cell or a ray can meet — and both are answered from this index rather than by walking every
/// face in turn.
struct Facets {
    polygons: Vec<Polygon>,
    planes: Vec<Option<csg::Plane>>,
    bounds: Option<Aabb3>,
    tree: Bvh,
}

impl Facets {
    fn of(polygons: Vec<Polygon>, tolerance: f64) -> Self {
        let boxes: Vec<Aabb3> = polygons.iter().map(polygon_box).collect();
        let items: Vec<(usize, Aabb3)> = boxes
            .iter()
            .enumerate()
            .map(|(index, box_)| (index, box_.expanded(tolerance)))
            .collect();
        Self {
            planes: polygons.iter().map(csg::Plane::of).collect(),
            bounds: boxes.iter().copied().reduce(Aabb3::union),
            tree: Bvh::build(&items),
            polygons,
        }
    }
}

/// The distinct planes a body's faces lie in, each with the box of the faces on it, under a BVH.
struct Cutters {
    planes: Vec<csg::Plane>,
    tree: Bvh,
}

impl Cutters {
    fn of(polygons: &[Polygon], tolerance: f64) -> Self {
        let mut planes: Vec<csg::Plane> = Vec::new();
        let mut regions: Vec<Aabb3> = Vec::new();
        for polygon in polygons {
            let Some(plane) = csg::Plane::of(polygon) else {
                continue;
            };
            let region = polygon_box(polygon).expanded(tolerance);
            match planes.iter().position(|known| same_plane(known, &plane)) {
                Some(at) => regions[at] = regions[at].union(region),
                None => {
                    planes.push(plane);
                    regions.push(region);
                }
            }
        }
        let items: Vec<(usize, Aabb3)> = regions.iter().copied().enumerate().collect();
        Self {
            planes,
            tree: Bvh::build(&items),
        }
    }
}

/// Whether two planes are one plane, within the band the closure states.
fn same_plane(one: &csg::Plane, other: &csg::Plane) -> bool {
    (one.normal.dot(other.normal) - 1.0).abs() <= 1e-9 && (one.offset - other.offset).abs() <= 1e-7
}

/// The box a polygon occupies.
fn polygon_box(polygon: &Polygon) -> Aabb3 {
    let first = polygon
        .points
        .first()
        .copied()
        .unwrap_or_else(|| Point3::new(0.0, 0.0, 0.0));
    Aabb3::from_points(polygon.points.iter().copied()).unwrap_or_else(|| Aabb3::new(first, first))
}

/// Split polygons by the other body's nearby face planes until no piece straddles one.
///
/// A piece asks the index which faces reach its box and is clipped only by those planes, so a
/// face on the far side of the other body never cuts it — not even through the infinite plane it
/// lies in. A vertex that a nearer cut misses is filled in afterwards by
/// [`insert_collinear_vertices`], which is where a T-junction on a neighbouring face is repaired.
fn subdivide(polygons: Vec<Polygon>, cutters: &Cutters, tolerance: f64) -> Vec<Polygon> {
    let mut pieces: Vec<Polygon> = Vec::with_capacity(polygons.len());
    for polygon in polygons {
        let region = polygon_box(&polygon).expanded(tolerance);
        let mut current = vec![polygon];
        // `query_aabb` answers ascending and without repeats, so the cuts are taken in one
        // deterministic order whatever the tree's shape is (K0).
        for index in cutters.tree.query_aabb(region) {
            let plane = &cutters.planes[index];
            let mut next = Vec::with_capacity(current.len());
            for piece in current {
                let (front, back, on) = csg::split(&piece, plane, tolerance);
                if let Some(on) = on {
                    // In this plane already: nothing to cut.
                    next.push(on);
                    continue;
                }
                next.extend(front);
                next.extend(back);
            }
            current = next;
        }
        pieces.extend(current);
    }
    pieces
        .into_iter()
        .filter(|piece| polygon_area(piece) > tolerance * tolerance)
        .collect()
}

/// The area of a planar polygon, from its signed shoelace in its own plane.
fn polygon_area(polygon: &Polygon) -> f64 {
    let Some(plane) = csg::Plane::of(polygon) else {
        return 0.0;
    };
    let mut total = 0.0;
    for index in 1..polygon.points.len() - 1 {
        let a = polygon.points[index] - polygon.points[0];
        let b = polygon.points[index + 1] - polygon.points[0];
        total += a.cross(b).dot(plane.normal) * 0.5;
    }
    total.abs()
}

/// Whether a cell lies inside a body, by casting rays from its middle.
///
/// A ray along an axis would graze an axis-aligned body's edges all day, so the directions are
/// deliberately awkward and a grazing hit throws the attempt away rather than counting it.
/// Which side of a body a cell is on, or the surface it lies on.
enum Side {
    Inside,
    Outside,
    /// The cell lies on the body's surface, and this is that surface's outward normal.
    On(Vector3),
}

fn classify(facets: &Facets, cell: &Polygon, tolerance: f64) -> Option<Side> {
    let count = cell.points.len();
    let middle = Point3::new(
        cell.points.iter().map(|p| p.x).sum::<f64>() / count as f64,
        cell.points.iter().map(|p| p.y).sum::<f64>() / count as f64,
        cell.points.iter().map(|p| p.z).sum::<f64>() / count as f64,
    );
    // A cell lying on the other body's surface has no side to be on: that is a coincident
    // face, which the closure refuses rather than deciding by a ray that starts on the plane.
    // Only a face whose box holds the middle can hold it, so the index says which to try.
    for index in facets
        .tree
        .query_aabb(Aabb3::new(middle, middle).expanded(tolerance))
    {
        let Some(plane) = facets.planes.get(index).copied().flatten() else {
            continue;
        };
        if plane.signed_distance(middle).abs() <= tolerance
            && csg::inside(&facets.polygons[index], plane.normal, middle)
        {
            return Some(Side::On(plane.normal));
        }
    }
    const DIRECTIONS: [[f64; 3]; 5] = [
        [0.6, 0.5, 0.624_5],
        [-0.37, 0.83, 0.42],
        [0.13, -0.91, 0.39],
        [0.71, 0.11, -0.69],
        [-0.55, -0.31, 0.77],
    ];
    let mut answered: i32 = 0;
    for direction in DIRECTIONS {
        let Some(ray) = Vector3::new(direction[0], direction[1], direction[2]).normalized() else {
            continue;
        };
        match ray_inside(facets, middle, ray, tolerance) {
            Some(true) => answered += 1,
            Some(false) => answered -= 1,
            None => continue,
        }
        if answered.abs() >= 2 {
            return Some(if answered > 0 {
                Side::Inside
            } else {
                Side::Outside
            });
        }
    }
    None
}

/// One ray's answer: `Some(inside)` when it did not graze anything.
fn ray_inside(facets: &Facets, from: Point3, direction: Vector3, tolerance: f64) -> Option<bool> {
    // The ray meets the body only inside the box that holds it, so the search is that segment and
    // only the faces whose boxes reach it. A face behind the start or beyond the body is never
    // tested, which is what makes the parity count a local question.
    let Some(bounds) = facets.bounds else {
        return Some(false);
    };
    // The index is built over boxes grown by the tolerance, so the hull the ray is clipped to is
    // grown the same way: a ray that grazes the hull within the tolerance is a graze, not a miss.
    let Some((enter, exit)) = ray_box(bounds.expanded(tolerance), from, direction) else {
        return Some(false);
    };
    if exit <= tolerance {
        return Some(false);
    }
    let start = enter.max(0.0);
    let Some(segment) = Aabb3::from_points([from + direction * start, from + direction * exit])
    else {
        return Some(false);
    };
    let mut hits = 0;
    for index in facets.tree.query_aabb(segment.expanded(tolerance)) {
        let plane = facets.planes.get(index).copied().flatten()?;
        let denominator = plane.normal.dot(direction);
        if denominator.abs() <= 1e-12 {
            continue;
        }
        let distance = (plane.offset - plane.normal.dot(Vector3::from(from))) / denominator;
        if distance <= tolerance {
            continue;
        }
        let hit = from + direction * distance;
        // A hit on or beside an edge is a graze: the count it contributes is not trustworthy.
        if near_boundary(&facets.polygons[index], hit, tolerance) {
            return None;
        }
        // Inside is decided exactly, so a hit along an edge cannot be counted on a rounded
        // crossing the way an interpolated x would allow.
        if csg::inside(&facets.polygons[index], plane.normal, hit) {
            hits += 1;
        }
    }
    Some(hits % 2 == 1)
}

/// The range of the ray's parameter inside a box, or `None` where the ray misses it.
fn ray_box(box_: Aabb3, from: Point3, direction: Vector3) -> Option<(f64, f64)> {
    let (mut enter, mut exit) = (f64::NEG_INFINITY, f64::INFINITY);
    for (origin, step, low, high) in [
        (from.x, direction.x, box_.min.x, box_.max.x),
        (from.y, direction.y, box_.min.y, box_.max.y),
        (from.z, direction.z, box_.min.z, box_.max.z),
    ] {
        if step.abs() <= f64::MIN_POSITIVE {
            if origin < low || origin > high {
                return None;
            }
            continue;
        }
        let one = (low - origin) / step;
        let two = (high - origin) / step;
        enter = enter.max(one.min(two));
        exit = exit.min(one.max(two));
    }
    (enter <= exit).then_some((enter, exit))
}

/// Whether a point is within tolerance of a polygon's boundary.
fn near_boundary(polygon: &Polygon, point: Point3, tolerance: f64) -> bool {
    let count = polygon.points.len();
    for index in 0..count {
        let from = polygon.points[index];
        let to = polygon.points[(index + 1) % count];
        if distance_to_segment(point, from, to) <= tolerance {
            return true;
        }
    }
    false
}

fn distance_to_segment(point: Point3, from: Point3, to: Point3) -> f64 {
    let direction = to - from;
    let length = direction.length();
    if length <= f64::MIN_POSITIVE {
        return point.distance(from);
    }
    let unit = direction * (1.0 / length);
    let along = (point - from).dot(unit).clamp(0.0, length);
    (point - (from + unit * along)).length()
}

fn polygons_of(body: &Body, operation: BooleanOperation) -> Result<Vec<Polygon>, KernelError> {
    let mut polygons = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(SurfaceDef::Plane { normal, .. }) = body.surface(face.surface) else {
                return Err(KernelError::unsupported(
                    Capability::Boolean(operation),
                    "a body boolean needs planar faces: this body has a face that is not a plane",
                ));
            };
            let outward = match face.sense {
                Sense::Forward => *normal,
                Sense::Reversed => *normal * -1.0,
            };
            for (index, loop_) in face.loops.iter().enumerate() {
                let mut points = Vec::with_capacity(loop_.coedges.len());
                for coedge in &loop_.coedges {
                    let edge = body.edge(coedge.edge).ok_or_else(|| {
                        KernelError::unsupported(
                            Capability::Boolean(operation),
                            "a face names an edge the body does not have",
                        )
                    })?;
                    let curve = body.curve(edge.curve).ok_or_else(|| {
                        KernelError::unsupported(
                            Capability::Boolean(operation),
                            "an edge names a curve the body does not have",
                        )
                    })?;
                    if !matches!(curve, CurveDef::Line { .. }) {
                        return Err(KernelError::unsupported(
                            Capability::Boolean(operation),
                            "a body boolean needs straight edges: this body has an edge that is \
                             not a line",
                        ));
                    }
                    let start = match coedge.sense {
                        Sense::Forward => edge.vertices[0],
                        Sense::Reversed => edge.vertices[1],
                    };
                    let vertex = body.vertex(start).ok_or_else(|| {
                        KernelError::unsupported(
                            Capability::Boolean(operation),
                            "an edge names a vertex the body does not have",
                        )
                    })?;
                    if points.last() != Some(&vertex.point) {
                        points.push(vertex.point);
                    }
                }
                if points.len() < 3 {
                    continue;
                }

                // The outer loop runs with the face's outward normal; a hole runs against it.
                let mut polygon = Polygon { points };
                let plane = csg::Plane::of(&polygon).ok_or_else(|| {
                    KernelError::unsupported(
                        Capability::Boolean(operation),
                        "a face's loop is degenerate, so it has no plane",
                    )
                })?;
                let wants_forward = index == 0;
                let agrees = plane.normal.dot(outward) > 0.0;
                if wants_forward != agrees {
                    polygon.points.reverse();
                }
                polygons.push(polygon);
            }
        }
    }
    Ok(polygons)
}

fn flipped(polygon: Polygon) -> Polygon {
    let mut points = polygon.points;
    points.reverse();
    Polygon { points }
}

/// Weld polygons into a body: shared vertices and edges, one face per polygon.
fn body_from_polygons(
    polygons: Vec<Polygon>,
    every_vertex: &[Point3],
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let mut builder = Builder::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut by_cluster: BTreeMap<usize, EntityId> = BTreeMap::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut by_edge: BTreeMap<(EntityId, EntityId), EntityId> = BTreeMap::new();
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut faces = Vec::new();

    // Every point the cells named, clustered so that two vertices within the tolerance are one.
    // The cell vertices come first, so the cluster's representative keeps the place the first
    // face named for it (K0).
    let mut candidates: Vec<Point3> = every_vertex.to_vec();
    candidates.extend(
        polygons
            .iter()
            .flat_map(|polygon| polygon.points.iter().copied()),
    );
    let weld = Weld::of(&candidates, tolerance.linear);
    let mut vertex_of = |point: Point3, builder: &mut Builder, vertices: &mut Vec<Vertex>| {
        let root = weld.root(point);
        if let Some(id) = by_cluster.get(&root) {
            return *id;
        }
        let id = builder.id();
        vertices.push(Vertex {
            id,
            point: weld.point(root),
            tolerance,
        });
        by_cluster.insert(root, id);
        id
    };

    // Every vertex any face has: an edge of one face may pass through a vertex of another,
    // which is a T-junction, and a mesh that keeps it is not watertight.
    let mut all_points: Vec<Point3> = weld.representatives();
    all_points.sort_by_key(|point| point_key(*point));
    all_points.dedup_by(|left, right| point_key(*left) == point_key(*right));

    for polygon in polygons {
        if polygon.points.len() < 3 {
            continue;
        }
        let polygon = Polygon {
            points: insert_collinear_vertices(polygon.points, &all_points, tolerance.linear),
        };
        let Some(plane) = csg::Plane::of(&polygon) else {
            continue;
        };
        let ids: Vec<EntityId> = polygon
            .points
            .iter()
            .map(|point| vertex_of(*point, &mut builder, &mut vertices))
            .collect();
        let surface = surfaces
            .iter()
            .position(|surface| match surface {
                SurfaceDef::Plane { normal, origin } => {
                    (normal.dot(plane.normal) - 1.0).abs() <= 1e-9
                        && (normal.dot(Vector3::from(*origin)) - plane.offset).abs()
                            <= tolerance.linear
                }
                _ => false,
            })
            .unwrap_or_else(|| {
                let origin = plane.normal * plane.offset;
                surfaces.push(SurfaceDef::Plane {
                    origin: Point3::new(origin.x, origin.y, origin.z),
                    normal: plane.normal,
                });
                surfaces.len() - 1
            });

        let mut coedges = Vec::with_capacity(ids.len());
        for index in 0..ids.len() {
            let (from, to) = (ids[index], ids[(index + 1) % ids.len()]);
            if from == to {
                continue;
            }
            let ordered = if from < to { (from, to) } else { (to, from) };
            let edge = match by_edge.get(&ordered) {
                Some(id) => *id,
                None => {
                    let from_point = vertices
                        .iter()
                        .find(|vertex| vertex.id == from)
                        .map(|vertex| vertex.point);
                    let to_point = vertices
                        .iter()
                        .find(|vertex| vertex.id == to)
                        .map(|vertex| vertex.point);
                    let (Some(from_point), Some(to_point)) = (from_point, to_point) else {
                        continue;
                    };
                    curves.push(CurveDef::line(from_point, to_point));
                    let id = builder.id();
                    edges.push(Edge {
                        id,
                        curve: CurveRef(curves.len() - 1),
                        vertices: [from, to],
                        tolerance,
                    });
                    by_edge.insert(ordered, id);
                    id
                }
            };
            let edge_vertices = edges
                .iter()
                .find(|candidate| candidate.id == edge)
                .map(|candidate| candidate.vertices);
            let Some(edge_vertices) = edge_vertices else {
                continue;
            };
            coedges.push(Coedge {
                pcurve: None,
                edge,
                sense: if edge_vertices[0] == from {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
            });
        }
        if coedges.len() < 3 {
            continue;
        }
        faces.push(Face {
            domain: None,
            id: builder.id(),
            surface: SurfaceRef(surface),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges,
            }],
            tolerance,
        });
    }

    Ok(Body {
        kind: cadio_model::BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![Shell { faces }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance,
    })
}

/// The welding a boolean needs: one vertex per cluster of points within the tolerance.
///
/// The bucket grid this replaces rounded `x / tolerance` to an integer, so two vertices that share
/// a point stayed two whenever that point sat near a half-integer multiple — and where the body
/// stood in the world decided the answer. Clustering asks the question the tolerance states: two
/// points within `tolerance.linear` are one vertex. The cluster's representative is the first
/// point of it the input named, so the identity does not depend on the order points are met.
struct Weld {
    /// The cluster root of every point the input named, by exact value.
    root_of: BTreeMap<(u64, u64, u64), usize>,
    /// The point each cluster root stands on.
    point_of: BTreeMap<usize, Point3>,
}

impl Weld {
    /// Cluster `points` within `tolerance`, keeping one representative per cluster.
    fn of(points: &[Point3], tolerance: f64) -> Self {
        // A probe box grown by the tolerance finds every pair that could be within it; the exact
        // distance then decides, so a diagonal pair the boxes bring together is not merged.
        let boxes: Vec<(usize, Aabb3)> = points
            .iter()
            .enumerate()
            .map(|(index, point)| (index, Aabb3::new(*point, *point).expanded(tolerance)))
            .collect();
        let mut parent: Vec<usize> = (0..points.len()).collect();
        for (one, other) in Bvh::build(&boxes).self_overlap_pairs() {
            if points[one].distance(points[other]) <= tolerance {
                merge_clusters(&mut parent, one, other);
            }
        }
        let mut root_of = BTreeMap::new();
        let mut point_of = BTreeMap::new();
        for (index, point) in points.iter().enumerate() {
            let root = cluster_root(&mut parent, index);
            root_of.insert(point_key(*point), root);
            point_of.insert(root, points[root]);
        }
        Self { root_of, point_of }
    }

    /// The cluster a point belongs to.
    fn root(&self, point: Point3) -> usize {
        *self
            .root_of
            .get(&point_key(point))
            .expect("every welded point is one the cells named")
    }

    /// The point a cluster stands on.
    fn point(&self, root: usize) -> Point3 {
        self.point_of[&root]
    }

    /// One point per cluster, in cluster order.
    fn representatives(&self) -> Vec<Point3> {
        self.point_of.values().copied().collect()
    }
}

/// The exact value of a point as a comparable key: equal coordinates share a key, and a signed
/// zero is the same point as an unsigned one.
fn point_key(point: Point3) -> (u64, u64, u64) {
    let bits = |value: f64| {
        if value == 0.0 {
            0.0f64.to_bits()
        } else {
            value.to_bits()
        }
    };
    (bits(point.x), bits(point.y), bits(point.z))
}

/// The root of a cluster, with the path compressed on the way.
fn cluster_root(parent: &mut [usize], index: usize) -> usize {
    let mut root = index;
    while parent[root] != root {
        root = parent[root];
    }
    let mut walk = index;
    while parent[walk] != root {
        let next = parent[walk];
        parent[walk] = root;
        walk = next;
    }
    root
}

/// Join two clusters, keeping the lower root so the representative is deterministic.
fn merge_clusters(parent: &mut [usize], one: usize, other: usize) {
    let (one, other) = (cluster_root(parent, one), cluster_root(parent, other));
    if one != other {
        parent[one.max(other)] = one.min(other);
    }
}

/// Insert, in order, every vertex that lies on one of a polygon's edges.
///
/// The BSP clips a face where another solid's plane crosses it, and the faces beside it keep a
/// vertex the clipped one now has: the edge between them is one segment on one side and two on
/// the other. Inserting the missing vertices on the longer side turns that back into a matching
/// pair, which is what a watertight mesh needs.
fn insert_collinear_vertices(points: Vec<Point3>, all: &[Point3], tolerance: f64) -> Vec<Point3> {
    let mut out = Vec::with_capacity(points.len() * 2);
    let count = points.len();
    for index in 0..count {
        let from = points[index];
        let to = points[(index + 1) % count];
        out.push(from);
        let direction = to - from;
        let length = direction.length();
        if length <= tolerance {
            continue;
        }
        let unit = direction * (1.0 / length);
        let mut insertions: Vec<(f64, Point3)> = Vec::new();
        for candidate in all {
            if candidate.distance(from) <= tolerance || candidate.distance(to) <= tolerance {
                continue;
            }
            let offset = *candidate - from;
            let along = offset.dot(unit);
            if along <= tolerance || along >= length - tolerance {
                continue;
            }
            let perpendicular = (offset - unit * along).length();
            if perpendicular <= tolerance {
                insertions.push((along, *candidate));
            }
        }
        insertions.sort_by(|left, right| left.0.total_cmp(&right.0));
        for (_, point) in insertions {
            if out
                .last()
                .is_some_and(|last| last.distance(point) <= tolerance)
            {
                continue;
            }
            out.push(point);
        }
    }
    out
}
