//! Host-neutral shared `DefinitionId` mesh instancing and screen-size LOD bucketing.
//!
//! Splits display preparation into:
//! 1. [`DefinitionMeshBank`]: one local-space tessellation per active `(DefinitionId, LodTier)`
//!    in deterministic `BTreeMap` order, reused across arbitrarily many occurrences.
//! 2. [`InstanceRecord`]: compact per-occurrence rigid/affine transform, normal matrix,
//!    visible `occurrence_id`, emphasis flags, and color tint.
//!
//! Screen-space pixel diameter thresholds select deterministic LOD tiers:
//! - `< 24 px` -> [`LodTier::Coarse`] (16 chords/circle)
//! - `24..120 px` -> [`LodTier::Medium`] (48 chords/circle)
//! - `>= 120 px` -> [`LodTier::Fine`] (projection-driven chords)

use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::fmt;

use crate::EntityId;
use crate::camera::{CameraState, FIELD_OF_VIEW_Y, Projection, Viewport};
use crate::frame::{Emphasis, SceneBand, SceneCurve, SceneEntity};
use crate::maths::{Bounds, Vec3, normal as newell_normal};

/// Upper screen-space diameter threshold (exclusive) for [`LodTier::Coarse`], in pixels.
pub const COARSE_MAX_DIAMETER_PX: f32 = 24.0;
/// Upper screen-space diameter threshold (exclusive) for [`LodTier::Medium`], in pixels.
pub const MEDIUM_MAX_DIAMETER_PX: f32 = 120.0;
/// Chords per full circle for [`LodTier::Coarse`] curved faces and arcs.
pub const COARSE_CHORDS_PER_CIRCLE: usize = 16;
/// Chords per full circle for [`LodTier::Medium`] curved faces and arcs.
pub const MEDIUM_CHORDS_PER_CIRCLE: usize = 48;

/// Canonical identifier of a reusable part definition shared across assembly occurrences.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DefinitionId(pub String);

impl DefinitionId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for DefinitionId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<&str> for DefinitionId {
    fn from(id: &str) -> Self {
        Self(id.to_owned())
    }
}

impl From<String> for DefinitionId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

impl fmt::Display for DefinitionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Deterministic screen-size level-of-detail tier for curved tessellation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LodTier {
    /// Distant or small occurrences (`< 24 px`): 16 chords per circle.
    Coarse,
    /// Mid-ground occurrences (`24..120 px`): 48 chords per circle.
    Medium,
    /// Foreground / close-up occurrences (`>= 120 px`): projection-driven smooth chords.
    Fine,
}

impl LodTier {
    /// Select a deterministic LOD tier from an occurrence's projected screen-space diameter.
    pub fn from_pixel_diameter(diameter_px: f32) -> Self {
        if !diameter_px.is_finite() || diameter_px < COARSE_MAX_DIAMETER_PX {
            Self::Coarse
        } else if diameter_px < MEDIUM_MAX_DIAMETER_PX {
            Self::Medium
        } else {
            Self::Fine
        }
    }

    /// Fixed chords per full circle for coarse/medium tiers, or `None` for projection-driven fine.
    pub const fn chords_per_circle(self) -> Option<usize> {
        match self {
            Self::Coarse => Some(COARSE_CHORDS_PER_CIRCLE),
            Self::Medium => Some(MEDIUM_CHORDS_PER_CIRCLE),
            Self::Fine => None,
        }
    }

    /// Curved-band chord count for this LOD tier.
    pub fn band_segments(
        self,
        band: &SceneBand,
        camera: &CameraState,
        viewport: Viewport,
    ) -> usize {
        let span_ratio = (band.span.abs() / TAU).clamp(0.0, 1.0);
        match self {
            Self::Coarse => ((span_ratio * COARSE_CHORDS_PER_CIRCLE as f32).ceil() as usize)
                .clamp(4, COARSE_CHORDS_PER_CIRCLE),
            Self::Medium => ((span_ratio * MEDIUM_CHORDS_PER_CIRCLE as f32).ceil() as usize)
                .clamp(8, MEDIUM_CHORDS_PER_CIRCLE),
            Self::Fine => band.gpu_segments(camera, viewport).clamp(8, 256),
        }
    }

