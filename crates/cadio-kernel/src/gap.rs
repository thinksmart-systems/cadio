//! The gap between two bodies: how far apart their surfaces are.
//!
//! A fit and a clearance are about two parts placed against one another, so the measurement is
//! surface to surface — over the analytic surfaces the two bodies are drawn on, never over the
//! triangles they happen to tessellate to. A tessellation's chord is not a fact about the part, so a
//! gap measured from one moves when the display tolerance does; measured from the surfaces, it is
//! the geometry's own answer to the last digit.
//!
//! Two bodies that share material have no gap, and the answer is zero rather than a negative
//! number: what happens where they overlap is interference's question.
//!
//! The answer is a pair of points, one on each boundary, that are nearer to each other than any
//! other pair, and it is found by alternating exact projections: project a point of one body onto
//! the other — [`crate::classify::point_body_distance`], which is the surface's own inversion where
//! the trim carries it and the rim's own curve where it does not — and that answer back again. Every
//! step then holds a pair of points that really are on the two surfaces, so its distance is an upper
//! bound that falls to the minimum of its own basin, and a face-pair that cannot beat the best answer
//! is never visited at all (the boxes below are that broad phase). The seeds are a deterministic
//! sample grid over each face, the point furthest inside its trim, and its rims, so a closest pair
//! that stands on an edge is found from an edge.
//!
//! Faces of one body are neighbours of each other and of nothing in the other body, so no adjacency
//! is excluded here — the corner-gap problem [`crate::wall::min_wall`] has cannot arise between two
//! bodies.

use cadio_model::{Body, BodyKind, Domain, EntityId, Face, Point3, SurfaceDef, Tolerance};

use crate::classify::{DistanceIndex, PointLocation, classify_point, point_body_distance};
use crate::error::KernelError;
use crate::spatial::{Aabb3, Bvh};
use crate::ssi::{SsiOutcome, intersect_surfaces};
use crate::surface_eval::SurfaceEval;
use crate::wall::{face_box, in_face, parameter_box, rim_points};

/// The distance between two bodies' surfaces, and the two faces it was measured between.
///
/// The faces are what makes the answer a place and not only a number: a fit that fails names the
/// region a reader has to look at, the way a wall does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub distance: f64,
    pub between: [EntityId; 2],
}

/// The intervals a face's parameters are seeded in, so a grid of `(SEEDS + 1)²` points.
const SEEDS: usize = 4;

/// How many alternating projections one seed is followed through.
const PROJECTIONS: usize = 24;

/// How many projections in a row may fail to improve the distance before the pair has settled.
///
/// The two points keep creeping along a flat valley long after the distance between them has stopped
/// moving — two parallel plates have a whole face of equally nearest pairs — and it is the distance
/// this measures, not the pair.
const STALLED: usize = 3;

/// How far a projection may move a point before it is still worth another one, relative to the size
/// of the pair being measured.
const STILL: f64 = 1e-13;

/// The distance between `a`'s and `b`'s surfaces, or zero where they share material.
pub fn bodies_gap(a: &Body, b: &Body, tolerance: Tolerance) -> Result<Gap, KernelError> {
    let one = BodyFaces::of(a, tolerance);
    let other = BodyFaces::of(b, tolerance);
    if one.faces.is_empty() || other.faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "a body with no faces has no distance to another",
        });
    }

    // Where the two surfaces meet *inside both trims* they touch, and the gap there is zero: a curve of
    // shared points is not a distance. A pair of surfaces that cross outside the piece either face
    // carries meets nowhere at all, which is what the trim is asked for.
    if let Some([left, right]) = meet(&one, &other, tolerance) {
        return Ok(Gap {
            distance: 0.0,
            between: [left, right],
        });
    }

    // A body wholly inside another shares material without its surfaces ever crossing: the answer is
    // a parity question, and it is `classify_point` that answers it.
    if let Some([inner, outer]) = contained(a, b, tolerance) {
        return Ok(Gap {
            distance: 0.0,
            between: [inner, outer],
        });
    }
    if let Some([inner, outer]) = contained(b, a, tolerance) {
        return Ok(Gap {
            distance: 0.0,
            between: [outer, inner],
        });
    }

    // Both directions are swept: a small feature of `b` facing a large face of `a` is a basin the
    // seeds of `a`'s face may never enter, and the same question asked from the other side reaches it.
    let forward = sweep(&one, &other, tolerance, None, 0.0);
    let backward = sweep(&other, &one, tolerance, forward, 0.0)
        .map(|(distance, from, onto)| (distance, onto, from));
    let best = match (forward, backward) {
        (Some(found), Some(also)) if also.0 < found.0 => Some(also),
        (found, _) => found,
    };

    match best {
        Some((distance, one, other)) => Ok(Gap {
            distance,
            between: [one, other],
        }),
        None => Err(KernelError::unsupported(
            crate::capability::Capability::MassProperties,
            "no face of this body has a position to measure against",
        )),
    }
}

