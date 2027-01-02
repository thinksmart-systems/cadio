//! Two-level TLAS/BLAS per-definition hardware instancing data model and math for Studio RT.
//!
//! Keeps unique CAD `Arc<Body>` definitions tessellated once in local space while each placed
//! occurrence contributes only a 3×4 rigid affine transform, per-instance material/body metadata,
//! and a previous-frame `cur_to_prev` rigid delta matrix for exact per-instance kinematic motion
//! vectors.

use super::bvh::{
    BvhScene, GpuMaterial, GpuTri, GpuTriGeom, GpuTriShade, make_gpu_tri, resolve_material_slot,
};
use super::geometry::{cross, dot, normalize, push_band, push_entity_faces};
use super::{Vertex, drawn, pack};
use crate::session::{CaptureStyle, Placement};
use std::collections::BTreeMap;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

static NEXT_RT_DEFINITION_ID: AtomicU64 = AtomicU64::new(1);

/// Allocate a globally unique monotonic Studio RT geometry definition ID.
///
/// Shared by `Session`'s `BodyTemplate` cache and fallback [`RtScene::from_flat`] builders so
/// rebuilt or preview geometry can never collide with a previously cached BLAS definition.
pub fn next_rt_definition_id() -> u64 {
    NEXT_RT_DEFINITION_ID.fetch_add(1, Ordering::Relaxed)
}

/// Identity 3×4 row-major affine matrix (`[r00,r01,r02,tx, r10,r11,r12,ty, r20,r21,r22,tz]`).
pub const IDENTITY_3X4: [f32; 12] = [
    1.0, 0.0, 0.0, 0.0, // row 0
    0.0, 1.0, 0.0, 0.0, // row 1
    0.0, 0.0, 1.0, 0.0, // row 2
];

/// One unique local-space geometry definition shared across one or more placed occurrences.
#[derive(Clone, Debug)]
pub struct RtDefinition {
    /// Stable monotonic identity for the underlying `Arc<cadio_model::Body>` (or fallback entity).
    pub definition_id: u64,
    /// Local-space display geometry (before applying any occurrence placement).
    pub local: Arc<cadio_viewer::SceneEntity>,
}

/// One visible placed occurrence referencing an [`RtDefinition`] by index.
#[derive(Clone, Debug)]
pub struct RtInstance {
    /// Persistent entity ID (e.g. `radial5/piston#1`) used for material lookup and motion tracking.
    pub entity_id: String,
    /// 1-based visible body index matching `body_id` in flattened `BvhScene` and `PrimaryGBuffer`.
    pub body_id: u32,
    /// Index into [`RtScene::definitions`].
    pub definition_index: usize,
    /// Row-major 3×4 rigid affine object-to-world transform.
    pub transform: [f32; 12],
}

/// Two-level instanced Studio RT scene snapshot (unique definitions + placed occurrences).
#[derive(Clone, Debug, Default)]
pub struct RtScene {
    pub definitions: Vec<RtDefinition>,
    pub instances: Vec<RtInstance>,
}

impl RtScene {
    /// Build a fallback 1:1 instanced scene from pre-flattened world-space [`cadio_viewer::SceneEntity`]s.
    pub fn from_flat(scene: &[cadio_viewer::SceneEntity]) -> Self {
        let mut definitions = Vec::new();
        let mut instances = Vec::new();
        for (visible, entity) in scene.iter().filter(|e| drawn(e)).enumerate() {
            let def_idx = definitions.len();
            let def_id = next_rt_definition_id();
            definitions.push(RtDefinition {
                definition_id: def_id,
                local: Arc::new(entity.clone()),
            });
            instances.push(RtInstance {
                entity_id: entity.id.as_str().to_owned(),
                body_id: (visible as u32).saturating_add(1),
                definition_index: def_idx,
                transform: IDENTITY_3X4,
            });
        }
        Self {
            definitions,
            instances,
        }
    }

    /// Build a fallback 1:1 instanced scene from shared `Arc<SceneEntity>` references without cloning geometry.
    pub fn from_flat_shared(scene: &[Arc<cadio_viewer::SceneEntity>]) -> Self {
        let mut definitions = Vec::new();
        let mut instances = Vec::new();
        for (visible, entity) in scene.iter().filter(|e| drawn(e)).enumerate() {
            let def_idx = definitions.len();
            let def_id = next_rt_definition_id();
            definitions.push(RtDefinition {
                definition_id: def_id,
                local: Arc::clone(entity),
            });
            instances.push(RtInstance {
                entity_id: entity.id.as_str().to_owned(),
                body_id: (visible as u32).saturating_add(1),
                definition_index: def_idx,
                transform: IDENTITY_3X4,
            });
        }
        Self {
            definitions,
            instances,
        }
    }

