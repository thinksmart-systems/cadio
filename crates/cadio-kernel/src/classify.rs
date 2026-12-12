//! Where a point stands against a face and against a solid, exactly.
//!
//! Three questions, one chart. A face is a piece of a surface trimmed by loops of coedges; asking
//! whether a parameter pair is on the face means asking whether it is inside the trim, and asking
//! whether a point is on a solid means asking whether the trim says so. So the module first turns a
//! face into the **chart** its loops draw in the surface's own parameters — the rims sampled in
//! `(u, v)` and in space at the same parameters — and every question below is answered from that one
//! representation rather than from a mesh: a chord's error is not a fact about the part.
//!
//! Nothing here matches on a surface kind. A surface is asked only the questions [`SurfaceEval`]
//! publishes — evaluate, invert, the closest point, which parameters wrap — so a surface added later
//! answers these queries the day it answers the trait.
//!
//! A solid is decided by parity, not by "behind a face is material": a ray from the point crosses the
//! boundary an odd number of times exactly when the point is inside, and every ray that touches an
//! edge, a vertex or a silhouette is discarded rather than trusted. The rays are irrational in every
//! component so that a box's own faces and its own edges are never parallel to one (docs/adr/0030).

use cadio_model::{
    Body, BodyKind, CurveDef, Domain, EntityId, Face, PCurve, Point3, Sense, SurfaceDef, Tolerance,
    Vector3,
};

use std::collections::BTreeMap;

use crate::capability::Capability;
use crate::error::KernelError;
use crate::spatial::{Aabb3, Bvh};
use crate::surface_eval::SurfaceEval;

/// Where a point stands against a closed solid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointLocation {
    Inside,
    /// On the boundary, within the tolerance that was asked with, and on this face.
    OnBoundary {
        face: EntityId,
        distance: f64,
    },
    Outside,
}

/// One place a ray meets a face: the parameter it lands at, the point, and whether the meeting is a
/// graze that a parity count must not trust.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayFaceHit {
    pub face: EntityId,
    /// The distance along the ray, in its own direction's units.
    pub t: f64,
    pub uv: (f64, f64),
    pub point: Point3,
    /// The ray touches the face, rather than crossing it: within the tolerance of a trim edge, or
    /// within a rounding of the surface's tangent plane.
    pub grazing: bool,
}

/// The closest point of a body to a query point, and where on the body it stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExtremaResult {
    pub face: EntityId,
    pub point: Point3,
    /// The parameters the extremum stands at, when this build can state them: the surface's own
    /// `(u, v)` for a projection onto a face, or the rim's parameter pair for a rim that inverts.
    pub uv: Option<(f64, f64)>,
    pub distance: f64,
}

/// How near its own tangent plane a ray may run before its meeting is a graze.
///
/// A ray that meets a smooth surface at an angle `θ` from the tangent plane has an intersection
/// condition quadratic in `θ`: the solver's own resolution `ε` in space is reached at a parameter
/// offset `δ ≈ √(2Rε)`, where the meeting stands `|D·N| ≈ δ/R ≈ √(2ε/R)`. At a body's default
/// tolerance and a radius of a few units that is already `2e-5`, so a threshold any tighter than
/// this one reports a tangency as a crossing — twice, at the two points the solver settles on.
const GRAZE: f64 = 1e-4;

/// The reciprocal of `π`, the irrational every probe ray is built from.
const INV_PI: f64 = std::f64::consts::FRAC_1_PI;

/// The reciprocal of `e`, the second irrational a probe ray is built from.
const INV_E: f64 = 1.0 / std::f64::consts::E;

/// The directions classification votes over.
///
/// Every component is irrational, so no face plane and no edge of an axis-aligned body is parallel to
/// a ray: the rays are `1/π` and `1/e` read directly rather than spells of a rounded decimal.
const PROBE_DIRECTIONS: [[f64; 3]; 5] = [
    [1.0, INV_PI, INV_E],
    [INV_PI, 1.0, INV_E],
    [INV_E, INV_PI, 1.0],
    [-1.0, INV_PI, INV_E],
    [INV_PI, -1.0, INV_E],
];

/// The slope of the ray a containment test crosses the rims with: `1/π`, so it is parallel to no rim
/// segment the kernel builds.
const PARITY_SLOPE: f64 = INV_PI;

/// Whether the parameters of a face carry the point: inside the trim, and on the piece of the surface
/// the face was built over.
///
/// A point on the trim's own rim is on the face — a closed region contains its boundary — and the
/// rim is judged in space, so a periodic parameter and a curved chart need no separate rule.
pub fn point_in_face_uv(body: &Body, face: &Face, uv: (f64, f64), tolerance: Tolerance) -> bool {
    PreparedFaceTrim::new(body, face, tolerance).is_some_and(|trim| trim.contains_uv(uv))
}

/// The trim chart for repeated containment queries against the same face.
pub(crate) struct PreparedFaceTrim<'a> {
    surface: &'a SurfaceDef,
    chart: Chart,
    bound: f64,
}

impl<'a> PreparedFaceTrim<'a> {
    pub(crate) fn new(body: &'a Body, face: &Face, tolerance: Tolerance) -> Option<Self> {
        Some(Self {
            surface: body.surface(face.surface)?,
            chart: chart_of(body, face, tolerance)?,
            bound: linear(tolerance),
        })
    }

    pub(crate) fn contains_uv(&self, uv: (f64, f64)) -> bool {
        if !(uv.0.is_finite() && uv.1.is_finite()) {
            return false;
        }
        if covers_uv(&self.chart, uv) {
            return true;
        }
        let at = self.surface.eval(uv.0, uv.1).point;
        self.chart.rim_within(at, self.bound)
    }
}

