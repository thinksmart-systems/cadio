//! CPU binned SAH-BVH builder and GPU storage buffer layout for Studio RT path tracing.
//!
//! Flattens visible [`cadio_viewer::SceneEntity`] geometry (faces with smooth vertex normals and
//! curved cylinder/cone bands) into contiguous `bytemuck::Pod` storage buffers:
//! - [`GpuBvhNode`] (32 bytes, 16-byte aligned)
//! - [`GpuTriGeom`] (48 bytes, hot intersection geometry)
//! - [`GpuTriShade`] (48 bytes, cold shading normals + material index)
//! - [`GpuMaterial`] (144 bytes, 16-byte aligned)

use super::geometry::{cross, dot, normalize, push_band, push_entity_faces, sub};
use super::{MaterialPreset, Vertex, drawn, pack};
use std::sync::Arc;

/// Number of histogram bins evaluated per axis during binned SAH splitting.
const SAH_BINS: usize = 16;
/// Maximum triangles kept in a BVH leaf before attempting an SAH split.
const MAX_LEAF_TRIS: usize = 4;
/// Maximum BVH recursion depth (safely below the 32-entry GPU internal-node traversal stack).
const MAX_BVH_DEPTH: usize = 30;
/// Traversal cost relative to a single triangle intersection in SAH evaluation.
const TRAVERSAL_COST: f32 = 1.25;
const INTERSECTION_COST: f32 = 1.0;
/// Minimum subtree size to spawn a scoped worker thread during top-level BVH construction.
#[cfg(not(target_arch = "wasm32"))]
const PARALLEL_SPLIT_THRESHOLD: usize = 4_096;
/// Maximum top-level fork depth for deterministic parallel BVH building (up to 2^3 = 8 workers).
const PARALLEL_MAX_DEPTH: usize = 3;

/// Sentinel child index for an empty slot in [`GpuBvhNode2`] (used only when a scene has a single
/// root leaf with no sibling).
pub const BVH2_EMPTY: u32 = u32::MAX;

/// Cache-line-aligned (64-byte) Aila-Laine BVH2 internal node storing both child AABBs and leaf
/// metadata directly inside the parent.
///
/// Eliminates leaf nodes from the GPU node buffer, reduces traversal from 3 separate 32-byte node
/// loads per step to 1 cache-line load, and intersects leaves immediately without stack traffic.
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuBvhNode2 {
    pub left_min: [f32; 3],
    pub left_idx: u32,
    pub left_max: [f32; 3],
    pub left_count: u32,
    pub right_min: [f32; 3],
    pub right_idx: u32,
    pub right_max: [f32; 3],
    pub right_count: u32,
}

/// GPU-packed BVH node (32 bytes, internal CPU representation).
///
/// When `tri_count > 0`, this is a leaf node covering `triangles[left_or_first .. left_or_first + tri_count]`.
/// When `tri_count == 0`, this is an internal node whose left child is at `left_or_first` and
/// right child is at `left_or_first + 1`.
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuBvhNode {
    pub aabb_min: [f32; 3],
    pub left_or_first: u32,
    pub aabb_max: [f32; 3],
    pub tri_count: u32,
}

/// GPU-packed triangle with precomputed edges, smooth vertex normals, and material index (96 bytes).
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuTri {
    pub v0: [f32; 3],
    pub material_index: u32,
    pub e1: [f32; 3],
    pub _pad1: u32,
    pub e2: [f32; 3],
    pub _pad2: u32,
    pub n0: [f32; 3],
    pub body_id: u32,
    pub n1: [f32; 3],
    pub _pad4: u32,
    pub n2: [f32; 3],
    pub _pad5: u32,
}

/// Hot GPU intersection geometry split from shading attributes (48 bytes, 16-byte aligned).
///
/// Keeping intersection data at half the stride of [`GpuTri`] doubles cache density during
/// software BVH traversal and any-hit shadow tests while staying within 4 storage buffers.
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuTriGeom {
    pub v0: [f32; 3],
    pub _pad0: u32,
    pub e1: [f32; 3],
    pub _pad1: u32,
    pub e2: [f32; 3],
    pub _pad2: u32,
}

/// Cold GPU shading attributes loaded only once for the winning closest hit (48 bytes).
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuTriShade {
    pub n0: [f32; 3],
    pub material_index: u32,
    pub n1: [f32; 3],
    pub body_id: u32,
    pub n2: [f32; 3],
    /// Packed 16×16-bit octahedral geometric normal `normalize(cross(e1, e2))` so HW RT & ReSTIR
    /// passes can evaluate flat geometric normals without binding `tri_geom`.
    pub geom_n_oct: u32,
}

