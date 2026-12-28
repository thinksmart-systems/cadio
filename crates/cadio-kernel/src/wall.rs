//! The material between two faces.
//!
//! A wall thickness is how far the material runs from a face to the surface behind it, so the
//! measurement is a ray: from a point on each face, along that face's inward normal, to the
//! nearest face it meets. Measuring the distance between triangle pairs instead reports the gap
//! across a corner — which is how a 10 mm box once measured 9.231 mm — and a boolean body, whose
//! faces are one per cell, would report a corner where two cells meet as zero thickness.
//!
//! A wall is not uniform along a face: an eccentric bore is thin on one side and thick on the
//! other, so one ray from the middle of a face finds only the one place it happened to start
//! from. Every face is therefore probed many times — a grid over its own parameters, the
//! midpoints of its rims, and the point furthest inside its trim — the rays are cast against the
//! faces' own bounding boxes first, and the thinnest ray of each face is refined where it stands.
//! The hits themselves are exact `classify::ray_face_hits` solutions against the analytic
//! surfaces, so a curved wall's thickness is its geometry's rather than a chord's. A ray is followed
//! until it leaves the material, and it may leave through the face it started on: a ball's far side and
//! a ring's far side are the same surface as its near one, and they are no less a wall for that.
//!
//! A body whose every face is a plane is probed once per face instead of on a grid: the material
//! between two planes is the planes' own offset, which is constant over the face and piecewise linear
//! where a face ends, so a grid and a refinement would spend a part's worth of rays re-finding the
//! same number. A planar body of a thousand faces is an ordinary thing to ask about — a drawn outline
//! has as many sides as its drawing had — and the grid would cost it a million rays.

use std::collections::BTreeMap;

use cadio_model::{
    Body, CurveDef, Domain, EntityId, Face, Point3, Sense, SurfaceDef, Tolerance, Vector3,
};

use crate::capability::Capability;
use crate::classify::{point_in_face_uv, ray_face_hits, sample_interior_point};
use crate::error::KernelError;
use crate::spatial::{Aabb3, Bvh};
use crate::surface_eval::SurfaceEval;

/// A face's parameter box: the range its `u` runs over, and the range its `v` runs over.
pub(crate) type ParameterBox = ((f64, f64), (f64, f64));

/// The thinnest material in a body, and the two faces it lies between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    pub thickness: f64,
    pub between: [EntityId; 2],
}

/// The intervals a face's parameters are probed in, so a grid of `(PROBES + 1)²` points.
const PROBES: usize = 4;

/// How many halvings the thinnest ray of a face is refined by before its step no longer matters.
const REFINEMENTS: usize = 24;

/// How finely a rim is sampled when a face states no parameter box of its own.
const RIM_STEPS: usize = 8;

/// How far a planar face's rim probe is pulled toward the face's own middle, as a fraction of the
/// distance between them: a probe on the rim stands on the boundary, and a wall thins toward it.
const RIM_PULL: f64 = 1e-3;

/// How far from parallel and from perpendicular two planar faces must stand before the wall between
/// them is read at its rims too.
///
/// A fine polygon's neighbouring facets differ by a fraction of a degree and the material behind them
/// is the same distance everywhere, so a thousand-sided prism asks for no rim probes at all; a taper's
/// planes do not, and its thin end is at its rim. One degree in radians separates the two.
const OBLIQUE: f64 = 0.017_453_292_506_438_72;

/// How near a ray may run to a plane's tangent direction before its meeting is a graze.
///
/// The same bound `classify::ray_face_hits` judges a meeting by: a ray this close to parallel meets
/// the patch as a touch rather than a crossing, and the solver drops it. Asking the plane first saves
/// the whole solve, which is what a thousand-sided prism spends its million rays on.
const GRAZING: f64 = 1e-4;