/// Fast-path boolean query for interference broad-phase using prebuilt [`BodyFaces`],
/// returning `true` iff `bodies_gap(a, b)` would be `<= tolerance.linear()`, short-circuiting as
/// soon as any witness within tolerance is found.
pub(crate) fn bodies_within_tolerance_indexed(
    one: &BodyFaces<'_>,
    other: &BodyFaces<'_>,
    tolerance: Tolerance,
) -> Result<bool, KernelError> {
    if one.faces.is_empty() || other.faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "a body with no faces has no distance to another",
        });
    }
    if meet(one, other, tolerance).is_some()
        || contained(one.body, other.body, tolerance).is_some()
        || contained(other.body, one.body, tolerance).is_some()
    {
        return Ok(true);
    }
    let threshold = tolerance.linear();
    let forward = sweep(one, other, tolerance, None, threshold);
    if forward.is_some_and(|(d, _, _)| d <= threshold) {
        return Ok(true);
    }
    let backward = sweep(other, one, tolerance, forward, threshold);
    Ok(backward.is_some_and(|(d, _, _)| d <= threshold))
}

/// One body's faces, in its own order, with the box of each and the tree over those boxes.
pub(crate) struct BodyFaces<'a> {
    body: &'a Body,
    faces: Vec<&'a Face>,
    bounds: Vec<Option<Aabb3>>,
    param_domains: Vec<Option<Domain>>,
    tree: Bvh,
    distance_index: Option<DistanceIndex<'a>>,
}

impl<'a> BodyFaces<'a> {
    pub(crate) fn of(body: &'a Body, tolerance: Tolerance) -> Self {
        let faces: Vec<&Face> = body.shells.iter().flat_map(|shell| &shell.faces).collect();
        let bounds = face_bounds(body, &faces, tolerance);
        let param_domains = faces
            .iter()
            .map(|face| {
                body.surface(face.surface).map(|surface| {
                    let ((u0, u1), (v0, v1)) = parameter_box(body, face, surface, tolerance);
                    Domain::new(u0, u1, v0, v1)
                })
            })
            .collect();
        let tree = Bvh::build(&indexed(&bounds));
        let distance_index = DistanceIndex::new(body, tolerance).ok();
        Self {
            body,
            faces,
            bounds,
            param_domains,
            tree,
            distance_index,
        }
    }
}