    /// Deterministic structural fingerprint covering definition IDs and instance topology while
    /// intentionally excluding rigid transforms, so placement-only kinematic edits preserve it.
    pub fn structure_signature(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mix = |h: &mut u64, v: u64| {
            *h ^= v;
            *h = h.wrapping_mul(0x0100_0000_01b3);
        };
        mix(&mut h, self.definitions.len() as u64);
        for def in &self.definitions {
            mix(&mut h, def.definition_id);
            mix(&mut h, u64::from(def.local.closed));
        }
        mix(&mut h, self.instances.len() as u64);
        for inst in &self.instances {
            let def_id = self
                .definitions
                .get(inst.definition_index)
                .map_or(0, |d| d.definition_id);
            mix(&mut h, def_id);
            mix(&mut h, u64::from(inst.body_id));
            for &b in inst.entity_id.as_bytes() {
                mix(&mut h, u64::from(b));
            }
            mix(&mut h, 0xff);
        }
        h
    }
}

/// GPU per-instance metadata (112 bytes, 16-byte aligned) bound by `pathtrace_hw.wgsl`,
/// `pathtrace_restir.wgsl`, and instanced `pathtrace_gbuffer.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuInstance {
    /// First triangle index in the shared unique-definition `tri_geom` / `tri_shade` buffers.
    pub tri_offset: u32,
    /// Number of triangles belonging to this instance's BLAS definition.
    pub tri_count: u32,
    /// Resolved slot into the `materials` storage buffer.
    pub material_index: u32,
    /// 1-based visible body ID for SVGF / ReSTIR surface disocclusion gating.
    pub body_id: u32,
    /// Row-major 3×4 current object-to-world rigid affine transform.
    pub model_row0: [f32; 4],
    pub model_row1: [f32; 4],
    pub model_row2: [f32; 4],
    /// Row-major 3×4 `prev_model * inv(cur_model)` delta mapping current world hit positions to
    /// exact previous-frame world positions for per-instance kinematic motion vectors.
    pub cur_to_prev_row0: [f32; 4],
    pub cur_to_prev_row1: [f32; 4],
    pub cur_to_prev_row2: [f32; 4],
}

impl GpuInstance {
    pub fn new(
        tri_offset: u32,
        tri_count: u32,
        material_index: u32,
        body_id: u32,
        model: [f32; 12],
        cur_to_prev: [f32; 12],
    ) -> Self {
        Self {
            tri_offset,
            tri_count,
            material_index,
            body_id,
            model_row0: [model[0], model[1], model[2], model[3]],
            model_row1: [model[4], model[5], model[6], model[7]],
            model_row2: [model[8], model[9], model[10], model[11]],
            cur_to_prev_row0: [
                cur_to_prev[0],
                cur_to_prev[1],
                cur_to_prev[2],
                cur_to_prev[3],
            ],
            cur_to_prev_row1: [
                cur_to_prev[4],
                cur_to_prev[5],
                cur_to_prev[6],
                cur_to_prev[7],
            ],
            cur_to_prev_row2: [
                cur_to_prev[8],
                cur_to_prev[9],
                cur_to_prev[10],
                cur_to_prev[11],
            ],
        }
    }

    pub fn with_identity_motion(self) -> Self {
        Self {
            cur_to_prev_row0: [1.0, 0.0, 0.0, 0.0],
            cur_to_prev_row1: [0.0, 1.0, 0.0, 0.0],
            cur_to_prev_row2: [0.0, 0.0, 1.0, 0.0],
            ..self
        }
    }
}

/// Outcome of an instanced scene update on [`super::pathtrace::StudioPathTracer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstancedUpdateKind {
    /// Scene had no visible triangles.
    Empty,
    /// Full BLAS + TLAS (or software BVH) rebuild executed.
    FullBuild,
    /// Fast kinematic path: 0 BLAS rebuilds and 0 CPU BVH rebuilds; only TLAS + instance metadata updated.
    TlasOnly { moving_instances: usize },
    /// Retained definitions with replacement meshes or changed material bindings.
    Resident {
        changed_definitions: usize,
        materials_changed: bool,
    },
}

