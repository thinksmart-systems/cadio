//! CPU binned SAH-BVH builder and GPU storage buffer layout for Studio RT path tracing.
//!
//! Flattens visible [`cadio_viewer::SceneEntity`] geometry (faces with smooth vertex normals and
//! curved cylinder/cone bands) into contiguous `bytemuck::Pod` storage buffers:
//! - [`GpuBvhNode`] (32 bytes, 16-byte aligned)
//! - [`GpuTri`] (96 bytes, 16-byte aligned)
//! - [`GpuMaterial`] (64 bytes, 16-byte aligned)

use super::geometry::{cross, dot, normalize, push_band, push_entity_faces, sub};
use super::{MaterialPreset, Vertex, drawn, pack};

/// Number of histogram bins evaluated per axis during binned SAH splitting.
const SAH_BINS: usize = 12;
/// Maximum triangles kept in a BVH leaf before attempting an SAH split.
const MAX_LEAF_TRIS: usize = 4;
/// Maximum BVH recursion depth (safely below the 64-entry GPU traversal stack).
const MAX_BVH_DEPTH: usize = 48;
/// Traversal cost relative to a single triangle intersection in SAH evaluation.
const TRAVERSAL_COST: f32 = 1.0;
const INTERSECTION_COST: f32 = 1.0;

/// GPU-packed BVH node (32 bytes, matching `struct GpuBvhNode` in `pathtrace.wgsl`).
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
    pub _pad3: u32,
    pub n1: [f32; 3],
    pub _pad4: u32,
    pub n2: [f32; 3],
    pub _pad5: u32,
}

/// Procedural triplanar micro-surface kind packed into [`GpuMaterial::surface_kind`].
pub const SURFACE_SMOOTH: f32 = 0.0;
pub const SURFACE_BRUSHED_METAL: f32 = 1.0;
pub const SURFACE_CARBON_FIBER: f32 = 2.0;
pub const SURFACE_CAST_IRON: f32 = 3.0;
pub const SURFACE_MACHINED_STEEL: f32 = 4.0;

/// GPU-packed physically-based OpenPBR / Principled BSDF v2 material parameters (64 bytes).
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
    tri: GpuTri,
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

        for (visible, entity) in scene.iter().filter(|e| drawn(e)).enumerate() {
            let visible = visible as u32;
            entity_vertices.clear();
            push_entity_faces(&mut entity_vertices, entity, visible);
            for (piece, band) in entity.bands.iter().enumerate() {
                let owner = entity.band_owners.get(piece).copied().unwrap_or(piece);
                let segments = band.segments(camera, viewport);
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

            let entity_key = entity.id.to_string();
            let mat_idx = match style.entity_materials.get(&entity_key) {
                Some(name) => {
                    resolve_material_slot(name, style, &mut materials, &mut material_slots)
                }
                None => default_mat_idx,
            };

            for chunk in entity_vertices.as_chunks::<3>().0 {
                if let Some(tri) = make_gpu_tri(
                    chunk[0].position,
                    chunk[1].position,
                    chunk[2].position,
                    chunk[0].normal,
                    chunk[1].normal,
                    chunk[2].normal,
                    mat_idx,
                ) {
                    raw_tris.push(tri);
                }
            }
        }

        Self::from_triangles(raw_tris, materials)
    }

    /// Build a binned SAH-BVH directly from pre-flattened triangles and materials.
    pub fn from_triangles(triangles: Vec<GpuTri>, mut materials: Vec<GpuMaterial>) -> Self {
        if materials.is_empty() {
            materials.push(GpuMaterial::from_preset(MaterialPreset::default()));
        }

        let mut build_tris: Vec<BuildTri> = Vec::with_capacity(triangles.len());
        let mut scene_bounds = Aabb::empty();
        for tri in triangles {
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
                tri,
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
                    _pad3: 0,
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

        let mut nodes = Vec::with_capacity(build_tris.len() * 2);
        nodes.push(GpuBvhNode {
            aabb_min: scene_bounds.min,
            left_or_first: 0,
            aabb_max: scene_bounds.max,
            tri_count: triangle_count,
        });
        subdivide(0, 0, build_tris.len(), 0, &mut build_tris, &mut nodes);

        let ordered_triangles = build_tris.into_iter().map(|bt| bt.tri).collect();
        Self {
            nodes,
            triangles: ordered_triangles,
            materials,
            bounds_min: scene_bounds.min,
            bounds_max: scene_bounds.max,
            triangle_count,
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

fn resolve_material_slot(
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
    } else if style.pbr_packs.contains_key(&key) {
        GpuMaterial {
            base_color: [0.62, 0.64, 0.68],
            metallic: 0.15,
            roughness: 0.45,
            ior: 1.5,
            transmission: 0.0,
            surface_kind: SURFACE_SMOOTH,
            attenuation_color: [1.0, 1.0, 1.0],
            attenuation_distance: 1000.0,
            coat: 0.0,
            coat_roughness: 0.04,
            thin_walled: 0.0,
            _pad: 0.0,
        }
    } else {
        GpuMaterial::from_preset(MaterialPreset::default())
    };
    let unit_scale_mm = if style.unit_scale_mm.is_finite() && style.unit_scale_mm > 0.0 {
        style.unit_scale_mm
    } else {
        1.0
    };
    mat.attenuation_distance = (mat.attenuation_distance / unit_scale_mm).max(1.0e-5);
    let slot = materials.len() as u32;
    materials.push(mat);
    slots.insert(key, slot);
    slot
}

fn make_gpu_tri(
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
        _pad3: 0,
        n1: fix_normal(n1),
        _pad4: 0,
        n2: fix_normal(n2),
        _pad5: 0,
    })
}

