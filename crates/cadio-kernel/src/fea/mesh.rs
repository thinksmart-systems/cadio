//! Deterministic pure-Rust conforming tetrahedral volume mesher for single closed solids.
//!
//! Uses axis-aligned planar face snapping + 5-tetrahedron alternating-parity decomposition +
//! boundary-snapped conforming Marching Tetrahedra (with global vertex-ID diagonal tie-breaking
//! so shared quad faces always split identically across adjacent tets).

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{Body, BodyKind, FaceId, Point3, SurfaceDef, Vector3};

use super::types::{FeaError, FeaMeshConfig};
use crate::spatial::Aabb3;
use crate::tessellate::{Triangle, is_closed, mesh_volume, tessellate_faces};

const INV_PI: f64 = std::f64::consts::FRAC_1_PI;
const INV_E: f64 = 1.0 / std::f64::consts::E;
const PROBE_DIRS: [[f64; 3]; 3] = [
    [1.0, INV_PI, INV_E],
    [INV_PI, 1.0, INV_E],
    [INV_E, INV_PI, 1.0],
];

/// Exterior boundary triangle of the tetrahedral volume mesh, wound outward.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BoundaryTriangle {
    pub nodes: [usize; 3],
    pub normal: Vector3,
    pub area: f64,
    pub face_id: Option<FaceId>,
}

/// Deterministic conforming tetrahedral volume mesh of a single solid body.
#[derive(Clone, Debug)]
pub(crate) struct TetMesh {
    pub nodes: Vec<Point3>,
    /// Positively oriented tetrahedra (`det(p1-p0, p2-p0, p3-p0) > 0`).
    pub tets: Vec<[usize; 4]>,
    pub boundary_triangles: Vec<BoundaryTriangle>,
    pub volume: f64,
    pub body_diag: f64,
}

#[derive(Clone, Copy, Debug)]
struct SurfaceTri {
    a: Point3,
    b: Point3,
    c: Point3,
    normal: Vector3,
    face_id: FaceId,
    aabb: Aabb3,
}

enum BvhNode {
    Leaf {
        aabb: Aabb3,
        indices: Vec<usize>,
    },
    Internal {
        aabb: Aabb3,
        left: Box<BvhNode>,
        right: Box<BvhNode>,
    },
}

struct SurfaceQuery {
    tris: Vec<SurfaceTri>,
    root: BvhNode,
    bounds: Aabb3,
}

impl SurfaceQuery {
    fn build(body: &Body) -> Result<Self, FeaError> {
        let face_meshes =
            tessellate_faces(body, body.tolerance).map_err(|err| FeaError::DegenerateMesh {
                reason: format!("surface tessellation failed: {err}"),
            })?;
        let mut raw_triangles = Vec::new();
        let mut tris = Vec::new();
        for (entity_id, face_tris) in face_meshes {
            let face_id = FaceId::from_entity(entity_id);
            for tri in face_tris {
                if !triangle_finite(tri) {
                    return Err(FeaError::DegenerateMesh {
                        reason: "surface tessellation produced non-finite vertex coordinates"
                            .to_owned(),
                    });
                }
                raw_triangles.push(tri);
                let ab = tri.b - tri.a;
                let ac = tri.c - tri.a;
                let cross = ab.cross(ac);
                let Some(normal) = cross.normalized() else {
                    continue;
                };
                let Some(aabb) = Aabb3::from_points([tri.a, tri.b, tri.c]) else {
                    continue;
                };
                tris.push(SurfaceTri {
                    a: tri.a,
                    b: tri.b,
                    c: tri.c,
                    normal,
                    face_id,
                    aabb,
                });
            }
        }
        if tris.len() < 4 {
            return Err(FeaError::DegenerateMesh {
                reason: format!(
                    "surface triangulation has only {} non-degenerate triangles",
                    tris.len()
                ),
            });
        }
        if !is_closed(&raw_triangles) {
            return Err(FeaError::OpenOrNonManifold {
                reason: "surface triangulation is not watertight".to_owned(),
            });
        }
        let vol = mesh_volume(&raw_triangles);
        if !vol.is_finite() || vol <= 1e-12 {
            return Err(FeaError::DegenerateMesh {
                reason: format!("body encloses non-positive volume ({vol:.6e} mm^3)"),
            });
        }
        let mut bounds = tris[0].aabb;
        for tri in &tris[1..] {
            bounds = bounds.union(tri.aabb);
        }
        let indices: Vec<usize> = (0..tris.len()).collect();
        let root = build_bvh(&tris, indices);
        Ok(Self { tris, root, bounds })
    }