/// Exact minimum wall thickness plus area-weighted `p01` and `median` material-crossing
/// thicknesses across all faces of `body`.
pub(crate) fn wall_distribution(
    body: &Body,
    tolerance: Tolerance,
) -> Result<(f64, f64, f64), KernelError> {
    let min = min_wall(body, tolerance)?.thickness;
    let faces: Vec<&Face> = body.shells.iter().flat_map(|shell| &shell.faces).collect();
    if faces.is_empty() {
        return Err(no_wall());
    }
    let surfaces: Vec<Option<&SurfaceDef>> = faces
        .iter()
        .map(|face| body.surface(face.surface))
        .collect();
    let all_planar = surfaces
        .iter()
        .all(|surface| matches!(surface, Some(SurfaceDef::Plane { .. })));
    let bounds: Vec<Option<Aabb3>> = faces
        .iter()
        .zip(&surfaces)
        .map(|(face, surface)| surface.map(|surface| face_box(body, face, surface, tolerance)))
        .collect();
    let boxes: Vec<(usize, Aabb3)> = bounds
        .iter()
        .enumerate()
        .filter_map(|(index, bounds)| bounds.map(|bounds| (index, bounds)))
        .collect();
    let tree = Bvh::build(&boxes);
    let ranges: Vec<ParameterBox> = faces
        .iter()
        .zip(&surfaces)
        .map(|(face, surface)| {
            surface
                .map(|surface| parameter_box(body, face, surface, tolerance))
                .unwrap_or(((0.0, 0.0), (0.0, 0.0)))
        })
        .collect();
    let rays = Rays {
        body,
        faces: &faces,
        bounds: &bounds,
        ranges: &ranges,
        tree: &tree,
        tolerance,
    };

    let mut weighted: Vec<(f64, f64)> = Vec::new();
    for (index, face) in faces.iter().enumerate() {
        let Some(surface) = surfaces[index] else {
            continue;
        };
        let Ok(area) = crate::mass::try_face_area(body, face, surface) else {
            continue;
        };
        if area <= 0.0 || !area.is_finite() {
            continue;
        }
        let mut face_samples = Vec::new();
        for (uv, point) in probes(
            body,
            face,
            surface,
            tolerance,
            ranges[index],
            all_planar,
            false,
        ) {
            let Some((start, direction)) = ray_at(surface, face, uv, point) else {
                continue;
            };
            if let Some((thickness, _)) = rays.thickness(start, direction, f64::INFINITY)
                && thickness.is_finite()
                && thickness > 0.0
            {
                face_samples.push(thickness);
            }
        }
        if !face_samples.is_empty() {
            let w = area / (face_samples.len() as f64);
            for t in face_samples {
                weighted.push((t, w));
            }
        }
    }

    if weighted.is_empty() {
        return Ok((min, min, min));
    }
    weighted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total_weight: f64 = weighted.iter().map(|(_, w)| *w).sum();
    let quantile = |q: f64| -> f64 {
        let target = total_weight * q;
        let mut acc = 0.0;
        for (t, w) in &weighted {
            acc += *w;
            if acc >= target {
                return (*t).max(min);
            }
        }
        weighted.last().map(|(t, _)| (*t).max(min)).unwrap_or(min)
    };
    Ok((min, quantile(0.01), quantile(0.50)))
}