    /// Curved-edge chord count for this LOD tier.
    pub fn curve_segments(
        self,
        curve: &SceneCurve,
        camera: &CameraState,
        viewport: Viewport,
    ) -> usize {
        match *curve {
            SceneCurve::Line { .. } => 1,
            SceneCurve::Arc { span, .. } | SceneCurve::Ellipse { span, .. } => {
                let span_ratio = (span.abs() / TAU).clamp(0.0, 1.0);
                match self {
                    Self::Coarse => ((span_ratio * COARSE_CHORDS_PER_CIRCLE as f32).ceil()
                        as usize)
                        .clamp(4, COARSE_CHORDS_PER_CIRCLE),
                    Self::Medium => ((span_ratio * MEDIUM_CHORDS_PER_CIRCLE as f32).ceil()
                        as usize)
                        .clamp(8, MEDIUM_CHORDS_PER_CIRCLE),
                    Self::Fine => curve.segments(camera, viewport).max(1),
                }
            }
        }
    }
}

/// Column-major 4x4 identity matrix.
pub const IDENTITY_MAT4: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Padded column-major 3x3 identity normal matrix (three 4-float columns).
pub const IDENTITY_NORMAL_MAT: [[f32; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// Transform a local-space 3D point by a column-major 4x4 affine matrix.
pub fn transform_point(model_mat: [[f32; 4]; 4], p: Vec3) -> Vec3 {
    Vec3::new(
        model_mat[0][0] * p.x + model_mat[1][0] * p.y + model_mat[2][0] * p.z + model_mat[3][0],
        model_mat[0][1] * p.x + model_mat[1][1] * p.y + model_mat[2][1] * p.z + model_mat[3][1],
        model_mat[0][2] * p.x + model_mat[1][2] * p.y + model_mat[2][2] * p.z + model_mat[3][2],
    )
}

/// Transform a local-space axis-aligned bounding box by a column-major 4x4 matrix into world AABB.
pub fn transform_bounds(local_bounds: Bounds, model_mat: [[f32; 4]; 4]) -> Bounds {
    let corners = local_bounds.corners();
    let first = transform_point(model_mat, corners[0]);
    let mut min = first;
    let mut max = first;
    for corner in &corners[1..] {
        let p = transform_point(model_mat, *corner);
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        min.z = min.z.min(p.z);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
        max.z = max.z.max(p.z);
    }
    Bounds::new(min, max)
}

/// Compute the 16-byte-padded inverse-transpose 3x3 normal matrix from a column-major 4x4 model matrix.
pub fn normal_matrix_from_model(m: [[f32; 4]; 4]) -> [[f32; 4]; 3] {
    let c0 = Vec3::new(m[0][0], m[0][1], m[0][2]);
    let c1 = Vec3::new(m[1][0], m[1][1], m[1][2]);
    let c2 = Vec3::new(m[2][0], m[2][1], m[2][2]);
    let r0 = c1.cross(c2);
    let r1 = c2.cross(c0);
    let r2 = c0.cross(c1);
    let det = c0.dot(r0);
    if !det.is_finite() || det.abs() <= 1.0e-12 {
        return IDENTITY_NORMAL_MAT;
    }
    let inv_det = 1.0 / det;
    let n0 = r0 * inv_det;
    let n1 = r1 * inv_det;
    let n2 = r2 * inv_det;
    [
        [n0.x, n0.y, n0.z, 0.0],
        [n1.x, n1.y, n1.z, 0.0],
        [n2.x, n2.y, n2.z, 0.0],
    ]
}

/// Project an occurrence's transformed local AABB through `camera` and `viewport` to estimate
/// its screen-space pixel diameter.
pub fn projected_pixel_diameter(
    local_bounds: Bounds,
    model_mat: [[f32; 4]; 4],
    camera: &CameraState,
    viewport: Viewport,
) -> f32 {
    if !viewport.width.is_finite()
        || !viewport.height.is_finite()
        || viewport.width <= 0.0
        || viewport.height <= 0.0
    {
        return 0.0;
    }
    let corners = local_bounds.corners();
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut projected_count = 0usize;

    let mut world_min = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut world_max = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for corner in corners {
        let wp = transform_point(model_mat, corner);
        world_min.x = world_min.x.min(wp.x);
        world_min.y = world_min.y.min(wp.y);
        world_min.z = world_min.z.min(wp.z);
        world_max.x = world_max.x.max(wp.x);
        world_max.y = world_max.y.max(wp.y);
        world_max.z = world_max.z.max(wp.z);
        if let Some(proj) = camera.project(wp, viewport) {
            min_x = min_x.min(proj.screen.x);
            max_x = max_x.max(proj.screen.x);
            min_y = min_y.min(proj.screen.y);
            max_y = max_y.max(proj.screen.y);
            projected_count += 1;
        }
    }

    if projected_count == 8 {
        let dx = (max_x - min_x).max(0.0);
        let dy = (max_y - min_y).max(0.0);
        let span = dx.max(dy);
        if span.is_finite() {
            return span;
        }
    }

    // Fallback when any corner straddles or sits behind the near plane: use bounding sphere radius.
    let center = (world_min + world_max) * 0.5;
    let radius = ((world_max - world_min) * 0.5).length();
    if !radius.is_finite() || radius <= 0.0 {
        return 0.0;
    }
    let (forward, _, _) = camera.basis();
    let depth = (center - camera.eye()).dot(forward);
    match camera.projection() {
        Projection::Perspective => {
            if depth + radius <= 0.0 {
                return 0.0;
            }
            let clamped_depth = depth.max(radius * 0.25).max(1.0e-4);
            let half_h = clamped_depth * (FIELD_OF_VIEW_Y * 0.5).tan();
            if half_h <= 0.0 {
                return viewport.width.max(viewport.height);
            }
            (radius / half_h) * viewport.height
        }
        Projection::Orthographic => {
            let half_h = camera.distance() * (FIELD_OF_VIEW_Y * 0.5).tan();
            if half_h <= 0.0 {
                0.0
            } else {
                (radius / half_h) * viewport.height
            }
        }
    }
}

/// Select the deterministic [`LodTier`] for a placed occurrence from its projected screen diameter.
pub fn select_lod_tier(
    local_bounds: Bounds,
    model_mat: [[f32; 4]; 4],
    camera: &CameraState,
    viewport: Viewport,
) -> LodTier {
    LodTier::from_pixel_diameter(projected_pixel_diameter(
        local_bounds,
        model_mat,
        camera,
        viewport,
    ))
}

/// One host-neutral local-space triangle vertex belonging to a shared part definition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalFaceVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Local B-Rep face owner index (`0..face_count`) preserved for GPU/CPU identity picking.
    pub face_owner: u32,
}

/// One host-neutral local-space edge segment belonging to a shared part definition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalEdgeSegment {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub face_owner: u32,
    pub edge_owner: u32,
}

