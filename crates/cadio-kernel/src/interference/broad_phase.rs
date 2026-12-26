//! Broad-phase body indexing (`IndexedBody`), SAT separating hulls, and BVH pair culling.

use cadio_model::{Body, Point3, SurfaceDef, Tolerance, Vector3};

use crate::gap::BodyFaces;
use crate::spatial::{Aabb3, Bvh};
use crate::tessellate::Triangle;
use crate::wall::face_box;

use super::mesh_index::RayGrid;

pub(super) fn warm_body_bounds(
    bodies: &[IndexedBody<'_>],
    indices: &[usize],
    tolerance: Tolerance,
) {
    if indices.is_empty() {
        return;
    }
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        let worker_count = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(indices.len());
        if worker_count > 1 {
            let cursor = std::sync::atomic::AtomicUsize::new(0);
            let cursor_ref = &cursor;
            std::thread::scope(|s| {
                for _ in 0..worker_count {
                    s.spawn(move || {
                        loop {
                            let k = cursor_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if k >= indices.len() {
                                break;
                            }
                            let _ = bodies[indices[k]].bounds(tolerance);
                        }
                    });
                }
            });
            return;
        }
    }
    for &k in indices {
        let _ = bodies[k].bounds(tolerance);
    }
}

pub(super) fn broad_phase_all_pairs(
    bodies: &[IndexedBody<'_>],
    tolerance: Tolerance,
) -> Vec<(usize, usize)> {
    let count = bodies.len();
    if count < 2 {
        return Vec::new();
    }
    let tol = tolerance.linear();
    if !(tol.is_finite()
        && tol > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return (0..count)
            .flat_map(|i| (i + 1..count).map(move |j| (i, j)))
            .collect();
    }
    let all: Vec<usize> = (0..count).collect();
    warm_body_bounds(bodies, &all, tolerance);

    let half_tol = tol * 0.5;
    let mut bvh_items = Vec::with_capacity(count);
    let mut degenerate = Vec::new();
    for (i, body) in bodies.iter().enumerate() {
        if let Some((aabb, _)) = body.bounds(tolerance) {
            bvh_items.push((i, aabb.expanded(half_tol)));
        } else {
            degenerate.push(i);
        }
    }
    let bvh = Bvh::build(&bvh_items);
    let mut pairs = bvh.self_overlap_pairs();
    if !degenerate.is_empty() {
        for &d in &degenerate {
            for other in 0..count {
                if other != d {
                    pairs.push((d.min(other), d.max(other)));
                }
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
    }
    pairs
}

pub(crate) struct IndexedBody<'a> {
    pub(super) body: &'a Body,
    bounds: std::sync::OnceLock<Option<(Aabb3, Bvh)>>,
    hull: std::sync::OnceLock<Option<SeparatingHull>>,
    gap_faces: std::sync::OnceLock<BodyFaces<'a>>,
}

impl<'a> IndexedBody<'a> {
    pub(crate) fn new(body: &'a Body) -> Self {
        Self {
            body,
            bounds: std::sync::OnceLock::new(),
            hull: std::sync::OnceLock::new(),
            gap_faces: std::sync::OnceLock::new(),
        }
    }

    pub(crate) fn bounds(&self, tolerance: Tolerance) -> Option<&(Aabb3, Bvh)> {
        self.bounds
            .get_or_init(|| body_bounds_and_bvh(self.body, tolerance))
            .as_ref()
    }

    pub(super) fn hull(&self) -> Option<&SeparatingHull> {
        self.hull
            .get_or_init(|| SeparatingHull::of(self.body))
            .as_ref()
    }

    pub(crate) fn gap_faces(&self, tolerance: Tolerance) -> &BodyFaces<'a> {
        self.gap_faces
            .get_or_init(|| BodyFaces::of(self.body, tolerance))
    }

    /// Returns `true` when this body and `other` have at least one pair of face AABBs within
    /// `max_distance` or one overall AABB contains the other (zero tessellation broad-phase).
    pub(crate) fn face_bvh_may_be_within(
        &self,
        other: &IndexedBody<'_>,
        tolerance: Tolerance,
        max_distance: f64,
    ) -> bool {
        let (Some((box_a, bvh_a)), Some((box_b, bvh_b))) =
            (self.bounds(tolerance), other.bounds(tolerance))
        else {
            return false;
        };
        if !box_a.expanded(max_distance).intersects(box_b) {
            return false;
        }
        // Multi-shell bodies may have one individual shell contained in the other body even when
        // neither overall AABB contains the other and no face AABBs overlap.
        if (self.body.shells.len() > 1 || other.body.shells.len() > 1) && box_a.intersects(box_b) {
            return true;
        }
        !bvh_a.overlap_pairs_within(bvh_b, max_distance).is_empty()
            || aabb_contains(box_a, box_b, max_distance)
            || aabb_contains(box_b, box_a, max_distance)
    }

    /// Returns `true` when this body and `other` are conservatively proven to be strictly farther
    /// apart than `min_gap` (cannot be in contact or near-gap within `min_gap`).
    pub(crate) fn separated_beyond(&self, other: &IndexedBody<'_>, min_gap: f64) -> bool {
        let (Some(hull_a), Some(hull_b)) = (self.hull(), other.hull()) else {
            return false;
        };
        hull_a.separated_beyond(hull_b, min_gap)
    }
}

#[derive(Clone, Copy)]
enum FaceBulge {
    /// Planes (along their normal) and cylinders/cones (along their axis) have zero chordal sag
    /// along the stored unit direction, while curved trim boundaries still carry sag in-plane.
    Axial(Vector3),
    /// General curved surfaces carry a conservative coarse-mesh chordal sag margin.
    Curved,
}

pub(super) struct SeparatingHull {
    axes: Vec<Vector3>,
    faces: Vec<(FaceBulge, Vec<Point3>)>,
    triangles: Vec<Triangle>,
    shell_probes: Vec<[f64; 3]>,
    tri_bvh: Bvh,
    ray_grid: RayGrid,
}

const SAT_COARSE_TOL: f64 = 1e-2;
const SAT_CURVED_SAG_MARGIN: f64 = 5e-2;

impl SeparatingHull {
    fn of(body: &Body) -> Option<Self> {
        let coarse = Tolerance::stated(SAT_COARSE_TOL, SAT_COARSE_TOL, SAT_COARSE_TOL)?;
        let tess = crate::tessellate::tessellate_faces(body, coarse).ok()?;
        if tess.is_empty() {
            return None;
        }
        let mut axes: Vec<Vector3> = Vec::new();
        let push_axis = |axes: &mut Vec<Vector3>, dir: Vector3| {
            let Some(u) = dir.normalized() else {
                return;
            };
            if axes.len() >= 32 {
                return;
            }
            if !axes
                .iter()
                .any(|existing| existing.dot(u).abs() > 1.0 - 1e-6)
            {
                axes.push(u);
            }
        };
        let mut face_kind = std::collections::BTreeMap::new();
        let mut face_shell = std::collections::BTreeMap::new();
        for (shell_idx, shell) in body.shells.iter().enumerate() {
            for face in &shell.faces {
                face_shell.insert(face.id, shell_idx);
                let kind = match body.surface(face.surface) {
                    Some(SurfaceDef::Plane { normal, .. }) => {
                        push_axis(&mut axes, *normal);
                        normal
                            .normalized()
                            .map_or(FaceBulge::Curved, FaceBulge::Axial)
                    }
                    Some(SurfaceDef::Cylinder { axis, .. } | SurfaceDef::Cone { axis, .. }) => {
                        push_axis(&mut axes, *axis);
                        axis.normalized()
                            .map_or(FaceBulge::Curved, FaceBulge::Axial)
                    }
                    Some(SurfaceDef::Torus { axis, .. }) => {
                        push_axis(&mut axes, *axis);
                        FaceBulge::Curved
                    }
                    _ => FaceBulge::Curved,
                };
                face_kind.insert(face.id, kind);
            }
        }
        let mut faces = Vec::with_capacity(tess.len());
        let mut triangles = Vec::new();
        let mut tri_boxes = Vec::new();
        let mut shell_probe_slots: Vec<Option<[f64; 3]>> = vec![None; body.shells.len()];
        for (fid, tris) in tess {
            if tris.is_empty() {
                continue;
            }
            if let Some(&shell_idx) = face_shell.get(&fid)
                && let Some(slot) = shell_probe_slots.get_mut(shell_idx)
                && slot.is_none()
            {
                let p = tris[0].a;
                *slot = Some([p.x, p.y, p.z]);
            }
            let kind = face_kind.get(&fid).copied().unwrap_or(FaceBulge::Curved);
            let mut pts = Vec::with_capacity(tris.len() * 3);
            for tri in tris {
                pts.push(tri.a);
                pts.push(tri.b);
                pts.push(tri.c);
                let idx = triangles.len();
                let tbox =
                    Aabb3::from_points([tri.a, tri.b, tri.c])?.expanded(SAT_CURVED_SAG_MARGIN);
                tri_boxes.push((idx, tbox));
                triangles.push(tri);
            }
            faces.push((kind, pts));
        }
        if faces.is_empty() {
            return None;
        }
        let mut shell_probes: Vec<[f64; 3]> = shell_probe_slots.into_iter().flatten().collect();
        if shell_probes.is_empty()
            && let Some(t) = triangles.first()
        {
            shell_probes.push([t.a.x, t.a.y, t.a.z]);
        }
        let tri_bvh = Bvh::build(&tri_boxes);
        let ray_grid = RayGrid::of(&triangles);
        Some(Self {
            axes,
            faces,
            triangles,
            shell_probes,
            tri_bvh,
            ray_grid,
        })
    }

    fn any_component_inside(&self, other: &Self) -> bool {
        self.shell_probes
            .iter()
            .any(|&p| other.ray_grid.crossings(p, &other.triangles) % 2 == 1)
    }

    /// Conservative `[min, max]` projection interval of this body along unit axis `axis`.
    fn project(&self, axis: Vector3) -> (f64, f64) {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for (kind, pts) in &self.faces {
            let bulge = match kind {
                FaceBulge::Axial(a) if a.dot(axis).abs() > 1.0 - 1e-6 => 0.0,
                FaceBulge::Axial(_) | FaceBulge::Curved => SAT_CURVED_SAG_MARGIN,
            };
            let mut f_lo = f64::INFINITY;
            let mut f_hi = f64::NEG_INFINITY;
            for &p in pts {
                let d = Vector3::from(p).dot(axis);
                if d < f_lo {
                    f_lo = d;
                }
                if d > f_hi {
                    f_hi = d;
                }
            }
            lo = lo.min(f_lo - bulge);
            hi = hi.max(f_hi + bulge);
        }
        (lo, hi)
    }

    /// Returns `true` when either:
    /// 1. A separating plane exists along any candidate axis (disjoint or flush-touching), OR
    /// 2. The conservative triangle-BVH meshes are separated by more than `2 * SAT_CURVED_SAG_MARGIN`
    ///    and neither body is nested inside the other (handles concave/nested clearances like a
    ///    piston inside a bore or a bolt inside a hole in microseconds).
    pub(super) fn separated_from(&self, other: &Self, tol: f64) -> bool {
        for &axis in self.axes.iter().chain(other.axes.iter()) {
            let (lo_a, hi_a) = self.project(axis);
            let (lo_b, hi_b) = other.project(axis);
            if hi_a <= lo_b + tol || hi_b <= lo_a + tol {
                return true;
            }
        }
        let margin = 2.0 * SAT_CURVED_SAG_MARGIN + tol;
        let any_close_pair =
            self.tri_bvh
                .overlap_pairs(&other.tri_bvh)
                .into_iter()
                .any(|(ia, ib)| {
                    !tris_separated_by_plane(&self.triangles[ia], &other.triangles[ib], margin)
                });
        if !any_close_pair && !self.any_component_inside(other) && !other.any_component_inside(self)
        {
            return true;
        }
        false
    }

    /// Returns `true` when the two bodies are conservatively proven to be strictly farther apart
    /// than `min_gap` (used by `assembly_contact_graph` to cull `DISJOINT` pairs before exact gap).
    pub(super) fn separated_beyond(&self, other: &Self, min_gap: f64) -> bool {
        for &axis in self.axes.iter().chain(other.axes.iter()) {
            let (lo_a, hi_a) = self.project(axis);
            let (lo_b, hi_b) = other.project(axis);
            if hi_a + min_gap < lo_b || hi_b + min_gap < lo_a {
                return true;
            }
        }
        let margin = 2.0 * SAT_CURVED_SAG_MARGIN + min_gap;
        let any_close_pair = self
            .tri_bvh
            .overlap_pairs_within(&other.tri_bvh, min_gap)
            .into_iter()
            .any(|(ia, ib)| {
                let ta = &self.triangles[ia];
                let tb = &other.triangles[ib];
                crate::spatial::tris_within_distance([ta.a, ta.b, ta.c], [tb.a, tb.b, tb.c], margin)
            });
        if !any_close_pair && !self.any_component_inside(other) && !other.any_component_inside(self)
        {
            return true;
        }
        false
    }
}

/// Conservative plane-separation test between two triangles: returns `true` when all vertices of
/// one triangle lie strictly farther than `margin` on one side of the other triangle's plane.
fn tris_separated_by_plane(a: &Triangle, b: &Triangle, margin: f64) -> bool {
    for (plane_tri, query_tri) in [(a, b), (b, a)] {
        let e1 = plane_tri.b - plane_tri.a;
        let e2 = plane_tri.c - plane_tri.a;
        let Some(normal) = e1.cross(e2).normalized() else {
            continue;
        };
        let d0 = (query_tri.a - plane_tri.a).dot(normal);
        let d1 = (query_tri.b - plane_tri.a).dot(normal);
        let d2 = (query_tri.c - plane_tri.a).dot(normal);
        if (d0 > margin && d1 > margin && d2 > margin)
            || (d0 < -margin && d1 < -margin && d2 < -margin)
        {
            return true;
        }
    }
    false
}

fn body_bounds_and_bvh(body: &Body, tolerance: Tolerance) -> Option<(Aabb3, Bvh)> {
    let mut items = Vec::new();
    let mut overall: Option<Aabb3> = None;
    let mut index = 0usize;
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(surface) = body.surface(face.surface) {
                let bounds = face_box(body, face, surface, tolerance);
                overall = Some(match overall {
                    Some(acc) => acc.union(bounds),
                    None => bounds,
                });
                items.push((index, bounds.expanded(tolerance.linear())));
            }
            index += 1;
        }
    }
    let overall = overall?;
    Some((overall, Bvh::build(&items)))
}

pub(super) fn aabb_contains(outer: &Aabb3, inner: &Aabb3, margin: f64) -> bool {
    let outer = outer.expanded(margin);
    outer.min.x <= inner.min.x
        && inner.max.x <= outer.max.x
        && outer.min.y <= inner.min.y
        && inner.max.y <= outer.max.y
        && outer.min.z <= inner.min.z
        && inner.max.z <= outer.max.z
}
