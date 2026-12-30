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

use std::sync::OnceLock;

use cadio_model::{Body, BodyKind, Domain, EntityId, Face, Point3, SurfaceDef, Tolerance};

use crate::classify::{DistanceIndex, PointClassifier, PointLocation, PreparedFaceTrim};
use crate::error::KernelError;
use crate::spatial::{Aabb3, Bvh};
use crate::ssi::{SsiOutcome, intersect_surfaces};
use crate::surface_eval::SurfaceEval;
use crate::wall::{face_box, is_seam_full_face, parameter_box, rim_points};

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
    match bodies_gap_indexed(&one, &other, tolerance, None)? {
        Some(gap) => Ok(gap),
        None => Err(KernelError::unsupported(
            crate::capability::Capability::MassProperties,
            "no face of this body has a position to measure against",
        )),
    }
}

/// Exact surface-to-surface gap using prebuilt [`BodyFaces`], with an optional `max_reach` bound.
///
/// When `max_reach` is `Some(cap)`, faces and body pairs whose AABBs are separated by strictly
/// more than `cap` are skipped; returns `Ok(None)` when no pair of boundary points lies within `cap`.
pub(crate) fn bodies_gap_indexed(
    one: &BodyFaces<'_>,
    other: &BodyFaces<'_>,
    tolerance: Tolerance,
    max_reach: Option<f64>,
) -> Result<Option<Gap>, KernelError> {
    if one.faces.is_empty() || other.faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "a body with no faces has no distance to another",
        });
    }

    if let (Some(cap), Some(box_a), Some(box_b)) = (max_reach, one.overall, other.overall)
        && !box_a.expanded(cap).intersects(&box_b)
    {
        return Ok(None);
    }

    // Where the two surfaces meet *inside both trims* they touch, and the gap there is zero: a curve of
    // shared points is not a distance. A pair of surfaces that cross outside the piece either face
    // carries meets nowhere at all, which is what the trim is asked for.
    if let Some([left, right]) = meet(one, other, tolerance) {
        return Ok(Some(Gap {
            distance: 0.0,
            between: [left, right],
        }));
    }

    // A body wholly inside another shares material without its surfaces ever crossing: the answer is
    // a parity question, and it is `PointClassifier` that answers it.
    if let Some([inner, outer]) = contained_indexed(one, other, tolerance) {
        return Ok(Some(Gap {
            distance: 0.0,
            between: [inner, outer],
        }));
    }
    if let Some([inner, outer]) = contained_indexed(other, one, tolerance) {
        return Ok(Some(Gap {
            distance: 0.0,
            between: [outer, inner],
        }));
    }

    // Both directions are swept: a small feature of `b` facing a large face of `a` is a basin the
    // seeds of `a`'s face may never enter, and the same question asked from the other side reaches it.
    let forward = sweep(one, other, tolerance, None, 0.0, max_reach);
    let backward = sweep(other, one, tolerance, forward, 0.0, max_reach)
        .map(|(distance, from, onto)| (distance, onto, from));
    let best = match (forward, backward) {
        (Some(found), Some(also)) if also.0 < found.0 => Some(also),
        (found, _) => found,
    };

    Ok(best.map(|(distance, left, right)| Gap {
        distance,
        between: [left, right],
    }))
}

/// Fast-path boolean query for interference broad-phase using prebuilt [`BodyFaces`],
/// returning `true` iff `bodies_gap(a, b)` would be `<= tolerance.linear()`, short-circuiting as
/// soon as any witness within tolerance is found.
pub(crate) fn bodies_within_tolerance_indexed(
    one: &BodyFaces<'_>,
    other: &BodyFaces<'_>,
    tolerance: Tolerance,
) -> Result<bool, KernelError> {
    bodies_within_distance_indexed(one, other, tolerance, tolerance.linear())
}

