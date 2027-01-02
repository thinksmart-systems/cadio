//! Exact ray-face intersection against trimmed analytic and spline surfaces.

use std::sync::OnceLock;

use cadio_model::{Body, CurveDef, EntityId, Face, Point3, SurfaceDef, Tolerance};

use crate::nurbs::ControlObb;
use crate::spatial::Aabb3;
use crate::surface_eval::SurfaceEval;

use super::GRAZE;
use super::chart::{conservative_surface_bounds, covers_uv};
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
    obb: Option<ControlObb>,
    center_pt: Point3,
    center_du: cadio_model::Vector3,
    center_dv: cadio_model::Vector3,
    center_normal: cadio_model::Vector3,
    /// True when sampled normals across the patch stay within ~17° of `center_normal`, so a
    /// projected tangent-plane seed is a strong first guess before trying the corner seeds.
    monotone: bool,
}

/// Precomputed trim chart and lazily built patch bounding boxes for repeated ray queries.
pub struct PreparedRayFace<'a> {
    pub(super) face: EntityId,
    pub(super) trim: PreparedFaceTrim<'a>,
    patches: OnceLock<Vec<PatchCell>>,
}

fn is_analytic_ray_surface(surface: &SurfaceDef) -> bool {
    matches!(
        surface,
        SurfaceDef::Plane { .. }
            | SurfaceDef::Cylinder { .. }
            | SurfaceDef::Sphere { .. }
            | SurfaceDef::Cone { .. }
    )
}