    /// Nearest point on the closed surface to `p`, returning `(dist, closest_point, face_id)`.
    fn nearest(&self, p: Point3) -> (f64, Point3, FaceId) {
        let mut best_d2 = f64::INFINITY;
        let mut best_pt = self.tris[0].a;
        let mut best_face = self.tris[0].face_id;
        nearest_bvh(
            &self.root,
            &self.tris,
            p,
            &mut best_d2,
            &mut best_pt,
            &mut best_face,
        );
        (best_d2.sqrt(), best_pt, best_face)
    }

    /// Match an exterior boundary triangle centroid + outward normal to its owning B-Rep `FaceId`.
    fn match_face(&self, centroid: Point3, outward: Vector3, search_tol: f64) -> Option<FaceId> {
        let mut best_aligned: Option<(f64, FaceId)> = None;
        let mut best_any: Option<(f64, FaceId)> = None;
        let probe = Aabb3::new(centroid, centroid).expanded(search_tol);
        let mut candidates = Vec::new();
        query_bvh_aabb(&self.root, &probe, &mut candidates);
        if candidates.is_empty() {
            let (_, _, face_id) = self.nearest(centroid);
            return Some(face_id);
        }
        for idx in candidates {
            let tri = &self.tris[idx];
            let cp = closest_point_on_triangle(centroid, tri.a, tri.b, tri.c);
            let d2 = (cp - centroid).dot(cp - centroid);
            if best_any.is_none_or(|(b, _)| d2 < b) {
                best_any = Some((d2, tri.face_id));
            }
            if tri.normal.dot(outward) > 0.25 && best_aligned.is_none_or(|(b, _)| d2 < b) {
                best_aligned = Some((d2, tri.face_id));
            }
        }
        best_aligned.or(best_any).map(|(_, id)| id)
    }

    /// Exact deterministic inside-outside test for a point away from the surface.
    fn is_inside(&self, p: Point3) -> bool {
        if !self.bounds.contains_point(p) {
            return false;
        }
        if self.tris.len() <= 512 {
            return self.winding_number(p) > 0.5;
        }
        let mut inside_votes = 0usize;
        let mut total_votes = 0usize;
        for dir_raw in PROBE_DIRS {
            let Some(dir) = Vector3::new(dir_raw[0], dir_raw[1], dir_raw[2]).normalized() else {
                continue;
            };
            if let Some(crossings) = self.ray_crossings(p, dir) {
                total_votes += 1;
                if crossings % 2 == 1 {
                    inside_votes += 1;
                }
            }
        }
        if total_votes == 0 {
            return self.winding_number(p) > 0.5;
        }
        inside_votes * 2 > total_votes
    }

    /// Generalized 3D solid-angle winding number (van Oosterom & Strackee 1983).
    fn winding_number(&self, p: Point3) -> f64 {
        let mut total_omega = 0.0;
        for tri in &self.tris {
            let u = tri.a - p;
            let v = tri.b - p;
            let w = tri.c - p;
            let lu = u.length();
            let lv = v.length();
            let lw = w.length();
            if lu <= 1e-15 || lv <= 1e-15 || lw <= 1e-15 {
                return 0.5;
            }
            let num = u.dot(v.cross(w));
            let den = lu * lv * lw + u.dot(v) * lw + v.dot(w) * lu + w.dot(u) * lv;
            total_omega += 2.0 * num.atan2(den);
        }
        total_omega / (4.0 * std::f64::consts::PI)
    }

    /// Signed distance (`< 0` inside, `> 0` outside).
    fn signed_distance(&self, p: Point3) -> f64 {
        let (dist, _, _) = self.nearest(p);
        if self.is_inside(p) { -dist } else { dist }
    }

