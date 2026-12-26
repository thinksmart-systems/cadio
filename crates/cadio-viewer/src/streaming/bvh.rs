//! Deterministic hierarchical spatial BVH with 6-plane camera frustum and screen-size LOD culling.
//!
//! Pure `std`, zero `unsafe`, zero third-party dependencies. Frustum-AABB tests use the conservative
//! p-vertex half-space test over all 6 clip planes extracted from [`CameraState::view_projection`],
//! guaranteeing zero false-negative culling for both perspective and orthographic cameras.

use std::cmp::Ordering;

use crate::EntityId;
use crate::camera::{CameraState, Viewport};
use crate::instancing::{
    COARSE_MAX_DIAMETER_PX, DefinitionId, LodTier, MEDIUM_MAX_DIAMETER_PX, projected_pixel_diameter,
};
use crate::maths::{Bounds, Vec3};

const LEAF_CAPACITY: usize = 8;
/// Small conservative slack on plane-AABB tests so boundary-grazing boxes are never dropped.
const FRUSTUM_PLANE_EPS: f32 = 1.0e-5;

/// One normalized inward-facing clip plane `normal · p + d >= 0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrustumPlane {
    pub normal: Vec3,
    pub d: f32,
}

impl FrustumPlane {
    /// Construct and normalize a plane from unnormalized coefficients `[a, b, c, d]`.
    pub fn from_coeffs(c: [f32; 4]) -> Option<Self> {
        let len = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
        if !len.is_finite() || len <= 1.0e-12 || !c[3].is_finite() {
            return None;
        }
        let inv = 1.0 / len;
        Some(Self {
            normal: Vec3::new(c[0] * inv, c[1] * inv, c[2] * inv),
            d: c[3] * inv,
        })
    }

    /// Signed distance from `point` into the positive (inside) half-space.
    #[inline]
    pub fn signed_distance(self, point: Vec3) -> f32 {
        self.normal.dot(point) + self.d
    }

    /// Returns `true` if any point of `bounds` lies in the positive half-space (`>= -eps`).
    #[inline]
    pub fn intersects_or_inside(self, bounds: Bounds) -> bool {
        let p_vertex = Vec3::new(
            if self.normal.x >= 0.0 {
                bounds.max.x
            } else {
                bounds.min.x
            },
            if self.normal.y >= 0.0 {
                bounds.max.y
            } else {
                bounds.min.y
            },
            if self.normal.z >= 0.0 {
                bounds.max.z
            } else {
                bounds.min.z
            },
        );
        self.signed_distance(p_vertex) >= -FRUSTUM_PLANE_EPS
    }
}

/// Six inward-facing frustum clip planes (`left, right, bottom, top, near, far`) extracted from
/// [`CameraState::view_projection`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrustumPlanes {
    pub planes: [FrustumPlane; 6],
}

impl FrustumPlanes {
    /// Extract all 6 normalized clip planes matching [`CameraState::view_projection`] (`z in [0, 1]`).
    pub fn from_camera(camera: &CameraState, viewport: Viewport) -> Option<Self> {
        let m = camera.view_projection(viewport)?;
        let r0 = m[0];
        let r1 = m[1];
        let r2 = m[2];
        let r3 = m[3];

        let left = FrustumPlane::from_coeffs([
            r3[0] + r0[0],
            r3[1] + r0[1],
            r3[2] + r0[2],
            r3[3] + r0[3],
        ])?;
        let right = FrustumPlane::from_coeffs([
            r3[0] - r0[0],
            r3[1] - r0[1],
            r3[2] - r0[2],
            r3[3] - r0[3],
        ])?;
        let bottom = FrustumPlane::from_coeffs([
            r3[0] + r1[0],
            r3[1] + r1[1],
            r3[2] + r1[2],
            r3[3] + r1[3],
        ])?;
        let top = FrustumPlane::from_coeffs([
            r3[0] - r1[0],
            r3[1] - r1[1],
            r3[2] - r1[2],
            r3[3] - r1[3],
        ])?;
        let near = FrustumPlane::from_coeffs([r2[0], r2[1], r2[2], r2[3]])?;
        let far = FrustumPlane::from_coeffs([
            r3[0] - r2[0],
            r3[1] - r2[1],
            r3[2] - r2[2],
            r3[3] - r2[3],
        ])?;

        Some(Self {
            planes: [left, right, bottom, top, near, far],
        })
    }

    /// Conservative AABB-frustum intersection test (zero false negatives).
    #[inline]
    pub fn intersects_bounds(&self, bounds: Bounds) -> bool {
        if !bounds.min.is_finite() || !bounds.max.is_finite() {
            return false;
        }
        self.planes
            .iter()
            .all(|plane| plane.intersects_or_inside(bounds))
    }