/// Shared local-space display tessellation for one `(DefinitionId, LodTier)` entry.
#[derive(Clone, Debug, PartialEq)]
pub struct DefinitionMesh {
    pub definition_id: DefinitionId,
    pub lod: LodTier,
    pub face_vertices: Vec<LocalFaceVertex>,
    pub edge_segments: Vec<LocalEdgeSegment>,
    pub local_bounds: Bounds,
    pub closed: bool,
}

impl DefinitionMesh {
    /// Tessellate a local-space [`SceneEntity`] once for `(definition_id, lod)`.
    pub fn from_local_entity(
        definition_id: DefinitionId,
        lod: LodTier,
        entity: &SceneEntity,
        camera: &CameraState,
        viewport: Viewport,
    ) -> Self {
        let mut face_vertices = Vec::new();
        push_local_faces(&mut face_vertices, entity);
        for (piece, band) in entity.bands.iter().enumerate() {
            let owner = entity.band_owners.get(piece).copied().unwrap_or(piece) as u32;
            let segments = lod.band_segments(band, camera, viewport);
            push_local_band(&mut face_vertices, band, owner, segments);
        }
        let local_bounds = local_vertex_bounds(&face_vertices)
            .or_else(|| entity.bounds())
            .unwrap_or_else(|| Bounds::new(Vec3::ZERO, Vec3::ZERO));
        if !entity.closed && !face_vertices.is_empty() {
            let owned = face_vertices.clone();
            for tri in owned.as_chunks::<3>().0 {
                for v in [tri[0], tri[2], tri[1]] {
                    face_vertices.push(LocalFaceVertex {
                        normal: [-v.normal[0], -v.normal[1], -v.normal[2]],
                        ..v
                    });
                }
            }
        }

        let mut edge_segments = Vec::new();
        for (index, curve) in entity.edges.iter().enumerate() {
            let owner = entity.edge_owners.get(index).copied().unwrap_or(0) as u32;
            push_local_curve(
                &mut edge_segments,
                curve,
                lod,
                camera,
                viewport,
                owner,
                index as u32,
            );
        }

        Self {
            definition_id,
            lod,
            face_vertices,
            edge_segments,
            local_bounds,
            closed: entity.closed,
        }
    }
}