impl GpuTri {
    /// Split into hot intersection geometry and cold shading attributes.
    #[inline]
    pub fn split(&self) -> (GpuTriGeom, GpuTriShade) {
        let geom_n = normalize(cross(self.e1, self.e2));
        (
            GpuTriGeom {
                v0: self.v0,
                _pad0: 0,
                e1: self.e1,
                _pad1: 0,
                e2: self.e2,
                _pad2: 0,
            },
            GpuTriShade {
                n0: self.n0,
                material_index: self.material_index,
                n1: self.n1,
                body_id: self.body_id,
                n2: self.n2,
                geom_n_oct: super::pathtrace_instancing::oct_encode_normal(geom_n),
            },
        )
    }
}

/// Procedural triplanar micro-surface kind packed into [`GpuMaterial::surface_kind`].
pub const SURFACE_SMOOTH: f32 = 0.0;
pub const SURFACE_BRUSHED_METAL: f32 = 1.0;
pub const SURFACE_CARBON_FIBER: f32 = 2.0;
pub const SURFACE_CAST_IRON: f32 = 3.0;
pub const SURFACE_MACHINED_STEEL: f32 = 4.0;

/// GPU-packed physically-based OpenPBR / Principled BSDF v2 material parameters (144 bytes).
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuMaterial {
    pub base_color: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
    pub ior: f32,
    pub transmission: f32,
    pub surface_kind: f32,
    pub attenuation_color: [f32; 3],
    pub attenuation_distance: f32,
    pub coat: f32,
    pub coat_roughness: f32,
    pub thin_walled: f32,
    pub _pad: f32,
    /// Texture layer (-1 for procedural), tiles per world unit, normal strength, Y sign.
    pub maps: [f32; 4],
    /// Linear emitted radiance and millimetres per world unit.
    pub emission_mm: [f32; 4],
    /// Object to world for flattened software occurrences. Hardware uses its instance table.
    pub model: [f32; 12],
}

impl GpuMaterial {
    /// Convert a built-in [`MaterialPreset`] into physically-based linear path-tracing parameters.
    pub fn from_preset(preset: MaterialPreset) -> Self {
        let ([r, g, b, roughness], metallic) = preset.studio_uniforms();
        let diel = preset.dielectric_params();
        // Textured dark presets carry their true dark linear albedo in their texture maps,
        // so calibrate their scalar RT albedo to match the textured dark studio appearance.
        let (base_color, metallic, roughness) = match preset {
            MaterialPreset::AnodizedBlack => ([0.028, 0.030, 0.034], 0.85, 0.34),
            MaterialPreset::CarbonFiber => ([0.025, 0.027, 0.031], 0.14, 0.26),
            MaterialPreset::RubberGrip => ([0.018, 0.019, 0.021], 0.0, 0.84),
            MaterialPreset::CastIron => ([0.048, 0.050, 0.055], 0.82, 0.58),
            MaterialPreset::MatteAbs => ([0.055, 0.060, 0.068], 0.0, 0.58),
            MaterialPreset::ClearAcrylic => ([0.95, 0.97, 0.99], 0.0, 0.03),
            MaterialPreset::FrostedAcrylic => ([0.93, 0.96, 0.99], 0.0, 0.32),
            MaterialPreset::Glass => ([0.96, 0.98, 0.97], 0.0, 0.02),
            MaterialPreset::FrostedGlass => ([0.94, 0.97, 0.96], 0.0, 0.28),
            MaterialPreset::TintedGlass => ([0.92, 0.98, 0.96], 0.0, 0.03),
            _ => ([r, g, b], metallic, roughness),
        };
        let surface_kind = match preset {
            MaterialPreset::BrushedAluminum => SURFACE_BRUSHED_METAL,
            MaterialPreset::CarbonFiber => SURFACE_CARBON_FIBER,
            MaterialPreset::CastIron => SURFACE_CAST_IRON,
            MaterialPreset::ChromeSteel | MaterialPreset::KnurledSteel => SURFACE_MACHINED_STEEL,
            _ => SURFACE_SMOOTH,
        };
        Self {
            base_color,
            metallic: metallic.clamp(0.0, 1.0),
            roughness: roughness.clamp(0.015, 1.0),
            ior: diel.ior.clamp(1.0, 3.0),
            transmission: diel.transmission.clamp(0.0, 1.0),
            surface_kind,
            attenuation_color: [
                diel.attenuation_color[0].clamp(1.0e-4, 1.0),
                diel.attenuation_color[1].clamp(1.0e-4, 1.0),
                diel.attenuation_color[2].clamp(1.0e-4, 1.0),
            ],
            attenuation_distance: diel.attenuation_distance.max(1.0e-3),
            coat: diel.coat.clamp(0.0, 1.0),
            coat_roughness: diel.coat_roughness.clamp(0.015, 1.0),
            thin_walled: if diel.thin_walled { 1.0 } else { 0.0 },
            _pad: 0.0,
            maps: [-1., 0., 0., 0.],
            emission_mm: [0., 0., 0., 1.],
            model: super::pathtrace_instancing::IDENTITY_3X4,
        }
    }
}