/// Cumulative traffic on this resident scene, excluding driver-owned acceleration memory.
/// The peak counts explicit buffers during migration, not allocations awaiting GPU retirement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct ResidentStats {
    pub tessellated_definitions: u64,
    pub geometry_upload_bytes: u64,
    pub geometry_copy_bytes: u64,
    pub instance_upload_bytes: u64,
    pub material_upload_bytes: u64,
    pub allocations: u64,
    pub buffer_bytes: u64,
    pub peak_transition_bytes: u64,
    pub reprojectable_instances: usize,
}

/// Runtime telemetry reported by the hardware two-level TLAS/BLAS scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HwInstancingStats {
    pub resident: ResidentStats,
    pub unique_blas_count: usize,
    pub instance_count: usize,
    pub blas_build_count: u64,
    pub tlas_update_count: u64,
    pub unique_triangle_count: u32,
    pub total_instanced_triangle_count: u32,
    pub unique_buffer_bytes: u64,
    pub flat_equivalent_buffer_bytes: u64,
}

/// Local-space triangle range and AABB for one unique definition BLAS.
#[derive(Clone, Copy, Debug)]
pub struct DefinitionMeshRange {
    pub definition_id: u64,
    pub tri_offset: u32,
    pub tri_count: u32,
    pub local_min: [f32; 3],
    pub local_max: [f32; 3],
}

/// CPU-prepared unique-definition mesh buffers and per-instance metadata ready for BLAS/TLAS build.
pub struct InstancedSceneData {
    /// Packed staging offset for newly tessellated definitions. None means GPU resident.
    pub(crate) uploads: Vec<Option<usize>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) density: f32,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) sources: Vec<Arc<cadio_viewer::SceneEntity>>,
    pub definitions: Vec<DefinitionMeshRange>,
    pub def_id_to_slot: BTreeMap<u64, usize>,
    pub vertices: Vec<[f32; 3]>,
    pub tri_geom: Vec<GpuTriGeom>,
    pub tri_shade: Vec<GpuTriShade>,
    pub materials: Vec<GpuMaterial>,
    pub materials_sig: u64,
    pub instances: Vec<GpuInstance>,
    pub instance_def_slots: Vec<usize>,
    pub instance_entity_ids: Vec<String>,
    pub instance_transforms: Vec<[f32; 12]>,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub unique_triangle_count: u32,
    pub total_instanced_triangle_count: u32,
    pub has_transmissive: bool,
}

/// Convert a Cadio rigid [`Placement`] (`spin` about Z, `tilt` about X, `roll` about Y, then translate)
/// plus an optional extra world translation (e.g. radial explode offset) into a row-major 3×4 matrix.
pub fn placement_to_transform_3x4(placement: Placement, extra_translation: [f32; 3]) -> [f32; 12] {
    if placement == Placement::default()
        && extra_translation[0] == 0.0
        && extra_translation[1] == 0.0
        && extra_translation[2] == 0.0
    {
        return IDENTITY_3X4;
    }
    let origin = placement.apply(cadio_model::Point3::new(0.0, 0.0, 0.0));
    let ex = placement.apply(cadio_model::Point3::new(1.0, 0.0, 0.0));
    let ey = placement.apply(cadio_model::Point3::new(0.0, 1.0, 0.0));
    let ez = placement.apply(cadio_model::Point3::new(0.0, 0.0, 1.0));
    let (tx, ty, tz) = (origin.x, origin.y, origin.z);
    [
        (ex.x - tx) as f32,
        (ey.x - tx) as f32,
        (ez.x - tx) as f32,
        (tx + f64::from(extra_translation[0])) as f32,
        (ex.y - ty) as f32,
        (ey.y - ty) as f32,
        (ez.y - ty) as f32,
        (ty + f64::from(extra_translation[1])) as f32,
        (ex.z - tz) as f32,
        (ey.z - tz) as f32,
        (ez.z - tz) as f32,
        (tz + f64::from(extra_translation[2])) as f32,
    ]
}