/// A point strictly inside the face, as far from every rim of the trim as this build can place it.
///
/// Deterministic: a coarse grid over the trim's own parameter box is refined three times toward the
/// cell with the largest clearance, so the answer depends only on the face. The point is on the
/// surface by construction, and the search refuses a candidate the trim does not carry, so a hole in
/// a plate never hands back a point inside the hole.
pub fn sample_interior_point(
    body: &Body,
    face: &Face,
    tolerance: Tolerance,
) -> Option<(Point3, (f64, f64))> {
    let surface = body.surface(face.surface)?;
    let chart = chart_of(body, face, tolerance)?;
    if chart.rims.is_empty() {
        // No trim at all: the face is the whole patch, and its middle is its most interior point.
        let ((u0, u1), (v0, v1)) = chart.range;
        let uv = ((u0 + u1) * 0.5, (v0 + v1) * 0.5);
        return Some((surface.eval(uv.0, uv.1).point, uv));
    }
    let mut cell = chart.range;
    let mut best: Option<((f64, f64), f64)> = None;
    for _ in 0..3 {
        let mut found: Option<((f64, f64), f64)> = None;
        for i in 0..INTERIOR_STEPS {
            for j in 0..INTERIOR_STEPS {
                let u = cell.0.0 + (cell.0.1 - cell.0.0) * (i as f64 + 0.5) / INTERIOR_STEPS as f64;
                let v = cell.1.0 + (cell.1.1 - cell.1.0) * (j as f64 + 0.5) / INTERIOR_STEPS as f64;
                let uv = (u, v);
                if !covers_uv(&chart, uv) {
                    continue;
                }
                let clearance = chart.clearance(uv);
                if clearance <= 0.0 {
                    continue;
                }
                if found.is_none_or(|(_, best)| clearance > best) {
                    found = Some((uv, clearance));
                }
            }
        }
        let Some((uv, _)) = found else {
            break;
        };
        best = found;
        // The next stage looks inside the cell that won, so the answer keeps improving around the
        // same region instead of jumping to another one. Each direction keeps its own width: a chart
        // is not a square, and a band a thousand long and one wide would otherwise be refined by the
        // long side in both.
        let width_u = ((cell.0.1 - cell.0.0) / INTERIOR_STEPS as f64).abs();
        let width_v = ((cell.1.1 - cell.1.0) / INTERIOR_STEPS as f64).abs();
        let (u0, u1) = chart.range.0;
        let (v0, v1) = chart.range.1;
        cell = (
            (
                (uv.0 - width_u).max(u0.min(u1)),
                (uv.0 + width_u).min(u0.max(u1)),
            ),
            (
                (uv.1 - width_v).max(v0.min(v1)),
                (uv.1 + width_v).min(v0.max(v1)),
            ),
        );
    }
    let (uv, _) = best?;
    Some((surface.eval(uv.0, uv.1).point, uv))
}

/// The rows and columns of the interior-point grid.
const INTERIOR_STEPS: usize = 9;

/// The rows and columns of the patch grid a ray is culled through.
const PATCH_STEPS: usize = 6;

#[derive(Clone, Copy)]
struct PatchCell {
    u_range: (f64, f64),
    v_range: (f64, f64),
    bounds: Aabb3,
}

/// Precomputed trim chart and patch bounding boxes for repeated ray queries against one face.
pub struct PreparedRayFace<'a> {
    face: EntityId,
    trim: PreparedFaceTrim<'a>,
    patches: Vec<PatchCell>,
}

impl<'a> PreparedRayFace<'a> {
    /// Precompute trim bounds and patch AABBs once for repeated ray tests against `face`.
    pub fn new(body: &'a Body, face: &Face, tolerance: Tolerance) -> Option<Self> {
        let trim = PreparedFaceTrim::new(body, face, tolerance)?;
        let ((u0, u1), (v0, v1)) = trim.chart.range;
        let mut patches = Vec::with_capacity(PATCH_STEPS * PATCH_STEPS);
        for i in 0..PATCH_STEPS {
            for j in 0..PATCH_STEPS {
                let u_range = (
                    u0 + (u1 - u0) * i as f64 / PATCH_STEPS as f64,
                    u0 + (u1 - u0) * (i + 1) as f64 / PATCH_STEPS as f64,
                );
                let v_range = (
                    v0 + (v1 - v0) * j as f64 / PATCH_STEPS as f64,
                    v0 + (v1 - v0) * (j + 1) as f64 / PATCH_STEPS as f64,
                );
                let bounds = patch_bounds(trim.surface, (u_range, v_range), trim.bound);
                patches.push(PatchCell {
                    u_range,
                    v_range,
                    bounds,
                });
            }
        }
        Some(Self {
            face: face.id,
            trim,
            patches,
        })
    }

    /// Check whether `(u, v)` lies on or inside this prepared face's trimmed parameter domain.
    pub fn contains_uv(&self, uv: (f64, f64)) -> bool {
        self.trim.contains_uv(uv)
    }

    /// Intersect one ray against this prepared face, returning hits in ascending distance order.
    pub fn hits(&self, origin: Point3, direction: cadio_model::Vector3) -> Vec<RayFaceHit> {
        let Some(direction) = direction.normalized() else {
            return Vec::new();
        };
        let mut found: Vec<(f64, f64, f64)> = Vec::new();
        for patch in &self.patches {
            if ray_box(origin, direction, &patch.bounds).is_none() {
                continue;
            }
            for su in 0..2 {
                for sv in 0..2 {
                    let seed = (
                        patch.u_range.0
                            + (patch.u_range.1 - patch.u_range.0) * (su as f64 + 0.5) / 2.0,
                        patch.v_range.0
                            + (patch.v_range.1 - patch.v_range.0) * (sv as f64 + 0.5) / 2.0,
                    );
                    let Some((u, v, t)) = newton_hit(
                        self.trim.surface,
                        seed,
                        origin,
                        direction,
                        self.trim.chart.range,
                        self.trim.bound,
                    ) else {
                        continue;
                    };
                    found.push((t, u, v));
                }
            }
        }
        // Newton reaches the same meeting from several seeds and from both sides of a periodic seam:
        // the meeting is one hit, stated at the parameters that found it first in this order.
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut hits: Vec<RayFaceHit> = Vec::new();
        for (t, u, v) in found {
            if t <= 0.0 {
                continue;
            }
            // Two meetings a rounding of a tangency apart are one meeting: a solver asked for `bound`
            // settles either side of a tangent point, and both sides are the same touch.
            if hits.last().is_some_and(|last| {
                (t - last.t).abs() <= self.trim.bound.max(GRAZE * (1.0 + t.abs()))
            }) {
                continue;
            }
            let at = self.trim.surface.eval(u, v);
            let point = origin + direction * t;
            // A meeting away from the trim that the trim does not carry is a meeting with the surface the
            // face was cut from, not with the face: the ray passes through where this face is not. The
            // rim is what makes a meeting near the trim a graze, so the trim is asked first — a tangent
            // meeting on the untrimmed extension is no hit at all, not a graze to be counted.
            let on_rim = self.trim.chart.rim_within(point, self.trim.bound * 4.0);
            if !on_rim && !covers_uv(&self.trim.chart, (u, v)) {
                continue;
            }
            let grazing = on_rim || direction.dot(at.normal).abs() <= GRAZE;
            hits.push(RayFaceHit {
                face: self.face,
                t,
                uv: (u, v),
                point,
                grazing,
            });
        }
        hits
    }
}

/// Every place a ray meets one face, in ascending distance along the ray.
///
/// A face's parameter box is subdivided, each patch's box culls the ray, and a three-equation Newton
/// solve `S(u, v) = O + t·D` finds the meeting inside the patches that survive. The solve is written
/// against [`SurfaceEval`] alone, so a plane, a cylinder, a sphere and a spline are the same code; a
/// periodic seam that two parameters both address is reported once.
pub fn ray_face_hits(
    body: &Body,
    face: &Face,
    origin: Point3,
    direction: cadio_model::Vector3,
    tolerance: Tolerance,
) -> Vec<RayFaceHit> {
    PreparedRayFace::new(body, face, tolerance)
        .map_or_else(Vec::new, |prepared| prepared.hits(origin, direction))
}