/// Flattened CPU SAH-BVH ready for GPU upload or CPU ray intersection testing.
#[derive(Clone, Debug)]
pub struct BvhScene {
    pub nodes: Vec<GpuBvhNode>,
    pub triangles: Vec<GpuTri>,
    pub materials: Vec<GpuMaterial>,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub triangle_count: u32,
}

/// Result of a CPU ray-BVH intersection query.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BvhHit {
    pub t: f32,
    pub tri_index: usize,
    pub u: f32,
    pub v: f32,
    pub normal: [f32; 3],
    pub material_index: u32,
}

#[derive(Clone, Copy, Debug)]
struct Aabb {
    min: [f32; 3],
    max: [f32; 3],
}

impl Aabb {
    fn empty() -> Self {
        Self {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        }
    }

    fn grow_point(&mut self, p: [f32; 3]) {
        self.min[0] = self.min[0].min(p[0]);
        self.min[1] = self.min[1].min(p[1]);
        self.min[2] = self.min[2].min(p[2]);
        self.max[0] = self.max[0].max(p[0]);
        self.max[1] = self.max[1].max(p[1]);
        self.max[2] = self.max[2].max(p[2]);
    }

    fn grow_aabb(&mut self, other: &Self) {
        if other.is_empty() {
            return;
        }
        self.grow_point(other.min);
        self.grow_point(other.max);
    }

    fn is_empty(&self) -> bool {
        self.min[0] > self.max[0] || self.min[1] > self.max[1] || self.min[2] > self.max[2]
    }

    fn surface_area(&self) -> f32 {
        if self.is_empty() {
            return 0.0;
        }
        let dx = (self.max[0] - self.min[0]).max(0.0);
        let dy = (self.max[1] - self.min[1]).max(0.0);
        let dz = (self.max[2] - self.min[2]).max(0.0);
        2.0 * (dx * dy + dy * dz + dz * dx)
    }
}

#[derive(Clone, Copy)]
struct BuildTri {
    tri_index: u32,
    bounds: Aabb,
    centroid: [f32; 3],
}

#[derive(Clone, Copy)]
struct SahBin {
    bounds: Aabb,
    count: usize,
}

impl SahBin {
    fn empty() -> Self {
        Self {
            bounds: Aabb::empty(),
            count: 0,
        }
    }
}

impl BvhScene {
    /// Build a binned SAH-BVH from visible [`cadio_viewer::SceneEntity`] geometry and studio materials.
    pub fn from_scene(
        scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        style: &crate::session::CaptureStyle,
    ) -> Self {
        Self::from_scene_iter(scene.iter().filter(|e| drawn(e)), camera, viewport, style)
    }

    /// Build a binned SAH-BVH directly from shared `Arc<SceneEntity>` entries without cloning.
    pub fn from_scene_shared(
        scene: &[Arc<cadio_viewer::SceneEntity>],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        style: &crate::session::CaptureStyle,
    ) -> Self {
        Self::from_scene_iter(
            scene.iter().map(Arc::as_ref).filter(|e| drawn(e)),
            camera,
            viewport,
            style,
        )
    }