/// Compute `prev * inv(cur)` in `f64` for rigid SE(3) 3×4 transforms (orthogonal 3×3 rotation +
/// translation). Returns exact [`IDENTITY_3X4`] whenever `cur == prev`.
pub fn rigid_cur_to_prev(cur: [f32; 12], prev: [f32; 12]) -> [f32; 12] {
    if cur == prev {
        return IDENTITY_3X4;
    }
    let c = cur.map(f64::from);
    let p = prev.map(f64::from);
    // Rigid inverse of cur = [R | t]: inv(cur) = [R^T | -R^T * t]
    let rt = [[c[0], c[4], c[8]], [c[1], c[5], c[9]], [c[2], c[6], c[10]]];
    let inv_t = [
        -(rt[0][0] * c[3] + rt[0][1] * c[7] + rt[0][2] * c[11]),
        -(rt[1][0] * c[3] + rt[1][1] * c[7] + rt[1][2] * c[11]),
        -(rt[2][0] * c[3] + rt[2][1] * c[7] + rt[2][2] * c[11]),
    ];
    let pr = [[p[0], p[1], p[2]], [p[4], p[5], p[6]], [p[8], p[9], p[10]]];
    let pt = [p[3], p[7], p[11]];

    let mut out = [0.0f32; 12];
    for row in 0..3 {
        for col in 0..3 {
            let val = pr[row][0] * rt[0][col] + pr[row][1] * rt[1][col] + pr[row][2] * rt[2][col];
            out[row * 4 + col] = val as f32;
        }
        let tr = pr[row][0] * inv_t[0] + pr[row][1] * inv_t[1] + pr[row][2] * inv_t[2] + pt[row];
        out[row * 4 + 3] = tr as f32;
    }
    out
}

/// Transform a local-space AABB by a 3×4 affine matrix (Arvo's tight corner/extent transform).
pub fn transform_aabb(
    local_min: [f32; 3],
    local_max: [f32; 3],
    m: [f32; 12],
) -> ([f32; 3], [f32; 3]) {
    let mut world_min = [m[3], m[7], m[11]];
    let mut world_max = [m[3], m[7], m[11]];
    for row in 0..3 {
        for col in 0..3 {
            let e = m[row * 4 + col];
            let a = e * local_min[col];
            let b = e * local_max[col];
            world_min[row] += a.min(b);
            world_max[row] += a.max(b);
        }
    }
    (world_min, world_max)
}

/// Encode a unit 3D normal into a packed 16×16-bit octahedral `u32` (matching WGSL `oct_decode_normal`).
#[inline]
pub fn oct_encode_normal(n: [f32; 3]) -> u32 {
    let l1 = n[0].abs() + n[1].abs() + n[2].abs();
    let (mut ox, mut oy) = if l1 > 1.0e-12 && l1.is_finite() {
        (n[0] / l1, n[1] / l1)
    } else {
        (0.0, 0.0)
    };
    if n[2] < 0.0 {
        let sx = if ox >= 0.0 { 1.0 } else { -1.0 };
        let sy = if oy >= 0.0 { 1.0 } else { -1.0 };
        let nx = (1.0 - oy.abs()) * sx;
        let ny = (1.0 - ox.abs()) * sy;
        ox = nx;
        oy = ny;
    }
    let ux = ((ox.clamp(-1.0, 1.0) * 0.5 + 0.5) * 65_535.0).round() as u32;
    let uy = ((oy.clamp(-1.0, 1.0) * 0.5 + 0.5) * 65_535.0).round() as u32;
    (ux & 0xffff) | ((uy & 0xffff) << 16)
}

/// Decode a packed 16×16-bit octahedral `u32` back into a unit 3D normal (mirrors WGSL).
#[inline]
pub fn oct_decode_normal(packed: u32) -> [f32; 3] {
    let fx = f32::from((packed & 0xffff) as u16) * (2.0 / 65_535.0) - 1.0;
    let fy = f32::from(((packed >> 16) & 0xffff) as u16) * (2.0 / 65_535.0) - 1.0;
    let mut x = fx;
    let mut y = fy;
    let z = 1.0 - fx.abs() - fy.abs();
    let t = (-z).max(0.0);
    x += if x >= 0.0 { -t } else { t };
    y += if y >= 0.0 { -t } else { t };
    normalize([x, y, z])
}

/// Deterministic world-to-pixel scale at the camera target so curved bands on shared definitions
/// tessellate identically across all occurrences and stay invariant across kinematic rotations.
fn pixels_per_world_unit(
    camera: &cadio_viewer::CameraState,
    viewport: cadio_viewer::Viewport,
) -> f32 {
    let h = viewport.height.max(1.0);
    let dist = camera.distance().max(1.0e-3);
    let half_span = if camera.projection() == cadio_viewer::Projection::Orthographic {
        // Match `CameraState` orthographic half-height (`distance * tan(fov_y / 2)`).
        (dist * (cadio_viewer::FIELD_OF_VIEW_Y * 0.5).tan()).max(1.0e-3)
    } else {
        (dist * (cadio_viewer::FIELD_OF_VIEW_Y * 0.5).tan()).max(1.0e-3)
    };
    h / (2.0 * half_span)
}