fn subdivide(
    node_idx: usize,
    first: usize,
    count: usize,
    depth: usize,
    tris: &mut [BuildTri],
    nodes: &mut Vec<GpuBvhNode>,
) {
    let mut node_bounds = Aabb::empty();
    let mut centroid_bounds = Aabb::empty();
    for bt in &tris[first..first + count] {
        node_bounds.grow_aabb(&bt.bounds);
        centroid_bounds.grow_point(bt.centroid);
    }
    nodes[node_idx].aabb_min = node_bounds.min;
    nodes[node_idx].aabb_max = node_bounds.max;
    nodes[node_idx].left_or_first = first as u32;
    nodes[node_idx].tri_count = count as u32;

    if count <= MAX_LEAF_TRIS || depth >= MAX_BVH_DEPTH {
        return;
    }

    let parent_area = node_bounds.surface_area();
    if parent_area <= 1.0e-16 {
        return;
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
        for bt in &tris[first..first + count] {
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
        return;
    };

    let slice = &mut tris[first..first + count];
    let mut mid_rel = partition_in_place(slice, |bt| bt.centroid[axis] < best_split_pos);
    if mid_rel == 0 || mid_rel == count {
        // Fallback to median split if numerical precision grouped all centroids on one side.
        slice.sort_by(|a, b| a.centroid[axis].total_cmp(&b.centroid[axis]));
        mid_rel = count / 2;
    }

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

    subdivide(left_child_idx, first, mid_rel, depth + 1, tris, nodes);
    subdivide(
        right_child_idx,
        first + mid_rel,
        count - mid_rel,
        depth + 1,
        tris,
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
mod tests {
    use super::*;

    fn unit_cube_triangles() -> Vec<GpuTri> {
        let verts = [
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [1.0, 1.0, -1.0],
            [-1.0, 1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [1.0, -1.0, 1.0],
            [1.0, 1.0, 1.0],
            [-1.0, 1.0, 1.0],
        ];
        let faces = [
            ([4, 5, 6, 7], [0.0, 0.0, 1.0]),
            ([1, 0, 3, 2], [0.0, 0.0, -1.0]),
            ([5, 1, 2, 6], [1.0, 0.0, 0.0]),
            ([0, 4, 7, 3], [-1.0, 0.0, 0.0]),
            ([7, 6, 2, 3], [0.0, 1.0, 0.0]),
            ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
        ];
        let mut tris = Vec::new();
        for (q, n) in faces {
            if let Some(t0) = make_gpu_tri(verts[q[0]], verts[q[1]], verts[q[2]], n, n, n, 0) {
                tris.push(t0);
            }
            if let Some(t1) = make_gpu_tri(verts[q[0]], verts[q[2]], verts[q[3]], n, n, n, 0) {
                tris.push(t1);
            }
        }
        tris
    }

    #[test]
    fn gpu_struct_sizes_match_wgsl_alignment() {
        assert_eq!(std::mem::size_of::<GpuBvhNode>(), 32);
        assert_eq!(std::mem::size_of::<GpuTri>(), 96);
        assert_eq!(std::mem::size_of::<GpuMaterial>(), 64);
    }

    #[test]
    fn gpu_material_surface_kind_packs_micro_surface_presets() {
        assert_eq!(
            GpuMaterial::from_preset(MaterialPreset::AnodizedRed).surface_kind,
            SURFACE_SMOOTH
        );
        assert_eq!(
            GpuMaterial::from_preset(MaterialPreset::BrushedAluminum).surface_kind,
            SURFACE_BRUSHED_METAL
        );
        assert_eq!(
            GpuMaterial::from_preset(MaterialPreset::CarbonFiber).surface_kind,
            SURFACE_CARBON_FIBER
        );
        assert_eq!(
            GpuMaterial::from_preset(MaterialPreset::CastIron).surface_kind,
            SURFACE_CAST_IRON
        );
        assert_eq!(
            GpuMaterial::from_preset(MaterialPreset::ChromeSteel).surface_kind,
            SURFACE_MACHINED_STEEL
        );
        assert_eq!(
            GpuMaterial::from_preset(MaterialPreset::KnurledSteel).surface_kind,
            SURFACE_MACHINED_STEEL
        );
    }

    #[test]
    fn sah_bvh_matches_brute_force_ray_intersections() {
        // Build a grid of 64 cubes (768 triangles) to exercise multi-level SAH splits.
        let mut tris = Vec::new();
        let base = unit_cube_triangles();
        for gx in 0..4 {
            for gy in 0..4 {
                for gz in 0..4 {
                    let offset = [gx as f32 * 3.0, gy as f32 * 3.0, gz as f32 * 3.0];
                    for mut tri in base.iter().copied() {
                        tri.v0[0] += offset[0];
                        tri.v0[1] += offset[1];
                        tri.v0[2] += offset[2];
                        tris.push(tri);
                    }
                }
            }
        }

        let bvh = BvhScene::from_triangles(tris.clone(), vec![]);
        assert_eq!(bvh.triangle_count, 768);
        assert!(
            bvh.nodes.len() > 1,
            "SAH-BVH should subdivide 768 triangles"
        );

        // Cast 128 deterministic rays across the grid and verify BVH matches brute-force hit distance.
        for i in 0..128 {
            let fi = i as f32;
            let origin = [
                -5.0,
                (fi * 0.37).sin() * 6.0 + 4.5,
                (fi * 0.53).cos() * 6.0 + 4.5,
            ];
            let target = [
                4.5,
                (fi * 0.19).cos() * 5.0 + 4.5,
                (fi * 0.29).sin() * 5.0 + 4.5,
            ];
            let dir = normalize(sub(target, origin));

            let bvh_hit = bvh.intersect_ray(origin, dir, 1.0e-4, 1.0e6);

            let mut brute_t = f32::INFINITY;
            for tri in &tris {
                if let Some((t, _, _)) = intersect_triangle(origin, dir, tri, 1.0e-4, brute_t) {
                    brute_t = t;
                }
            }
            let brute_hit = brute_t.is_finite().then_some(brute_t);

            match (bvh_hit, brute_hit) {
                (Some(hit), Some(bt)) => {
                    assert!(
                        (hit.t - bt).abs() < 1.0e-4,
                        "ray {i}: BVH t={} != brute t={bt}",
                        hit.t
                    );
                }
                (None, None) => {}
                (a, b) => panic!("ray {i}: mismatch BVH={a:?} vs brute={b:?}"),
            }
        }
    }

    #[test]
    fn empty_bvh_returns_no_hit_and_non_empty_gpu_buffers() {
        let bvh = BvhScene::from_triangles(vec![], vec![]);
        assert_eq!(bvh.triangle_count, 0);
        assert!(!bvh.nodes.is_empty());
        assert!(!bvh.triangles.is_empty());
        assert!(!bvh.materials.is_empty());
        assert!(
            bvh.intersect_ray([0.0, 0.0, 5.0], [0.0, 0.0, -1.0], 1.0e-4, 1.0e6)
                .is_none()
        );
    }
}