/// Where a point stands against a closed solid.
///
/// The boundary is decided first and in space — the closest point of every face near the probe,
/// including the rims — because a point on the boundary is neither inside nor outside and a parity
/// count through a surface it stands on has no answer. Beyond that, the irrational probe rays vote.
pub fn classify_point(
    body: &Body,
    point: Point3,
    tolerance: Tolerance,
) -> Result<PointLocation, KernelError> {
    refuse_unless_solid(body)?;
    let faces: Vec<&Face> = body.shells.iter().flat_map(|shell| &shell.faces).collect();
    if faces.is_empty() {
        return Ok(PointLocation::Outside);
    }
    let charts: Vec<Option<Chart>> = faces
        .iter()
        .map(|face| chart_of(body, face, tolerance))
        .collect();
    let boxes: Vec<(usize, Aabb3)> = faces
        .iter()
        .enumerate()
        .filter_map(|(index, face)| {
            let surface = body.surface(face.surface)?;
            let chart = charts[index].as_ref()?;
            Some((index, face_bounds(surface, chart, tolerance)))
        })
        .collect();
    let tree = Bvh::build(&boxes);

    // The boundary first: a face whose box the probe touches is asked for its exact distance.
    let probe = Aabb3::new(point, point).expanded(linear(tolerance) * 4.0);
    for index in tree.query_aabb(probe) {
        let Some(face) = faces.get(index) else {
            continue;
        };
        let Some(chart) = charts[index].as_ref() else {
            continue;
        };
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let Some(extrema) = face_extrema(surface, chart, point, tolerance) else {
            continue;
        };
        if extrema.distance <= linear(tolerance) {
            return Ok(PointLocation::OnBoundary {
                face: face.id,
                distance: extrema.distance,
            });
        }
    }

    // Which smooth surface each face is drawn on, for telling a seam from an edge.
    let mut surfaces: BTreeMap<EntityId, usize> = BTreeMap::new();
    for face in &faces {
        surfaces.insert(face.id, face.surface.0);
    }

    // Then the parity count, one vote per ray that met nothing on an edge, a vertex or a silhouette.
    let mut votes: Vec<bool> = Vec::new();
    for direction in PROBE_DIRECTIONS {
        let Some(direction) =
            cadio_model::Vector3::new(direction[0], direction[1], direction[2]).normalized()
        else {
            continue;
        };
        let mut found: Vec<RayFaceHit> = Vec::new();
        for face in &faces {
            found.extend(ray_face_hits(body, face, point, direction, tolerance));
        }
        found.sort_by(|a, b| a.t.total_cmp(&b.t));
        if found.iter().any(|hit| hit.grazing) {
            continue;
        }
        let mut crossings: Vec<RayFaceHit> = Vec::new();
        let mut trustworthy = true;
        for hit in found {
            if let Some(last) = crossings.last()
                && (hit.t - last.t).abs() <= linear(tolerance).max(GRAZE * hit.t.abs())
            {
                // One point, reached by two faces: one smooth surface drawn as two patches is one
                // crossing, and two surfaces is an edge the ray threaded rather than crossed.
                if surfaces.get(&last.face) == surfaces.get(&hit.face) {
                    continue;
                }
                trustworthy = false;
                break;
            }
            crossings.push(hit);
        }
        if !trustworthy {
            continue;
        }
        votes.push(crossings.len() % 2 == 1);
    }
    match (votes.iter().filter(|vote| **vote).count(), votes.len()) {
        (_, 0) => Err(KernelError::Ambiguous {
            predicate: "point in solid",
        }),
        (inside, total) if inside * 2 > total => Ok(PointLocation::Inside),
        (inside, total) if inside * 2 < total => Ok(PointLocation::Outside),
        // A tie is not a majority, so the first ray that could be trusted answers: the votes are
        // generated in a fixed order, and this keeps the answer a function of the input.
        _ => Ok(if votes[0] {
            PointLocation::Inside
        } else {
            PointLocation::Outside
        }),
    }
}

/// The exact closest point of a body to `point`, over every face of a solid or a sheet.
///
/// The broad phase is a [`Bvh`] over the faces' boxes, grown until a face is in reach and then
/// re-queried with the distance that face reported: a face whose box is further than the best
/// distance cannot hold a closer point, so the set that remains is exactly the one that can win.
/// The answer on each face is the surface's own projection when the trim carries it and the rim's
/// own curve when it does not, both exact rather than a triangle's chord.
pub fn point_body_distance(
    body: &Body,
    point: Point3,
    tolerance: Tolerance,
) -> Result<ExtremaResult, KernelError> {
    if body.kind == BodyKind::Wire || body.face_count() == 0 {
        return Err(KernelError::unsupported(
            Capability::MassProperties,
            "a distance to a body needs a surface, and a wire has none",
        ));
    }
    let faces: Vec<&Face> = body.shells.iter().flat_map(|shell| &shell.faces).collect();
    let charts: Vec<Option<Chart>> = faces
        .iter()
        .map(|face| chart_of(body, face, tolerance))
        .collect();
    let boxes: Vec<(usize, Aabb3)> = faces
        .iter()
        .enumerate()
        .filter_map(|(index, face)| {
            let surface = body.surface(face.surface)?;
            let chart = charts[index].as_ref()?;
            Some((index, face_bounds(surface, chart, tolerance)))
        })
        .collect();
    let tree = Bvh::build(&boxes);

    // The search starts where the body's own box ends: no face is nearer than that, and a query far
    // out in space is then one question rather than a climb from a tolerance.
    let reach = boxes
        .iter()
        .map(|(_, bounds)| *bounds)
        .reduce(Aabb3::union)
        .map(|bounds| box_distance(&bounds, point))
        .unwrap_or(0.0)
        .max(linear(tolerance) * 4.0);
    let mut radius = reach;
    let mut answer: Option<(usize, Extremum)> = None;
    for _ in 0..64 {
        let candidates = tree.query_aabb(Aabb3::new(point, point).expanded(radius));
        if candidates.is_empty() {
            radius *= 2.0;
            continue;
        }
        let Some(found) = closest_of(&faces, &charts, body, point, tolerance, &candidates) else {
            break;
        };
        let (_, extremum) = found;
        // A face outside this box stands further than the best distance found inside it, so the
        // answer is exact once the best distance is inside the box — or once every face is in it.
        if extremum.distance <= radius || candidates.len() == boxes.len() {
            answer = Some(found);
            break;
        }
        // The next question is asked at the distance that was found: a face can only win by standing
        // nearer than it, and its own box is at least as near as its surface.
        radius = extremum.distance;
    }
    // Whatever the walk settled on, a body with a face is answered exactly: the whole list is asked
    // when the broad phase did not close in one place.
    let all: Vec<usize> = (0..faces.len()).collect();
    let (index, extremum) = match answer {
        Some(found) => found,
        None => closest_of(&faces, &charts, body, point, tolerance, &all).ok_or_else(|| {
            KernelError::unsupported(
                Capability::MassProperties,
                "no face of this body has a position to measure against",
            )
        })?,
    };
    Ok(ExtremaResult {
        face: faces[index].id,
        point: extremum.point,
        uv: extremum.uv,
        distance: extremum.distance,
    })
}