pub(super) fn definition_band_segments(band: &cadio_viewer::SceneBand, px_per_world: f32) -> usize {
    let across = band
        .low_radius
        .abs()
        .max(band.high_radius.abs())
        .max(1.0e-6);
    let by_pixels = ((across * px_per_world * band.span.abs()) / 4.0).ceil() as usize;
    let min_by_span = ((band.span.abs() / std::f32::consts::TAU) * 24.0).ceil() as usize;
    by_pixels.max(min_by_span).clamp(8, 256)
}

/// Deterministic fingerprint of resolved [`GpuMaterial`] parameters and per-instance material slots.
pub fn compute_materials_signature(materials: &[GpuMaterial], instance_mat_slots: &[u32]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x0100_0000_01b3);
    };
    mix(&mut h, materials.len() as u64);
    for mat in materials {
        for &byte in bytemuck::bytes_of(mat) {
            mix(&mut h, u64::from(byte));
        }
    }
    mix(&mut h, instance_mat_slots.len() as u64);
    for &slot in instance_mat_slots {
        mix(&mut h, u64::from(slot));
    }
    h
}

/// Resolve the [`GpuMaterial`] table and per-instance material indices for `rt_scene` and `style`.
pub fn resolve_scene_materials(
    rt_scene: &RtScene,
    style: &CaptureStyle,
) -> (Vec<GpuMaterial>, Vec<u32>, u64) {
    let mut materials = Vec::new();
    let mut slots: BTreeMap<String, u32> = BTreeMap::new();
    let default_name = style
        .material_override
        .as_deref()
        .unwrap_or_else(|| style.material.label());
    let default_idx = resolve_material_slot(default_name, style, &mut materials, &mut slots);
    let mut instance_mats = Vec::with_capacity(rt_scene.instances.len());
    for inst in &rt_scene.instances {
        let mat_idx = match style.entity_materials.get(inst.entity_id.as_str()) {
            Some(name) => resolve_material_slot(name, style, &mut materials, &mut slots),
            None => default_idx,
        };
        instance_mats.push(mat_idx);
    }
    let sig = compute_materials_signature(&materials, &instance_mats);
    (materials, instance_mats, sig)
}

impl InstancedSceneData {
    /// Tessellate only unique [`RtDefinition`]s once in local space and assemble per-instance
    /// metadata and tight world-space bounds.
    pub fn from_rt_scene(
        rt_scene: &RtScene,
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        style: &CaptureStyle,
    ) -> Self {
        Self::prepare(rt_scene, camera, viewport, style, |_, _| None)
    }