/// The two faces whose surfaces meet inside **both** trims, when any pair does.
fn meet(one: &BodyFaces<'_>, other: &BodyFaces<'_>, tolerance: Tolerance) -> Option<[EntityId; 2]> {
    for (left_index, right_index) in one.tree.overlap_pairs(&other.tree) {
        let (Some(left), Some(right)) = (one.faces.get(left_index), other.faces.get(right_index))
        else {
            continue;
        };
        let (Some(left_surface), Some(right_surface)) = (
            one.body.surface(left.surface),
            other.body.surface(right.surface),
        ) else {
            continue;
        };
        let outcome = intersect_surfaces(
            left_surface,
            domain_of(one.body, left, left_surface, tolerance),
            right_surface,
            domain_of(other.body, right, right_surface, tolerance),
            tolerance,
        );
        let Ok(outcome) = outcome else {
            continue;
        };
        let (Some(left_bounds), Some(right_bounds)) =
            (one.bounds[left_index], other.bounds[right_index])
        else {
            continue;
        };
        if touches(
            &Faces {
                body: one.body,
                face: left,
                surface: left_surface,
            },
            &Faces {
                body: other.body,
                face: right,
                surface: right_surface,
            },
            &outcome,
            left_bounds.union(right_bounds).diagonal(),
            tolerance,
        ) {
            return Some([left.id, right.id]);
        }
    }
    None
}

/// One face, read with the body that carries it.
#[derive(Clone, Copy)]
struct Faces<'a> {
    body: &'a Body,
    face: &'a Face,
    surface: &'a SurfaceDef,
}

/// Whether the relation's own shared points lie inside both trims.
///
/// `intersect_surfaces` answers for two *bounded patches*, and it states a relation when the surfaces
/// meet inside the parameter boxes it was given. A box is not a trim: a plate's cap box still rectifies
/// across the hole cut in it, so a cylinder standing in that hole meets the cap's *surface* in circles
/// that lie in no part of the cap. Those are not contact, and the trim is what says so.
fn touches(
    one: &Faces<'_>,
    other: &Faces<'_>,
    outcome: &SsiOutcome,
    reach: f64,
    tolerance: Tolerance,
) -> bool {
    let on_both =
        |point: Point3| on_trim(one, point, tolerance) && on_trim(other, point, tolerance);
    match outcome {
        SsiOutcome::Disjoint => false,
        // One surface drawn as two patches states no curve between them: what says they meet is a
        // point of one patch being a point of the other, so each patch's own witnesses are asked.
        SsiOutcome::Coincident { .. } => face_points(one.body, one.face, tolerance)
            .into_iter()
            .chain(face_points(other.body, other.face, tolerance))
            .any(on_both),
        SsiOutcome::TangentPoint { point, .. } => on_both(*point),
        SsiOutcome::TangentLine { origin, direction } => {
            let Some(direction) = direction.normalized() else {
                return false;
            };
            // The line touches both patches somewhere within their boxes, so it is walked across them.
            (-STEPS..=STEPS).any(|step| {
                let along = reach * step as f64 / STEPS as f64;
                on_both(*origin + direction * along)
            })
        }
        SsiOutcome::Transverse { branches } => branches.iter().any(|branch| {
            (0..=STEPS).any(|step| {
                let t = step as f64 / STEPS as f64;
                on_both(branch.curve_3d.point_at(t))
            })
        }),
    }
}

/// How many places a shared curve or line is sampled at before the trim is believed.
const STEPS: i32 = 8;

/// Whether a point of the two surfaces is inside one face's trim.
fn on_trim(face: &Faces<'_>, point: Point3, tolerance: Tolerance) -> bool {
    let ((u0, u1), (v0, v1)) = parameter_box(face.body, face.face, face.surface, tolerance);
    let Some(projection) =
        face.surface
            .closest_point(point, Some(Domain::new(u0, u1, v0, v1)), tolerance.linear())
    else {
        return false;
    };
    // A point sampled from a fitted curve stands a rounding off the surface it was fitted to.
    projection.distance <= tolerance.linear() * 4.0
        && in_face(
            face.body,
            face.face,
            (projection.u, projection.v),
            tolerance,
        )
}