/// Classification of a split half-edge or sub-face cell at a tangent junction between two faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TangentCellClass {
    /// The cell curves into the interior of the other solid.
    In,
    /// The cell curves into the exterior of the other solid.
    Out,
    /// The two surfaces osculate with aligned outward normals.
    OnShared,
    /// The two surfaces osculate with opposed outward normals.
    OnAntiShared,
}

/// Classify a split half-edge / cell of surface `a` against surface `b` at a tangent junction
/// point `(u_a, v_a)` / `(u_b, v_b)` along tangent direction `direction` (pointing into the cell)
/// by comparing normal curvatures `kappa_n(A)` vs `kappa_n(B)`.
#[allow(clippy::too_many_arguments)]
pub fn classify_tangent_junction(
    a: &SurfaceDef,
    uv_a: (f64, f64),
    sense_a: Sense,
    b: &SurfaceDef,
    uv_b: (f64, f64),
    sense_b: Sense,
    direction: Vector3,
    tolerance: Tolerance,
) -> Option<TangentCellClass> {
    let dir = direction.normalized()?;
    let (na, ka) = normal_and_curvature_along(a, uv_a.0, uv_a.1, dir)?;
    let (nb, kb) = normal_and_curvature_along(b, uv_b.0, uv_b.1, dir)?;
    let out_na = if sense_a == Sense::Forward {
        na
    } else {
        na * -1.0
    };
    let out_nb = if sense_b == Sense::Forward {
        nb
    } else {
        nb * -1.0
    };
    let out_ka = if sense_a == Sense::Forward { ka } else { -ka };
    let out_kb = if sense_b == Sense::Forward { kb } else { -kb };

    let dot = out_na.dot(out_nb);
    if dot.abs() < 1.0 - tolerance.angular.max(1e-6) {
        return None;
    }
    let eps = 1e-8 * (out_ka.abs() + out_kb.abs() + 1.0);
    if dot >= 0.0 {
        let diff = out_ka - out_kb;
        if diff > eps {
            Some(TangentCellClass::Out)
        } else if diff < -eps {
            Some(TangentCellClass::In)
        } else {
            Some(TangentCellClass::OnShared)
        }
    } else {
        // Opposed outward normals: B's interior lies in direction +out_na.
        let sum = out_ka + out_kb;
        if sum > eps {
            Some(TangentCellClass::In)
        } else if sum < -eps {
            Some(TangentCellClass::Out)
        } else {
            Some(TangentCellClass::OnAntiShared)
        }
    }
}

fn normal_and_curvature_along(
    surface: &SurfaceDef,
    u: f64,
    v: f64,
    dir: Vector3,
) -> Option<(Vector3, f64)> {
    let (du, dv, duu, duv, dvv, raw_normal) = match surface {
        SurfaceDef::Nurbs(nurbs) => {
            let d2 = crate::nurbs_ops::evaluate_surface_d2(nurbs, u, v);
            (d2.du, d2.dv, d2.duu, d2.duv, d2.dvv, d2.normal)
        }
        _ => {
            let h = 1e-5;
            let c = surface.eval(u, v);
            let up = surface.eval(u + h, v);
            let um = surface.eval(u - h, v);
            let vp = surface.eval(u, v + h);
            let vm = surface.eval(u, v - h);
            let inv2h = 0.5 / h;
            (
                c.du,
                c.dv,
                (up.du - um.du) * inv2h,
                (up.dv - um.dv) * inv2h,
                (vp.dv - vm.dv) * inv2h,
                c.normal,
            )
        }
    };
    let normal = raw_normal.normalized()?;
    let first = du.dot(du);
    let cross = du.dot(dv);
    let second = dv.dot(dv);
    let det = first * second - cross * cross;
    if det.abs() <= f64::MIN_POSITIVE {
        return None;
    }
    let right = dir.dot(du);
    let left = dir.dot(dv);
    let u_dot = (right * second - left * cross) / det;
    let v_dot = (left * first - right * cross) / det;
    let l = duu.dot(normal);
    let m = duv.dot(normal);
    let n = dvv.dot(normal);
    let kappa = l * u_dot * u_dot + 2.0 * m * u_dot * v_dot + n * v_dot * v_dot;
    Some((normal, kappa))
}

fn refuse_unless_solid(body: &Body) -> Result<(), KernelError> {
    match body.kind {
        BodyKind::Solid => Ok(()),
        BodyKind::Sheet => Err(KernelError::unsupported(
            Capability::MassProperties,
            "a point is inside a solid; a sheet encloses nothing, so it has no inside",
        )),
        BodyKind::Wire => Err(KernelError::unsupported(
            Capability::MassProperties,
            "a point is inside a solid; a wire has no faces, so it has no boundary to be inside",
        )),
        BodyKind::NonManifold => Err(KernelError::unsupported(
            Capability::MassProperties,
            "a point is inside a solid; a non-manifold body does not bound a single enclosed region",
        )),
    }
}

/// One extremity of one face: its distance, the point it stands at, and the parameters if stated.
#[derive(Clone, Copy)]
struct Extremum {
    distance: f64,
    point: Point3,
    uv: Option<(f64, f64)>,
}

fn closest_of(
    faces: &[&Face],
    charts: &[Option<Chart>],
    body: &Body,
    point: Point3,
    tolerance: Tolerance,
    candidates: &[usize],
) -> Option<(usize, Extremum)> {
    let mut best: Option<(usize, Extremum)> = None;
    // The broad phase was built over the faces' own indices, so a slot is a face's index.
    for slot in candidates {
        let Some(face) = faces.get(*slot) else {
            continue;
        };
        let Some(chart) = charts[*slot].as_ref() else {
            continue;
        };
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let Some(extremum) = face_extrema(surface, chart, point, tolerance) else {
            continue;
        };
        if best.is_none_or(|(_, current)| extremum.distance < current.distance) {
            best = Some((*slot, extremum));
        }
    }
    best
}

/// The closest point of one face to `point`: the surface's own projection where the trim carries it,
/// and each rim's own curve where it does not.
fn face_extrema(
    surface: &SurfaceDef,
    chart: &Chart,
    point: Point3,
    tolerance: Tolerance,
) -> Option<Extremum> {
    let mut best: Option<Extremum> = None;
    // The surface is asked for the closest point of the piece the face owns, not of the whole surface:
    // a cone's farther nappe and a patch's neighbouring span are nearer in space and are not this
    // face, and the box is what rules them out before the trim has to.
    if let Some(projection) = surface.closest_point(point, chart.domain, linear(tolerance))
        && covers_uv(chart, (projection.u, projection.v))
    {
        best = Some(Extremum {
            distance: projection.distance,
            point: projection.point,
            uv: Some((projection.u, projection.v)),
        });
    }
    for rim in &chart.rims {
        for arc in &rim.arcs {
            let (distance, at, t) = arc_closest(arc, point);
            if best.is_none_or(|current| distance < current.distance) {
                best = Some(Extremum {
                    distance,
                    point: at,
                    uv: arc.uv_at(t, surface, chart.domain, linear(tolerance) * 4.0),
                });
            }
        }
    }
    best
}