/// Deterministic bank of shared local-space definition meshes keyed by `(DefinitionId, LodTier)`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DefinitionMeshBank {
    meshes: BTreeMap<(DefinitionId, LodTier), DefinitionMesh>,
}

impl DefinitionMeshBank {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, id: &DefinitionId, lod: LodTier) -> Option<&DefinitionMesh> {
        self.meshes.get(&(id.clone(), lod))
    }

    pub fn insert(&mut self, mesh: DefinitionMesh) {
        self.meshes
            .insert((mesh.definition_id.clone(), mesh.lod), mesh);
    }

    /// Return an existing mesh for `(id, lod)`, or build and cache it once via `local_entity`.
    pub fn get_or_build(
        &mut self,
        id: &DefinitionId,
        lod: LodTier,
        local_entity: &SceneEntity,
        camera: &CameraState,
        viewport: Viewport,
    ) -> &DefinitionMesh {
        let key = (id.clone(), lod);
        self.meshes.entry(key).or_insert_with(|| {
            DefinitionMesh::from_local_entity(id.clone(), lod, local_entity, camera, viewport)
        })
    }

    pub fn len(&self) -> usize {
        self.meshes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.meshes.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&(DefinitionId, LodTier), &DefinitionMesh)> {
        self.meshes.iter()
    }

    /// Count of distinct `DefinitionId` entries across all active LOD tiers.
    pub fn unique_definition_count(&self) -> usize {
        let mut ids = std::collections::BTreeSet::new();
        for (id, _) in self.meshes.keys() {
            ids.insert(id.as_str());
        }
        ids.len()
    }

    /// Sum of face vertices stored across all cached `(DefinitionId, LodTier)` meshes.
    pub fn total_face_vertices(&self) -> usize {
        self.meshes.values().map(|m| m.face_vertices.len()).sum()
    }

    /// Sum of edge segments stored across all cached `(DefinitionId, LodTier)` meshes.
    pub fn total_edge_segments(&self) -> usize {
        self.meshes.values().map(|m| m.edge_segments.len()).sum()
    }
}

/// Bitmask conversion for [`Emphasis`] into compact GPU-ready `emphasis_flags`.
pub const fn emphasis_to_flags(emphasis: Emphasis) -> u32 {
    match emphasis {
        Emphasis::Normal => 0,
        Emphasis::Preselected => 1,
        Emphasis::Selected => 2,
        Emphasis::Muted => 3,
    }
}

/// Compact per-occurrence instance record referencing one `(DefinitionId, LodTier)` mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct InstanceRecord {
    /// Persistent entity / occurrence identifier preserved for picking and selection.
    pub entity_id: EntityId,
    /// Shared part definition key into [`DefinitionMeshBank`].
    pub definition_id: DefinitionId,
    /// Active screen-size LOD tier selected for this occurrence.
    pub lod: LodTier,
    /// Column-major 4x4 object-to-world transform.
    pub model_mat: [[f32; 4]; 4],
    /// Column-major 3x3 inverse-transpose normal matrix (each column padded to 4 floats).
    pub normal_mat: [[f32; 4]; 3],
    /// Zero-based visible occurrence index encoded in the GPU identity buffer.
    pub occurrence_id: u32,
    /// Packed [`Emphasis`] flags (`0 = Normal, 1 = Preselected, 2 = Selected, 3 = Muted`).
    pub emphasis_flags: u32,
    /// Optional linear RGBA tint multiplier (`[1.0, 1.0, 1.0, 1.0]` for neutral).
    pub color_tint: [f32; 4],
}

/// Complete host-neutral instanced assembly scene: shared definition bank + compact instance list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstancedScene {
    pub bank: DefinitionMeshBank,
    pub instances: Vec<InstanceRecord>,
}

impl InstancedScene {
    pub fn new(bank: DefinitionMeshBank, instances: Vec<InstanceRecord>) -> Self {
        Self { bank, instances }
    }

    /// Conservative union of transformed local AABBs across every visible instance
    /// (exact for axis-aligned rotations; guaranteed enclosing bound for arbitrary rotations).
    pub fn world_bounds(&self) -> Option<Bounds> {
        let mut combined: Option<Bounds> = None;
        for inst in &self.instances {
            let Some(mesh) = self.bank.get(&inst.definition_id, inst.lod) else {
                continue;
            };
            let wb = transform_bounds(mesh.local_bounds, inst.model_mat);
            combined = Some(match combined {
                None => wb,
                Some(acc) => acc.union(wb),
            });
        }
        combined
    }