fn analytic_hit_ts(
    surface: &SurfaceDef,
    origin: Point3,
    direction: cadio_model::Vector3,
) -> ([(f64, Point3); 2], usize) {
    let empty = ([(0.0, origin); 2], 0);
    let d_sq = direction.dot(direction);
    if !d_sq.is_finite() || d_sq <= 1e-24 {
        return empty;
    }
    match surface {
        SurfaceDef::Plane {
            origin: plane_origin,
            normal,
        } => {
            let denom = normal.dot(direction);
            if denom.abs() <= 1e-15 {
                return empty;
            }
            let t = (*plane_origin - origin).dot(*normal) / denom;
            if t.is_finite() {
                ([(t, origin + direction * t), (0.0, origin)], 1)
            } else {
                empty
            }
        }
        SurfaceDef::Cylinder {
            origin: cyl_origin,
            axis,
            radius,
        } => {
            let Some(a) = axis.normalized() else {
                return empty;
            };
            let oc = origin - *cyl_origin;
            let oa = oc.dot(a);
            let da = direction.dot(a);
            let dp = oc - a * oa;
            let dd = direction - a * da;
            let aa = dd.dot(dd);
            if aa <= 1e-18 {
                return empty;
            }
            // Shift to the ray's closest approach to the cylinder axis to prevent catastrophic
            // cancellation in `dp·dp - r^2` when `origin` is far from a small cylinder.
            let t_mid = -dp.dot(dd) / aa;
            let q = dp + dd * t_mid;
            let r = radius.abs();
            let q_len = q.length();
            let disc = (r - q_len) * (r + q_len);
            if disc < -1e-12 * r * r {
                return empty;
            }
            let h = (disc.max(0.0) / aa).sqrt();
            let t0 = t_mid - h;
            let t1 = t_mid + h;
            let p0 = *cyl_origin + (q - dd * h) + a * (oa + da * t0);
            let p1 = *cyl_origin + (q + dd * h) + a * (oa + da * t1);
            ([(t0, p0), (t1, p1)], 2)
        }
        SurfaceDef::Sphere { centre, radius } => {
            // Hearn-Baker closest-approach formulation avoids `|oc|^2 - r^2` cancellation for
            // distant ray origins (e.g., `|origin - centre| = 1e8, radius = 1`).
            let oc = origin - *centre;
            let t_mid = -oc.dot(direction) / d_sq;
            let q = oc + direction * t_mid;
            let r = radius.abs();
            let q_len = q.length();
            let disc = (r - q_len) * (r + q_len);
            if disc < -1e-12 * r * r {
                return empty;
            }
            let h = (disc.max(0.0) / d_sq).sqrt();
            let p0 = *centre + (q - direction * h);
            let p1 = *centre + (q + direction * h);
            ([(t_mid - h, p0), (t_mid + h, p1)], 2)
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let Some(a) = axis.normalized() else {
                return empty;
            };
            let k2 = slope * slope;
            let oc_raw = origin - *apex;
            // Shift the ray origin to closest approach to the cone apex so distant ray origins
            // do not overwhelm `o_perp^2 - k^2 * oa^2` in floating-point arithmetic.
            let t_shift = -oc_raw.dot(direction) / d_sq;
            let oc = oc_raw + direction * t_shift;
            let da = direction.dot(a);
            let oa = oc.dot(a);
            let d_perp = direction - a * da;
            let o_perp = oc - a * oa;
            let aa = d_perp.dot(d_perp) - k2 * da * da;
            let bb = 2.0 * (o_perp.dot(d_perp) - k2 * oa * da);
            let cc = o_perp.dot(o_perp) - k2 * oa * oa;
            if aa.abs() <= 1e-14 {
                if bb.abs() <= 1e-14 {
                    return empty;
                }
                let dt = -cc / bb;
                let t = t_shift + dt;
                return if t.is_finite() {
                    ([(t, *apex + oc + direction * dt), (0.0, origin)], 1)
                } else {
                    empty
                };
            }
            let disc = bb * bb - 4.0 * aa * cc;
            let scale = aa.abs() * (o_perp.dot(o_perp) + k2 * oa * oa).max(1.0);
            if disc < -1e-12 * scale {
                return empty;
            }
            let sq = disc.max(0.0).sqrt();
            let q_quad = -0.5 * (bb + if bb >= 0.0 { sq } else { -sq });
            let (mut dt0, mut dt1) = if q_quad.abs() > 1e-30 {
                (q_quad / aa, cc / q_quad)
            } else {
                let inv = 0.5 / aa;
                ((-bb - sq) * inv, (-bb + sq) * inv)
            };
            if dt1 < dt0 {
                std::mem::swap(&mut dt0, &mut dt1);
            }
            let p0 = *apex + oc + direction * dt0;
            let p1 = *apex + oc + direction * dt1;
            ([(t_shift + dt0, p0), (t_shift + dt1, p1)], 2)
        }
        _ => empty,
    }
}

impl<'a> PreparedRayFace<'a> {
    /// Precompute trim bounds once for repeated ray tests against `face`. Subpatch acceleration
    /// grids for free-form surfaces are built lazily on first ray query; analytic surfaces
    /// (`Plane`, `Cylinder`, `Sphere`, `Cone`) intersect directly in closed form.
    pub fn new(body: &'a Body, face: &Face, tolerance: Tolerance) -> Option<Self> {
        let trim = PreparedFaceTrim::new(body, face, tolerance)?;
        Some(Self {
            face: face.id,
            trim,
            patches: OnceLock::new(),
        })
    }