    /// Exact point-in-frustum test.
    #[inline]
    pub fn contains_point(&self, point: Vec3) -> bool {
        if !point.is_finite() {
            return false;
        }
        self.planes
            .iter()
            .all(|plane| plane.signed_distance(point) >= -FRUSTUM_PLANE_EPS)
    }
}

/// Configurable screen-size LOD selection policy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodPolicy {
    pub coarse_max_diameter_px: f32,
    pub medium_max_diameter_px: f32,
}

impl Default for LodPolicy {
    fn default() -> Self {
        Self {
            coarse_max_diameter_px: COARSE_MAX_DIAMETER_PX,
            medium_max_diameter_px: MEDIUM_MAX_DIAMETER_PX,
        }
    }
}

impl LodPolicy {
    /// Classify a projected pixel diameter into a deterministic [`LodTier`].
    pub fn select_tier(self, diameter_px: f32) -> LodTier {
        if !diameter_px.is_finite() || diameter_px < self.coarse_max_diameter_px {
            LodTier::Coarse
        } else if diameter_px < self.medium_max_diameter_px {
            LodTier::Medium
        } else {
            LodTier::Fine
        }
    }
}

/// One placed occurrence indexed inside [`StreamingBvh`].
#[derive(Clone, Debug, PartialEq)]
pub struct BvhOccurrence {
    pub occurrence_index: usize,
    pub entity_id: EntityId,
    pub definition_id: DefinitionId,
    pub local_bounds: Bounds,
    pub world_bounds: Bounds,
    pub model_mat: [[f32; 4]; 4],
}

/// One occurrence that passed frustum culling, annotated with its screen-size [`LodTier`].
#[derive(Clone, Debug, PartialEq)]
pub struct VisibleOccurrence {
    pub occurrence_index: usize,
    pub entity_id: EntityId,
    pub definition_id: DefinitionId,
    pub lod: LodTier,
    pub projected_diameter_px: f32,
}

/// Deterministic result of querying [`StreamingBvh::visible_occurrences`].
#[derive(Clone, Debug, PartialEq)]
pub struct BvhQueryResult {
    /// Visible occurrences sorted strictly by `occurrence_index` for K0 determinism.
    pub visible: Vec<VisibleOccurrence>,
    pub nodes_visited: usize,
    pub subtrees_culled: usize,
    pub total_occurrences: usize,
}

#[derive(Clone, Debug)]
enum BvhNodeKind {
    Leaf { start: usize, len: usize },
    Internal { left: usize, right: usize },
}

#[derive(Clone, Debug)]
struct BvhNode {
    bounds: Bounds,
    kind: BvhNodeKind,
}

/// Deterministic flat top-down spatial BVH over world-space occurrence AABBs.
#[derive(Clone, Debug, Default)]
pub struct StreamingBvh {
    entries: Vec<BvhOccurrence>,
    indices: Vec<usize>,
    nodes: Vec<BvhNode>,
}

impl StreamingBvh {
    /// Build a deterministic BVH over `entries` using longest-axis median partitioning with
    /// strict `occurrence_index` tie-breaking.
    pub fn build(entries: Vec<BvhOccurrence>) -> Self {
        let n = entries.len();
        if n == 0 {
            return Self::default();
        }
        let mut indices: Vec<usize> = (0..n).collect();
        let mut nodes = Vec::with_capacity(n.saturating_mul(2).max(1));
        build_node(&entries, &mut indices, 0, n, &mut nodes);
        Self {
            entries,
            indices,
            nodes,
        }
    }

    /// Number of indexed occurrences.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of BVH nodes constructed.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Access all indexed occurrences in their original order.
    pub fn occurrences(&self) -> &[BvhOccurrence] {
        &self.entries
    }

    /// Exact union world-space AABB across every occurrence in the BVH.
    pub fn world_bounds(&self) -> Option<Bounds> {
        self.nodes.first().map(|root| root.bounds)
    }