    /// Deterministic count of instances assigned to each [`LodTier`].
    pub fn lod_histogram(&self) -> BTreeMap<LodTier, usize> {
        let mut counts = BTreeMap::new();
        for inst in &self.instances {
            *counts.entry(inst.lod).or_insert(0) += 1;
        }
        counts
    }

    /// Group instance indices deterministically by `(DefinitionId, LodTier)` draw batch.
    pub fn batches(&self) -> BTreeMap<(DefinitionId, LodTier), Vec<usize>> {
        let mut grouped: BTreeMap<(DefinitionId, LodTier), Vec<usize>> = BTreeMap::new();
        for (idx, inst) in self.instances.iter().enumerate() {
            grouped
                .entry((inst.definition_id.clone(), inst.lod))
                .or_default()
                .push(idx);
        }
        grouped
    }

    /// Number of unique definitions represented in the bank.
    pub fn unique_definition_count(&self) -> usize {
        self.bank.unique_definition_count()
    }

    /// Total face vertices stored once in the shared definition bank.
    pub fn shared_face_vertex_count(&self) -> usize {
        self.bank.total_face_vertices()
    }

    /// Equivalent face vertex count if every occurrence expanded its own uninstanced buffer.
    pub fn uninstanced_face_vertex_count(&self) -> usize {
        self.instances
            .iter()
            .filter_map(|inst| self.bank.get(&inst.definition_id, inst.lod))
            .map(|mesh| mesh.face_vertices.len())
            .sum()
    }
}

fn basis_of(axis: Vec3) -> (Vec3, Vec3) {
    let n = axis.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let reference = if n.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = n
        .cross(reference)
        .normalize()
        .unwrap_or(Vec3::new(0.0, 1.0, 0.0));
    let v = n.cross(u);
    (u, v)
}

fn radial_normal_at(point: Vec3, origin: Vec3, axis: Vec3) -> Option<[f32; 3]> {
    let radial = point - origin;
    let along = axis * radial.dot(axis);
    (radial - along).normalize().map(|n| [n.x, n.y, n.z])
}