pub fn min_wall(body: &Body, tolerance: Tolerance) -> Result<Wall, KernelError> {
    let faces: Vec<&Face> = body.shells.iter().flat_map(|shell| &shell.faces).collect();
    if faces.is_empty() {
        return Err(no_wall());
    }
    let surfaces: Vec<Option<&SurfaceDef>> = faces
        .iter()
        .map(|face| body.surface(face.surface))
        .collect();
    // A body of planes alone needs no grid and no refinement: its walls are the distances between
    // its planes, which do not vary across a face.
    let all_planar = surfaces
        .iter()
        .all(|surface| matches!(surface, Some(SurfaceDef::Plane { .. })));
    let bounds: Vec<Option<Aabb3>> = faces
        .iter()
        .zip(&surfaces)
        .map(|(face, surface)| surface.map(|surface| face_box(body, face, surface, tolerance)))
        .collect();
    // The broad phase a ray is culled through: a face whose box the probe segment misses cannot be
    // the thickness behind this point, so the exact ray solver is only ever asked about faces in
    // reach of the current best answer.
    let boxes: Vec<(usize, Aabb3)> = bounds
        .iter()
        .enumerate()
        .filter_map(|(index, bounds)| bounds.map(|bounds| (index, bounds)))
        .collect();
    // The box a face is read over is asked of its rims, which is the one expensive thing a probe has:
    // it is read once per face here rather than once per ray.
    let ranges: Vec<ParameterBox> = faces
        .iter()
        .zip(&surfaces)
        .map(|(face, surface)| match surface {
            Some(surface) => parameter_box(body, face, surface, tolerance),
            None => ((0.0, 0.0), (0.0, 0.0)),
        })
        .collect();
    // A face's rims are probed when the body curves, when the trim has a hole in it, or when the face
    // meets an oblique neighbour: those are the faces whose thinnest place is not their middle.
    let rims: Vec<bool> = if all_planar {
        planar_rim_faces(&faces, &surfaces)
    } else {
        vec![true; faces.len()]
    };
    let rays = Rays {
        body,
        faces: &faces,
        bounds: &bounds,
        ranges: &ranges,
        tree: &Bvh::build(&boxes),
        tolerance,
    };

    let mut best: Option<Wall> = None;
    for (index, face) in faces.iter().enumerate() {
        let Some(surface) = surfaces[index] else {
            continue;
        };
        let ((u0, u1), (v0, v1)) = ranges[index];
        // The thinnest ray this face offers, kept with the parameters that cast it so it can be
        // refined where it stands.
        let mut local: Option<(f64, (f64, f64), EntityId)> = None;
        for (uv, point) in probes(
            body,
            face,
            surface,
            tolerance,
            ((u0, u1), (v0, v1)),
            all_planar,
            rims[index],
        ) {
            let Some((start, direction)) = ray_at(surface, face, uv, point) else {
                continue;
            };
            let limit = best.map(|wall| wall.thickness).unwrap_or(f64::INFINITY);
            if let Some((thickness, hit)) = rays.thickness(start, direction, limit)
                && local.is_none_or(|found| thickness < found.0)
            {
                local = Some((thickness, uv, hit));
            }
        }
        let Some((mut thickness, mut uv, mut hit)) = local else {
            continue;
        };
        // A grid can only land near a local thin spot. The winning ray is improved by halving a
        // step in each parameter until the step is smaller than the shape of the answer — which a
        // body of planes never needs, because the answer cannot change across a face.
        let (mut step_u, mut step_v) = ((u1 - u0) / PROBES as f64, (v1 - v0) / PROBES as f64);
        let refinements = if all_planar { 0 } else { REFINEMENTS };
        for _ in 0..refinements {
            for (along_u, along_v) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                let trial = (uv.0 + step_u * along_u, uv.1 + step_v * along_v);
                if !inside(((u0, u1), (v0, v1)), trial) || !in_face(body, face, trial, tolerance) {
                    continue;
                }
                let point = surface.eval(trial.0, trial.1).point;
                let Some((start, direction)) = ray_at(surface, face, trial, point) else {
                    continue;
                };
                let limit = best.map(|wall| wall.thickness).unwrap_or(f64::INFINITY);
                if let Some((found, other)) = rays.thickness(start, direction, limit.min(thickness))
                    && found < thickness
                {
                    thickness = found;
                    hit = other;
                    uv = trial;
                }
            }
            step_u *= 0.5;
            step_v *= 0.5;
        }
        // Two faces, named in one order whichever way the ray happened to run: a thickness has no
        // direction, and a report must not depend on it.
        let (one, other) = if face.id <= hit {
            (face.id, hit)
        } else {
            (hit, face.id)
        };
        if best.is_none_or(|found| thickness < found.thickness) {
            best = Some(Wall {
                thickness,
                between: [one, other],
            });
        }
    }

    best.ok_or_else(no_wall)
}

/// A body without a face behind a face has no wall to report.
fn no_wall() -> KernelError {
    KernelError::unsupported(
        Capability::MassProperties,
        "a wall needs a face with material behind it, and no face of this body meets another
         along its inward normal",
    )
}

