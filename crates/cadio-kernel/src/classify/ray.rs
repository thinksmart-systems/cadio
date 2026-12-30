//! Exact ray-face intersection against trimmed analytic and spline surfaces.

use cadio_model::{Body, EntityId, Face, Point3, SurfaceDef, Tolerance};

use crate::spatial::Aabb3;
use crate::surface_eval::SurfaceEval;

use super::GRAZE;
use super::chart::covers_uv;
use super::trim::PreparedFaceTrim;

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

/// The rows and columns of the patch grid a ray is culled through.
const PATCH_STEPS: usize = 8;

#[derive(Clone, Copy)]
struct PatchCell {
    u_range: (f64, f64),
    v_range: (f64, f64),
    bounds: Aabb3,
    center_pt: Point3,
    center_du: cadio_model::Vector3,
    center_dv: cadio_model::Vector3,
    center_normal: cadio_model::Vector3,
    /// True when sampled normals across the patch stay within ~17° of `center_normal`, so a
    /// non-grazing ray can cross the subpatch at most once and needs only one projected seed.
    monotone: bool,
}

/// Precomputed trim chart and patch bounding boxes for repeated ray queries against one face.
pub struct PreparedRayFace<'a> {
    pub(super) face: EntityId,
    pub(super) trim: PreparedFaceTrim<'a>,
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
                let (bounds, center_pt, center_du, center_dv, center_normal, monotone) =
                    patch_cell_summary(trim.surface, (u_range, v_range), trim.bound);
                patches.push(PatchCell {
                    u_range,
                    v_range,
                    bounds,
                    center_pt,
                    center_du,
                    center_dv,
                    center_normal,
                    monotone,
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

    /// Intersect one ray against this prepared face and return `true` as soon as any valid hit
    /// with `0 < t <= max_t` satisfies `accept`.
    ///
    /// Patches are tested front-to-back and culled against `max_t`, avoiding unnecessary Newton
    /// solves on distant patches when checking binary visibility/occlusion.
    pub fn any_hit_before(
        &self,
        origin: Point3,
        direction: cadio_model::Vector3,
        max_t: f64,
        mut accept: impl FnMut(&RayFaceHit) -> bool,
    ) -> bool {
        if !max_t.is_finite() || max_t <= 0.0 {
            return false;
        }
        let Some(direction) = direction.normalized() else {
            return false;
        };
        let mut candidates = [(0.0_f64, 0usize); PATCH_STEPS * PATCH_STEPS];
        let mut count = 0usize;
        for (idx, patch) in self.patches.iter().enumerate() {
            if let Some((near, _far)) = ray_box(origin, direction, &patch.bounds)
                && near <= max_t
            {
                candidates[count] = (near, idx);
                count += 1;
            }
        }
        candidates[..count].sort_by(|a, b| a.0.total_cmp(&b.0));

        const CORNER_SEEDS: [(f64, f64); 4] =
            [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)];
        for &(_, idx) in &candidates[..count] {
            let patch = &self.patches[idx];
            let mut try_seed = |seed: (f64, f64)| -> bool {
                let Some((u, v, t)) = newton_hit(
                    self.trim.surface,
                    seed,
                    origin,
                    direction,
                    self.trim.chart.range,
                    self.trim.bound,
                ) else {
                    return false;
                };
                if t <= 0.0 || t > max_t {
                    return false;
                }
                let point = origin + direction * t;
                let on_rim = self.trim.chart.rim_within(point, self.trim.bound * 4.0);
                if !on_rim && !covers_uv(&self.trim.chart, (u, v)) {
                    return false;
                }
                let at = self.trim.surface.eval(u, v);
                let grazing = on_rim || direction.dot(at.normal).abs() <= GRAZE;
                let hit = RayFaceHit {
                    face: self.face,
                    t,
                    uv: (u, v),
                    point,
                    grazing,
                };
                accept(&hit)
            };

            if patch.monotone && direction.dot(patch.center_normal).abs() >= 0.35 {
                let seed = linear_patch_seed(patch, origin, direction);
                if try_seed(seed) {
                    return true;
                }
                continue;
            }
            for (fu, fv) in CORNER_SEEDS {
                let seed = (
                    patch.u_range.0 + (patch.u_range.1 - patch.u_range.0) * fu,
                    patch.v_range.0 + (patch.v_range.1 - patch.v_range.0) * fv,
                );
                if try_seed(seed) {
                    return true;
                }
            }
        }
        false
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

/// Intersect the ray with the patch's center tangent plane to seed Newton directly near the
/// crossing on smooth non-grazing subpatches.
fn linear_patch_seed(
    patch: &PatchCell,
    origin: Point3,
    direction: cadio_model::Vector3,
) -> (f64, f64) {
    let uc = 0.5 * (patch.u_range.0 + patch.u_range.1);
    let vc = 0.5 * (patch.v_range.0 + patch.v_range.1);
    let column = direction * -1.0;
    let det = patch.center_du.dot(patch.center_dv.cross(column));
    let scale = patch.center_du.length() * patch.center_dv.length();
    if !det.is_finite() || scale <= 0.0 || det.abs() <= 1e-12 * scale {
        return (uc, vc);
    }
    let rhs = origin - patch.center_pt;
    let du = triple(rhs, patch.center_dv, column) / det;
    let dv = triple(patch.center_du, rhs, column) / det;
    if !du.is_finite() || !dv.is_finite() {
        return (uc, vc);
    }
    (
        (uc + du).clamp(patch.u_range.0, patch.u_range.1),
        (vc + dv).clamp(patch.v_range.0, patch.v_range.1),
    )
}

/// The box and tangent-plane summary one patch of a face covers, from its `3 x 3` grid.
fn patch_cell_summary(
    surface: &SurfaceDef,
    patch: ((f64, f64), (f64, f64)),
    tolerance: f64,
) -> (
    Aabb3,
    Point3,
    cadio_model::Vector3,
    cadio_model::Vector3,
    cadio_model::Vector3,
    bool,
) {
    let mut points = Vec::with_capacity(9);
    let mut normals = Vec::with_capacity(9);
    let mut center_pt = Point3::new(0.0, 0.0, 0.0);
    let mut center_du = cadio_model::Vector3::ZERO;
    let mut center_dv = cadio_model::Vector3::ZERO;
    let mut center_normal = cadio_model::Vector3::ZERO;
    for i in 0..=2 {
        let u = patch.0.0 + (patch.0.1 - patch.0.0) * i as f64 / 2.0;
        for j in 0..=2 {
            let v = patch.1.0 + (patch.1.1 - patch.1.0) * j as f64 / 2.0;
            let sample = surface.eval(u, v);
            points.push(sample.point);
            normals.push(sample.normal);
            if i == 1 && j == 1 {
                center_pt = sample.point;
                center_du = sample.du;
                center_dv = sample.dv;
                center_normal = sample.normal;
            }
        }
    }
    let monotone = center_normal.length() > 0.5
        && normals
            .iter()
            .all(|n| n.length() > 0.5 && n.dot(center_normal) >= 0.95);
    let bounds = Aabb3::from_points(points).unwrap_or_else(|| {
        let zero = cadio_model::Point3::new(0.0, 0.0, 0.0);
        Aabb3::new(zero, zero)
    });
    let pad = if monotone {
        bounds.diagonal() * 0.02 + tolerance
    } else {
        bounds.diagonal() * 0.05 + tolerance
    };
    (
        bounds.expanded(pad),
        center_pt,
        center_du,
        center_dv,
        center_normal,
        monotone,
    )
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
    for _ in 0..24 {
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
        for _ in 0..6 {
            let next_u = (u + along_u).clamp(range.0.0, range.0.1);
            let next_v = (v + along_v).clamp(range.1.0, range.1.1);
            let next_t = (t + along_ray).max(0.0);
            let candidate_pt = match surface {
                SurfaceDef::Nurbs(ns) => crate::nurbs::evaluate_point(ns, next_u, next_v),
                _ => surface.eval(next_u, next_v).point,
            };
            let length = (candidate_pt - origin - direction * next_t).length();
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