fn push_local_faces(out: &mut Vec<LocalFaceVertex>, entity: &SceneEntity) {
    let mut tri_count = 0usize;
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for (piece, ring) in entity.faces.iter().enumerate() {
        let axis = entity.face_axes.get(piece).copied().flatten();
        if axis.is_none() && ring.len() == 3 && ring.iter().all(|p| p.is_finite()) {
            tri_count += 1;
            for p in ring {
                min[0] = min[0].min(p.x);
                min[1] = min[1].min(p.y);
                min[2] = min[2].min(p.z);
                max[0] = max[0].max(p.x);
                max[1] = max[1].max(p.y);
                max[2] = max[2].max(p.z);
            }
        }
    }
    let smoothed = if tri_count > 0 {
        let diag =
            ((max[0] - min[0]).powi(2) + (max[1] - min[1]).powi(2) + (max[2] - min[2]).powi(2))
                .sqrt();
        let inv_cell = 1.0 / (diag * 1.0e-5).max(1.0e-6);
        let mut keys: Vec<((usize, [i64; 3]), u32)> = Vec::with_capacity(tri_count * 3);
        let mut area_normals: Vec<Vec3> = Vec::with_capacity(tri_count);
        let mut tri_idx = 0u32;
        for (piece, ring) in entity.faces.iter().enumerate() {
            let axis = entity.face_axes.get(piece).copied().flatten();
            if axis.is_some() || ring.len() != 3 || !ring.iter().all(|p| p.is_finite()) {
                continue;
            }
            let owner = entity.face_owners.get(piece).copied().unwrap_or(piece);
            let area_n = (ring[1] - ring[0]).cross(ring[2] - ring[0]);
            let valid = area_n.dot(area_n) > 1.0e-20;
            area_normals.push(if valid { area_n } else { Vec3::ZERO });
            let base = tri_idx * 3;
            if valid {
                for (corner, p) in ring.iter().enumerate() {
                    let key = (
                        owner,
                        [
                            (p.x * inv_cell).round() as i64,
                            (p.y * inv_cell).round() as i64,
                            (p.z * inv_cell).round() as i64,
                        ],
                    );
                    keys.push((key, base + corner as u32));
                }
            }
            tri_idx += 1;
        }
        keys.sort_unstable_by_key(|(k, _)| *k);
        let mut buf = vec![Vec3::ZERO; (tri_idx as usize) * 3];
        for run in keys.chunk_by(|a, b| a.0 == b.0) {
            let mut sum = Vec3::ZERO;
            for &(_, slot) in run {
                sum = sum + area_normals[(slot / 3) as usize];
            }
            if let Some(unit) = sum.normalize() {
                for &(_, slot) in run {
                    buf[slot as usize] = unit;
                }
            }
        }
        Some(buf)
    } else {
        None
    };

    let mut tri_idx = 0usize;
    for (piece, ring) in entity.faces.iter().enumerate() {
        if ring.len() < 3 || !ring.iter().all(|p| p.is_finite()) {
            continue;
        }
        let owner = entity.face_owners.get(piece).copied().unwrap_or(piece) as u32;
        let axis = entity.face_axes.get(piece).copied().flatten();
        let flat = newell_normal(ring).unwrap_or(Vec3::new(0.0, 0.0, 1.0));
        if axis.is_none()
            && ring.len() == 3
            && let Some(ref smoothed) = smoothed
        {
            let base = tri_idx * 3;
            tri_idx += 1;
            for (corner, p) in ring.iter().enumerate() {
                let candidate = smoothed[base + corner];
                let n = if candidate.dot(flat) > 0.25 {
                    candidate
                } else {
                    flat
                };
                out.push(LocalFaceVertex {
                    position: [p.x, p.y, p.z],
                    normal: [n.x, n.y, n.z],
                    face_owner: owner,
                });
            }
        } else {
            for index in 1..ring.len() - 1 {
                for point in [ring[0], ring[index], ring[index + 1]] {
                    let normal = match axis {
                        Some((origin, dir)) => radial_normal_at(point, origin, dir)
                            .map(|rn| {
                                let d = rn[0] * flat.x + rn[1] * flat.y + rn[2] * flat.z;
                                if d < 0.0 {
                                    [-rn[0], -rn[1], -rn[2]]
                                } else {
                                    rn
                                }
                            })
                            .unwrap_or([flat.x, flat.y, flat.z]),
                        None => [flat.x, flat.y, flat.z],
                    };
                    out.push(LocalFaceVertex {
                        position: [point.x, point.y, point.z],
                        normal,
                        face_owner: owner,
                    });
                }
            }
        }
    }
}

fn push_local_band(
    out: &mut Vec<LocalFaceVertex>,
    band: &SceneBand,
    face_owner: u32,
    segments: usize,
) {
    if !band.low.is_finite()
        || !band.high.is_finite()
        || !band.normal.is_finite()
        || !band.low_radius.is_finite()
        || !band.high_radius.is_finite()
        || !band.start.is_finite()
        || !band.span.is_finite()
    {
        return;
    }
    let segments = segments.clamp(4, 512);
    let (u, v) = basis_of(band.normal);
    let sign = if band.outward { 1.0 } else { -1.0 };
    let inv = band.span / (segments as f32);
    let eval = |index: usize| {
        let (sin, cos) = (band.start + inv * (index as f32)).sin_cos();
        let radial = u * cos + v * sin;
        let low = band.low + radial * band.low_radius;
        let high = band.high + radial * band.high_radius;
        let normal = [radial.x * sign, radial.y * sign, radial.z * sign];
        ([low.x, low.y, low.z], [high.x, high.y, high.z], normal)
    };
    out.reserve(segments * 6);
    let (mut low0, mut high0, mut n0) = eval(0);
    for index in 0..segments {
        let (low1, high1, n1) = eval(index + 1);
        let e1 = Vec3::new(low1[0] - low0[0], low1[1] - low0[1], low1[2] - low0[2]);
        let e2 = Vec3::new(high1[0] - low0[0], high1[1] - low0[1], high1[2] - low0[2]);
        let turns = e1.cross(e2);
        let want = Vec3::new(n0[0], n0[1], n0[2]);
        let corners = if turns.dot(want) > 0.0 {
            [
                (low0, n0),
                (low1, n1),
                (high1, n1),
                (low0, n0),
                (high1, n1),
                (high0, n0),
            ]
        } else {
            [
                (low0, n0),
                (high1, n1),
                (low1, n1),
                (low0, n0),
                (high0, n0),
                (high1, n1),
            ]
        };
        for (position, normal) in corners {
            out.push(LocalFaceVertex {
                position,
                normal,
                face_owner,
            });
        }
        low0 = low1;
        high0 = high1;
        n0 = n1;
    }
}