/// What a ray is cast against: the body, its faces, the box of each, and the tree over those boxes.
struct Rays<'a> {
    body: &'a Body,
    faces: &'a [&'a Face],
    bounds: &'a [Option<Aabb3>],
    ranges: &'a [ParameterBox],
    tree: &'a Bvh,
    tolerance: Tolerance,
}

impl Rays<'_> {
    /// The thinnest material behind one ray: the exact meeting of the nearest face it reaches.
    fn thickness(&self, start: Point3, direction: Vector3, limit: f64) -> Option<(f64, EntityId)> {
        // The segment a ray can reach inside: no answer beyond the best one found can be an answer.
        let mut best: Option<(f64, EntityId)> = None;
        let mut candidates: Vec<usize> = if limit.is_finite() {
            let end = start + direction * limit;
            // The segment's box, whichever way the ray runs: a ray along -x, -y or -z is the one a
            // box built from its two corners the wrong way round would drop.
            let segment = Aabb3::new(
                Point3::new(start.x.min(end.x), start.y.min(end.y), start.z.min(end.z)),
                Point3::new(start.x.max(end.x), start.y.max(end.y), start.z.max(end.z)),
            );
            self.tree
                .query_aabb(segment.expanded(self.tolerance.linear() * 4.0))
        } else {
            (0..self.faces.len()).collect()
        };
        candidates.sort_unstable();
        for other in candidates {
            let Some(face) = self.faces.get(other) else {
                continue;
            };
            let Some(surface) = self.body.surface(face.surface) else {
                continue;
            };
            // No answer beyond the best one found can be an answer.
            let reach = best.map(|found| found.0).unwrap_or(limit);
            if let SurfaceDef::Plane { origin, normal } = surface
                && let Some(normal) = normal.normalized()
            {
                let outward = if face.sense == Sense::Reversed {
                    normal * -1.0
                } else {
                    normal
                };
                // A plane is solved rather than searched: one division states where the ray meets the
                // plane, and the face's own trim decides whether the meeting is the face's. A ray within
                // [`GRAZING`] of the plane's tangent meets it only as a touch, which is no crossing,
                // and a ray approaching from outside the face (`direction · outward <= GRAZING`) enters
                // solid rather than exiting a wall.
                let across = direction.dot(outward);
                if across <= GRAZING {
                    continue;
                }
                let distance =
                    (Vector3::from(*origin) - Vector3::from(start)).dot(outward) / across;
                if distance <= self.tolerance.linear() * 4.0 || distance >= reach {
                    continue;
                }
                let ((u0, u1), (v0, v1)) = self.ranges[other];
                let landed = surface.closest_point(
                    start + direction * distance,
                    Some(Domain::new(u0, u1, v0, v1)),
                    self.tolerance.linear(),
                );
                if let Some(landed) = landed
                    && in_face(self.body, face, (landed.u, landed.v), self.tolerance)
                {
                    best = Some((distance, face.id));
                }
                continue;
            }
            // A box the ray misses, or reaches after the best answer, cannot hold the thickness this
            // ray was cast to find.
            if let Some(bounds) = self.bounds.get(other).copied().flatten()
                && ray_box(start, direction, &bounds).is_none_or(|(near, _)| near > reach)
            {
                continue;
            }
            for found in ray_face_hits(self.body, face, start, direction, self.tolerance) {
                if found.grazing {
                    continue;
                }
                let distance = found.t;
                // A ray leaving a face meets that face's own plane a tolerance behind its start: the
                // first crossing that counts is the material's, not the surface the probe stood on.
                if distance <= self.tolerance.linear() * 4.0 {
                    continue;
                }
                let reach = best.map(|found| found.0).unwrap_or(limit);
                if distance < reach {
                    best = Some((distance, face.id));
                }
            }
        }
        best
    }
}

/// Where a face is probed from: the point itself, and the unit direction the material lies in.
///
/// The ray starts *on* the surface rather than a tolerance inside it, because the thickness is the
/// distance between two surfaces and a start offset would be subtracted from every answer. The face a
/// probe stands on is no obstacle to that: the ray leaves it at no distance, and a meeting that near
/// is not a wall.
fn ray_at(
    surface: &SurfaceDef,
    face: &Face,
    uv: (f64, f64),
    point: Point3,
) -> Option<(Point3, Vector3)> {
    let normal = surface.eval(uv.0, uv.1).normal.normalized()?;
    // The surface's own normal points away from its material for a forward face and into it for a
    // reversed one, so the inward direction is the one the whole body agrees on.
    let outward = match face.sense {
        Sense::Forward => normal,
        Sense::Reversed => normal * -1.0,
    };
    Some((point, outward * -1.0))
}