    fn ray_crossings(&self, origin: Point3, dir: Vector3) -> Option<usize> {
        let mut candidates = Vec::new();
        query_bvh_ray(&self.root, origin, dir, &mut candidates);
        let mut hits = Vec::new();
        for idx in candidates {
            let tri = &self.tris[idx];
            match ray_triangle_hit(origin, dir, tri) {
                RayTriOutcome::Miss => {}
                RayTriOutcome::Grazing => return None,
                RayTriOutcome::Hit(t) => hits.push(t),
            }
        }
        hits.sort_by(f64::total_cmp);
        let mut unique = 0usize;
        let mut last_t = f64::NEG_INFINITY;
        for t in hits {
            if (t - last_t).abs() > 1e-9 * (1.0 + t.abs()) {
                unique += 1;
                last_t = t;
            }
        }
        Some(unique)
    }
}

enum RayTriOutcome {
    Miss,
    Grazing,
    Hit(f64),
}

fn ray_triangle_hit(origin: Point3, dir: Vector3, tri: &SurfaceTri) -> RayTriOutcome {
    let e1 = tri.b - tri.a;
    let e2 = tri.c - tri.a;
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-12 {
        return RayTriOutcome::Miss;
    }
    let inv_det = 1.0 / det;
    let tvec = origin - tri.a;
    let u = tvec.dot(pvec) * inv_det;
    let eps = 1e-7;
    if u < -eps || u > 1.0 + eps {
        return RayTriOutcome::Miss;
    }
    let qvec = tvec.cross(e1);
    let v = dir.dot(qvec) * inv_det;
    if v < -eps || u + v > 1.0 + eps {
        return RayTriOutcome::Miss;
    }
    let t = e2.dot(qvec) * inv_det;
    if t <= 1e-12 {
        return RayTriOutcome::Miss;
    }
    if u < eps || v < eps || (u + v) > 1.0 - eps {
        return RayTriOutcome::Grazing;
    }
    RayTriOutcome::Hit(t)
}

fn build_bvh(tris: &[SurfaceTri], mut indices: Vec<usize>) -> BvhNode {
    let mut aabb = tris[indices[0]].aabb;
    for &idx in &indices[1..] {
        aabb = aabb.union(tris[idx].aabb);
    }
    if indices.len() <= 8 {
        return BvhNode::Leaf { aabb, indices };
    }
    let axis = aabb.longest_axis();
    indices.sort_by(|&a, &b| {
        let ca = tri_centroid_axis(&tris[a], axis);
        let cb = tri_centroid_axis(&tris[b], axis);
        ca.total_cmp(&cb).then_with(|| a.cmp(&b))
    });
    let mid = indices.len() / 2;
    let right_indices = indices.split_off(mid);
    let left = Box::new(build_bvh(tris, indices));
    let right = Box::new(build_bvh(tris, right_indices));
    BvhNode::Internal { aabb, left, right }
}

fn tri_centroid_axis(tri: &SurfaceTri, axis: usize) -> f64 {
    match axis {
        0 => (tri.a.x + tri.b.x + tri.c.x) / 3.0,
        1 => (tri.a.y + tri.b.y + tri.c.y) / 3.0,
        _ => (tri.a.z + tri.b.z + tri.c.z) / 3.0,
    }
}

fn aabb_dist_sq(aabb: &Aabb3, p: Point3) -> f64 {
    let dx = if p.x < aabb.min.x {
        aabb.min.x - p.x
    } else if p.x > aabb.max.x {
        p.x - aabb.max.x
    } else {
        0.0
    };
    let dy = if p.y < aabb.min.y {
        aabb.min.y - p.y
    } else if p.y > aabb.max.y {
        p.y - aabb.max.y
    } else {
        0.0
    };
    let dz = if p.z < aabb.min.z {
        aabb.min.z - p.z
    } else if p.z > aabb.max.z {
        p.z - aabb.max.z
    } else {
        0.0
    };
    dx * dx + dy * dy + dz * dz
}

