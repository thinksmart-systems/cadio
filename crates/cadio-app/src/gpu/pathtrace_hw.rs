//! Hardware ray-query two-level TLAS/BLAS acceleration structures and trace pipeline for Studio RT.
//!
//! Builds **1 BLAS per unique mesh definition** (in local space, sharing one concatenated
//! `BLAS_INPUT` vertex buffer) and a **multi-instance TLAS** where each `wgpu::TlasInstance`
//! carries the occurrence's 3×4 rigid affine transform and `custom_data` = instance index.
//!
//! When only occurrence transforms change (e.g. `crank_deg` slider drag, `commit_focus_parameter`,
//! or Motion playback), [`HardwareScene::try_update_tlas_only`] skips all tessellation, BLAS
//! rebuilds, and CPU BVH builds — updating only the TLAS instances + compact [`GpuInstance`]
//! metadata buffer (including exact `cur_to_prev` rigid delta matrices for per-instance kinematic
//! motion vectors) in `< 1-2 ms`.
//!
//! The hardware WGSL shader is only compiled when the device reports
//! `Features::EXPERIMENTAL_RAY_QUERY`, so non-RT devices never see `enable wgpu_ray_query;`.

use super::bvh::{GpuTriGeom, GpuTriShade};
use super::pathtrace_instancing::{
    GpuInstance, HwInstancingStats, IDENTITY_3X4, InstancedSceneData, RtScene,
    resolve_scene_materials, rigid_cur_to_prev, transform_aabb,
};
use crate::session::CaptureStyle;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use wgpu::util::DeviceExt as _;

struct BlasDefinition {
    blas: Option<wgpu::Blas>,
    vertices_digest: [u8; 32],
    tri_offset: u32,
    tri_count: u32,
    local_min: [f32; 3],
    local_max: [f32; 3],
}

/// Two-level TLAS/BLAS hardware acceleration bundle kept alive for the uploaded scene.
pub struct HardwareScene {
    definitions: Vec<BlasDefinition>,
    def_id_to_slot: BTreeMap<u64, usize>,
    tlas: wgpu::Tlas,
    tlas_capacity: usize,
    _vertices: wgpu::Buffer,
    tri_geom: wgpu::Buffer,
    tri_shade: wgpu::Buffer,
    materials: wgpu::Buffer,
    pub(super) materials_sig: u64,
    instances_buf: wgpu::Buffer,
    instances_capacity: usize,
    cpu_instances: Vec<GpuInstance>,
    prev_transforms: BTreeMap<String, [f32; 12]>,
    has_nonzero_motion: bool,
    motion_consumed: bool,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
    unique_triangle_count: u32,
    total_instanced_triangle_count: u32,
    has_transmissive: bool,
    unique_blas_count: usize,
    blas_build_count: u64,
    tlas_update_count: u64,
}