    /// Cull invisible subtrees against `frustum` and assign screen-size [`LodTier`]s to every
    /// visible occurrence using `camera`, `viewport`, and `lod_policy`.
    ///
    /// Guarantees zero false-negative culling against a brute-force frustum-AABB oracle.
    pub fn visible_occurrences(
        &self,
        frustum: &FrustumPlanes,
        camera: &CameraState,
        viewport: Viewport,
        lod_policy: LodPolicy,
    ) -> BvhQueryResult {
        let total_occurrences = self.entries.len();
        if self.nodes.is_empty() {
            return BvhQueryResult {
                visible: Vec::new(),
                nodes_visited: 0,
                subtrees_culled: 0,
                total_occurrences,
            };
        }

        let mut visible = Vec::new();
        let mut stack = Vec::with_capacity(64);
        stack.push(0usize);
        let mut nodes_visited = 0usize;
        let mut subtrees_culled = 0usize;

        while let Some(node_idx) = stack.pop() {
            nodes_visited += 1;
            let node = &self.nodes[node_idx];
            if !frustum.intersects_bounds(node.bounds) {
                subtrees_culled += 1;
                continue;
            }
            match node.kind {
                BvhNodeKind::Leaf { start, len } => {
                    for &entry_idx in &self.indices[start..start + len] {
                        let occ = &self.entries[entry_idx];
                        if !frustum.intersects_bounds(occ.world_bounds) {
                            continue;
                        }
                        let diameter_px = projected_pixel_diameter(
                            occ.local_bounds,
                            occ.model_mat,
                            camera,
                            viewport,
                        );
                        let lod = lod_policy.select_tier(diameter_px);
                        visible.push(VisibleOccurrence {
                            occurrence_index: occ.occurrence_index,
                            entity_id: occ.entity_id.clone(),
                            definition_id: occ.definition_id.clone(),
                            lod,
                            projected_diameter_px: diameter_px,
                        });
                    }
                }
                BvhNodeKind::Internal { left, right } => {
                    stack.push(right);
                    stack.push(left);
                }
            }
        }

        visible.sort_by_key(|v| v.occurrence_index);
        BvhQueryResult {
            visible,
            nodes_visited,
            subtrees_culled,
            total_occurrences,
        }
    }

    /// Convenience helper extracting [`FrustumPlanes`] directly from `(camera, viewport)`.
    pub fn query_camera(
        &self,
        camera: &CameraState,
        viewport: Viewport,
        lod_policy: LodPolicy,
    ) -> BvhQueryResult {
        let Some(frustum) = FrustumPlanes::from_camera(camera, viewport) else {
            return BvhQueryResult {
                visible: Vec::new(),
                nodes_visited: 0,
                subtrees_culled: 0,
                total_occurrences: self.entries.len(),
            };
        };
        self.visible_occurrences(&frustum, camera, viewport, lod_policy)
    }
}

fn compute_bounds(entries: &[BvhOccurrence], indices: &[usize]) -> Bounds {
    let first = entries[indices[0]].world_bounds;
    let mut acc = first;
    for &idx in &indices[1..] {
        acc = acc.union(entries[idx].world_bounds);
    }
    acc
}

fn centroid_axis(bounds: Bounds, axis: usize) -> f32 {
    let c = bounds.center();
    match axis {
        0 => c.x,
        1 => c.y,
        _ => c.z,
    }
}

fn build_node(
    entries: &[BvhOccurrence],
    indices: &mut [usize],
    start: usize,
    len: usize,
    nodes: &mut Vec<BvhNode>,
) -> usize {
    let bounds = compute_bounds(entries, &indices[start..start + len]);
    let node_idx = nodes.len();
    nodes.push(BvhNode {
        bounds,
        kind: BvhNodeKind::Leaf { start, len },
    });

    if len <= LEAF_CAPACITY {
        return node_idx;
    }

    // Choose the axis with widest centroid spread (deterministic X -> Y -> Z tie-breaking).
    let mut c_min = entries[indices[start]].world_bounds.center();
    let mut c_max = c_min;
    for &idx in &indices[start + 1..start + len] {
        let c = entries[idx].world_bounds.center();
        c_min.x = c_min.x.min(c.x);
        c_min.y = c_min.y.min(c.y);
        c_min.z = c_min.z.min(c.z);
        c_max.x = c_max.x.max(c.x);
        c_max.y = c_max.y.max(c.y);
        c_max.z = c_max.z.max(c.z);
    }
    let ext_x = c_max.x - c_min.x;
    let ext_y = c_max.y - c_min.y;
    let ext_z = c_max.z - c_min.z;
    let axis = if ext_x >= ext_y && ext_x >= ext_z {
        0
    } else if ext_y >= ext_z {
        1
    } else {
        2
    };

    let slice = &mut indices[start..start + len];
    slice.sort_by(|&a, &b| {
        let ca = centroid_axis(entries[a].world_bounds, axis);
        let cb = centroid_axis(entries[b].world_bounds, axis);
        match ca.total_cmp(&cb) {
            Ordering::Equal => entries[a]
                .occurrence_index
                .cmp(&entries[b].occurrence_index),
            other => other,
        }
    });

    let mid = len / 2;
    let left = build_node(entries, indices, start, mid, nodes);
    let right = build_node(entries, indices, start + mid, len - mid, nodes);
    nodes[node_idx].kind = BvhNodeKind::Internal { left, right };
    node_idx
}