fn nearest_bvh(
    node: &BvhNode,
    tris: &[SurfaceTri],
    p: Point3,
    best_d2: &mut f64,
    best_pt: &mut Point3,
    best_face: &mut FaceId,
) {
    match node {
        BvhNode::Leaf { aabb, indices } => {
            if aabb_dist_sq(aabb, p) > *best_d2 {
                return;
            }
            for &idx in indices {
                let tri = &tris[idx];
                let cp = closest_point_on_triangle(p, tri.a, tri.b, tri.c);
                let d2 = (cp - p).dot(cp - p);
                if d2 < *best_d2 {
                    *best_d2 = d2;
                    *best_pt = cp;
                    *best_face = tri.face_id;
                }
            }
        }
        BvhNode::Internal { aabb, left, right } => {
            if aabb_dist_sq(aabb, p) > *best_d2 {
                return;
            }
            let dl = aabb_dist_sq(node_aabb(left), p);
            let dr = aabb_dist_sq(node_aabb(right), p);
            if dl <= dr {
                nearest_bvh(left, tris, p, best_d2, best_pt, best_face);
                if dr <= *best_d2 {
                    nearest_bvh(right, tris, p, best_d2, best_pt, best_face);
                }
            } else {
                nearest_bvh(right, tris, p, best_d2, best_pt, best_face);
                if dl <= *best_d2 {
                    nearest_bvh(left, tris, p, best_d2, best_pt, best_face);
                }
            }
        }
    }
}

fn node_aabb(node: &BvhNode) -> &Aabb3 {
    match node {
        BvhNode::Leaf { aabb, .. } | BvhNode::Internal { aabb, .. } => aabb,
    }
}

fn query_bvh_aabb(node: &BvhNode, probe: &Aabb3, out: &mut Vec<usize>) {
    match node {
        BvhNode::Leaf { aabb, indices } => {
            if aabb.intersects(probe) {
                out.extend_from_slice(indices);
            }
        }
        BvhNode::Internal { aabb, left, right } => {
            if aabb.intersects(probe) {
                query_bvh_aabb(left, probe, out);
                query_bvh_aabb(right, probe, out);
            }
        }
    }
}

fn query_bvh_ray(node: &BvhNode, origin: Point3, dir: Vector3, out: &mut Vec<usize>) {
    match node {
        BvhNode::Leaf { aabb, indices } => {
            if aabb.intersects_ray(origin, dir, f64::INFINITY) {
                out.extend_from_slice(indices);
            }
        }
        BvhNode::Internal { aabb, left, right } => {
            if aabb.intersects_ray(origin, dir, f64::INFINITY) {
                query_bvh_ray(left, origin, dir, out);
                query_bvh_ray(right, origin, dir, out);
            }
        }
    }
}

/// Exact closest point on triangle `(a, b, c)` to point `p` (Ericson Voronoi regions).
fn closest_point_on_triangle(p: Point3, a: Point3, b: Point3, c: Point3) -> Point3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

fn triangle_finite(t: Triangle) -> bool {
    [t.a, t.b, t.c]
        .iter()
        .all(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite())
}