/// A rim's rim, sampled at the same parameters in the face's chart and in space.
struct RimArc {
    curve: CurveDef,
    pcurve: Option<PCurve>,
    reversed: bool,
    samples: usize,
    bounds: Aabb3,
}

impl RimArc {
    /// The parameter the rim's own curve is read at, which a reversed coedge reads backwards.
    fn own_parameter(&self, t: f64) -> f64 {
        if self.reversed { 1.0 - t } else { t }
    }

    fn space_at(&self, t: f64) -> Point3 {
        self.curve.point_at(self.own_parameter(t))
    }

    /// The parameter pair this rim stands at, from its own pcurve when it states one and by inverting
    /// its space position when it does not — the honest fallback for a rim the build cannot describe
    /// in the chart (a sampled crossing, a quartic seam).
    fn uv_at(
        &self,
        t: f64,
        surface: &SurfaceDef,
        domain: Option<Domain>,
        tolerance: f64,
    ) -> Option<(f64, f64)> {
        match &self.pcurve {
            Some(pcurve) => {
                let at = pcurve.point_at(self.own_parameter(t));
                Some((at.x, at.y))
            }
            None => surface.invert(self.space_at(t), domain, tolerance),
        }
    }
}

/// One loop of a face: its rims, and the two polyline readings of them the chart questions use.
///
/// The two readings are sampled at the same parameters and kept point for point, because the pairing
/// is what lets the chart say which reading it can trust.
struct Rim {
    /// The rim in the face's own parameters, as the loop states them: unwrapped at the end.
    uv: Vec<(f64, f64)>,
    space: Vec<Point3>,
    arcs: Vec<RimArc>,
    /// Whether this loop is a hole in the face rather than part of its boundary: `Loop::internal`, and
    /// for a face written before the flag existed, "not the first loop".
    internal: bool,
}

/// A face's trim, read once: the rims in the surface's parameters and in space, the parameters that
/// wrap, and the parameter box the face is drawn over.
struct Chart {
    rims: Vec<Rim>,
    period_u: Option<f64>,
    period_v: Option<f64>,
    /// The piece of the surface the face was built over, when the construction stated one that has area.
    domain: Option<Domain>,
    /// The parameters a seed, a patch and an interior point are drawn from.
    range: ((f64, f64), (f64, f64)),
}

impl Chart {
    /// Return `true` if `point` is within `max_dist` of any trim arc, culling via arc AABBs.
    fn rim_within(&self, point: Point3, max_dist: f64) -> bool {
        for rim in &self.rims {
            for arc in &rim.arcs {
                if !point_near_box(point, arc.bounds, max_dist) {
                    continue;
                }
                if arc_closest(arc, point).0 <= max_dist {
                    return true;
                }
            }
        }
        false
    }

    /// How far `uv` stands from the trim in the chart's own parameters, which is the clearance an
    /// interior point is chosen by.
    fn clearance(&self, uv: (f64, f64)) -> f64 {
        let mut best = f64::INFINITY;
        for rim in &self.rims {
            if rim.uv.len() < 2 {
                continue;
            }
            // A rim that wraps the surface does not close in the chart, and joining its ends would
            // draw a chord across the face that no rim is on.
            let segments = if rim_closed(&rim.uv) {
                rim.uv.len()
            } else {
                rim.uv.len() - 1
            };
            for index in 0..segments {
                let point = rim.uv[index];
                let next = rim.uv[(index + 1) % rim.uv.len()];
                for shift in self.uv_shifts(point.0, uv.0) {
                    let distance = segment_distance(point, next, (shift, 0.0), uv);
                    best = best.min(distance);
                }
            }
        }
        best
    }

    /// The whole periods `u` is moved by before a chart distance is taken, so a seam is not a wall.
    fn uv_shifts(&self, rim_u: f64, query_u: f64) -> Vec<f64> {
        match self.period_u {
            Some(period) if period > 0.0 => {
                let k = ((query_u - rim_u) / period).round();
                vec![0.0, k * period]
            }
            _ => vec![0.0],
        }
    }
}

fn segment_distance(from: (f64, f64), to: (f64, f64), shift: (f64, f64), query: (f64, f64)) -> f64 {
    let from = (from.0 + shift.0, from.1 + shift.1);
    let to = (to.0 + shift.0, to.1 + shift.1);
    let along = (to.0 - from.0, to.1 - from.1);
    let length = along.0 * along.0 + along.1 * along.1;
    let offset = (query.0 - from.0, query.1 - from.1);
    let t = if length <= f64::MIN_POSITIVE {
        0.0
    } else {
        ((offset.0 * along.0 + offset.1 * along.1) / length).clamp(0.0, 1.0)
    };
    let at = (from.0 + along.0 * t, from.1 + along.1 * t);
    let (dx, dy) = (query.0 - at.0, query.1 - at.1);
    (dx * dx + dy * dy).sqrt()
}