/// The closest pair of boundary points, found by alternating exact projections from the seeds of every
/// face of `source`.
///
/// `best` carries a pair already found, in `(distance, source face, target face)` order, so a second
/// sweep starts with its broad phase already closed and costs one projection per face that could beat it.
fn sweep(
    source: &BodyFaces<'_>,
    target: &BodyFaces<'_>,
    tolerance: Tolerance,
    best: Option<(f64, EntityId, EntityId)>,
    early_stop: f64,
) -> Option<(f64, EntityId, EntityId)> {
    let mut best = best;
    for (index, face) in source.faces.iter().enumerate() {
        let Some(surface) = source.body.surface(face.surface) else {
            continue;
        };
        // A face whose own box cannot reach the other body inside the best answer found so far holds
        // no closer pair, and neither does any face of the target beyond it.
        let Some(bounds) = source.bounds[index] else {
            continue;
        };
        let reach = best.map(|found| found.0).unwrap_or(f64::INFINITY);
        if target.tree.query_aabb(bounds.expanded(reach)).is_empty() {
            continue;
        }
        for seed in seeds(source.body, face, surface, tolerance) {
            let mut point = seed;
            let mut current = face.id;
            let mut reached = f64::INFINITY;
            let mut stalled = 0;
            for _ in 0..PROJECTIONS {
                let Some(near) = closest_on_body(target, point, tolerance) else {
                    break;
                };
                if best.is_none_or(|found| near.0 < found.0) {
                    best = Some((near.0, current, near.1));
                }
                if near.0 < reached - STILL * (1.0 + near.0) {
                    reached = near.0;
                    stalled = 0;
                } else {
                    stalled += 1;
                    if stalled >= STALLED {
                        break;
                    }
                }
                if near.0 <= early_stop {
                    return best;
                }
                // Back onto this body: the next projection starts from a point that really is on the
                // surface it is projected from, so every step measures a pair of boundary points, and
                // the face it lands on is the one the pair is named after.
                let Some(back) = closest_on_body(source, near.2, tolerance) else {
                    break;
                };
                let movement = back.2.distance(point);
                point = back.2;
                current = back.1;
                if movement <= STILL * (1.0 + near.0) {
                    break;
                }
            }
        }
    }
    best
}

/// The box of every face of one body, in the body's own face order.
fn face_bounds(body: &Body, faces: &[&Face], tolerance: Tolerance) -> Vec<Option<Aabb3>> {
    faces
        .iter()
        .map(|face| {
            let surface = body.surface(face.surface)?;
            Some(face_box(body, face, surface, tolerance))
        })
        .collect()
}

/// The boxes a broad phase is built over, as the `(face index, box)` pairs a [`Bvh`] takes.
fn indexed(bounds: &[Option<Aabb3>]) -> Vec<(usize, Aabb3)> {
    bounds
        .iter()
        .enumerate()
        .filter_map(|(index, bounds)| bounds.map(|bounds| (index, bounds)))
        .collect()
}

/// The parameter box a face's surface is stated over, which is how an intersection is asked about a
/// patch rather than a whole surface.
fn domain_of(body: &Body, face: &Face, surface: &SurfaceDef, tolerance: Tolerance) -> Domain {
    let ((u0, u1), (v0, v1)) = parameter_box(body, face, surface, tolerance);
    Domain::new(u0, u1, v0, v1)
}

/// Every point a body is probed at when asking whether it lies inside another: the inside of each of
/// its faces and their rims.
fn witnesses(body: &Body, tolerance: Tolerance) -> Vec<(EntityId, Point3)> {
    let mut found = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for point in face_points(body, face, tolerance) {
                found.push((face.id, point));
            }
        }
    }
    found
}

/// The points one face is read at: the inside of its trim and the ends and middles of its rims.
fn face_points(body: &Body, face: &Face, tolerance: Tolerance) -> Vec<Point3> {
    let mut found = Vec::new();
    if let Some((point, _)) = crate::classify::sample_interior_point(body, face, tolerance) {
        found.push(point);
    }
    found.extend(rim_points(body, face, 2));
    found
}