/// Every place a face is probed: a grid over its own parameters, its rims' midpoints, and the
/// point furthest inside its trim.
fn probes(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    tolerance: Tolerance,
    range: ParameterBox,
    all_planar: bool,
    rims: bool,
) -> Vec<((f64, f64), Point3)> {
    let ((u0, u1), (v0, v1)) = range;
    let mut found: Vec<((f64, f64), Point3)> = Vec::new();
    // A body of planes is probed once per face: its thickness is the distance between its planes, which
    // is constant across a face, so a grid over it would spend a part's worth of rays re-finding it.
    let steps = if all_planar { 0 } else { PROBES + 1 };
    for i in 0..steps {
        for j in 0..steps {
            let u = u0 + (u1 - u0) * i as f64 / PROBES as f64;
            let v = v0 + (v1 - v0) * j as f64 / PROBES as f64;
            // A grid over the parameter box is not a grid over the face: a hole in a plate leaves
            // cells inside its own box that carry no material at all, and a ray cast from one of
            // them would start in mid-air.
            if !in_face(body, face, (u, v), tolerance) {
                continue;
            }
            found.push(((u, v), surface.eval(u, v).point));
        }
    }
    let interior = sample_interior_point(body, face, tolerance);
    if let Some((point, uv)) = interior {
        found.push((uv, point));
    }
    if !rims {
        return found;
    }
    for point in rim_midpoints(body, face) {
        // A planar face that tapers is thinnest at its rim, and a probe *on* the rim is the face's
        // boundary: it is pulled a little toward the face's own middle instead.
        let probe = match (matches!(surface, SurfaceDef::Plane { .. }), interior) {
            (true, Some((middle, _))) => pulled(point, middle),
            _ => point,
        };
        let Some(projection) = surface.closest_point(probe, None, tolerance.linear()) else {
            continue;
        };
        let uv = (projection.u, projection.v);
        if in_face(body, face, uv, tolerance) {
            found.push((uv, probe));
        }
    }
    found
}

/// The point a fraction [`RIM_PULL`] of the way from `from` toward `to`.
fn pulled(from: Point3, to: Point3) -> Point3 {
    let offset = to - from;
    if offset.length() <= f64::MIN_POSITIVE {
        return from;
    }
    from + offset * RIM_PULL
}

/// The faces whose rims are probed on a body of planes: a face whose trim has a hole in it, and a face
/// standing oblique to a face it shares an edge with — a taper's thin end is at its rim.
fn planar_rim_faces(faces: &[&Face], surfaces: &[Option<&SurfaceDef>]) -> Vec<bool> {
    let normal_of = |index: usize| match surfaces.get(index).copied().flatten()? {
        SurfaceDef::Plane { normal, .. } => normal.normalized(),
        _ => None,
    };
    let mut faces_of: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (index, face) in faces.iter().enumerate() {
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            faces_of.entry(coedge.edge.value()).or_default().push(index);
        }
    }
    faces
        .iter()
        .enumerate()
        .map(|(index, face)| {
            if face.loops.len() > 1 {
                return true;
            }
            let Some(normal) = normal_of(index) else {
                return true;
            };
            face.loops
                .iter()
                .flat_map(|loop_| &loop_.coedges)
                .any(|coedge| {
                    faces_of.get(&coedge.edge.value()).is_some_and(|touching| {
                        touching.iter().any(|other| {
                            *other != index
                                && normal_of(*other).is_some_and(|neighbour| {
                                    let cosine = normal.dot(neighbour).abs();
                                    cosine > OBLIQUE.sin() && cosine < OBLIQUE.cos()
                                })
                        })
                    })
                })
        })
        .collect()
}