    fn from_scene_iter<'a>(
        drawn_entities: impl Iterator<Item = &'a cadio_viewer::SceneEntity>,
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        style: &crate::session::CaptureStyle,
    ) -> Self {
        let mut materials = Vec::new();
        let mut material_slots: std::collections::BTreeMap<String, u32> =
            std::collections::BTreeMap::new();

        let default_name = style
            .material_override
            .as_deref()
            .unwrap_or_else(|| style.material.label());
        let default_mat_idx =
            resolve_material_slot(default_name, style, &mut materials, &mut material_slots);

        let mut raw_tris = Vec::new();
        let mut entity_vertices: Vec<Vertex> = Vec::new();

        for (visible, entity) in drawn_entities.enumerate() {
            let visible = visible as u32;
            entity_vertices.clear();
            push_entity_faces(&mut entity_vertices, entity, visible);
            for (piece, band) in entity.bands.iter().enumerate() {
                let owner = entity.band_owners.get(piece).copied().unwrap_or(piece);
                // Smooth-shaded GPU radial normals keep sub-pixel silhouette accuracy without
                // forcing 360 flat-shaded chords per tiny bolt or cooling fin.
                let segments = band.gpu_segments(camera, viewport);
                push_band(&mut entity_vertices, band, pack(visible, owner), segments);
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

            let entity_key = entity.id.as_str();
            let mat_idx = match style.entity_materials.get(entity_key) {
                Some(name) => {
                    resolve_material_slot(name, style, &mut materials, &mut material_slots)
                }
                None => default_mat_idx,
            };

            let body_id = visible.saturating_add(1);
            for chunk in entity_vertices.as_chunks::<3>().0 {
                if let Some(mut tri) = make_gpu_tri(
                    chunk[0].position,
                    chunk[1].position,
                    chunk[2].position,
                    chunk[0].normal,
                    chunk[1].normal,
                    chunk[2].normal,
                    mat_idx,
                ) {
                    tri.body_id = body_id;
                    raw_tris.push(tri);
                }
            }
        }

        Self::from_triangles(raw_tris, materials)
    }

    /// Pack the binary SAH-BVH into cache-line-aligned 64-byte [`GpuBvhNode2`] internal nodes
    /// storing both child AABBs and leaf ranges directly in each parent.
    pub fn pack_bvh2(&self) -> Vec<GpuBvhNode2> {
        let empty_node = GpuBvhNode2 {
            left_min: [0.0; 3],
            left_idx: BVH2_EMPTY,
            left_max: [0.0; 3],
            left_count: 0,
            right_min: [0.0; 3],
            right_idx: BVH2_EMPTY,
            right_max: [0.0; 3],
            right_count: 0,
        };
        if self.triangle_count == 0 || self.nodes.is_empty() {
            return vec![empty_node];
        }
        let root = self.nodes[0];
        if root.tri_count > 0 {
            return vec![GpuBvhNode2 {
                left_min: root.aabb_min,
                left_idx: root.left_or_first,
                left_max: root.aabb_max,
                left_count: root.tri_count,
                ..empty_node
            }];
        }

        let mut wide_map = vec![BVH2_EMPTY; self.nodes.len()];
        let mut internal_indices = Vec::with_capacity(self.nodes.len() / 2 + 1);
        for (idx, node) in self.nodes.iter().enumerate() {
            if node.tri_count == 0 {
                wide_map[idx] = internal_indices.len() as u32;
                internal_indices.push(idx);
            }
        }

        let mut wide = Vec::with_capacity(internal_indices.len());
        for orig_idx in internal_indices {
            let node = self.nodes[orig_idx];
            let l_orig = node.left_or_first as usize;
            let r_orig = l_orig + 1;
            let pack_child = |child_idx: usize| -> ([f32; 3], u32, [f32; 3], u32) {
                let Some(child) = self.nodes.get(child_idx) else {
                    return ([0.0; 3], BVH2_EMPTY, [0.0; 3], 0);
                };
                if child.tri_count > 0 {
                    (
                        child.aabb_min,
                        child.left_or_first,
                        child.aabb_max,
                        child.tri_count,
                    )
                } else {
                    (child.aabb_min, wide_map[child_idx], child.aabb_max, 0)
                }
            };
            let (left_min, left_idx, left_max, left_count) = pack_child(l_orig);
            let (right_min, right_idx, right_max, right_count) = pack_child(r_orig);
            wide.push(GpuBvhNode2 {
                left_min,
                left_idx,
                left_max,
                left_count,
                right_min,
                right_idx,
                right_max,
                right_count,
            });
        }
        wide
    }

    /// Whether any material in this scene transmits light (`transmission * (1 - metallic) > 0.01`).
    ///
    /// When `false`, shadow rays can terminate immediately on the very first opaque intersection
    /// without sorting hits or loading shading/material buffers.
    pub fn has_transmissive_materials(&self) -> bool {
        self.materials
            .iter()
            .any(|m| m.transmission * (1.0 - m.metallic) > 0.01)
    }

    /// Build a binned SAH-BVH directly from pre-flattened triangles and materials.
    pub fn from_triangles(triangles: Vec<GpuTri>, mut materials: Vec<GpuMaterial>) -> Self {
        if materials.is_empty() {
            materials.push(GpuMaterial::from_preset(MaterialPreset::default()));
        }

        let mut build_tris: Vec<BuildTri> = Vec::with_capacity(triangles.len());
        let mut scene_bounds = Aabb::empty();
        for (idx, tri) in triangles.iter().enumerate() {
            let v0 = tri.v0;
            let v1 = [v0[0] + tri.e1[0], v0[1] + tri.e1[1], v0[2] + tri.e1[2]];
            let v2 = [v0[0] + tri.e2[0], v0[1] + tri.e2[1], v0[2] + tri.e2[2]];
            let mut bounds = Aabb::empty();
            bounds.grow_point(v0);
            bounds.grow_point(v1);
            bounds.grow_point(v2);
            scene_bounds.grow_aabb(&bounds);
            let centroid = [
                (v0[0] + v1[0] + v2[0]) * (1.0 / 3.0),
                (v0[1] + v1[1] + v2[1]) * (1.0 / 3.0),
                (v0[2] + v1[2] + v2[2]) * (1.0 / 3.0),
            ];
            build_tris.push(BuildTri {
                tri_index: idx as u32,
                bounds,
                centroid,
            });
        }

        let triangle_count = build_tris.len() as u32;
        if build_tris.is_empty() {
            return Self {
                nodes: vec![GpuBvhNode {
                    aabb_min: [0.0; 3],
                    left_or_first: 0,
                    aabb_max: [0.0; 3],
                    tri_count: 0,
                }],
                triangles: vec![GpuTri {
                    v0: [0.0; 3],
                    material_index: 0,
                    e1: [0.0; 3],
                    _pad1: 0,
                    e2: [0.0; 3],
                    _pad2: 0,
                    n0: [0.0, 1.0, 0.0],
                    body_id: 0,
                    n1: [0.0, 1.0, 0.0],
                    _pad4: 0,
                    n2: [0.0, 1.0, 0.0],
                    _pad5: 0,
                }],
                materials,
                bounds_min: [0.0; 3],
                bounds_max: [0.0; 3],
                triangle_count: 0,
            };
        }

        let nodes = build_bvh_nodes(&mut build_tris, PARALLEL_MAX_DEPTH);
        let ordered_triangles = build_tris
            .iter()
            .map(|bt| triangles[bt.tri_index as usize])
            .collect();
        Self {
            nodes,
            triangles: ordered_triangles,
            materials,
            bounds_min: scene_bounds.min,
            bounds_max: scene_bounds.max,
            triangle_count,
        }
    }

    /// Test whether a ray hits *any* triangle in `[t_min, t_max]` (early-exit occlusion query).
    pub fn intersect_occluded(
        &self,
        origin: [f32; 3],
        dir: [f32; 3],
        t_min: f32,
        t_max: f32,
    ) -> bool {
        if self.triangle_count == 0 || self.nodes.is_empty() {
            return false;
        }
        let inv_dir = [safe_inv(dir[0]), safe_inv(dir[1]), safe_inv(dir[2])];
        if ray_aabb_hit(
            origin,
            inv_dir,
            self.nodes[0].aabb_min,
            self.nodes[0].aabb_max,
            t_min,
            t_max,
        )
        .is_none()
        {
            return false;
        }

        let mut stack = [0u32; 64];
        let mut stack_ptr = 0usize;
        let mut cur_idx = 0usize;
        loop {
            let node = self.nodes[cur_idx];
            if node.tri_count > 0 {
                let first = node.left_or_first as usize;
                let end = (first + node.tri_count as usize).min(self.triangles.len());
                for tri in &self.triangles[first..end] {
                    if intersect_triangle(origin, dir, tri, t_min, t_max).is_some() {
                        return true;
                    }
                }
            } else {
                let left_idx = node.left_or_first as usize;
                let right_idx = left_idx + 1;
                if right_idx < self.nodes.len() {
                    let hit_left = ray_aabb_hit(
                        origin,
                        inv_dir,
                        self.nodes[left_idx].aabb_min,
                        self.nodes[left_idx].aabb_max,
                        t_min,
                        t_max,
                    )
                    .is_some();
                    let hit_right = ray_aabb_hit(
                        origin,
                        inv_dir,
                        self.nodes[right_idx].aabb_min,
                        self.nodes[right_idx].aabb_max,
                        t_min,
                        t_max,
                    )
                    .is_some();
                    match (hit_left, hit_right) {
                        (true, true) => {
                            if stack_ptr < stack.len() {
                                stack[stack_ptr] = right_idx as u32;
                                stack_ptr += 1;
                            }
                            cur_idx = left_idx;
                            continue;
                        }
                        (true, false) => {
                            cur_idx = left_idx;
                            continue;
                        }
                        (false, true) => {
                            cur_idx = right_idx;
                            continue;
                        }
                        (false, false) => {}
                    }
                }
            }
            if stack_ptr == 0 {
                return false;
            }
            stack_ptr -= 1;
            cur_idx = stack[stack_ptr] as usize;
        }
    }

    /// Intersect a ray with this BVH on the CPU (matching the GPU traversal algorithm).
    pub fn intersect_ray(
        &self,
        origin: [f32; 3],
        dir: [f32; 3],
        t_min: f32,
        t_max: f32,
    ) -> Option<BvhHit> {
        if self.triangle_count == 0 || self.nodes.is_empty() {
            return None;
        }
        let inv_dir = [safe_inv(dir[0]), safe_inv(dir[1]), safe_inv(dir[2])];

        let mut best_t = t_max;
        let mut best_hit: Option<BvhHit> = None;

        let mut stack = [0u32; 64];
        let mut stack_ptr = 0usize;
        if ray_aabb_hit(
            origin,
            inv_dir,
            self.nodes[0].aabb_min,
            self.nodes[0].aabb_max,
            t_min,
            best_t,
        )
        .is_some()
        {
            stack[0] = 0;
            stack_ptr = 1;
        }

        while stack_ptr > 0 {
            stack_ptr -= 1;
            let node = self.nodes[stack[stack_ptr] as usize];
            if node.tri_count > 0 {
                let first = node.left_or_first as usize;
                let end = (first + node.tri_count as usize).min(self.triangles.len());
                for (tri_idx, tri) in self.triangles[first..end].iter().enumerate() {
                    if let Some((t, u, v)) = intersect_triangle(origin, dir, tri, t_min, best_t) {
                        best_t = t;
                        let w = 1.0 - u - v;
                        let n = normalize([
                            tri.n0[0] * w + tri.n1[0] * u + tri.n2[0] * v,
                            tri.n0[1] * w + tri.n1[1] * u + tri.n2[1] * v,
                            tri.n0[2] * w + tri.n1[2] * u + tri.n2[2] * v,
                        ]);
                        best_hit = Some(BvhHit {
                            t,
                            tri_index: first + tri_idx,
                            u,
                            v,
                            normal: n,
                            material_index: tri.material_index,
                        });
                    }
                }
            } else {
                let left_idx = node.left_or_first as usize;
                let right_idx = left_idx + 1;
                if right_idx >= self.nodes.len() {
                    continue;
                }
                let t_left = ray_aabb_hit(
                    origin,
                    inv_dir,
                    self.nodes[left_idx].aabb_min,
                    self.nodes[left_idx].aabb_max,
                    t_min,
                    best_t,
                );
                let t_right = ray_aabb_hit(
                    origin,
                    inv_dir,
                    self.nodes[right_idx].aabb_min,
                    self.nodes[right_idx].aabb_max,
                    t_min,
                    best_t,
                );
                match (t_left, t_right) {
                    (Some(tl), Some(tr)) => {
                        let (near, far) = if tl <= tr {
                            (left_idx as u32, right_idx as u32)
                        } else {
                            (right_idx as u32, left_idx as u32)
                        };
                        if stack_ptr + 2 <= stack.len() {
                            stack[stack_ptr] = far;
                            stack[stack_ptr + 1] = near;
                            stack_ptr += 2;
                        }
                    }
                    (Some(_), None) => {
                        if stack_ptr < stack.len() {
                            stack[stack_ptr] = left_idx as u32;
                            stack_ptr += 1;
                        }
                    }
                    (None, Some(_)) => {
                        if stack_ptr < stack.len() {
                            stack[stack_ptr] = right_idx as u32;
                            stack_ptr += 1;
                        }
                    }
                    (None, None) => {}
                }
            }
        }
        best_hit
    }
}