/// Read a face's trim: one rim per loop, sampled in the chart and in space at the same parameters.
fn chart_of(body: &Body, face: &Face, tolerance: Tolerance) -> Option<Chart> {
    let surface = body.surface(face.surface)?;
    let (period_u, period_v) = surface.period();
    let domain = usable_domain(face);
    let bound = linear(tolerance);
    // What a chart reading is measured against when asking whether it has any width: the piece the
    // face was built over, or — with no box stated — the surface's own turn.
    let reference = match domain {
        Some(domain) => ((domain.u1 - domain.u0).abs(), (domain.v1 - domain.v0).abs()),
        None => (period_u.unwrap_or(1.0), period_v.unwrap_or(1.0)),
    };
    let mut rims: Vec<Rim> = Vec::new();
    for (index, loop_) in face.loops.iter().enumerate() {
        if loop_.coedges.is_empty() {
            continue;
        }
        let mut arcs: Vec<RimArc> = Vec::new();
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            arcs.push(RimArc {
                samples: arc_samples(curve, tolerance),
                curve: curve.clone(),
                pcurve: coedge.pcurve.clone(),
                reversed: coedge.sense == Sense::Reversed,
                bounds: Aabb3::new(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
            });
        }
        if arcs.is_empty() {
            continue;
        }
        // The chart reading and the space reading are sampled at the same parameters and kept
        // aligned point for point: a seam repeats a point, and the repeat is what says the parameter
        // wrapped rather than the rim stepping somewhere.
        let mut space: Vec<Point3> = Vec::new();
        for arc in &mut arcs {
            let mut pts = Vec::with_capacity(arc.samples + 1);
            for step in 0..=arc.samples {
                let pt = arc.space_at(step as f64 / arc.samples as f64);
                pts.push(pt);
                space.push(pt);
            }
            if let Some(aabb) = Aabb3::from_points(pts) {
                arc.bounds = aabb.expanded(aabb.diagonal() * 0.05 + bound);
            }
        }
        // A rim that does not invert is a rim this chart cannot place: it still bounds the face in
        // space, so it keeps answering distance questions, but the trim is then stated by its box.
        let mut uv: Vec<(f64, f64)> = Vec::new();
        for arc in &arcs {
            let mut stated = true;
            for step in 0..=arc.samples {
                match arc.uv_at(
                    step as f64 / arc.samples as f64,
                    surface,
                    domain,
                    bound * 4.0,
                ) {
                    Some(pair) => uv.push(pair),
                    None => {
                        stated = false;
                        break;
                    }
                }
            }
            if !stated {
                uv.clear();
                break;
            }
        }
        rims.push(Rim {
            uv,
            space,
            arcs,
            internal: loop_.internal || (index > 0 && !face.states_holes()),
        });
    }
    // A surface may close over the box the face was built over without stating a period of its own:
    // a rebuilt spline patch's azimuth still runs one whole turn, and its two parameter ends are the
    // same place. Where they are, `u ± span` is one place and the chart is read that way.
    let period_u = period_u.or_else(|| {
        let domain = domain?;
        let span = (domain.u1 - domain.u0).abs();
        (span > 0.0 && closes_along(surface, domain, bound)).then_some(span)
    });
    let mut low = (f64::INFINITY, f64::INFINITY);
    let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for rim in &mut rims {
        let mut chart = std::mem::take(&mut rim.uv);
        let space = &rim.space;
        // A reading that lies on one line of the chart is not a trim: it is a rim stated across its
        // own seam without being unwrapped, which the model's contract forbids, and the line it draws
        // doubles back on itself instead of enclosing the region. The rim's own space samples are
        // read back through the surface instead — the reading a rim with no stated pcurve gets — so
        // the trim is the region rather than a line through it.
        if chart.len() >= 3 && collapsed(&chart, reference) {
            let inverted: Option<Vec<(f64, f64)>> = space
                .iter()
                .map(|point| surface.invert(*point, domain, bound * 4.0))
                .collect();
            if let Some(inverted) = inverted {
                chart = inverted;
            }
        }
        unwrap_rim(&mut chart, period_u, period_v);
        for point in &chart {
            low = (low.0.min(point.0), low.1.min(point.1));
            high = (high.0.max(point.0), high.1.max(point.1));
        }
        rim.uv = chart;
    }
    // The piece of the surface the face was built over is the range a seed and a patch are drawn
    // from when it is stated: a rim can wrap a closed surface, so the rim's own box need not span
    // the face (a latitude circle's box has no height at all).
    let range = if let Some(domain) = domain {
        ((domain.u0, domain.u1), (domain.v0, domain.v1))
    } else if low.0.is_finite() && high.0 >= low.0 {
        let width = (high.0 - low.0).max(high.1 - low.1).max(1.0);
        let margin = width * 1e-6;
        (
            (low.0 - margin, high.0 + margin),
            (low.1 - margin, high.1 + margin),
        )
    } else {
        // A closed surface with no stated box: its own period is the honest range, and a parameter
        // outside the knot domain is clamped by the evaluator rather than read as another patch.
        (
            (0.0, period_u.unwrap_or(1.0)),
            (0.0, period_v.unwrap_or(1.0)),
        )
    };
    Some(Chart {
        rims,
        period_u,
        period_v,
        domain,
        range,
    })
}

/// Whether the surface's own two parameter ends meet along `u`, so the parameter runs a whole turn
/// over the face's box and `u ± span` addresses the same place.
fn closes_along(surface: &SurfaceDef, domain: Domain, tolerance: f64) -> bool {
    (0..5).all(|step| {
        let v = domain.v0 + (domain.v1 - domain.v0) * step as f64 / 4.0;
        surface
            .eval(domain.u0, v)
            .point
            .distance(surface.eval(domain.u1, v).point)
            <= tolerance * 10.0
    })
}

/// The face's bounded parameter box, when the construction stated one that has area.
///
/// A box that names a single parameter in either direction is a construction's placeholder rather
/// than a piece of a surface, and a clamp into it would answer the wrong point.
fn usable_domain(face: &Face) -> Option<Domain> {
    let domain = face.domain?;
    let finite = [domain.u0, domain.u1, domain.v0, domain.v1]
        .iter()
        .all(|value| value.is_finite());
    (finite && domain.u1 > domain.u0 && domain.v1 > domain.v0).then_some(domain)
}

/// Whether the trim carries a parameter pair: inside the piece the face was built over, and inside an
/// odd number of its loops.
fn covers_uv(chart: &Chart, uv: (f64, f64)) -> bool {
    if !(uv.0.is_finite() && uv.1.is_finite()) {
        return false;
    }
    if let Some(domain) = chart.domain {
        let (u, v) = (
            into_range(uv.0, domain.u0, domain.u1, chart.period_u),
            into_range(uv.1, domain.v0, domain.v1, chart.period_v),
        );
        let slack_u = (domain.u1 - domain.u0).abs() * 1e-9;
        let slack_v = (domain.v1 - domain.v0).abs() * 1e-9;
        if u < domain.u0 - slack_u
            || u > domain.u1 + slack_u
            || v < domain.v0 - slack_v
            || v > domain.v1 + slack_v
        {
            return false;
        }
    }
    let bounds = chart
        .rims
        .iter()
        .filter(|rim| rim.uv.len() >= 2 && !rim_wraps(rim, chart))
        .count();
    if bounds == 0 && chart.domain.is_some() {
        // The box above is the whole of the face: no loop closes a region inside it.
        return true;
    }
    crossing_parity(chart, uv)
}

/// Whether a rim wraps the surface instead of closing on itself in the chart.
///
/// A wrapping rim states no region by itself — a latitude circle bounds two bands — so a face that
/// states its own parameter box has already answered which band it is, and the rim does not answer
/// again. Without a box the rim is the only statement there is, and the crossing count reads it.
fn rim_wraps(rim: &Rim, chart: &Chart) -> bool {
    !rim_closed(&rim.uv) && chart.period_u.is_some() && chart.domain.is_some()
}

/// Whether the trim carries `query` by the even-odd rule, which is what `Loop::internal` states:
/// material is inside the outer loop and outside every hole in it. Read that way a hole needs no
/// branch of its own, a hole whose direction disagrees with the outer one still subtracts, and a
/// face written before the flag existed — its first loop the boundary, the rest holes — is carried
/// by the same rule.
fn crossing_parity(chart: &Chart, query: (f64, f64)) -> bool {
    // Where every rim that bounds the face wraps the surface, no loop states the face's own boundary:
    // the box the face was built over does, so the count starts inside it and each closed hole takes
    // its own region away. A face with an outer loop that closes needs no such start.
    let mut odd = chart.domain.is_some()
        && !chart
            .rims
            .iter()
            .any(|rim| !rim.internal && !rim_wraps(rim, chart));
    for rim in &chart.rims {
        if rim.uv.len() < 2 {
            continue;
        }
        let closed = rim_closed(&rim.uv);
        if rim_wraps(rim, chart) {
            continue;
        }
        let shifts: Vec<f64> = match (closed, chart.period_u) {
            // A rim that wraps the surface is not closed in the chart: its own copies, one period
            // apart, are what closes it, and the ray meets exactly one of them.
            (false, Some(period)) if period > 0.0 => {
                vec![-2.0 * period, -period, 0.0, period, 2.0 * period]
            }
            (false, _) => vec![0.0],
            // A rim closed in the chart is one loop wherever it was drawn: the copy nearest the
            // query is the one that answers, and the others are the same loop seen elsewhere.
            (true, Some(period)) if period > 0.0 => {
                let mean = rim.uv.iter().map(|point| point.0).sum::<f64>() / rim.uv.len() as f64;
                vec![((query.0 - mean) / period).round() * period]
            }
            (true, _) => vec![0.0],
        };
        let segments = if closed {
            rim.uv.len()
        } else {
            rim.uv.len().saturating_sub(1)
        };
        let count = rim.uv.len();
        for shift in shifts {
            for index in 0..segments {
                let from = (rim.uv[index].0 + shift, rim.uv[index].1);
                let to = (
                    rim.uv[(index + 1) % count].0 + shift,
                    rim.uv[(index + 1) % count].1,
                );
                if crosses_ray(from, to, query) {
                    odd = !odd;
                }
            }
        }
    }
    odd
}