/// Fast-path boolean query returning `true` iff the exact surface-to-surface gap between `one`
/// and `other` is `<= max_distance`, short-circuiting as soon as any exact witness within
/// `max_distance` is found.
pub(crate) fn bodies_within_distance_indexed(
    one: &BodyFaces<'_>,
    other: &BodyFaces<'_>,
    tolerance: Tolerance,
    max_distance: f64,
) -> Result<bool, KernelError> {
    if one.faces.is_empty() || other.faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "a body with no faces has no distance to another",
        });
    }
    let threshold = max_distance.max(0.0);
    if let (Some(box_a), Some(box_b)) = (one.overall, other.overall)
        && !box_a.expanded(threshold).intersects(&box_b)
    {
        return Ok(false);
    }
    let face_pairs = one.tree.overlap_pairs_within(&other.tree, threshold);
    if face_pairs.is_empty() {
        return Ok(contained_indexed(one, other, tolerance).is_some()
            || contained_indexed(other, one, tolerance).is_some());
    }
    // Fast exact-surface contact witness: test boundary vertices/midpoints/interior samples of
    // overlapping face pairs directly against the opposite face's analytic surface and trim.
    // Any hit proves exact distance <= threshold without running SSI, PointClassifier, or building
    // full-body DistanceIndex charts.
    for &(left_idx, right_idx) in &face_pairs {
        if face_witness_touches_face(one, left_idx, other, right_idx, tolerance, threshold)
            || face_witness_touches_face(other, right_idx, one, left_idx, tolerance, threshold)
        {
            return Ok(true);
        }
    }
    let (hit, inconclusive) = meet_checked(one, other, tolerance);
    if hit.is_some()
        || contained_indexed(one, other, tolerance).is_some()
        || contained_indexed(other, one, tolerance).is_some()
    {
        return Ok(true);
    }
    // Only short-circuit when every overlapping face pair was mathematically proven
    // `SsiOutcome::Disjoint`, neither solid is contained in the other (Jordan-Brouwer
    // separation), and we are only testing zero-gap contact (`threshold <= tolerance.linear()`).
    if !inconclusive
        && threshold <= tolerance.linear()
        && one.body.kind == BodyKind::Solid
        && other.body.kind == BodyKind::Solid
    {
        return Ok(false);
    }
    let forward = sweep(one, other, tolerance, None, threshold, Some(threshold));
    if forward.is_some_and(|(d, _, _)| d <= threshold) {
        return Ok(true);
    }
    let backward = sweep(other, one, tolerance, forward, threshold, Some(threshold));
    Ok(backward.is_some_and(|(d, _, _)| d <= threshold))
}

fn face_witness_touches_face(
    src: &BodyFaces<'_>,
    src_idx: usize,
    dst: &BodyFaces<'_>,
    dst_idx: usize,
    tolerance: Tolerance,
    threshold: f64,
) -> bool {
    let (Some(dst_face), Some(dst_domain), Some(dst_box)) = (
        dst.faces.get(dst_idx),
        dst.param_domains[dst_idx],
        dst.bounds[dst_idx],
    ) else {
        return false;
    };
    let Some(dst_surface) = dst.body.surface(dst_face.surface) else {
        return false;
    };
    let dst_expanded = dst_box.expanded(threshold);
    for &point in src.face_witness_points(src_idx) {
        if !dst_expanded.contains_point(point) {
            continue;
        }
        let Some(proj) = dst_surface.closest_point(point, Some(dst_domain), tolerance.linear())
        else {
            continue;
        };
        if proj.distance <= threshold && dst.in_face_cached(dst_idx, (proj.u, proj.v)) {
            return true;
        }
    }
    false
}

/// One body's faces, in its own order, with the box of each and the tree over those boxes.
pub(crate) struct BodyFaces<'a> {
    body: &'a Body,
    tolerance: Tolerance,
    faces: Vec<&'a Face>,
    bounds: Vec<Option<Aabb3>>,
    overall: Option<Aabb3>,
    param_domains: Vec<Option<Domain>>,
    seam_full: Vec<bool>,
    trims: Vec<OnceLock<Option<PreparedFaceTrim<'a>>>>,
    tree: Bvh,
    distance_index: OnceLock<Option<DistanceIndex<'a>>>,
    classifier: OnceLock<PointClassifier<'a>>,
    witnesses: OnceLock<Vec<(EntityId, Point3)>>,
    face_witnesses: Vec<OnceLock<Vec<Point3>>>,
    face_seeds: Vec<OnceLock<Vec<Point3>>>,
}