pub(super) fn resolve_material_slot(
    name: &str,
    style: &crate::session::CaptureStyle,
    materials: &mut Vec<GpuMaterial>,
    slots: &mut std::collections::BTreeMap<String, u32>,
) -> u32 {
    let key = name.trim().to_ascii_lowercase();
    if let Some(&slot) = slots.get(&key) {
        return slot;
    }
    let mut mat = if let Some(preset) = MaterialPreset::parse(&key) {
        GpuMaterial::from_preset(preset)
    } else if let Some((layer, (_, loaded))) = style
        .pbr_packs
        .iter()
        .enumerate()
        .find(|(_, (k, _))| **k == key)
    {
        let pack = &loaded.pack;
        let [r, g, b] = pack.emission;
        GpuMaterial {
            base_color: pack.base_tint.map(|c| c.clamp(0., 1.)),
            metallic: pack.metallic.clamp(0., 1.),
            roughness: pack.roughness_scale.clamp(0.05, 2.),
            maps: [
                layer as f32,
                1. / pack.tile_mm.max(0.001),
                pack.normal_strength.clamp(0., 2.),
                if pack.flip_normal_y { -1. } else { 1. },
            ],
            emission_mm: [r, g, b, 1.],
            ..GpuMaterial::from_preset(MaterialPreset::Clay)
        }
    } else {
        GpuMaterial::from_preset(MaterialPreset::default())
    };
    let unit_scale_mm = if style.unit_scale_mm.is_finite() && style.unit_scale_mm > 0.0 {
        style.unit_scale_mm
    } else {
        1.0
    };
    mat.maps[1] *= unit_scale_mm;
    mat.emission_mm[3] = unit_scale_mm;
    mat.attenuation_distance = (mat.attenuation_distance / unit_scale_mm).max(1.0e-5);
    let slot = materials.len() as u32;
    materials.push(mat);
    slots.insert(key, slot);
    slot
}