/// The middle of every rim of a face, in space: the furthest a face can be probed from without
/// leaving it, and the place a wall behind an edge is thinnest.
fn rim_midpoints(body: &Body, face: &Face) -> Vec<Point3> {
    let mut found = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            found.push(curve.point_at(0.5));
        }
    }
    found
}

/// Every point a face's own rims are sampled at, so a face that states no box can still be boxed.
pub(crate) fn rim_points(body: &Body, face: &Face, steps: usize) -> Vec<Point3> {
    let mut found = Vec::new();
    for loop_ in &face.loops {
        sample_rim(body, loop_, steps, &mut found);
    }
    found
}

fn sample_rim(body: &Body, loop_: &cadio_model::Loop, steps: usize, found: &mut Vec<Point3>) {
    for coedge in &loop_.coedges {
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        let Some(curve) = body.curve(edge.curve) else {
            continue;
        };
        for step in 0..=steps {
            let t = step as f64 / steps as f64;
            let t = if coedge.sense == Sense::Reversed {
                1.0 - t
            } else {
                t
            };
            found.push(curve.point_at(t));
        }
    }
}

/// Compare separate rims on the same turn, even if their seam or traversal differs.
pub(crate) fn include_interval(range: &mut (f64, f64), (lo, hi): (f64, f64), period: Option<f64>) {
    let shift = match period {
        Some(p) if range.0.is_finite() => ((range.0 + range.1 - lo - hi) / (2. * p)).round() * p,
        _ => 0.,
    };
    range.0 = range.0.min(lo + shift);
    range.1 = range.1.max(hi + shift);
    if let Some(p) = period
        && range.1 - range.0 >= p
    {
        *range = (0., p);
    }
}

/// The parameters a face is probed over: the box it states, or — when it states none — the box its
/// own rims project into, and the whole period of a surface whose rims say nothing either.
pub(crate) fn parameter_box(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    tolerance: Tolerance,
) -> ParameterBox {
    if let Some(domain) = crate::classify::usable_domain(face) {
        return ((domain.u0, domain.u1), (domain.v0, domain.v1));
    }
    if let Some(cap) = crate::classify::Cap::of(body, face) {
        return cap.range();
    }
    let (period_u, period_v) = crate::surface_eval::angular_periods(surface);
    let empty = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut u, mut v) = (empty, empty);
    let mut points = Vec::new();
    let mut uv = Vec::new();
    for rim in &face.loops {
        points.clear();
        sample_rim(body, rim, RIM_STEPS, &mut points);
        uv.clear();
        uv.extend(points.iter().filter_map(|&point| {
            let at = surface.closest_point(point, None, tolerance.linear())?;
            Some((at.u, at.v))
        }));
        if uv.is_empty() {
            continue;
        }
        // The last sample on a full turn projects back to the first angle.
        // Lift in traversal order before taking extrema, just as trim classification does.
        crate::classify::unwrap_rim(&mut uv, period_u, period_v);
        let (mut ru, mut rv) = (empty, empty);
        for &(x, y) in &uv {
            ru = (ru.0.min(x), ru.1.max(x));
            rv = (rv.0.min(y), rv.1.max(y));
        }
        include_interval(&mut u, ru, period_u);
        include_interval(&mut v, rv, period_v);
    }
    if u.1 > u.0 && v.1 > v.0 {
        return (u, v);
    }
    let (period_u, period_v) = surface.period();
    (
        (0.0, period_u.unwrap_or(std::f64::consts::TAU)),
        (0.0, period_v.unwrap_or(1.0)),
    )
}

/// Whether a parameter pair is inside the box a face is probed over.
fn inside(range: ParameterBox, uv: (f64, f64)) -> bool {
    let ((u0, u1), (v0, v1)) = range;
    uv.0 >= u0 && uv.0 <= u1 && uv.1 >= v0 && uv.1 <= v1
}