impl<'a> BodyFaces<'a> {
    pub(crate) fn of(body: &'a Body, tolerance: Tolerance) -> Self {
        let faces: Vec<&Face> = body.shells.iter().flat_map(|shell| &shell.faces).collect();
        let bounds = face_bounds(body, &faces, tolerance);
        let overall = bounds.iter().flatten().copied().reduce(Aabb3::union);
        let mut param_domains = Vec::with_capacity(faces.len());
        let mut seam_full = Vec::with_capacity(faces.len());
        for face in &faces {
            if let Some(surface) = body.surface(face.surface) {
                let range @ ((u0, u1), (v0, v1)) = parameter_box(body, face, surface, tolerance);
                param_domains.push(Some(Domain::new(u0, u1, v0, v1)));
                seam_full.push(is_seam_full_face(body, face, surface, range));
            } else {
                param_domains.push(None);
                seam_full.push(false);
            }
        }
        let tree = Bvh::build(&indexed(&bounds));
        let trims = (0..faces.len()).map(|_| OnceLock::new()).collect();
        let face_witnesses = (0..faces.len()).map(|_| OnceLock::new()).collect();
        let face_seeds = (0..faces.len()).map(|_| OnceLock::new()).collect();
        Self {
            body,
            tolerance,
            faces,
            bounds,
            overall,
            param_domains,
            seam_full,
            trims,
            tree,
            distance_index: OnceLock::new(),
            classifier: OnceLock::new(),
            witnesses: OnceLock::new(),
            face_witnesses,
            face_seeds,
        }
    }

    fn trim_of(&self, index: usize) -> Option<&PreparedFaceTrim<'a>> {
        self.trims[index]
            .get_or_init(|| PreparedFaceTrim::new(self.body, self.faces[index], self.tolerance))
            .as_ref()
    }

    fn in_face_cached(&self, index: usize, uv: (f64, f64)) -> bool {
        if self.seam_full[index]
            && let Some(domain) = self.param_domains[index]
        {
            let margin = self.tolerance.linear().max(1e-9);
            if uv.0 >= domain.u0 - margin
                && uv.0 <= domain.u1 + margin
                && uv.1 >= domain.v0 - margin
                && uv.1 <= domain.v1 + margin
            {
                return true;
            }
        }
        self.trim_of(index).is_some_and(|trim| trim.contains_uv(uv))
    }

    fn face_witness_points(&self, index: usize) -> &[Point3] {
        self.face_witnesses[index]
            .get_or_init(|| face_points(self.body, self.faces[index], self.tolerance))
    }

    fn distance_index(&self) -> Option<&DistanceIndex<'a>> {
        self.distance_index
            .get_or_init(|| DistanceIndex::new(self.body, self.tolerance).ok())
            .as_ref()
    }

    fn classifier(&self) -> &PointClassifier<'a> {
        self.classifier
            .get_or_init(|| PointClassifier::new(self.body, self.tolerance))
    }

    fn witnesses(&self) -> &[(EntityId, Point3)] {
        self.witnesses
            .get_or_init(|| witnesses(self.body, self.tolerance))
    }

    fn face_seeds(&self, index: usize, face: &Face, surface: &SurfaceDef) -> &[Point3] {
        self.face_seeds[index].get_or_init(|| seeds(self, index, face, surface, self.tolerance))
    }
}

/// The two faces whose surfaces meet inside **both** trims, when any pair does.
fn meet(one: &BodyFaces<'_>, other: &BodyFaces<'_>, tolerance: Tolerance) -> Option<[EntityId; 2]> {
    meet_checked(one, other, tolerance).0
}

/// Like [`meet`], also reporting whether any overlapping face pair failed exact SSI.
fn meet_checked(
    one: &BodyFaces<'_>,
    other: &BodyFaces<'_>,
    tolerance: Tolerance,
) -> (Option<[EntityId; 2]>, bool) {
    let mut inconclusive = false;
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
        let (Some(left_domain), Some(right_domain)) = (
            one.param_domains[left_index],
            other.param_domains[right_index],
        ) else {
            continue;
        };
        let outcome = intersect_surfaces(
            left_surface,
            left_domain,
            right_surface,
            right_domain,
            tolerance,
        );
        let Ok(outcome) = outcome else {
            inconclusive = true;
            continue;
        };
        if matches!(outcome, SsiOutcome::Disjoint) {
            continue;
        }
        let (Some(left_bounds), Some(right_bounds)) =
            (one.bounds[left_index], other.bounds[right_index])
        else {
            inconclusive = true;
            continue;
        };
        if touches(
            &Faces {
                faces: one,
                index: left_index,
                face: left,
                surface: left_surface,
                domain: left_domain,
            },
            &Faces {
                faces: other,
                index: right_index,
                face: right,
                surface: right_surface,
                domain: right_domain,
            },
            &outcome,
            left_bounds.union(right_bounds).diagonal(),
            tolerance,
        ) {
            return (Some([left.id, right.id]), inconclusive);
        }
        // `touches` tests finite parameter samples on transverse/coincident branches, which can
        // miss a narrow overlap inside nonrectangular trims; keep the distance fallback active.
        inconclusive = true;
    }
    (None, inconclusive)
}