pub(super) fn make_gpu_tri(
    v0: [f32; 3],
    v1: [f32; 3],
    v2: [f32; 3],
    n0: [f32; 3],
    n1: [f32; 3],
    n2: [f32; 3],
    material_index: u32,
) -> Option<GpuTri> {
    if !v0
        .iter()
        .chain(v1.iter())
        .chain(v2.iter())
        .all(|x| x.is_finite())
    {
        return None;
    }
    let e1 = sub(v1, v0);
    let e2 = sub(v2, v0);
    let geom = cross(e1, e2);
    if dot(geom, geom) <= 1.0e-20 {
        return None;
    }
    let fallback = normalize(geom);
    let fix_normal = |n: [f32; 3]| -> [f32; 3] {
        if n.iter().all(|x| x.is_finite()) && dot(n, n) > 1.0e-12 {
            normalize(n)
        } else {
            fallback
        }
    };
    Some(GpuTri {
        v0,
        material_index,
        e1,
        _pad1: 0,
        e2,
        _pad2: 0,
        n0: fix_normal(n0),
        body_id: 0,
        n1: fix_normal(n1),
        _pad4: 0,
        n2: fix_normal(n2),
        _pad5: 0,
    })
}

fn build_bvh_nodes(tris: &mut [BuildTri], par_budget: usize) -> Vec<GpuBvhNode> {
    let mut nodes = Vec::with_capacity(tris.len().saturating_mul(2).max(1));
    nodes.push(GpuBvhNode {
        aabb_min: [0.0; 3],
        left_or_first: 0,
        aabb_max: [0.0; 3],
        tri_count: 0,
    });
    subdivide_slice(0, 0, tris, 0, par_budget, &mut nodes);
    nodes
}