    fn patches(&self) -> &[PatchCell] {
        self.patches.get_or_init(|| {
            let ((u0, u1), (v0, v1)) = self.trim.chart.range;
            let refined_nurbs = if let SurfaceDef::Nurbs(ns) = self.trim.surface {
                let u_splits: Vec<f64> = (0..=PATCH_STEPS)
                    .map(|i| u0 + (u1 - u0) * i as f64 / PATCH_STEPS as f64)
                    .collect();
                let v_splits: Vec<f64> = (0..=PATCH_STEPS)
                    .map(|j| v0 + (v1 - v0) * j as f64 / PATCH_STEPS as f64)
                    .collect();
                crate::nurbs::refine_for_grid(ns, &u_splits, &v_splits)
            } else {
                None
            };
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
                    let (bounds, obb, center_pt, center_du, center_dv, center_normal, monotone) =
                        patch_cell_summary(
                            self.trim.surface,
                            refined_nurbs.as_ref(),
                            (u_range, v_range),
                            self.trim.bound,
                        );
                    patches.push(PatchCell {
                        u_range,
                        v_range,
                        bounds,
                        obb,
                        center_pt,
                        center_du,
                        center_dv,
                        center_normal,
                        monotone,
                    });
                }
            }
            patches
        })
    }

    fn visit_analytic_hits(
        &self,
        origin: Point3,
        direction: cadio_model::Vector3,
        max_t: f64,
        mut on_hit: impl FnMut(RayFaceHit) -> bool,
    ) -> bool {
        let (ts, count) = analytic_hit_ts(self.trim.surface, origin, direction);
        let inv_tol = self.trim.bound.max(1e-6);
        let ((u0, u1), (v0, v1)) = self.trim.chart.range;
        let mut last_t: Option<f64> = None;
        for &(t, point) in &ts[..count] {
            if !t.is_finite() || t <= 0.0 || t > max_t {
                continue;
            }
            if last_t.is_some_and(|prev| {
                (t - prev).abs() <= self.trim.bound.max(1e-12 * (1.0 + t.abs()))
            }) {
                continue;
            }
            let Some((raw_u, raw_v)) = self.trim.surface.invert(point, None, inv_tol) else {
                continue;
            };
            let u = crate::surface_eval::wrapped_near(raw_u, u0, u1, self.trim.chart.period_u);
            let v = crate::surface_eval::wrapped_near(raw_v, v0, v1, self.trim.chart.period_v);
            let on_rim = self.trim.chart.rim_within(point, self.trim.bound * 4.0);
            if !on_rim {
                // Reject intersections on the infinite analytic extension outside the face's own
                // parameter range (matching `newton_hit`'s range clamping — essential when a
                // periodic cylinder/cone has `chart.domain == None` and `starts_inside_domain`).
                let pad_u = (u1 - u0).abs() * 1e-9 + self.trim.bound.max(1e-9);
                let pad_v = (v1 - v0).abs() * 1e-9 + self.trim.bound.max(1e-9);
                if u < u0 - pad_u || u > u1 + pad_u || v < v0 - pad_v || v > v1 + pad_v {
                    continue;
                }
                if !covers_uv(&self.trim.chart, (u, v)) {
                    continue;
                }
            }
            let at = self.trim.surface.eval(u, v);
            let grazing = on_rim || direction.dot(at.normal).abs() <= GRAZE;
            last_t = Some(t);
            let hit = RayFaceHit {
                face: self.face,
                t,
                uv: (u, v),
                point,
                grazing,
            };
            if on_hit(hit) {
                return true;
            }
        }
        false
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
        if is_analytic_ray_surface(self.trim.surface) {
            return self.visit_analytic_hits(origin, direction, max_t, |hit| accept(&hit));
        }
        let patches = self.patches();
        let mut candidates = [(0.0_f64, 0usize); PATCH_STEPS * PATCH_STEPS];
        let mut count = 0usize;
        for (idx, patch) in patches.iter().enumerate() {
            if let Some((near, _far)) = ray_patch_bounds(origin, direction, patch)
                && near <= max_t
            {
                candidates[count] = (near, idx);
                count += 1;
            }
        }
        candidates[..count].sort_by(|a, b| a.0.total_cmp(&b.0));

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum SeedOutcome {
            Accepted,
            ConvergedInPatch,
            Missed,
        }
        const CORNER_SEEDS: [(f64, f64); 4] =
            [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)];
        let target = (self.trim.bound * 1e-2).max(f64::MIN_POSITIVE);
        for &(_, idx) in &candidates[..count] {
            let patch = &patches[idx];
            let mut try_seed = |seed: (f64, f64)| -> SeedOutcome {
                let Some((u, v, t)) = newton_hit(
                    self.trim.surface,
                    seed,
                    origin,
                    direction,
                    self.trim.chart.range,
                    self.trim.bound,
                    target,
                ) else {
                    return SeedOutcome::Missed;
                };
                let in_patch = u >= patch.u_range.0
                    && u <= patch.u_range.1
                    && v >= patch.v_range.0
                    && v <= patch.v_range.1;
                let miss_outcome = if in_patch {
                    SeedOutcome::ConvergedInPatch
                } else {
                    SeedOutcome::Missed
                };
                if t <= 0.0 || t > max_t {
                    return miss_outcome;
                }
                let point = origin + direction * t;
                let on_rim = self.trim.chart.rim_within(point, self.trim.bound * 4.0);
                if !on_rim && !covers_uv(&self.trim.chart, (u, v)) {
                    return miss_outcome;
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
                if accept(&hit) {
                    SeedOutcome::Accepted
                } else {
                    miss_outcome
                }
            };

            if patch.monotone && direction.dot(patch.center_normal).abs() >= 0.35 {
                let seed = linear_patch_seed(patch, origin, direction);
                match try_seed(seed) {
                    SeedOutcome::Accepted => return true,
                    // On a monotone patch whose normal stays within ~18 deg of center_normal and
                    // whose ray angle is at least ~20.5 deg off tangent, D·N has constant sign so
                    // the ray crosses the patch at most once; skip the 4 redundant corner solves.
                    SeedOutcome::ConvergedInPatch => continue,
                    SeedOutcome::Missed => {}
                }
            }
            for (fu, fv) in CORNER_SEEDS {
                let seed = (
                    patch.u_range.0 + (patch.u_range.1 - patch.u_range.0) * fu,
                    patch.v_range.0 + (patch.v_range.1 - patch.v_range.0) * fv,
                );
                if try_seed(seed) == SeedOutcome::Accepted {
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
        if is_analytic_ray_surface(self.trim.surface) {
            let mut hits = Vec::with_capacity(2);
            self.visit_analytic_hits(origin, direction, f64::INFINITY, |hit| {
                hits.push(hit);
                false
            });
            return hits;
        }
        let mut found: Vec<(f64, f64, f64)> = Vec::new();
        let target = (self.trim.bound * 1e-4).clamp(f64::MIN_POSITIVE, 1e-10);
        for patch in self.patches() {
            if ray_patch_bounds(origin, direction, patch).is_none() {
                continue;
            }
            if patch.monotone && direction.dot(patch.center_normal).abs() >= 0.35 {
                let seed = linear_patch_seed(patch, origin, direction);
                if let Some((u, v, t)) = newton_hit(
                    self.trim.surface,
                    seed,
                    origin,
                    direction,
                    self.trim.chart.range,
                    self.trim.bound,
                    target,
                ) {
                    found.push((t, u, v));
                    if u >= patch.u_range.0
                        && u <= patch.u_range.1
                        && v >= patch.v_range.0
                        && v <= patch.v_range.1
                    {
                        continue;
                    }
                }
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
                        target,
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

/// Conservative bounding volume and tangent-plane summary for one subpatch.
fn patch_cell_summary(
    surface: &SurfaceDef,
    refined_nurbs: Option<&cadio_model::NurbsSurface>,
    patch: ((f64, f64), (f64, f64)),
    tolerance: f64,
) -> (
    Aabb3,
    Option<ControlObb>,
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
    let sampled_bounds = Aabb3::from_points(points).unwrap_or_else(|| {
        let zero = cadio_model::Point3::new(0.0, 0.0, 0.0);
        Aabb3::new(zero, zero)
    });
    let conservative = match (surface, refined_nurbs) {
        (SurfaceDef::Nurbs(_), Some(refined)) => {
            crate::nurbs::active_control_bounds(refined, patch.0, patch.1)
                .or_else(|| conservative_surface_bounds(surface, patch))
        }
        _ => conservative_surface_bounds(surface, patch),
    };
    let bounds = conservative.map_or(sampled_bounds, |c| sampled_bounds.union(c));
    let pad = bounds.diagonal() * 1e-6 + tolerance * 2.0;
    let obb = if let SurfaceDef::Nurbs(ns) = surface
        && let Some(e3) = center_normal.normalized()
    {
        let e1 = (center_du - e3 * center_du.dot(e3))
            .normalized()
            .unwrap_or_else(|| CurveDef::basis(e3).0);
        let e2 = e3.cross(e1);
        let hull_surf = refined_nurbs.unwrap_or(ns);
        crate::nurbs::active_control_obb(hull_surf, patch.0, patch.1, center_pt, [e1, e2, e3], pad)
    } else {
        None
    };
    (
        bounds.expanded(pad),
        obb,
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
    target: f64,
) -> Option<(f64, f64, f64)> {
    let (mut u, mut v) = seed;
    let mut at = surface.eval(u, v);
    let mut t = (at.point - origin).dot(direction).max(0.0);
    let mut best: Option<(f64, f64, f64, f64)> = None;
    for _ in 0..24 {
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
        let mut accepted_len = current;
        for _ in 0..6 {
            let next_u = (u + along_u).clamp(range.0.0, range.0.1);
            let next_v = (v + along_v).clamp(range.1.0, range.1.1);
            let next_t = (t + along_ray).max(0.0);
            let candidate_pt = match surface {
                SurfaceDef::Nurbs(ns) => crate::nurbs::evaluate_point(ns, next_u, next_v),
                SurfaceDef::Extrusion {
                    generator,
                    direction: sweep,
                } => {
                    let along = sweep.normalized().unwrap_or(cadio_model::Vector3::ZERO);
                    generator.point_at(next_u) + along * next_v
                }
                SurfaceDef::Revolution {
                    axis_origin,
                    axis_dir,
                    generator,
                } => {
                    let axis = axis_dir.normalized().unwrap_or(cadio_model::Vector3::ZERO);
                    let offset = generator.point_at(next_v) - *axis_origin;
                    let (s, c) = next_u.sin_cos();
                    let turned =
                        offset * c + axis.cross(offset) * s + axis * (axis.dot(offset) * (1.0 - c));
                    *axis_origin + turned
                }
                _ => surface.eval(next_u, next_v).point,
            };
            let length = (candidate_pt - origin - direction * next_t).length();
            if length < current {
                u = next_u;
                v = next_v;
                t = next_t;
                accepted_len = length;
                accepted = true;
                break;
            }
            along_u *= 0.5;
            along_v *= 0.5;
            along_ray *= 0.5;
        }
        if accepted && best.is_none_or(|c| accepted_len < c.0) {
            best = Some((accepted_len, u, v, t));
        }
        if !accepted
            || accepted_len <= target
            || (u - previous.0)
                .abs()
                .max((v - previous.1).abs())
                .max((t - previous.2).abs())
                <= 1e-15
        {
            break;
        }
        at = surface.eval(u, v);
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

/// Conservative ray intersection interval against a subpatch's AABB and optional control-hull OBB.
fn ray_patch_bounds(
    origin: Point3,
    direction: cadio_model::Vector3,
    patch: &PatchCell,
) -> Option<(f64, f64)> {
    let (mut near, mut far) = ray_box(origin, direction, &patch.bounds)?;
    if let Some(obb) = &patch.obb {
        let (o_near, o_far) = ray_obb(origin, direction, obb)?;
        near = near.max(o_near);
        far = far.min(o_far);
        if far < near.max(0.0) {
            return None;
        }
    }
    Some((near, far))
}

/// The stretch of a ray inside an oriented bounding box, or `None` when it misses it.
fn ray_obb(
    origin: Point3,
    direction: cadio_model::Vector3,
    obb: &ControlObb,
) -> Option<(f64, f64)> {
    let rel = origin - obb.origin;
    let mut near = f64::NEG_INFINITY;
    let mut far = f64::INFINITY;
    for k in 0..3 {
        let start = rel.dot(obb.axes[k]);
        let along = direction.dot(obb.axes[k]);
        let (low, high) = (obb.min[k], obb.max[k]);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::PointLocation;
    use crate::classify::point::PointClassifier;
    use crate::{Limit, extrude};
    use cadio_model::{Domain, NurbsSurface, Profile, Vector3};

    #[test]
    fn any_hit_before_falls_back_to_corner_seeds_on_nonuniform_planar_nurbs() {
        let tol = Tolerance::default();
        // Planar degree-1 patch S(u, v) = (f(u), v, 0) with f' = 1e-8 on [0, 0.01] and
        // [0.055, 0.07], and f' = 1 elsewhere: sampled normals are constant everywhere, yet the
        // tangent-plane seed from the patch center clamps to u = 0 and fails backtracking.
        let knots_u = [0.0, 0.0, 0.01, 0.055, 0.07, 1.0, 1.0];
        let u_vals = [0.0, 0.01, 0.055, 0.07, 1.0];
        let mut x_vals = Vec::with_capacity(u_vals.len());
        let mut x = 0.0_f64;
        x_vals.push(x);
        for w in u_vals.windows(2) {
            let slope = if (w[0] == 0.0 && w[1] == 0.01) || (w[0] == 0.055 && w[1] == 0.07) {
                1e-8
            } else {
                1.0
            };
            x += slope * (w[1] - w[0]);
            x_vals.push(x);
        }
        let max_x = *x_vals.last().expect("max_x");
        let mut control = Vec::with_capacity(x_vals.len());
        let mut weights = Vec::with_capacity(x_vals.len());
        for &cx in &x_vals {
            control.push(vec![Point3::new(cx, 0.0, 0.0), Point3::new(cx, 1.0, 0.0)]);
            weights.push(vec![1.0, 1.0]);
        }
        let patch = NurbsSurface {
            degree_u: 1,
            degree_v: 1,
            control,
            weights,
            knots_u: knots_u.to_vec(),
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
        };
        // Build a matching box on [0, max_x] × [0, 1] × [-1, 0] and replace its z = 0 top face.
        let mut body = extrude(
            &Profile::rectangle(max_x, 1.0),
            Limit::offset(0.5),
            Limit::offset(0.5),
            tol,
        )
        .expect("box");
        let shift = Vector3::new(0.5 * max_x, 0.5, -0.5);
        for v in &mut body.vertices {
            v.point = v.point + shift;
        }
        for c in &mut body.curves {
            match c {
                CurveDef::Line { origin, .. } => *origin = *origin + shift,
                _ => panic!("unexpected non-line curve on box"),
            }
        }
        for s in &mut body.surfaces {
            if let SurfaceDef::Plane { origin, .. } = s {
                *origin = *origin + shift;
            }
        }
        let top_face = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .find(|f| {
                matches!(
                    body.surface(f.surface),
                    Some(SurfaceDef::Plane { origin, normal })
                        if origin.z.abs() < 1e-6 && normal.z > 0.5
                )
            })
            .expect("top face")
            .clone();
        body.surfaces[top_face.surface.0] = SurfaceDef::nurbs(patch.clone());
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                if face.id == top_face.id {
                    face.domain = Some(Domain {
                        u0: 0.0,
                        u1: 1.0,
                        v0: 0.0,
                        v1: 1.0,
                    });
                    for lp in &mut face.loops {
                        for coedge in &mut lp.coedges {
                            coedge.pcurve = None;
                        }
                    }
                }
            }
        }
        assert!(crate::validate::validate(&body).is_ok());

        let face = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .find(|f| f.id == top_face.id)
            .expect("top face");
        let prepared = PreparedRayFace::new(&body, face, tol).expect("prepared");
        let target = crate::nurbs::evaluate(&patch, 0.03125, 0.53).0;
        let ray_origin = Point3::new(target.x, target.y, 1.0);
        let ray_dir = Vector3::new(0.0, 0.0, -1.0);
        assert!(
            prepared.any_hit_before(ray_origin, ray_dir, 2.0, |hit| (hit.t - 1.0).abs() < 1e-4),
            "any_hit_before must fall back to corner seeds when the projected seed fails"
        );
    }

    #[test]
    fn subpatch_conservative_bounds_preserve_interior_tent_between_eight_by_eight_stations() {
        let tol = Tolerance::default();
        let mut body = extrude(
            &Profile::rectangle(10.0, 10.0),
            Limit::offset(1.0),
            Limit::offset(1.0),
            tol,
        )
        .expect("box");
        // Degree-1 cap with a tall tent supported on u ∈ [0.07, 0.10] peaking at u = 1/12:
        // completely missed by every 8×8 subpatch 3×3 sample station (multiples of 1/16).
        let u_knots = [0.0, 0.0, 0.07, 1.0 / 12.0, 0.10, 1.0, 1.0];
        let u_pos = [0.0, 0.07, 1.0 / 12.0, 0.10, 1.0];
        let v_pos = [0.0, 0.5, 1.0];
        let mut control = Vec::with_capacity(u_pos.len());
        let mut weights = Vec::with_capacity(u_pos.len());
        for (i, &u) in u_pos.iter().enumerate() {
            let x = -5.0 + 10.0 * u;
            let mut row = Vec::with_capacity(v_pos.len());
            let mut w_row = Vec::with_capacity(v_pos.len());
            for (j, &v) in v_pos.iter().enumerate() {
                let y = -5.0 + 10.0 * v;
                let z = if i == 2 && j == 1 { 10.0 } else { 1.0 };
                row.push(Point3::new(x, y, z));
                w_row.push(1.0);
            }
            control.push(row);
            weights.push(w_row);
        }
        let tent = NurbsSurface {
            degree_u: 1,
            degree_v: 1,
            control,
            weights,
            knots_u: u_knots.to_vec(),
            knots_v: vec![0.0, 0.0, 0.5, 1.0, 1.0],
        };
        let top_face_id = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .find_map(|f| match body.surface(f.surface) {
                Some(SurfaceDef::Plane { origin, normal })
                    if (origin.z - 1.0).abs() < 1e-6 && normal.z > 0.5 =>
                {
                    Some((f.id, f.surface))
                }
                _ => None,
            })
            .expect("top face");
        body.surfaces[top_face_id.1.0] = SurfaceDef::nurbs(tent);
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                if face.id == top_face_id.0 {
                    face.domain = Some(Domain {
                        u0: 0.0,
                        u1: 1.0,
                        v0: 0.0,
                        v1: 1.0,
                    });
                    for lp in &mut face.loops {
                        for coedge in &mut lp.coedges {
                            coedge.pcurve = None;
                        }
                    }
                }
            }
        }
        assert!(crate::validate::validate(&body).is_ok());

        let peak_x = -5.0 + 10.0 / 12.0;
        let classifier = PointClassifier::new(&body, tol);
        assert_eq!(
            classifier
                .classify(Point3::new(peak_x, 0.0, 5.0))
                .expect("inside narrow tent"),
            PointLocation::Inside
        );
        let top_face = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .find(|f| f.id == top_face_id.0)
            .expect("top face");
        let prepared = PreparedRayFace::new(&body, top_face, tol).expect("prepared");
        assert!(
            prepared.any_hit_before(
                Point3::new(peak_x, 0.0, 5.0),
                Vector3::new(0.0, 0.0, 1.0),
                10.0,
                |hit| (hit.t - 5.0).abs() < 1e-4,
            ),
            "subpatch bounds must not cull an upward ray hitting the u=1/12 tent"
        );
    }
}