/// One face, read with the body that carries it.
#[derive(Clone, Copy)]
struct Faces<'a, 'b> {
    faces: &'a BodyFaces<'b>,
    index: usize,
    face: &'b Face,
    surface: &'b SurfaceDef,
    domain: Domain,
}

/// Whether the relation's own shared points lie inside both trims.
///
/// `intersect_surfaces` answers for two *bounded patches*, and it states a relation when the surfaces
/// meet inside the parameter boxes it was given. A box is not a trim: a plate's cap box still rectifies
/// across the hole cut in it, so a cylinder standing in that hole meets the cap's *surface* in circles
/// that lie in no part of the cap. Those are not contact, and the trim is what says so.
fn touches(
    one: &Faces<'_, '_>,
    other: &Faces<'_, '_>,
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
        SsiOutcome::Coincident { .. } => face_points(one.faces.body, one.face, tolerance)
            .into_iter()
            .chain(face_points(other.faces.body, other.face, tolerance))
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
        SsiOutcome::TangentCircle { arcs } => arcs.iter().any(|arc| {
            let bounds = |side: &Faces<'_, '_>| {
                let trim = side.faces.trim_of(side.index)?;
                let path = crate::pcurve::project_within(side.surface, arc, tolerance.linear())?;
                crate::face_split::contact_stops(side.faces.body, side.face, trim, &path, tolerance)
            };
            let mut stops = bounds(one).unwrap_or_else(|| vec![0., 1.]);
            if let Some(other) = bounds(other) {
                stops.extend(other);
            }
            stops.sort_by(f64::total_cmp);
            stops.iter().any(|&t| on_both(arc.point_at(t)))
                || stops
                    .windows(2)
                    .any(|ts| on_both(arc.point_at(0.5 * (ts[0] + ts[1]))))
        }),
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
fn on_trim(face: &Faces<'_, '_>, point: Point3, tolerance: Tolerance) -> bool {
    let Some(projection) = face
        .surface
        .closest_point(point, Some(face.domain), tolerance.linear())
    else {
        return false;
    };
    // A point sampled from a fitted curve stands a rounding off the surface it was fitted to.
    projection.distance <= tolerance.linear() * 4.0
        && face
            .faces
            .in_face_cached(face.index, (projection.u, projection.v))
}

/// The closest pair of boundary points, found by alternating exact projections from the seeds of every
/// face of `source`.
///
/// `best` carries a pair already found, in `(distance, source face, target face)` order, so a second
/// sweep starts with its broad phase already closed and costs one projection per face that could beat it.
/// `max_reach`, when `Some(cap)`, prunes faces that cannot hold a pair within `cap`.
fn sweep(
    source: &BodyFaces<'_>,
    target: &BodyFaces<'_>,
    tolerance: Tolerance,
    best: Option<(f64, EntityId, EntityId)>,
    early_stop: f64,
    max_reach: Option<f64>,
) -> Option<(f64, EntityId, EntityId)> {
    let cap = max_reach.unwrap_or(f64::INFINITY);
    let mut best = best;
    let dedup_tol = (tolerance.linear() * 10.0).max(1e-9);
    let mut seen_seeds: Vec<Point3> = Vec::new();
    let mut seen_target: Vec<Point3> = Vec::new();
    for (index, face) in source.faces.iter().enumerate() {
        let Some(surface) = source.body.surface(face.surface) else {
            continue;
        };
        // A face whose own box cannot reach the other body inside the best answer found so far
        // (or `cap`) holds no closer pair, and neither does any face of the target beyond it.
        let Some(bounds) = source.bounds[index] else {
            continue;
        };
        let reach = best.map(|found| found.0).unwrap_or(f64::INFINITY).min(cap);
        if target.tree.query_aabb(bounds.expanded(reach)).is_empty() {
            continue;
        }
        for &seed in source.face_seeds(index, face, surface) {
            if seen_seeds.iter().any(|p| p.distance(seed) <= dedup_tol) {
                continue;
            }
            if seen_seeds.len() < 512 {
                seen_seeds.push(seed);
            }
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
                if seen_target.iter().any(|p| p.distance(near.2) <= dedup_tol) {
                    break;
                }
                if seen_target.len() < 512 {
                    seen_target.push(near.2);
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
fn contained_indexed(
    inner: &BodyFaces<'_>,
    outer: &BodyFaces<'_>,
    tolerance: Tolerance,
) -> Option<[EntityId; 2]> {
    if inner.body.kind != BodyKind::Solid || outer.body.kind != BodyKind::Solid {
        return None;
    }
    let (Some(inner_bounds), Some(outer_bounds)) = (inner.overall, outer.overall) else {
        return None;
    };
    if !inner_bounds.intersects(&outer_bounds) {
        return None;
    }
    let outer_expanded = outer_bounds.expanded(tolerance.linear());
    let mut classifier: Option<&PointClassifier<'_>> = None;
    for &(face, point) in inner.witnesses() {
        if !outer_expanded.contains_point(point) {
            continue;
        }
        let clf = classifier.get_or_insert_with(|| outer.classifier());
        let Ok(location) = clf.classify(point) else {
            continue;
        };
        if location == PointLocation::Outside {
            continue;
        }
        let nearest = outer
            .distance_index()
            .and_then(|idx| idx.distance(point).ok())
            .map(|extremum| extremum.face)
            .or_else(|| outer.faces.first().map(|face| face.id))?;
        return Some([face, nearest]);
    }
    None
}

/// The exact closest point of a body to `point`, and the face it stands on.
///
/// Two readings of the same question, and the smaller of the two is the answer because each is a
/// point that really is on the body: `classify::DistanceIndex::distance`, which follows the trim and
/// each rim's own curve, and each face's own surface projection where that face carries it —
/// cached [`BodyFaces::in_face_cached`], which knows a seam-bounded face from a trimmed one.
fn closest_on_body(
    target: &BodyFaces<'_>,
    point: Point3,
    tolerance: Tolerance,
) -> Option<(f64, EntityId, Point3)> {
    let mut best = target
        .distance_index()
        .and_then(|idx| idx.distance(point).ok())
        .map(|extrema| (extrema.distance, extrema.face, extrema.point));
    let candidates: Vec<usize> = match best {
        Some((dist, _, _)) => target
            .tree
            .query_aabb(Aabb3::new(point, point).expanded(dist + tolerance.linear())),
        None => (0..target.faces.len()).collect(),
    };
    let has_index = best.is_some();
    for idx in candidates {
        // `DistanceIndex::distance` already evaluates surface + rim projection for every
        // trimmed face; only seam-bounded full-period faces need the box-based trim fallback.
        if has_index && !target.seam_full[idx] {
            continue;
        }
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
        if !target.in_face_cached(idx, (projection.u, projection.v)) {
            continue;
        }
        best = Some((projection.distance, face.id, projection.point));
    }
    best
}

/// The points a face is projected from: a grid over its own parameters, the point furthest inside its
/// trim, and its rims.
fn seeds(
    source: &BodyFaces<'_>,
    index: usize,
    face: &Face,
    surface: &SurfaceDef,
    tolerance: Tolerance,
) -> Vec<Point3> {
    let Some(domain) = source.param_domains[index] else {
        return Vec::new();
    };
    let (u0, u1) = (domain.u0, domain.u1);
    let (v0, v1) = (domain.v0, domain.v1);
    let mut found = Vec::new();
    for i in 0..=SEEDS {
        for j in 0..=SEEDS {
            let u = u0 + (u1 - u0) * i as f64 / SEEDS as f64;
            let v = v0 + (v1 - v0) * j as f64 / SEEDS as f64;
            // A grid over the parameter box is not a grid over the face: a plate's hole leaves cells
            // inside its own box that belong to no material, and a seed there is not on the body.
            if !source.in_face_cached(index, (u, v)) {
                continue;
            }
            found.push(surface.eval(u, v).point);
        }
    }
    if let Some((point, _)) = crate::classify::sample_interior_point(source.body, face, tolerance) {
        found.push(point);
    }
    found.extend(rim_points(source.body, face, 2));
    found
}