/// Whether the parameters of a face carry a point, which is the question a grid, a seed and a
/// projection all have to answer.
///
/// [`point_in_face_uv`] reads a face's trim from its loops, and that reading is right for every face a
/// loop bounds a region of. A surface that closes over both of its parameters states its seam as a loop
/// instead — a whole ring is one face whose loop is the seam circle traversed both ways — and that loop
/// closes on itself in the chart, so the trim reads it as a boundary where there is none. A face like
/// that is its own parameter box, and the box is what this asks.
pub(crate) fn is_seam_full_face(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    range: ParameterBox,
) -> bool {
    seam_bounded(face) && wraps(surface, range) && crate::classify::Cap::of(body, face).is_none()
}

pub(crate) fn in_face(body: &Body, face: &Face, uv: (f64, f64), tolerance: Tolerance) -> bool {
    if let Some(surface) = body.surface(face.surface) {
        let range = parameter_box(body, face, surface, tolerance);
        if is_seam_full_face(body, face, surface, range) && inside(range, uv) {
            return true;
        }
    }
    point_in_face_uv(body, face, uv, tolerance)
}

/// Whether every loop of a face is one closed edge: a seam rather than a region's own boundary.
fn seam_bounded(face: &Face) -> bool {
    !face.loops.is_empty()
        && face.loops.iter().all(|loop_| {
            !loop_.internal
                && !loop_.coedges.is_empty()
                && loop_
                    .coedges
                    .iter()
                    .all(|coedge| coedge.edge == loop_.coedges[0].edge)
        })
}

/// Whether a surface closes over its parameters and the face's box covers a whole period of that turn.
fn wraps(surface: &SurfaceDef, range: ParameterBox) -> bool {
    let (period_u, period_v) = surface.period();
    let whole = |period: Option<f64>, (low, high): (f64, f64)| match period {
        Some(period) if period > 0.0 => (high - low - period).abs() <= 1e-9 * period,
        _ => true,
    };
    (period_u.is_some() || period_v.is_some())
        && whole(period_u, range.0)
        && whole(period_v, range.1)
}

/// The box a face covers, for the broad phase: its rims, and — for a face that curves — a grid over the
/// surface it is drawn on, grown so that a sampled box is never smaller than the face it stands for.
pub(crate) fn face_box(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    tolerance: Tolerance,
) -> Aabb3 {
    let planar = matches!(surface, SurfaceDef::Plane { .. });
    let mut points = rim_points(body, face, RIM_STEPS);
    // A plane's face is the hull of its own rim, so a grid over its parameters measures nothing new;
    // a curved face bulges past the chords its rim draws, and only a grid finds the bulge.
    if !planar || points.is_empty() {
        let ((u0, u1), (v0, v1)) = parameter_box(body, face, surface, tolerance);
        for i in 0..=4 {
            for j in 0..=4 {
                let u = u0 + (u1 - u0) * i as f64 / 4.0;
                let v = v0 + (v1 - v0) * j as f64 / 4.0;
                points.push(surface.eval(u, v).point);
            }
        }
    }
    let bounds = Aabb3::from_points(points).unwrap_or(Aabb3::new(
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(0.0, 0.0, 0.0),
    ));
    // A polygon's box is exactly its corners' box, and growing it would make a ray that runs away from a
    // neighbouring face pass through that face's own box — a solve spent on a wall that is not there. A
    // curved face is another matter: the grid under-states its bulge by a few percent of its own size.
    let margin = if planar && polygonal(body, face) {
        tolerance.linear() * 4.0
    } else {
        bounds.diagonal() * 0.05 + tolerance.linear() * 4.0
    };
    bounds.expanded(margin)
}

/// Whether every rim of a face is a straight segment, so that the face is exactly the polygon its corners
/// draw.
fn polygonal(body: &Body, face: &Face) -> bool {
    !face.loops.is_empty()
        && face
            .loops
            .iter()
            .flat_map(|loop_| &loop_.coedges)
            .all(|coedge| {
                body.edge(coedge.edge)
                    .and_then(|edge| body.curve(edge.curve))
                    .is_some_and(|curve| matches!(curve, CurveDef::Line { .. }))
            })
}

/// The stretch of a ray inside a box, or `None` when it misses it.
fn ray_box(origin: Point3, direction: Vector3, bounds: &Aabb3) -> Option<(f64, f64)> {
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
    (near <= far && far >= 0.0).then_some((near, far))
}