impl HardwareScene {
    /// Build missing BLASes and the new TLAS in one submission. The triangle metadata
    /// can move within the packed buffers even when a local BLAS remains unchanged.
    /// Returns `None` for an empty scene or if driver validation rejects the build.
    pub fn build(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &InstancedSceneData,
        prior_blas_builds: u64,
        prior_tlas_updates: u64,
        previous: Option<&Self>,
    ) -> Option<Self> {
        if data.instances.is_empty() || data.unique_triangle_count == 0 || data.vertices.is_empty()
        {
            return None;
        }
        let max_tlas = usize::try_from(device.limits().max_tlas_instance_count).unwrap_or(0);
        if data.instances.len() > max_tlas || data.instances.len() > (1usize << 24) {
            return None;
        }
        let tlas_capacity = data
            .instances
            .len()
            .next_power_of_two()
            .max(16)
            .min(max_tlas);
        let instances_capacity = tlas_capacity;

        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio rt hw blas vertices"),
            contents: bytemuck::cast_slice(&data.vertices),
            usage: wgpu::BufferUsages::BLAS_INPUT,
        });
        let tri_geom = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio rt hw def tri_geom"),
            contents: bytemuck::cast_slice(&data.tri_geom),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let tri_shade = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio rt hw def tri_shade"),
            contents: bytemuck::cast_slice(&data.tri_shade),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let materials = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio rt hw materials"),
            contents: bytemuck::cast_slice(&data.materials),
            usage: wgpu::BufferUsages::STORAGE,
        });

        let instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadio rt hw instances"),
            size: (instances_capacity * std::mem::size_of::<GpuInstance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&instances_buf, 0, bytemuck::cast_slice(&data.instances));

        let mut definitions = Vec::with_capacity(data.definitions.len());
        let mut size_descs: Vec<(usize, wgpu::BlasTriangleGeometrySizeDescriptor)> =
            Vec::with_capacity(data.definitions.len());
        let mut unique_blas_count = 0usize;

        for (slot, def) in data.definitions.iter().enumerate() {
            // Definition IDs survive rigid motion. Check the ordered local vertices too:
            // a different tessellation of that same definition invalidates primitive indices.
            let first = def.tri_offset as usize * 3;
            let end = first + def.tri_count as usize * 3;
            let vertices_digest: [u8; 32] = Sha256::digest(bytemuck::cast_slice::<_, u8>(
                data.vertices.get(first..end)?,
            ))
            .into();
            let cached = previous.and_then(|old| {
                let prior = old
                    .definitions
                    .get(*old.def_id_to_slot.get(&def.definition_id)?)?;
                if prior.vertices_digest == vertices_digest {
                    prior.blas.clone()
                } else {
                    None
                }
            });
            let mut entry = BlasDefinition {
                blas: cached,
                vertices_digest,
                tri_offset: def.tri_offset,
                tri_count: def.tri_count,
                local_min: def.local_min,
                local_max: def.local_max,
            };
            unique_blas_count += usize::from(def.tri_count > 0);
            if entry.blas.is_some() || def.tri_count == 0 {
                definitions.push(entry);
                continue;
            }
            let vertex_count = def.tri_count.checked_mul(3)?;
            let size_desc = wgpu::BlasTriangleGeometrySizeDescriptor {
                vertex_format: wgpu::VertexFormat::Float32x3,
                vertex_count,
                index_format: None,
                index_count: None,
                flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
            };
            let blas = device.create_blas(
                &wgpu::CreateBlasDescriptor {
                    label: Some("cadio rt hw def blas"),
                    flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                    update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                },
                wgpu::BlasGeometrySizeDescriptors::Triangles {
                    descriptors: vec![size_desc.clone()],
                },
            );
            size_descs.push((slot, size_desc));
            entry.blas = Some(blas);
            definitions.push(entry);
        }

        let mut tlas = device.create_tlas(&wgpu::CreateTlasDescriptor {
            label: Some("cadio rt hw tlas"),
            max_instances: u32::try_from(tlas_capacity).ok()?,
            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        });

        for (inst_idx, (&def_slot, &transform)) in data
            .instance_def_slots
            .iter()
            .zip(data.instance_transforms.iter())
            .enumerate()
        {
            let blas = definitions.get(def_slot)?.blas.as_ref()?;
            if let Some(slot) = tlas.get_mut_single(inst_idx) {
                *slot = Some(wgpu::TlasInstance::new(
                    blas,
                    transform,
                    inst_idx as u32,
                    0xff,
                ));
            }
        }

        let mut blas_entries: Vec<wgpu::BlasBuildEntry<'_>> = Vec::with_capacity(size_descs.len());
        for (slot, size_desc) in &size_descs {
            let def = &definitions[*slot];
            let Some(blas) = def.blas.as_ref() else {
                continue;
            };
            let geometry = wgpu::BlasTriangleGeometry {
                size: size_desc,
                vertex_buffer: &vertex_buffer,
                first_vertex: def.tri_offset.checked_mul(3)?,
                vertex_stride: 12,
                index_buffer: None,
                first_index: None,
                transform_buffer: None,
                transform_buffer_offset: None,
            };
            blas_entries.push(wgpu::BlasBuildEntry {
                blas,
                geometry: wgpu::BlasGeometries::TriangleGeometries(vec![geometry]),
            });
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cadio rt hw two-level acceleration build"),
        });
        encoder.build_acceleration_structures(blas_entries.iter(), std::iter::once(&tlas));
        queue.submit(Some(encoder.finish()));

        if let Some(error) = pollster::block_on(scope.pop()) {
            eprintln!(
                "cadio-gpu: two-level hardware acceleration build failed, falling back to software BVH: {error}"
            );
            return None;
        }

        let built = blas_entries.len() as u64;
        let mut prev_transforms = BTreeMap::new();
        for (entity_id, &transform) in data
            .instance_entity_ids
            .iter()
            .zip(data.instance_transforms.iter())
        {
            prev_transforms.insert(entity_id.clone(), transform);
        }

        Some(Self {
            definitions,
            def_id_to_slot: data.def_id_to_slot.clone(),
            tlas,
            tlas_capacity,
            _vertices: vertex_buffer,
            tri_geom,
            tri_shade,
            materials,
            materials_sig: data.materials_sig,
            instances_buf,
            instances_capacity,
            cpu_instances: data.instances.clone(),
            prev_transforms,
            has_nonzero_motion: false,
            motion_consumed: false,
            bounds_min: data.bounds_min,
            bounds_max: data.bounds_max,
            unique_triangle_count: data.unique_triangle_count,
            total_instanced_triangle_count: data.total_instanced_triangle_count,
            has_transmissive: data.has_transmissive,
            unique_blas_count,
            blas_build_count: prior_blas_builds.saturating_add(built),
            tlas_update_count: prior_tlas_updates.saturating_add(1),
        })
    }

    /// Fast kinematic / placement update path: when every definition in `rt_scene` already has a
    /// built BLAS and materials match, skips all tessellation, BLAS builds, and CPU BVH rebuilds,
    /// updating only the TLAS instance transforms + [`GpuInstance`] buffer (`cur_to_prev`).
    ///
    /// Returns `Some(moving_instances)` on fast-path hit, or `None` when a full rebuild is needed.
    pub fn try_update_tlas_only(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rt_scene: &RtScene,
        style: &CaptureStyle,
    ) -> Option<usize> {
        let (_materials, instance_mats, materials_sig) = resolve_scene_materials(rt_scene, style);
        if materials_sig != self.materials_sig {
            return None;
        }

        let mut new_instances: Vec<GpuInstance> = Vec::with_capacity(rt_scene.instances.len());
        let mut new_tlas_slots: Vec<(usize, [f32; 12])> =
            Vec::with_capacity(rt_scene.instances.len());
        let mut new_transforms: BTreeMap<String, [f32; 12]> = BTreeMap::new();
        let mut bounds_min = [f32::INFINITY; 3];
        let mut bounds_max = [f32::NEG_INFINITY; 3];
        let mut total_instanced_tris: u64 = 0;
        let mut moving_instances = 0usize;

        for (i, inst) in rt_scene.instances.iter().enumerate() {
            let def_id = rt_scene
                .definitions
                .get(inst.definition_index)?
                .definition_id;
            let &def_slot = self.def_id_to_slot.get(&def_id)?;
            let def = self.definitions.get(def_slot)?;
            if def.tri_count == 0 {
                continue;
            }
            def.blas.as_ref()?;
            let mat_idx = instance_mats.get(i).copied().unwrap_or(0);
            let prev_m = self
                .prev_transforms
                .get(&inst.entity_id)
                .copied()
                .unwrap_or(inst.transform);
            let cur_to_prev = rigid_cur_to_prev(inst.transform, prev_m);
            if cur_to_prev != IDENTITY_3X4 {
                moving_instances += 1;
            }
            let (wmin, wmax) = transform_aabb(def.local_min, def.local_max, inst.transform);
            for axis in 0..3 {
                bounds_min[axis] = bounds_min[axis].min(wmin[axis]);
                bounds_max[axis] = bounds_max[axis].max(wmax[axis]);
            }
            total_instanced_tris = total_instanced_tris.saturating_add(u64::from(def.tri_count));
            new_instances.push(GpuInstance::new(
                def.tri_offset,
                def.tri_count,
                mat_idx,
                inst.body_id,
                inst.transform,
                cur_to_prev,
            ));
            new_tlas_slots.push((def_slot, inst.transform));
            new_transforms.insert(inst.entity_id.clone(), inst.transform);
        }

        if new_instances.is_empty()
            || new_instances.len() > self.tlas_capacity
            || new_instances.len() > self.instances_capacity
        {
            return None;
        }

        let prev_count = self.cpu_instances.len();
        let new_count = new_instances.len();
        for (inst_idx, &(def_slot, transform)) in new_tlas_slots.iter().enumerate() {
            let blas = self.definitions[def_slot].blas.as_ref()?;
            if let Some(slot) = self.tlas.get_mut_single(inst_idx) {
                *slot = Some(wgpu::TlasInstance::new(
                    blas,
                    transform,
                    inst_idx as u32,
                    0xff,
                ));
            }
        }
        for stale_idx in new_count..prev_count {
            if let Some(slot) = self.tlas.get_mut_single(stale_idx) {
                *slot = None;
            }
        }

        queue.write_buffer(&self.instances_buf, 0, bytemuck::cast_slice(&new_instances));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cadio rt hw tlas-only kinematic update"),
        });
        encoder.build_acceleration_structures(std::iter::empty(), std::iter::once(&self.tlas));
        queue.submit(Some(encoder.finish()));

        self.cpu_instances = new_instances;
        self.prev_transforms = new_transforms;
        self.bounds_min = bounds_min;
        self.bounds_max = bounds_max;
        self.total_instanced_triangle_count = total_instanced_tris.min(u64::from(u32::MAX)) as u32;
        self.tlas_update_count = self.tlas_update_count.saturating_add(1);
        self.has_nonzero_motion = moving_instances > 0;
        self.motion_consumed = false;
        Some(moving_instances)
    }

    /// Ensure per-instance kinematic motion deltas (`cur_to_prev`) apply to exactly the first traced
    /// frame after a TLAS update and reset cleanly to identity on subsequent static/orbit frames.
    pub fn prepare_motion_for_trace(&mut self, queue: &wgpu::Queue) {
        if self.has_nonzero_motion && self.motion_consumed {
            for inst in &mut self.cpu_instances {
                *inst = inst.with_identity_motion();
            }
            queue.write_buffer(
                &self.instances_buf,
                0,
                bytemuck::cast_slice(&self.cpu_instances),
            );
            self.has_nonzero_motion = false;
            self.motion_consumed = false;
        } else if self.has_nonzero_motion {
            self.motion_consumed = true;
        }
    }

    /// Bindable top-level acceleration structure for the uploaded scene.
    pub fn tlas(&self) -> &wgpu::Tlas {
        &self.tlas
    }

    pub fn instances_buf(&self) -> &wgpu::Buffer {
        &self.instances_buf
    }

    pub fn tri_geom(&self) -> &wgpu::Buffer {
        &self.tri_geom
    }

    pub fn tri_shade(&self) -> &wgpu::Buffer {
        &self.tri_shade
    }

    pub fn materials(&self) -> &wgpu::Buffer {
        &self.materials
    }

    pub fn cpu_instances(&self) -> &[GpuInstance] {
        &self.cpu_instances
    }

    pub fn bounds_min(&self) -> [f32; 3] {
        self.bounds_min
    }

    pub fn bounds_max(&self) -> [f32; 3] {
        self.bounds_max
    }

    pub fn unique_triangle_count(&self) -> u32 {
        self.unique_triangle_count
    }

    pub fn has_transmissive(&self) -> bool {
        self.has_transmissive
    }

    pub fn has_nonzero_motion(&self) -> bool {
        self.has_nonzero_motion
    }

    pub fn blas_build_count(&self) -> u64 {
        self.blas_build_count
    }

    pub fn tlas_update_count(&self) -> u64 {
        self.tlas_update_count
    }

    /// Telemetry summary including unique vs flattened triangle & VRAM footprint comparison.
    pub fn stats(&self) -> HwInstancingStats {
        let per_tri_bytes = (std::mem::size_of::<[f32; 3]>() * 3
            + std::mem::size_of::<GpuTriGeom>()
            + std::mem::size_of::<GpuTriShade>()) as u64;
        let unique_buffer_bytes = u64::from(self.unique_triangle_count) * per_tri_bytes
            + (self.cpu_instances.len() * std::mem::size_of::<GpuInstance>()) as u64;
        let flat_equivalent_buffer_bytes =
            u64::from(self.total_instanced_triangle_count) * per_tri_bytes;
        HwInstancingStats {
            unique_blas_count: self.unique_blas_count,
            instance_count: self.cpu_instances.len(),
            blas_build_count: self.blas_build_count,
            tlas_update_count: self.tlas_update_count,
            unique_triangle_count: self.unique_triangle_count,
            total_instanced_triangle_count: self.total_instanced_triangle_count,
            unique_buffer_bytes,
            flat_equivalent_buffer_bytes,
        }
    }
}