fn push_local_curve(
    out: &mut Vec<LocalEdgeSegment>,
    curve: &SceneCurve,
    lod: LodTier,
    camera: &CameraState,
    viewport: Viewport,
    face_owner: u32,
    edge_owner: u32,
) {
    match *curve {
        SceneCurve::Line { from, to } => {
            if from.is_finite() && to.is_finite() {
                out.push(LocalEdgeSegment {
                    start: [from.x, from.y, from.z],
                    end: [to.x, to.y, to.z],
                    face_owner,
                    edge_owner,
                });
            }
        }
        SceneCurve::Arc {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            if !centre.is_finite()
                || !normal.is_finite()
                || !radius.is_finite()
                || !start.is_finite()
                || !span.is_finite()
            {
                return;
            }
            let segments = lod.curve_segments(curve, camera, viewport).max(1);
            let (u, v) = basis_of(normal);
            let inv = span / (segments as f32);
            let at = |i: usize| {
                let (sin, cos) = (start + inv * (i as f32)).sin_cos();
                let p = centre + u * (radius * cos) + v * (radius * sin);
                [p.x, p.y, p.z]
            };
            let mut prev = at(0);
            for i in 1..=segments {
                let next = at(i);
                out.push(LocalEdgeSegment {
                    start: prev,
                    end: next,
                    face_owner,
                    edge_owner,
                });
                prev = next;
            }
        }
        SceneCurve::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            if !centre.is_finite()
                || !normal.is_finite()
                || !x_axis.is_finite()
                || !major.is_finite()
                || !minor.is_finite()
                || !start.is_finite()
                || !span.is_finite()
            {
                return;
            }
            let segments = lod.curve_segments(curve, camera, viewport).max(1);
            let Some(n) = normal.normalize() else {
                return;
            };
            let Some(u) = (x_axis - n * x_axis.dot(n)).normalize() else {
                return;
            };
            let v = n.cross(u);
            let inv = span / (segments as f32);
            let at = |i: usize| {
                let (sin, cos) = (start + inv * (i as f32)).sin_cos();
                let p = centre + u * (major * cos) + v * (minor * sin);
                [p.x, p.y, p.z]
            };
            let mut prev = at(0);
            for i in 1..=segments {
                let next = at(i);
                out.push(LocalEdgeSegment {
                    start: prev,
                    end: next,
                    face_owner,
                    edge_owner,
                });
                prev = next;
            }
        }
    }
}