/// Validate single-part solid contract before volume meshing.
pub(crate) fn validate_body_contract(body: &Body) -> Result<(), FeaError> {
    if body.kind != BodyKind::Solid {
        return Err(FeaError::NotASolid { kind: body.kind });
    }
    if body.shells.is_empty() {
        return Err(FeaError::OpenOrNonManifold {
            reason: "body contains no shells".to_owned(),
        });
    }
    if body.shells.len() > 1 {
        return Err(FeaError::MultiShellOrAssembly {
            shell_count: body.shells.len(),
        });
    }
    if let Err(err) = crate::validate::validate(body) {
        return Err(FeaError::OpenOrNonManifold {
            reason: format!("body failed structural validation ({})", err.check()),
        });
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VertClass {
    Inside,
    OnBoundary,
    Outside,
}

/// Generate a deterministic, conforming tetrahedral volume mesh of `body`.
pub(crate) fn build_tet_mesh(body: &Body, config: &FeaMeshConfig) -> Result<TetMesh, FeaError> {
    validate_body_contract(body)?;

    if let Some(size) = config.element_size_mm
        && (!size.is_finite() || size <= 0.0)
    {
        return Err(FeaError::DegenerateMesh {
            reason: format!("element_size_mm must be finite and > 0 (got {size})"),
        });
    }
    if config.target_elements_per_axis == 0 || config.max_nodes < 8 {
        return Err(FeaError::DegenerateMesh {
            reason: "mesh configuration must allow at least 1 element per axis and >= 8 nodes"
                .to_owned(),
        });
    }

    let surface = SurfaceQuery::build(body)?;
    let dims = Vector3::new(
        surface.bounds.max.x - surface.bounds.min.x,
        surface.bounds.max.y - surface.bounds.min.y,
        surface.bounds.max.z - surface.bounds.min.z,
    );
    let body_diag = surface.bounds.diagonal();
    let min_dim = dims.x.min(dims.y).min(dims.z);
    if !body_diag.is_finite() || body_diag <= 1e-9 || min_dim <= 1e-9 {
        return Err(FeaError::DegenerateMesh {
            reason: "body bounding box has zero or non-finite extent".to_owned(),
        });
    }

    let (xs, ys, zs) = build_grid_axes(body, surface.bounds, config);
    let nx_pts = xs.len();
    let ny_pts = ys.len();
    let nz_pts = zs.len();
    let n_grid = nx_pts * ny_pts * nz_pts;

    let mut raw_points = Vec::with_capacity(n_grid);
    let mut vert_class = Vec::with_capacity(n_grid);
    let mut vert_sd = Vec::with_capacity(n_grid);

    let boundary_eps = body_diag * 1e-6;
    for (k, &z) in zs.iter().enumerate() {
        let dz_local = local_spacing(&zs, k);
        for (j, &y) in ys.iter().enumerate() {
            let dy_local = local_spacing(&ys, j);
            for (i, &x) in xs.iter().enumerate() {
                let dx_local = local_spacing(&xs, i);
                let snap_r = (0.22 * dx_local.min(dy_local).min(dz_local)).max(boundary_eps);
                let p = Point3::new(x, y, z);
                let (dist, closest, _) = surface.nearest(p);
                if dist <= snap_r {
                    raw_points.push(closest);
                    vert_class.push(VertClass::OnBoundary);
                    vert_sd.push(0.0);
                } else if surface.is_inside(p) {
                    raw_points.push(p);
                    vert_class.push(VertClass::Inside);
                    vert_sd.push(-dist);
                } else {
                    raw_points.push(p);
                    vert_class.push(VertClass::Outside);
                    vert_sd.push(dist);
                }
            }
        }
    }

    let vid = |i: usize, j: usize, k: usize| (k * ny_pts + j) * nx_pts + i;
    let mut edge_cuts: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut raw_tets: Vec<[usize; 4]> = Vec::new();
    let min_tet_vol = (body_diag * 1e-6).powi(3);

    for k in 0..(nz_pts - 1) {
        for j in 0..(ny_pts - 1) {
            for i in 0..(nx_pts - 1) {
                let v0 = vid(i, j, k);
                let v1 = vid(i + 1, j, k);
                let v2 = vid(i + 1, j + 1, k);
                let v3 = vid(i, j + 1, k);
                let v4 = vid(i, j, k + 1);
                let v5 = vid(i + 1, j, k + 1);
                let v6 = vid(i + 1, j + 1, k + 1);
                let v7 = vid(i, j + 1, k + 1);

                let cell_tets = if (i + j + k) % 2 == 0 {
                    [
                        [v0, v1, v2, v5],
                        [v0, v2, v3, v7],
                        [v0, v5, v4, v7],
                        [v2, v5, v6, v7],
                        [v0, v2, v5, v7],
                    ]
                } else {
                    [
                        [v1, v0, v3, v4],
                        [v1, v2, v3, v6],
                        [v1, v4, v5, v6],
                        [v3, v4, v6, v7],
                        [v1, v3, v4, v6],
                    ]
                };

                for tet in cell_tets {
                    emit_clipped_tet(
                        tet,
                        &surface,
                        &vert_class,
                        &vert_sd,
                        &mut raw_points,
                        &mut edge_cuts,
                        &mut raw_tets,
                        min_tet_vol,
                    );
                }
            }
        }
    }

    if raw_tets.is_empty() {
        return Err(FeaError::DegenerateMesh {
            reason: "volume mesher produced zero interior tetrahedra".to_owned(),
        });
    }

    // Compact referenced nodes deterministically in ascending raw-index order.
    let mut used = BTreeSet::new();
    for tet in &raw_tets {
        for &n in tet {
            used.insert(n);
        }
    }
    let mut remap = BTreeMap::new();
    let mut nodes = Vec::with_capacity(used.len());
    for old_idx in used {
        let new_idx = nodes.len();
        remap.insert(old_idx, new_idx);
        nodes.push(raw_points[old_idx]);
    }

    let mut tets = Vec::with_capacity(raw_tets.len());
    let mut total_vol = 0.0;
    for raw in raw_tets {
        let mut t = [
            remap[&raw[0]],
            remap[&raw[1]],
            remap[&raw[2]],
            remap[&raw[3]],
        ];
        let v = signed_tet_volume(nodes[t[0]], nodes[t[1]], nodes[t[2]], nodes[t[3]]);
        if v < -min_tet_vol {
            t.swap(2, 3);
            total_vol += -v;
            tets.push(t);
        } else if v > min_tet_vol {
            total_vol += v;
            tets.push(t);
        }
    }

    if tets.is_empty() || !total_vol.is_finite() || total_vol <= 1e-12 {
        return Err(FeaError::DegenerateMesh {
            reason: "compacted tetrahedral mesh has zero positive volume".to_owned(),
        });
    }

    // Extract exterior boundary faces (triangular faces incident to exactly 1 tetrahedron).
    let mut face_counts: BTreeMap<[usize; 3], (usize, [usize; 3])> = BTreeMap::new();
    for &[a, b, c, d] in &tets {
        let outward_faces = [[a, c, b], [a, b, d], [b, c, d], [a, d, c]];
        for tri in outward_faces {
            let mut key = tri;
            key.sort_unstable();
            face_counts
                .entry(key)
                .and_modify(|(count, _)| *count += 1)
                .or_insert((1, tri));
        }
    }

    let search_tol = (body_diag * 0.05).max(1e-3);
    let mut boundary_triangles = Vec::new();
    for (_, (count, tri)) in face_counts {
        if count != 1 {
            continue;
        }
        let pa = nodes[tri[0]];
        let pb = nodes[tri[1]];
        let pc = nodes[tri[2]];
        let cross = (pb - pa).cross(pc - pa);
        let twice_area = cross.length();
        if twice_area <= 1e-15 {
            continue;
        }
        let normal = cross * (1.0 / twice_area);
        let centroid = Point3::new(
            (pa.x + pb.x + pc.x) / 3.0,
            (pa.y + pb.y + pc.y) / 3.0,
            (pa.z + pb.z + pc.z) / 3.0,
        );
        let face_id = surface.match_face(centroid, normal, search_tol);
        boundary_triangles.push(BoundaryTriangle {
            nodes: tri,
            normal,
            area: 0.5 * twice_area,
            face_id,
        });
    }

    if boundary_triangles.is_empty() {
        return Err(FeaError::DegenerateMesh {
            reason: "tetrahedral mesh has no exterior boundary faces".to_owned(),
        });
    }

    Ok(TetMesh {
        nodes,
        tets,
        boundary_triangles,
        volume: total_vol,
        body_diag,
    })
}

fn local_spacing(axis: &[f64], idx: usize) -> f64 {
    let prev = if idx > 0 {
        (axis[idx] - axis[idx - 1]).abs()
    } else {
        f64::INFINITY
    };
    let next = if idx + 1 < axis.len() {
        (axis[idx + 1] - axis[idx]).abs()
    } else {
        f64::INFINITY
    };
    prev.min(next)
}

fn build_grid_axes(
    body: &Body,
    bounds: Aabb3,
    config: &FeaMeshConfig,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let lx = bounds.max.x - bounds.min.x;
    let ly = bounds.max.y - bounds.min.y;
    let lz = bounds.max.z - bounds.min.z;
    let min_dim = lx.min(ly).min(lz);

    let mut h_e = config
        .element_size_mm
        .unwrap_or_else(|| min_dim / (config.target_elements_per_axis as f64));

    let raw_planes = collect_axis_planes(body, bounds);

    loop {
        let xs = subdivide_axis(bounds.min.x, bounds.max.x, &raw_planes[0], h_e);
        let ys = subdivide_axis(bounds.min.y, bounds.max.y, &raw_planes[1], h_e);
        let zs = subdivide_axis(bounds.min.z, bounds.max.z, &raw_planes[2], h_e);
        let total = xs.len().saturating_mul(ys.len()).saturating_mul(zs.len());
        if total <= config.max_nodes || (xs.len() <= 2 && ys.len() <= 2 && zs.len() <= 2) {
            return (xs, ys, zs);
        }
        let scale = ((total as f64) / (config.max_nodes as f64))
            .cbrt()
            .max(1.08);
        h_e *= scale;
    }
}

fn collect_axis_planes(body: &Body, bounds: Aabb3) -> [Vec<f64>; 3] {
    let mut axes = [Vec::new(), Vec::new(), Vec::new()];
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) {
                if normal.x.abs() > 1.0 - 1e-6 && origin.x > bounds.min.x && origin.x < bounds.max.x
                {
                    axes[0].push(origin.x);
                } else if normal.y.abs() > 1.0 - 1e-6
                    && origin.y > bounds.min.y
                    && origin.y < bounds.max.y
                {
                    axes[1].push(origin.y);
                } else if normal.z.abs() > 1.0 - 1e-6
                    && origin.z > bounds.min.z
                    && origin.z < bounds.max.z
                {
                    axes[2].push(origin.z);
                }
            }
        }
    }
    for coords in &mut axes {
        coords.sort_by(f64::total_cmp);
    }
    axes
}