/// Whether the segment `from → to` crosses the ray leaving `query` with the parity slope.
fn crosses_ray(from: (f64, f64), to: (f64, f64), query: (f64, f64)) -> bool {
    let direction = (1.0, PARITY_SLOPE);
    let s_from = (from.1 - query.1) * direction.0 - (from.0 - query.0) * direction.1;
    let s_to = (to.1 - query.1) * direction.0 - (to.0 - query.0) * direction.1;
    if !(s_from.is_finite() && s_to.is_finite()) || (s_from > 0.0) == (s_to > 0.0) {
        return false;
    }
    let frac = s_from / (s_from - s_to);
    let hit_u = from.0 + frac * (to.0 - from.0);
    let hit_v = from.1 + frac * (to.1 - from.1);
    let along_ray = (hit_u - query.0) * direction.0 + (hit_v - query.1) * direction.1;
    along_ray > 0.0
}

/// Whether a loop's chart reading has no width in one of the chart's own directions.
fn collapsed(uv: &[(f64, f64)], reference: (f64, f64)) -> bool {
    let (mut low, mut high) = (uv[0], uv[0]);
    for point in uv {
        low = (low.0.min(point.0), low.1.min(point.1));
        high = (high.0.max(point.0), high.1.max(point.1));
    }
    let slack = 1e-6;
    (high.0 - low.0).abs() <= reference.0.abs().max(1.0) * slack
        || (high.1 - low.1).abs() <= reference.1.abs().max(1.0) * slack
}

/// Whether a rim's chart polyline closes on itself rather than wrapping the surface.
fn rim_closed(uv: &[(f64, f64)]) -> bool {
    let (Some(first), Some(last)) = (uv.first(), uv.last()) else {
        return false;
    };
    let (mut low, mut high) = (first.0, first.0);
    for point in uv {
        low = low.min(point.0);
        high = high.max(point.0);
    }
    let scale = (high - low).abs().max(1.0);
    ((first.0 - last.0).powi(2) + (first.1 - last.1).powi(2)).sqrt() <= scale * 1e-6
}

/// A rim's chart polyline, its `u` reading moved by whole periods so consecutive samples are near.
fn unwrap_rim(uv: &mut [(f64, f64)], period_u: Option<f64>, period_v: Option<f64>) {
    let unwrap = |uv: &mut [(f64, f64)], period: Option<f64>, along: usize| {
        let Some(period) = period.filter(|period| *period > 0.0) else {
            return;
        };
        for index in 1..uv.len() {
            let previous = if along == 0 {
                uv[index - 1].0
            } else {
                uv[index - 1].1
            };
            let current = if along == 0 { uv[index].0 } else { uv[index].1 };
            let shift = ((previous - current) / period).round() * period;
            if along == 0 {
                uv[index].0 = current + shift;
            } else {
                uv[index].1 = current + shift;
            }
        }
    };
    unwrap(uv, period_u, 0);
    unwrap(uv, period_v, 1);
}

/// `t` moved by whole periods to stand as near `[low, high]` as it can.
fn into_range(t: f64, low: f64, high: f64, period: Option<f64>) -> f64 {
    let Some(period) = period.filter(|period| *period > 0.0) else {
        return t;
    };
    if high <= low {
        return t;
    }
    let wrapped = low + (t - low).rem_euclid(period);
    let outside = |value: f64| {
        if value < low {
            low - value
        } else if value > high {
            value - high
        } else {
            0.0
        }
    };
    if outside(wrapped - period) < outside(wrapped) {
        wrapped - period
    } else {
        wrapped
    }
}

/// How many chords a rim's own curve is sampled in.
///
/// shortcut: the count is capped at 512, so a large arc's chord sag exceeds the body's linear
/// tolerance; containment therefore judges a near-rim point in space through the rim's own curve
/// rather than through these chords. Raise the cap if a chord itself is ever asked for a distance.
fn arc_samples(curve: &CurveDef, tolerance: Tolerance) -> usize {
    let sag = (linear(tolerance) * 1e-2).max(f64::MIN_POSITIVE);
    let steps = |radius: f64, sweep: f64| -> usize {
        let radius = radius.abs().max(f64::MIN_POSITIVE);
        let ratio = (1.0 - (sag / radius).min(1.0)).clamp(-1.0, 1.0);
        let step = 2.0 * ratio.acos();
        let count = if step <= 1e-9 {
            512
        } else {
            (sweep.abs() / step).ceil() as usize
        };
        count.clamp(4, 512)
    };
    match curve {
        CurveDef::Line { .. } => 1,
        CurveDef::Circle { radius, span, .. } => steps(*radius, *span),
        CurveDef::Ellipse {
            major, minor, span, ..
        } => steps(major.max(*minor), *span),
        CurveDef::Nurbs(_) => 64,
        CurveDef::CylinderSeam { .. } => 32,
    }
}

fn point_near_box(point: Point3, aabb: Aabb3, margin: f64) -> bool {
    point.x >= aabb.min.x - margin
        && point.x <= aabb.max.x + margin
        && point.y >= aabb.min.y - margin
        && point.y <= aabb.max.y + margin
        && point.z >= aabb.min.z - margin
        && point.z <= aabb.max.z + margin
}

/// The nearest point of a rim arc to `point`, refined on the arc's own curve after a scan seeds it.
fn arc_closest(arc: &RimArc, point: Point3) -> (f64, Point3, f64) {
    let mut best = (f64::INFINITY, arc.space_at(0.0), 0.0);
    for step in 0..=arc.samples {
        let t = step as f64 / arc.samples as f64;
        let at = arc.space_at(t);
        let distance = at.distance(point);
        if distance < best.0 {
            best = (distance, at, t);
        }
    }
    let width = 1.0 / arc.samples as f64;
    let t = golden_min(
        |t| arc.space_at(t).distance(point),
        (best.2 - width).max(0.0),
        (best.2 + width).min(1.0),
    );
    let at = arc.space_at(t);
    (at.distance(point), at, t)
}