#[cfg(not(target_arch = "wasm32"))]
fn stitch_subtree(nodes: &mut Vec<GpuBvhNode>, slot_idx: usize, mut subtree: Vec<GpuBvhNode>) {
    if subtree.is_empty() {
        return;
    }
    let tail_start = nodes.len();
    let shift = tail_start.saturating_sub(1) as u32;
    for node in &mut subtree {
        if node.tri_count == 0 {
            node.left_or_first = node.left_or_first.saturating_add(shift);
        }
    }
    nodes[slot_idx] = subtree[0];
    nodes.extend_from_slice(&subtree[1..]);
}

fn find_sah_split(slice: &mut [BuildTri], depth: usize) -> (Aabb, Option<usize>) {
    let count = slice.len();
    let mut node_bounds = Aabb::empty();
    let mut centroid_bounds = Aabb::empty();
    for bt in slice.iter() {
        node_bounds.grow_aabb(&bt.bounds);
        centroid_bounds.grow_point(bt.centroid);
    }

    if count <= MAX_LEAF_TRIS || depth >= MAX_BVH_DEPTH {
        return (node_bounds, None);
    }

    let parent_area = node_bounds.surface_area();
    if parent_area <= 1.0e-16 {
        return (node_bounds, None);
    }

    let leaf_cost = INTERSECTION_COST * (count as f32);
    let mut best_cost = leaf_cost;
    let mut best_axis = None;
    let mut best_split_pos = 0.0f32;

    for axis in 0..3 {
        let c_min = centroid_bounds.min[axis];
        let c_max = centroid_bounds.max[axis];
        let extent = c_max - c_min;
        if extent <= 1.0e-7 {
            continue;
        }

        let mut bins = [SahBin::empty(); SAH_BINS];
        let scale = (SAH_BINS as f32) / extent;
        for bt in slice.iter() {
            let b = (((bt.centroid[axis] - c_min) * scale) as usize).min(SAH_BINS - 1);
            bins[b].count += 1;
            bins[b].bounds.grow_aabb(&bt.bounds);
        }

        let mut left_area = [0.0f32; SAH_BINS - 1];
        let mut left_count = [0usize; SAH_BINS - 1];
        let mut left_box = Aabb::empty();
        let mut left_sum = 0usize;
        for i in 0..(SAH_BINS - 1) {
            left_sum += bins[i].count;
            left_box.grow_aabb(&bins[i].bounds);
            left_count[i] = left_sum;
            left_area[i] = left_box.surface_area();
        }

        let mut right_box = Aabb::empty();
        let mut right_sum = 0usize;
        for i in (0..(SAH_BINS - 1)).rev() {
            right_sum += bins[i + 1].count;
            right_box.grow_aabb(&bins[i + 1].bounds);
            if left_count[i] == 0 || right_sum == 0 {
                continue;
            }
            let cost = TRAVERSAL_COST
                + INTERSECTION_COST
                    * (left_area[i] * (left_count[i] as f32)
                        + right_box.surface_area() * (right_sum as f32))
                    / parent_area;
            if cost < best_cost {
                best_cost = cost;
                best_axis = Some(axis);
                best_split_pos = c_min + ((i + 1) as f32) * (extent / (SAH_BINS as f32));
            }
        }
    }

    let Some(axis) = best_axis else {
        return (node_bounds, None);
    };

    let mut mid_rel = partition_in_place(slice, |bt| bt.centroid[axis] < best_split_pos);
    if mid_rel == 0 || mid_rel == count {
        // Fallback to median split if numerical precision grouped all centroids on one side.
        slice.sort_by(|a, b| a.centroid[axis].total_cmp(&b.centroid[axis]));
        mid_rel = count / 2;
    }
    (node_bounds, Some(mid_rel))
}