fn local_vertex_bounds(vertices: &[LocalFaceVertex]) -> Option<Bounds> {
    let first = vertices.first()?;
    let mut min = Vec3::new(first.position[0], first.position[1], first.position[2]);
    let mut max = min;
    for v in &vertices[1..] {
        min.x = min.x.min(v.position[0]);
        min.y = min.y.min(v.position[1]);
        min.z = min.z.min(v.position[2]);
        max.x = max.x.max(v.position[0]);
        max.y = max.y.max(v.position[1]);
        max.z = max.z.max(v.position[2]);
    }
    Some(Bounds::new(min, max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::wound_outward;

    fn unit_cylinder_entity(radius: f32, height: f32) -> SceneEntity {
        let half = height * 0.5;
        let top_ring = wound_outward(
            vec![
                Vec3::new(-radius, -radius, half),
                Vec3::new(radius, -radius, half),
                Vec3::new(radius, radius, half),
                Vec3::new(-radius, radius, half),
            ],
            Vec3::new(0.0, 0.0, 1.0),
        );
        let band = SceneBand {
            low: Vec3::new(0.0, 0.0, -half),
            low_radius: radius,
            high: Vec3::new(0.0, 0.0, half),
            high_radius: radius,
            normal: Vec3::new(0.0, 0.0, 1.0),
            start: 0.0,
            span: TAU,
            outward: true,
        };
        SceneEntity {
            id: EntityId::new("cyl_def"),
            visible: true,
            emphasis: Emphasis::Normal,
            closed: true,
            faces: vec![top_ring],
            face_owners: vec![0],
            face_normals: vec![Vec3::new(0.0, 0.0, 1.0)],
            face_axes: vec![None],
            edges: vec![SceneCurve::arc(
                Vec3::new(0.0, 0.0, half),
                Vec3::new(0.0, 0.0, 1.0),
                radius,
                0.0,
                TAU,
            )],
            bands: vec![band],
            band_owners: vec![1],
            edge_owners: vec![0],
        }
    }

    fn translation_matrix(tx: f32, ty: f32, tz: f32) -> [[f32; 4]; 4] {
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [tx, ty, tz, 1.0],
        ]
    }

    #[test]
    fn lod_tier_thresholds_match_exact_pixel_contract() {
        assert_eq!(LodTier::from_pixel_diameter(0.0), LodTier::Coarse);
        assert_eq!(LodTier::from_pixel_diameter(23.99), LodTier::Coarse);
        assert_eq!(LodTier::from_pixel_diameter(24.0), LodTier::Medium);
        assert_eq!(LodTier::from_pixel_diameter(119.99), LodTier::Medium);
        assert_eq!(LodTier::from_pixel_diameter(120.0), LodTier::Fine);
        assert_eq!(LodTier::from_pixel_diameter(600.0), LodTier::Fine);
        assert_eq!(LodTier::from_pixel_diameter(f32::NAN), LodTier::Coarse);
        assert_eq!(LodTier::Coarse.chords_per_circle(), Some(16));
        assert_eq!(LodTier::Medium.chords_per_circle(), Some(48));
        assert_eq!(LodTier::Fine.chords_per_circle(), None);
    }

    #[test]
    fn projected_diameter_selects_coarse_medium_and_fine_by_camera_distance() {
        let local_bounds = Bounds::new(Vec3::new(-5.0, -5.0, -5.0), Vec3::new(5.0, 5.0, 5.0));
        let viewport = Viewport::new(800.0, 600.0);

        let near_cam = CameraState::new(Vec3::ZERO, 40.0);
        let mid_cam = CameraState::new(Vec3::ZERO, 200.0);
        let far_cam = CameraState::new(Vec3::ZERO, 1200.0);

        assert_eq!(
            select_lod_tier(local_bounds, IDENTITY_MAT4, &near_cam, viewport),
            LodTier::Fine
        );
        assert_eq!(
            select_lod_tier(local_bounds, IDENTITY_MAT4, &mid_cam, viewport),
            LodTier::Medium
        );
        assert_eq!(
            select_lod_tier(local_bounds, IDENTITY_MAT4, &far_cam, viewport),
            LodTier::Coarse
        );
    }

    #[test]
    fn definition_mesh_bank_deduplicates_thousand_instances_across_lods() {
        let local = unit_cylinder_entity(4.0, 10.0);
        let local_bounds = local.bounds().expect("local bounds");
        let camera = CameraState::new(Vec3::ZERO, 500.0);
        let viewport = Viewport::new(1000.0, 800.0);
        let def_id = DefinitionId::new("fastener_m8");

        let mut bank = DefinitionMeshBank::new();
        let mut instances = Vec::with_capacity(1000);
        for i in 0..1000u32 {
            let col = (i % 40) as f32 * 25.0 - 500.0;
            let row = (i / 40) as f32 * 25.0 - 300.0;
            let model_mat = translation_matrix(col, row, 0.0);
            let lod = select_lod_tier(local_bounds, model_mat, &camera, viewport);
            bank.get_or_build(&def_id, lod, &local, &camera, viewport);
            instances.push(InstanceRecord {
                entity_id: EntityId::new(&format!("occ_{i}")),
                definition_id: def_id.clone(),
                lod,
                model_mat,
                normal_mat: normal_matrix_from_model(model_mat),
                occurrence_id: i,
                emphasis_flags: emphasis_to_flags(Emphasis::Normal),
                color_tint: [1.0; 4],
            });
        }
        let scene = InstancedScene::new(bank, instances);
        assert_eq!(scene.unique_definition_count(), 1);
        assert!(scene.bank.len() <= 3);
        let ratio = scene.shared_face_vertex_count() as f64
            / scene.uninstanced_face_vertex_count().max(1) as f64;
        assert!(
            ratio < 0.01,
            "shared vertices must stay well below 1% of uninstanced for 1,000 identical fasteners, got {ratio:.4}"
        );
        let coarse = scene.bank.get(&def_id, LodTier::Coarse);
        let fine_mesh = DefinitionMesh::from_local_entity(
            def_id.clone(),
            LodTier::Fine,
            &local,
            &CameraState::new(Vec3::ZERO, 30.0),
            viewport,
        );
        if let Some(coarse) = coarse {
            assert!(coarse.face_vertices.len() < fine_mesh.face_vertices.len());
        }
    }
}