/// The parameter that minimises `f`, by golden section.
fn golden_min(f: impl Fn(f64) -> f64, mut low: f64, mut high: f64) -> f64 {
    const RATIO: f64 = 0.618_033_988_749_894_8;
    let mut c = high - RATIO * (high - low);
    let mut d = low + RATIO * (high - low);
    let (mut at_c, mut at_d) = (f(c), f(d));
    for _ in 0..90 {
        if high - low <= 1e-15 * (1.0 + low.abs() + high.abs()) {
            break;
        }
        if at_c < at_d {
            high = d;
            d = c;
            at_d = at_c;
            c = high - RATIO * (high - low);
            at_c = f(c);
        } else {
            low = c;
            c = d;
            at_c = at_d;
            d = low + RATIO * (high - low);
            at_d = f(d);
        }
    }
    (low + high) * 0.5
}

/// The box one patch of a face covers, from its own corners and middle.
fn patch_bounds(surface: &SurfaceDef, patch: ((f64, f64), (f64, f64)), tolerance: f64) -> Aabb3 {
    let mut points = Vec::with_capacity(9);
    for i in 0..=2 {
        for j in 0..=2 {
            let u = patch.0.0 + (patch.0.1 - patch.0.0) * i as f64 / 2.0;
            let v = patch.1.0 + (patch.1.1 - patch.1.0) * j as f64 / 2.0;
            points.push(surface.eval(u, v).point);
        }
    }
    let bounds = Aabb3::from_points(points).expect("a patch has corners");
    bounds.expanded(bounds.diagonal() * 0.05 + tolerance)
}

/// The box a face covers, from its trim and a sample of its own surface.
fn face_bounds(surface: &SurfaceDef, chart: &Chart, tolerance: Tolerance) -> Aabb3 {
    let mut points: Vec<Point3> = chart
        .rims
        .iter()
        .flat_map(|rim| rim.space.iter().copied())
        .collect();
    let ((u0, u1), (v0, v1)) = chart.range;
    for i in 0..=4 {
        for j in 0..=4 {
            let u = u0 + (u1 - u0) * i as f64 / 4.0;
            let v = v0 + (v1 - v0) * j as f64 / 4.0;
            points.push(surface.eval(u, v).point);
        }
    }
    let bounds = Aabb3::from_points(points).unwrap_or(Aabb3::new(
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(0.0, 0.0, 0.0),
    ));
    // The sampled box under-states a curved face's bulge by a few percent of its own size, and the
    // box is a broad phase: over-stating it costs one projection, under-stating it loses an answer.
    bounds.expanded(bounds.diagonal() * 0.05 + linear(tolerance) * 4.0)
}

/// The parameters at which a ray meets a surface inside one patch, by three-equation Newton.
fn newton_hit(
    surface: &SurfaceDef,
    seed: (f64, f64),
    origin: Point3,
    direction: cadio_model::Vector3,
    range: ((f64, f64), (f64, f64)),
    bound: f64,
) -> Option<(f64, f64, f64)> {
    let (mut u, mut v) = seed;
    let first = surface.eval(u, v);
    let mut t = (first.point - origin).dot(direction).max(0.0);
    let mut best: Option<(f64, f64, f64, f64)> = None;
    // The walk is asked for two orders more than the caller's tolerance: Newton is quadratic once it
    // is close, so the extra digits cost a step or two, and a hit's distance is then the geometry's
    // rather than the tolerance's.
    let target = (bound * 1e-2).max(f64::MIN_POSITIVE);
    for _ in 0..48 {
        let at = surface.eval(u, v);
        let residual = at.point - origin - direction * t;
        let length = residual.length();
        if best.is_none_or(|current| length < current.0) {
            best = Some((length, u, v, t));
        }
        if length <= target {
            break;
        }
        // The Jacobian's columns are the two partials and the negated ray: a parameterisation that
        // collapses there states no crossing, so the seed is abandoned rather than nudged.
        let column = direction * -1.0;
        let determinant = at.du.dot(at.dv.cross(column));
        let scale = at.du.length() * at.dv.length();
        if !determinant.is_finite() || scale <= 0.0 || determinant.abs() <= 1e-14 * scale {
            break;
        }
        let step = residual * -1.0;
        let mut along_u = triple(step, at.dv, column) / determinant;
        let mut along_v = triple(at.du, step, column) / determinant;
        let mut along_ray = triple(at.du, at.dv, step) / determinant;
        if ![along_u, along_v, along_ray]
            .iter()
            .all(|value| value.is_finite())
        {
            break;
        }
        let (previous, current) = ((u, v, t), length);
        let mut accepted = false;
        for _ in 0..10 {
            let next_u = (u + along_u).clamp(range.0.0, range.0.1);
            let next_v = (v + along_v).clamp(range.1.0, range.1.1);
            let next_t = (t + along_ray).max(0.0);
            let candidate = surface.eval(next_u, next_v);
            let length = (candidate.point - origin - direction * next_t).length();
            if length < current {
                u = next_u;
                v = next_v;
                t = next_t;
                accepted = true;
                break;
            }
            along_u *= 0.5;
            along_v *= 0.5;
            along_ray *= 0.5;
        }
        if !accepted
            || (u - previous.0)
                .abs()
                .max((v - previous.1).abs())
                .max((t - previous.2).abs())
                <= 1e-15
        {
            break;
        }
    }
    best.filter(|current| current.0 <= bound * 8.0)
        .map(|(_, u, v, t)| (u, v, t))
}

fn triple(
    first: cadio_model::Vector3,
    second: cadio_model::Vector3,
    third: cadio_model::Vector3,
) -> f64 {
    first.dot(second.cross(third))
}

/// How far a point stands from a box, which is nothing when it is inside it.
fn box_distance(bounds: &Aabb3, point: Point3) -> f64 {
    let along = |low: f64, high: f64, value: f64| (low - value).max(value - high).max(0.0);
    let (x, y, z) = (
        along(bounds.min.x, bounds.max.x, point.x),
        along(bounds.min.y, bounds.max.y, point.y),
        along(bounds.min.z, bounds.max.z, point.z),
    );
    (x * x + y * y + z * z).sqrt()
}

/// The stretch of a ray inside a box, or `None` when it misses it.
fn ray_box(origin: Point3, direction: cadio_model::Vector3, bounds: &Aabb3) -> Option<(f64, f64)> {
    let mut near = f64::NEG_INFINITY;
    let mut far = f64::INFINITY;
    for axis in 0..3 {
        let (start, along, low, high) = match axis {
            0 => (origin.x, direction.x, bounds.min.x, bounds.max.x),
            1 => (origin.y, direction.y, bounds.min.y, bounds.max.y),
            _ => (origin.z, direction.z, bounds.min.z, bounds.max.z),
        };
        if along.abs() <= f64::MIN_POSITIVE {
            if start < low || start > high {
                return None;
            }
            continue;
        }
        let first = (low - start) / along;
        let second = (high - start) / along;
        near = near.max(first.min(second));
        far = far.min(first.max(second));
    }
    (far >= near.max(0.0)).then_some((near, far))
}

/// The body's linear tolerance, or the smallest usable one when the body states none.
fn linear(tolerance: Tolerance) -> f64 {
    if tolerance.linear.is_finite() && tolerance.linear > 0.0 {
        tolerance.linear
    } else {
        1e-12
    }
}