fn subdivide_slice(
    node_idx: usize,
    global_first: usize,
    slice: &mut [BuildTri],
    depth: usize,
    par_budget: usize,
    nodes: &mut Vec<GpuBvhNode>,
) {
    let count = slice.len();
    let (node_bounds, split) = find_sah_split(slice, depth);
    nodes[node_idx].aabb_min = node_bounds.min;
    nodes[node_idx].aabb_max = node_bounds.max;
    nodes[node_idx].left_or_first = global_first as u32;
    nodes[node_idx].tri_count = count as u32;

    let Some(mid_rel) = split else {
        return;
    };

    let left_child_idx = nodes.len();
    let right_child_idx = left_child_idx + 1;
    nodes.push(GpuBvhNode {
        aabb_min: [0.0; 3],
        left_or_first: 0,
        aabb_max: [0.0; 3],
        tri_count: 0,
    });
    nodes.push(GpuBvhNode {
        aabb_min: [0.0; 3],
        left_or_first: 0,
        aabb_max: [0.0; 3],
        tri_count: 0,
    });

    nodes[node_idx].left_or_first = left_child_idx as u32;
    nodes[node_idx].tri_count = 0;

    let (left_slice, right_slice) = slice.split_at_mut(mid_rel);
    #[cfg(not(target_arch = "wasm32"))]
    if par_budget > 0
        && left_slice.len() >= PARALLEL_SPLIT_THRESHOLD
        && right_slice.len() >= PARALLEL_SPLIT_THRESHOLD
    {
        let next_budget = par_budget - 1;
        let (left_sub, right_sub_opt) = std::thread::scope(|scope| {
            let right_handle = scope.spawn(|| {
                let mut sub = Vec::with_capacity(right_slice.len().saturating_mul(2).max(1));
                sub.push(GpuBvhNode {
                    aabb_min: [0.0; 3],
                    left_or_first: 0,
                    aabb_max: [0.0; 3],
                    tri_count: 0,
                });
                subdivide_slice(
                    0,
                    global_first + mid_rel,
                    right_slice,
                    depth + 1,
                    next_budget,
                    &mut sub,
                );
                sub
            });
            let mut left_sub = Vec::with_capacity(left_slice.len().saturating_mul(2).max(1));
            left_sub.push(GpuBvhNode {
                aabb_min: [0.0; 3],
                left_or_first: 0,
                aabb_max: [0.0; 3],
                tri_count: 0,
            });
            subdivide_slice(
                0,
                global_first,
                left_slice,
                depth + 1,
                next_budget,
                &mut left_sub,
            );
            (left_sub, right_handle.join().ok())
        });
        stitch_subtree(nodes, left_child_idx, left_sub);
        if let Some(right_sub) = right_sub_opt {
            stitch_subtree(nodes, right_child_idx, right_sub);
        } else {
            subdivide_slice(
                right_child_idx,
                global_first + mid_rel,
                right_slice,
                depth + 1,
                0,
                nodes,
            );
        }
        return;
    }
    #[cfg(target_arch = "wasm32")]
    let _ = par_budget;

    subdivide_slice(
        left_child_idx,
        global_first,
        left_slice,
        depth + 1,
        0,
        nodes,
    );
    subdivide_slice(
        right_child_idx,
        global_first + mid_rel,
        right_slice,
        depth + 1,
        0,
        nodes,
    );
}

fn partition_in_place<T>(slice: &mut [T], mut predicate: impl FnMut(&T) -> bool) -> usize {
    let mut left = 0usize;
    let mut right = slice.len();
    while left < right {
        if predicate(&slice[left]) {
            left += 1;
        } else {
            right -= 1;
            slice.swap(left, right);
        }
    }
    left
}

fn safe_inv(v: f32) -> f32 {
    if v.abs() < 1.0e-12 {
        if v.is_sign_negative() {
            -1.0e12
        } else {
            1.0e12
        }
    } else {
        1.0 / v
    }
}

fn ray_aabb_hit(
    origin: [f32; 3],
    inv_dir: [f32; 3],
    bmin: [f32; 3],
    bmax: [f32; 3],
    t_min: f32,
    t_max: f32,
) -> Option<f32> {
    let mut t0 = t_min;
    let mut t1 = t_max;
    for i in 0..3 {
        let a = (bmin[i] - origin[i]) * inv_dir[i];
        let b = (bmax[i] - origin[i]) * inv_dir[i];
        let near = a.min(b);
        let far = a.max(b);
        t0 = t0.max(near);
        t1 = t1.min(far);
        if t1 < t0 {
            return None;
        }
    }
    Some(t0)
}

fn intersect_triangle(
    origin: [f32; 3],
    dir: [f32; 3],
    tri: &GpuTri,
    t_min: f32,
    t_max: f32,
) -> Option<(f32, f32, f32)> {
    let pvec = cross(dir, tri.e2);
    let det = dot(tri.e1, pvec);
    if det.abs() < 1.0e-9 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = sub(origin, tri.v0);
    let u = dot(tvec, pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = cross(tvec, tri.e1);
    let v = dot(dir, qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(tri.e2, qvec) * inv_det;
    if t >= t_min && t <= t_max {
        Some((t, u, v))
    } else {
        None
    }
}

#[cfg(test)]
#[path = "bvh_tests.rs"]
mod tests;