    /// Produce only missing meshes. Triangle offsets in instances refer to the final GPU
    /// layout, whereas the staging vectors contain a dense sequence of dirty ranges.
    pub(super) fn prepare(
        rt_scene: &RtScene,
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        style: &CaptureStyle,
        mut reuse: impl FnMut(&RtDefinition, f32) -> Option<DefinitionMeshRange>,
    ) -> Self {
        let mut uploads = Vec::with_capacity(rt_scene.definitions.len());
        let mut unique_triangle_count = 0;
        let (materials, instance_mats, materials_sig) = resolve_scene_materials(rt_scene, style);
        let px_per_world = pixels_per_world_unit(camera, viewport);

        let mut definitions = Vec::with_capacity(rt_scene.definitions.len());
        let mut def_id_to_slot = BTreeMap::new();
        let mut vertices: Vec<[f32; 3]> = Vec::new();
        let mut tri_geom: Vec<GpuTriGeom> = Vec::new();
        let mut tri_shade: Vec<GpuTriShade> = Vec::new();
        let mut entity_vertices: Vec<Vertex> = Vec::new();

        for (def_idx, def) in rt_scene.definitions.iter().enumerate() {
            def_id_to_slot.insert(def.definition_id, def_idx);
            if let Some(mut range) = reuse(def, px_per_world) {
                range.tri_offset = unique_triangle_count;
                unique_triangle_count += range.tri_count;
                definitions.push(range);
                uploads.push(None);
                continue;
            }
            uploads.push(Some(tri_geom.len()));
            entity_vertices.clear();
            let entity = def.local.as_ref();
            push_entity_faces(&mut entity_vertices, entity, def_idx as u32);
            for (piece, band) in entity.bands.iter().enumerate() {
                let owner = entity.band_owners.get(piece).copied().unwrap_or(piece);
                let segments = definition_band_segments(band, px_per_world);
                push_band(
                    &mut entity_vertices,
                    band,
                    pack(def_idx as u32, owner),
                    segments,
                );
            }
            if !entity.closed {
                let owned_len = entity_vertices.len();
                for idx in (0..owned_len).step_by(3) {
                    if idx + 2 >= owned_len {
                        break;
                    }
                    let v0 = entity_vertices[idx];
                    let v1 = entity_vertices[idx + 1];
                    let v2 = entity_vertices[idx + 2];
                    for vertex in [v0, v2, v1] {
                        entity_vertices.push(Vertex {
                            normal: [-vertex.normal[0], -vertex.normal[1], -vertex.normal[2]],
                            ..vertex
                        });
                    }
                }
            }

            let tri_offset = tri_geom.len() as u32;
            let mut local_min = [f32::INFINITY; 3];
            let mut local_max = [f32::NEG_INFINITY; 3];
            for chunk in entity_vertices.as_chunks::<3>().0 {
                if let Some(tri) = make_gpu_tri(
                    chunk[0].position,
                    chunk[1].position,
                    chunk[2].position,
                    chunk[0].normal,
                    chunk[1].normal,
                    chunk[2].normal,
                    0,
                ) {
                    let v0 = tri.v0;
                    let v1 = [v0[0] + tri.e1[0], v0[1] + tri.e1[1], v0[2] + tri.e1[2]];
                    let v2 = [v0[0] + tri.e2[0], v0[1] + tri.e2[1], v0[2] + tri.e2[2]];
                    for p in [v0, v1, v2] {
                        for axis in 0..3 {
                            local_min[axis] = local_min[axis].min(p[axis]);
                            local_max[axis] = local_max[axis].max(p[axis]);
                        }
                    }
                    vertices.push(v0);
                    vertices.push(v1);
                    vertices.push(v2);
                    let (g, s) = tri.split();
                    tri_geom.push(g);
                    tri_shade.push(s);
                }
            }
            let tri_count = (tri_geom.len() as u32).saturating_sub(tri_offset);
            if tri_count == 0 {
                local_min = [0.0; 3];
                local_max = [0.0; 3];
            }
            let tri_offset = unique_triangle_count;
            unique_triangle_count += tri_count;
            definitions.push(DefinitionMeshRange {
                definition_id: def.definition_id,
                tri_offset,
                tri_count,
                local_min,
                local_max,
            });
        }

        let mut instances = Vec::with_capacity(rt_scene.instances.len());
        let mut instance_def_slots = Vec::with_capacity(rt_scene.instances.len());
        let mut instance_entity_ids = Vec::with_capacity(rt_scene.instances.len());
        let mut instance_transforms = Vec::with_capacity(rt_scene.instances.len());
        let mut bounds_min = [f32::INFINITY; 3];
        let mut bounds_max = [f32::NEG_INFINITY; 3];
        let mut total_instanced_tris: u64 = 0;

        for (i, inst) in rt_scene.instances.iter().enumerate() {
            let Some(def_range) = definitions.get(inst.definition_index) else {
                continue;
            };
            if def_range.tri_count == 0 {
                continue;
            }
            let mat_idx = instance_mats.get(i).copied().unwrap_or(0);
            let (wmin, wmax) =
                transform_aabb(def_range.local_min, def_range.local_max, inst.transform);
            for axis in 0..3 {
                bounds_min[axis] = bounds_min[axis].min(wmin[axis]);
                bounds_max[axis] = bounds_max[axis].max(wmax[axis]);
            }
            total_instanced_tris =
                total_instanced_tris.saturating_add(u64::from(def_range.tri_count));
            instances.push(GpuInstance::new(
                def_range.tri_offset,
                def_range.tri_count,
                mat_idx,
                inst.body_id,
                inst.transform,
                IDENTITY_3X4,
            ));
            instance_def_slots.push(inst.definition_index);
            instance_entity_ids.push(inst.entity_id.clone());
            instance_transforms.push(inst.transform);
        }

        if !bounds_min[0].is_finite() {
            bounds_min = [0.0; 3];
            bounds_max = [0.0; 3];
        }
        let has_transmissive = materials
            .iter()
            .any(|m| m.transmission * (1.0 - m.metallic) > 0.01);
        let total_instanced_triangle_count = total_instanced_tris.min(u64::from(u32::MAX)) as u32;

        Self {
            uploads,
            #[cfg(not(target_arch = "wasm32"))]
            density: px_per_world,
            #[cfg(not(target_arch = "wasm32"))]
            sources: rt_scene
                .definitions
                .iter()
                .map(|d| d.local.clone())
                .collect(),
            definitions,
            def_id_to_slot,
            vertices,
            tri_geom,
            tri_shade,
            materials,
            materials_sig,
            instances,
            instance_def_slots,
            instance_entity_ids,
            instance_transforms,
            bounds_min,
            bounds_max,
            unique_triangle_count,
            total_instanced_triangle_count,
            has_transmissive,
        }
    }