/// The two faces `inner` shares material through, when it lies inside `outer`.
fn contained(inner: &Body, outer: &Body, tolerance: Tolerance) -> Option<[EntityId; 2]> {
    if inner.kind != BodyKind::Solid {
        return None;
    }
    // Containment needs the two bodies to occupy the same place at all, which is one box question
    // and saves the parity rays a pair of parts that stand apart has no answer for.
    let reach = |body: &Body| {
        body.shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .filter_map(|face| body.surface(face.surface).map(|surface| (face, surface)))
            .map(|(face, surface)| face_box(body, face, surface, tolerance))
            .reduce(Aabb3::union)
    };
    let (Some(inner_bounds), Some(outer_bounds)) = (reach(inner), reach(outer)) else {
        return None;
    };
    if !inner_bounds.intersects(&outer_bounds) {
        return None;
    }
    for (face, point) in witnesses(inner, tolerance) {
        let Ok(location) = classify_point(outer, point, tolerance) else {
            continue;
        };
        if location == PointLocation::Outside {
            continue;
        }
        let nearest = point_body_distance(outer, point, tolerance)
            .ok()
            .map(|extremum| extremum.face)
            .or_else(|| {
                outer
                    .shells
                    .iter()
                    .flat_map(|shell| &shell.faces)
                    .next()
                    .map(|face| face.id)
            })?;
        return Some([face, nearest]);
    }
    None
}

/// The exact closest point of a body to `point`, and the face it stands on.
///
/// Two readings of the same question, and the smaller of the two is the answer because each is a
/// point that really is on the body: `classify::point_body_distance`, which follows the trim and each
/// rim's own curve, and each face's own surface projection where that face carries it —
/// [`in_face`], which knows a seam-bounded face from a trimmed one. A projection onto a trimmed face
/// is clamped into the face's own parameter box, which for these parameterisations is the closest
/// point of the bounded patch because the two partials are perpendicular.
fn closest_on_body(
    target: &BodyFaces<'_>,
    point: Point3,
    tolerance: Tolerance,
) -> Option<(f64, EntityId, Point3)> {
    let mut best = target
        .distance_index
        .as_ref()
        .and_then(|idx| idx.distance(point).ok())
        .map(|extrema| (extrema.distance, extrema.face, extrema.point));
    let candidates: Vec<usize> = match best {
        Some((dist, _, _)) => target
            .tree
            .query_aabb(Aabb3::new(point, point).expanded(dist + tolerance.linear())),
        None => (0..target.faces.len()).collect(),
    };
    for idx in candidates {
        let face = target.faces[idx];
        let (Some(surface), Some(domain)) =
            (target.body.surface(face.surface), target.param_domains[idx])
        else {
            continue;
        };
        let Some(projection) = surface.closest_point(point, Some(domain), tolerance.linear())
        else {
            continue;
        };
        if best.is_some_and(|found| projection.distance >= found.0) {
            continue;
        }
        if !in_face(target.body, face, (projection.u, projection.v), tolerance) {
            continue;
        }
        best = Some((projection.distance, face.id, projection.point));
    }
    best
}

/// The points a face is projected from: a grid over its own parameters, the point furthest inside its
/// trim, and its rims.
fn seeds(body: &Body, face: &Face, surface: &SurfaceDef, tolerance: Tolerance) -> Vec<Point3> {
    let ((u0, u1), (v0, v1)) = parameter_box(body, face, surface, tolerance);
    let mut found = Vec::new();
    for i in 0..=SEEDS {
        for j in 0..=SEEDS {
            let u = u0 + (u1 - u0) * i as f64 / SEEDS as f64;
            let v = v0 + (v1 - v0) * j as f64 / SEEDS as f64;
            // A grid over the parameter box is not a grid over the face: a plate's hole leaves cells
            // inside its own box that belong to no material, and a seed there is not on the body.
            if !in_face(body, face, (u, v), tolerance) {
                continue;
            }
            found.push(surface.eval(u, v).point);
        }
    }
    if let Some((point, _)) = crate::classify::sample_interior_point(body, face, tolerance) {
        found.push(point);
    }
    found.extend(rim_points(body, face, 2));
    found
}