/// Hardware trace compute pipeline and its two-level acceleration-structure bind group layout.
pub struct HwTrace {
    pub bgl: wgpu::BindGroupLayout,
    pub pipeline: wgpu::ComputePipeline,
}

impl HwTrace {
    /// Compile the hardware trace pipeline. Returns `None` and logs if validation fails, so the
    /// caller can silently stay on the software Compute BVH path.
    pub fn new(device: &wgpu::Device) -> Option<Self> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio studio pathtrace hw shader"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("pathtrace_hw.wgsl"),
                    "\n",
                    include_str!("pathtrace_primary.wgsl")
                )
                .into(),
            ),
        });
        // Three scene buffers, one primary record, and
        // 4 write-only storage textures (accum_out, guide_out, albedo_out, motion_out),
        // well within `wgpu::Limits::downlevel_defaults()`.
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio rt trace hw bgl"),
            entries: &[
                uniform_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::AccelerationStructure {
                        vertex_return: false,
                    },
                    count: None,
                },
                storage_ro_entry(2),
                storage_ro_entry(3),
                unfilterable_tex_entry(4),
                storage_tex_entry(5, wgpu::TextureFormat::Rgba32Float),
                storage_tex_entry(6, wgpu::TextureFormat::Rgba32Float),
                unfilterable_tex_entry(7),
                storage_tex_entry(8, wgpu::TextureFormat::Rgba32Float),
                unfilterable_tex_entry(9),
                unfilterable_tex_entry(10),
                unfilterable_tex_entry(15),
                unfilterable_tex_entry(16),
                unfilterable_tex_entry(17),
                storage_ro_entry(18),
                storage_tex_entry(19, wgpu::TextureFormat::Rgba32Float),
                super::pathtrace_restir::storage_rw_entry(23),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadio rt trace hw layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cadio rt trace hw"),
            layout: Some(&layout),
            module: &shader,
            entry_point: Some("trace_main"),
            compilation_options: Default::default(),
            cache: None,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            tracing::warn!(
                target: "cadio::gpu",
                %error,
                "hardware ray query pipeline validation failed, falling back to software BVH"
            );
            return None;
        }
        Some(Self { bgl, pipeline })
    }
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn storage_ro_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn unfilterable_tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn storage_tex_entry(binding: u32, format: wgpu::TextureFormat) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}