    /// Flatten this instanced scene into a world-space CPU [`BvhScene`] on demand (used only when
    /// software Compute BVH is required, e.g. section planes or non-RT adapters).
    pub fn to_software_bvh(&self) -> BvhScene {
        debug_assert!(self.uploads.iter().all(Option::is_some));
        let mut raw_tris = Vec::with_capacity(self.total_instanced_triangle_count as usize);
        let xform_pt = |m: &[f32; 4], m1: &[f32; 4], m2: &[f32; 4], p: [f32; 3]| -> [f32; 3] {
            [
                m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3],
                m1[0] * p[0] + m1[1] * p[1] + m1[2] * p[2] + m1[3],
                m2[0] * p[0] + m2[1] * p[1] + m2[2] * p[2] + m2[3],
            ]
        };
        let xform_dir = |m: &[f32; 4], m1: &[f32; 4], m2: &[f32; 4], d: [f32; 3]| -> [f32; 3] {
            normalize([
                m[0] * d[0] + m[1] * d[1] + m[2] * d[2],
                m1[0] * d[0] + m1[1] * d[1] + m1[2] * d[2],
                m2[0] * d[0] + m2[1] * d[1] + m2[2] * d[2],
            ])
        };

        let mut materials = self.materials.clone();
        for (i, inst) in self.instances.iter().enumerate() {
            let mut material_index = inst.material_index;
            let mut mat = materials[material_index as usize];
            if (mat.maps[0] >= 0. || mat.surface_kind != 0.)
                && self.instance_transforms[i] != IDENTITY_3X4
            {
                mat.model = self.instance_transforms[i];
                material_index = materials.len() as u32;
                materials.push(mat);
            }
            let start = inst.tri_offset as usize;
            let end = start
                .saturating_add(inst.tri_count as usize)
                .min(self.tri_geom.len());
            for tri_idx in start..end {
                let g = self.tri_geom[tri_idx];
                let s = self.tri_shade[tri_idx];
                let v0 = xform_pt(&inst.model_row0, &inst.model_row1, &inst.model_row2, g.v0);
                let v1 = xform_pt(
                    &inst.model_row0,
                    &inst.model_row1,
                    &inst.model_row2,
                    [g.v0[0] + g.e1[0], g.v0[1] + g.e1[1], g.v0[2] + g.e1[2]],
                );
                let v2 = xform_pt(
                    &inst.model_row0,
                    &inst.model_row1,
                    &inst.model_row2,
                    [g.v0[0] + g.e2[0], g.v0[1] + g.e2[1], g.v0[2] + g.e2[2]],
                );
                let n0 = xform_dir(&inst.model_row0, &inst.model_row1, &inst.model_row2, s.n0);
                let n1 = xform_dir(&inst.model_row0, &inst.model_row1, &inst.model_row2, s.n1);
                let n2 = xform_dir(&inst.model_row0, &inst.model_row1, &inst.model_row2, s.n2);
                let e1 = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
                let e2 = [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]];
                let geom = cross(e1, e2);
                if dot(geom, geom) <= 1.0e-20 {
                    continue;
                }
                raw_tris.push(GpuTri {
                    v0,
                    material_index,
                    e1,
                    _pad1: 0,
                    e2,
                    _pad2: 0,
                    n0,
                    body_id: inst.body_id,
                    n1,
                    _pad4: 0,
                    n2,
                    _pad5: 0,
                });
            }
        }
        BvhScene::from_triangles(raw_tris, materials)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply_3x4(m: [f32; 12], p: [f32; 3]) -> [f32; 3] {
        [
            m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3],
            m[4] * p[0] + m[5] * p[1] + m[6] * p[2] + m[7],
            m[8] * p[0] + m[9] * p[1] + m[10] * p[2] + m[11],
        ]
    }

    #[test]
    fn resident_ranges_skip_staging_without_changing_triangle_addresses() {
        let mut driver = crate::session::driver::Driver::new();
        for width in [6, 8, 12] {
            driver
                .call("doc.create_body", serde_json::json!({"width":width}))
                .unwrap();
        }
        let scene = RtScene::from_flat(&driver.session().scene());
        let camera = cadio_viewer::CameraState::new(cadio_viewer::Vec3::ZERO, 100.);
        let vp = cadio_viewer::Viewport::new(120., 80.);
        let style = CaptureStyle::default();
        let full = InstancedSceneData::from_rt_scene(&scene, &camera, vp, &style);
        let dirty = full.definitions[1];
        let delta = InstancedSceneData::prepare(&scene, &camera, vp, &style, |d, _| {
            (d.definition_id != dirty.definition_id)
                .then(|| full.definitions[full.def_id_to_slot[&d.definition_id]])
        });
        assert_eq!(delta.uploads, [None, Some(0), None]);
        assert_eq!(delta.instances, full.instances);
        let first = dirty.tri_offset as usize * 3;
        assert!(first > 0 && dirty.tri_count > 0);
        assert_eq!(
            delta.vertices,
            full.vertices[first..first + dirty.tri_count as usize * 3]
        );
    }

    #[test]
    fn gpu_instance_size_and_alignment_match_wgsl() {
        assert_eq!(std::mem::size_of::<GpuInstance>(), 112);
        assert_eq!(std::mem::size_of::<GpuInstance>() % 16, 0);
    }

    #[test]
    fn oct_normal_roundtrip_is_accurate_across_sphere() {
        let samples = [
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
            normalize([0.3, -0.7, 0.65]),
            normalize([-0.8, 0.25, -0.54]),
            normalize([-0.15, -0.92, -0.36]),
            normalize([0.577, 0.577, 0.577]),
        ];
        for n in samples {
            let encoded = oct_encode_normal(n);
            let decoded = oct_decode_normal(encoded);
            let cos_err = dot(n, decoded);
            assert!(
                cos_err > 0.999_99,
                "oct roundtrip error too large for {n:?}: got {decoded:?}, dot={cos_err}"
            );
        }
    }

    #[test]
    fn rigid_cur_to_prev_recovers_exact_previous_world_position() {
        let prev_p = Placement::from_degrees(12.0, -5.0, 8.0, 25.0, -10.0, 15.0);
        let cur_p = Placement::from_degrees(18.5, 4.0, 8.0, 55.0, -10.0, 35.0);
        let prev_m = placement_to_transform_3x4(prev_p, [0.0; 3]);
        let cur_m = placement_to_transform_3x4(cur_p, [0.0; 3]);
        let delta = rigid_cur_to_prev(cur_m, prev_m);

        for local in [[0.0, 0.0, 0.0], [10.0, -3.5, 7.25], [-4.0, 12.0, -9.0]] {
            let prev_world = apply_3x4(prev_m, local);
            let cur_world = apply_3x4(cur_m, local);
            let mapped_prev = apply_3x4(delta, cur_world);
            for axis in 0..3 {
                assert!(
                    (mapped_prev[axis] - prev_world[axis]).abs() < 1.0e-4,
                    "axis {axis} mismatch: got {} expected {}",
                    mapped_prev[axis],
                    prev_world[axis]
                );
            }
        }

        assert_eq!(rigid_cur_to_prev(cur_m, cur_m), IDENTITY_3X4);
    }

    #[test]
    fn structure_signature_stays_stable_across_kinematic_transform_updates() {
        let local = Arc::new(cadio_viewer::SceneEntity {
            id: cadio_viewer::EntityId::new("def"),
            visible: true,
            emphasis: cadio_viewer::Emphasis::Normal,
            closed: true,
            faces: Vec::new(),
            face_owners: Vec::new(),
            face_normals: Vec::new(),
            face_axes: Vec::new(),
            edges: Vec::new(),
            bands: Vec::new(),
            band_owners: Vec::new(),
            edge_owners: Vec::new(),
        });
        let scene_a = RtScene {
            definitions: vec![RtDefinition {
                definition_id: 7,
                local: Arc::clone(&local),
            }],
            instances: vec![
                RtInstance {
                    entity_id: "piston#1".into(),
                    body_id: 1,
                    definition_index: 0,
                    transform: IDENTITY_3X4,
                },
                RtInstance {
                    entity_id: "piston#2".into(),
                    body_id: 2,
                    definition_index: 0,
                    transform: placement_to_transform_3x4(Placement::at(10.0, 0.0, 0.0), [0.0; 3]),
                },
            ],
        };
        let mut scene_b = scene_a.clone();
        scene_b.instances[1].transform = placement_to_transform_3x4(
            Placement::from_degrees(20.0, 5.0, 0.0, 45.0, 0.0, 0.0),
            [0.0; 3],
        );
        assert_eq!(scene_a.structure_signature(), scene_b.structure_signature());

        let mut scene_c = scene_a.clone();
        scene_c.definitions[0].definition_id = 8;
        assert_ne!(scene_a.structure_signature(), scene_c.structure_signature());
    }
}