fn subdivide_axis(lo: f64, hi: f64, interior_planes: &[f64], h_e: f64) -> Vec<f64> {
    let span = hi - lo;
    let min_gap = (0.25 * h_e).min(span * 0.25).max(1e-6);
    let mut anchors = vec![lo];
    for &c in interior_planes {
        let prev = *anchors.last().unwrap_or(&lo);
        if c - prev >= min_gap && hi - c >= min_gap {
            anchors.push(c);
        }
    }
    anchors.push(hi);

    let mut out = Vec::new();
    for pair in anchors.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let steps = (((b - a) / h_e).round() as usize).max(1);
        if out.is_empty() {
            out.push(a);
        }
        for s in 1..=steps {
            let t = (s as f64) / (steps as f64);
            let val = if s == steps { b } else { a + (b - a) * t };
            out.push(val);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn emit_clipped_tet(
    tet: [usize; 4],
    surface: &SurfaceQuery,
    vert_class: &[VertClass],
    vert_sd: &[f64],
    points: &mut Vec<Point3>,
    edge_cuts: &mut BTreeMap<(usize, usize), usize>,
    out: &mut Vec<[usize; 4]>,
    min_vol: f64,
) {
    let mut ins = Vec::with_capacity(4);
    let mut ons = Vec::with_capacity(4);
    let mut outs = Vec::with_capacity(4);
    for v in tet {
        match vert_class[v] {
            VertClass::Inside => ins.push(v),
            VertClass::OnBoundary => ons.push(v),
            VertClass::Outside => outs.push(v),
        }
    }

    if outs.is_empty() {
        // All vertices are inside or on-boundary; check centroid when all 4 lie on the boundary.
        if !ins.is_empty() || surface.is_inside(tet_centroid(points, tet)) {
            push_if_valid(tet, points, out, min_vol);
        }
        return;
    }
    if ins.is_empty() {
        // No strictly-inside vertices and at least one outside vertex -> outside solid.
        return;
    }

    // Sort strictly-inside vertices by ascending global vertex ID so every shared quad face
    // `(u, v, m(v,o), m(u,o))` deterministically splits along diagonal `(min(u,v), m(max(u,v),o))`.
    ins.sort_unstable();
    ons.sort_unstable();
    outs.sort_unstable();

    let mut cut = |u: usize, v: usize| -> usize {
        let key = if u < v { (u, v) } else { (v, u) };
        if let Some(&idx) = edge_cuts.get(&key) {
            return idx;
        }
        let pu = points[u];
        let pv = points[v];
        let sdu = vert_sd[u];
        let sdv = vert_sd[v];
        let cut_pt = bisect_surface_cut(surface, pu, pv, sdu, sdv);
        let idx = points.len();
        points.push(cut_pt);
        edge_cuts.insert(key, idx);
        idx
    };

    match (ins.len(), ons.len(), outs.len()) {
        (1, 0, 3) => {
            let i0 = ins[0];
            let m0 = cut(i0, outs[0]);
            let m1 = cut(i0, outs[1]);
            let m2 = cut(i0, outs[2]);
            push_if_valid([i0, m0, m1, m2], points, out, min_vol);
        }
        (1, 1, 2) => {
            let i0 = ins[0];
            let b0 = ons[0];
            let m0 = cut(i0, outs[0]);
            let m1 = cut(i0, outs[1]);
            push_if_valid([i0, b0, m0, m1], points, out, min_vol);
        }
        (1, 2, 1) => {
            let i0 = ins[0];
            let b0 = ons[0];
            let b1 = ons[1];
            let m0 = cut(i0, outs[0]);
            push_if_valid([i0, b0, b1, m0], points, out, min_vol);
        }
        (2, 0, 2) => {
            let (i0, i1) = (ins[0], ins[1]);
            let (o0, o1) = (outs[0], outs[1]);
            let c00 = cut(i0, o0);
            let c01 = cut(i0, o1);
            let c10 = cut(i1, o0);
            let c11 = cut(i1, o1);
            // Prism with bottom (i0, c00, c01), top (i1, c10, c11); diagonals (i0, c10) & (i0, c11).
            push_if_valid([i0, i1, c10, c11], points, out, min_vol);
            push_if_valid([i0, c00, c10, c11], points, out, min_vol);
            push_if_valid([i0, c00, c11, c01], points, out, min_vol);
        }
        (2, 1, 1) => {
            let (i0, i1) = (ins[0], ins[1]);
            let b0 = ons[0];
            let o0 = outs[0];
            let c0 = cut(i0, o0);
            let c1 = cut(i1, o0);
            // Pyramid with apex b0 and base quad (i0, i1, c1, c0); diagonal (i0, c1).
            push_if_valid([b0, i0, i1, c1], points, out, min_vol);
            push_if_valid([b0, i0, c1, c0], points, out, min_vol);
        }
        (3, 0, 1) => {
            let (i0, i1, i2) = (ins[0], ins[1], ins[2]);
            let o0 = outs[0];
            let c0 = cut(i0, o0);
            let c1 = cut(i1, o0);
            let c2 = cut(i2, o0);
            // Prism with bottom (i0, i1, i2) and top (c0, c1, c2);
            // diagonals (i0, c1), (i0, c2), (i1, c2).
            push_if_valid([i0, i1, i2, c2], points, out, min_vol);
            push_if_valid([i0, i1, c1, c2], points, out, min_vol);
            push_if_valid([i0, c0, c1, c2], points, out, min_vol);
        }
        _ => {}
    }
}

fn bisect_surface_cut(
    surface: &SurfaceQuery,
    p_in: Point3,
    p_out: Point3,
    sd_in: f64,
    sd_out: f64,
) -> Point3 {
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let denom = sd_out - sd_in;
    if denom.abs() > 1e-12 {
        let t0 = (-sd_in / denom).clamp(0.05, 0.95);
        let p0 = lerp_point(p_in, p_out, t0);
        if surface.signed_distance(p0) <= 0.0 {
            lo = t0;
        } else {
            hi = t0;
        }
    }
    for _ in 0..14 {
        let mid = 0.5 * (lo + hi);
        let pm = lerp_point(p_in, p_out, mid);
        if surface.signed_distance(pm) <= 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let mid = lerp_point(p_in, p_out, 0.5 * (lo + hi));
    let (_, closest, _) = surface.nearest(mid);
    closest
}

fn lerp_point(a: Point3, b: Point3, t: f64) -> Point3 {
    Point3::new(
        a.x + (b.x - a.x) * t,
        a.y + (b.y - a.y) * t,
        a.z + (b.z - a.z) * t,
    )
}

fn tet_centroid(points: &[Point3], tet: [usize; 4]) -> Point3 {
    let [a, b, c, d] = tet.map(|idx| points[idx]);
    Point3::new(
        0.25 * (a.x + b.x + c.x + d.x),
        0.25 * (a.y + b.y + c.y + d.y),
        0.25 * (a.z + b.z + c.z + d.z),
    )
}

fn push_if_valid(tet: [usize; 4], points: &[Point3], out: &mut Vec<[usize; 4]>, min_vol: f64) {
    let mut t = tet;
    let v = signed_tet_volume(points[t[0]], points[t[1]], points[t[2]], points[t[3]]);
    if !v.is_finite() || v.abs() <= min_vol {
        return;
    }
    if v < 0.0 {
        t.swap(2, 3);
    }
    out.push(t);
}

pub(crate) fn signed_tet_volume(a: Point3, b: Point3, c: Point3, d: Point3) -> f64 {
    (b - a).dot((c - a).cross(d - a)) / 6.0
}
