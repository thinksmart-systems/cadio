//! Hardware ray-query two-level TLAS/BLAS acceleration structures and trace pipeline for Studio RT.
//!
//! Builds **1 BLAS per unique mesh definition** (in local space, sharing one concatenated
//! `BLAS_INPUT` vertex buffer) and a **multi-instance TLAS** where each `wgpu::TlasInstance`
//! carries the occurrence's 3×4 rigid affine transform and `custom_data` = instance index.
//!
//! When only occurrence transforms change (e.g. `crank_deg` slider drag, `commit_focus_parameter`,
//! or Motion playback), [`HardwareScene::try_update_resident`] skips all tessellation, BLAS
//! rebuilds, and CPU BVH builds — updating only the TLAS instances + compact [`GpuInstance`]
//! metadata buffer (including exact `cur_to_prev` rigid delta matrices for per-instance kinematic
//! motion vectors) in `< 1-2 ms`.
//!
//! The hardware WGSL shader is only compiled when the device reports
//! `Features::EXPERIMENTAL_RAY_QUERY`, so non-RT devices never see `enable wgpu_ray_query;`.

use super::bvh::{GpuTriGeom, GpuTriShade};
use super::pathtrace_instancing::{
    DefinitionMeshRange, GpuInstance, HwInstancingStats, IDENTITY_3X4, InstancedSceneData,
    InstancedUpdateKind, ResidentStats, RtDefinition, definition_band_segments, rigid_cur_to_prev,
};
mod resident;
use resident::{geometry_buffers, write_instances};
use std::collections::BTreeMap;
use std::sync::Arc;
use wgpu::util::DeviceExt as _;

struct BlasDefinition {
    blas: Option<wgpu::Blas>,
    range: DefinitionMeshRange,
    source: Arc<cadio_viewer::SceneEntity>,
}

/// Two-level TLAS/BLAS hardware acceleration bundle kept alive for the uploaded scene.
pub struct HardwareScene {
    definitions: Vec<BlasDefinition>,
    def_id_to_slot: BTreeMap<u64, usize>,
    tlas: wgpu::Tlas,
    density: f32,
    vertices: wgpu::Buffer,
    tri_geom: wgpu::Buffer,
    tri_shade: wgpu::Buffer,
    materials: wgpu::Buffer,
    pub(super) materials_sig: u64,
    materials_changed: bool,
    instances_buf: wgpu::Buffer,
    resident: ResidentStats,
    entity_ids: Vec<String>,
    instance_slots: Vec<usize>,
    cpu_instances: Vec<GpuInstance>,
    traced: Vec<Option<[f32; 12]>>,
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

fn apply_motion(
    instances: &mut [GpuInstance],
    traced: &[Option<[f32; 12]>],
    current: &[[f32; 12]],
) -> usize {
    let mut moving = 0;
    for ((inst, prev), &model) in instances.iter_mut().zip(traced).zip(current) {
        // A zero rotation row cannot be a valid rigid transform. It marks replaced geometry.
        let delta = prev.map_or([0.; 12], |old| rigid_cur_to_prev(model, old));
        if delta != IDENTITY_3X4 {
            *inst = GpuInstance::new(
                inst.tri_offset,
                inst.tri_count,
                inst.material_index,
                inst.body_id,
                model,
                delta,
            );
            moving += 1;
        }
    }
    moving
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
        if data.instances.is_empty() || data.unique_triangle_count == 0 {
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
        let mut stats = previous.map_or_else(ResidentStats::default, |p| p.resident);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cadio rt hw two-level acceleration build"),
        });
        let [vertex_buffer, tri_geom, tri_shade] =
            geometry_buffers(device, queue, &mut encoder, data, previous, &mut stats);
        let materials = if let Some(p) = previous.filter(|p| p.materials_sig == data.materials_sig)
        {
            p.materials.clone()
        } else {
            Self::create_materials(device, data, &mut stats)
        };

        let instances_buf =
            if let Some(p) = previous.filter(|p| p.cpu_instances.len() == data.instances.len()) {
                p.instances_buf.clone()
            } else {
                stats.allocations += 1;
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("cadio rt hw instances"),
                    size: (instances_capacity * size_of::<GpuInstance>()) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            };
        let mut traced = data
            .instance_transforms
            .iter()
            .copied()
            .map(Some)
            .collect::<Vec<_>>();
        stats.reprojectable_instances = 0;
        if let Some(p) =
            previous.filter(|p| p.corresponds(data) && p.materials_sig == data.materials_sig)
        {
            traced.clone_from(&p.traced);
            for (i, &slot) in data.instance_def_slots.iter().enumerate() {
                if data.uploads[slot].is_some()
                    || p.definitions[slot].range.definition_id
                        != data.definitions[slot].definition_id
                {
                    traced[i] = None;
                }
            }
            stats.reprojectable_instances = traced.iter().flatten().count();
        }
        let mut instances = data.instances.clone();
        let moving = apply_motion(&mut instances, &traced, &data.instance_transforms);
        let before = previous
            .filter(|p| p.cpu_instances.len() == instances.len())
            .map_or(&[][..], |p| p.cpu_instances.as_slice());
        write_instances(queue, &instances_buf, before, &instances, &mut stats);
        let previous_bytes = stats.buffer_bytes;
        stats.buffer_bytes = vertex_buffer.size()
            + tri_geom.size()
            + tri_shade.size()
            + materials.size()
            + instances_buf.size();
        let mut peak = stats.buffer_bytes;
        if let Some(p) = previous {
            if vertex_buffer != p.vertices {
                peak += p.vertices.size() + p.tri_geom.size() + p.tri_shade.size();
            }
            if materials != p.materials {
                peak += p.materials.size();
            }
            if instances_buf != p.instances_buf {
                peak += p.instances_buf.size();
            }
        }
        stats.peak_transition_bytes = stats.peak_transition_bytes.max(peak).max(previous_bytes);

        let mut definitions = Vec::with_capacity(data.definitions.len());
        let mut size_descs: Vec<(usize, wgpu::BlasTriangleGeometrySizeDescriptor)> =
            Vec::with_capacity(data.definitions.len());
        let mut unique_blas_count = 0usize;

        for (slot, def) in data.definitions.iter().enumerate() {
            let blas = if data.uploads[slot].is_none() {
                let old = previous?;
                old.definitions
                    .get(*old.def_id_to_slot.get(&def.definition_id)?)?
                    .blas
                    .clone()
            } else {
                None
            };
            let mut entry = BlasDefinition {
                blas,
                range: *def,
                source: data.sources[slot].clone(),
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
                first_vertex: def.range.tri_offset.checked_mul(3)?,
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

        encoder.build_acceleration_structures(blas_entries.iter(), std::iter::once(&tlas));
        queue.submit(Some(encoder.finish()));

        if let Some(error) = pollster::block_on(scope.pop()) {
            eprintln!(
                "cadio-gpu: two-level hardware acceleration build failed, falling back to software BVH: {error}"
            );
            return None;
        }

        let built = blas_entries.len() as u64;
        Some(Self {
            definitions,
            def_id_to_slot: data.def_id_to_slot.clone(),
            tlas,
            density: data.density,
            vertices: vertex_buffer,
            tri_geom,
            tri_shade,
            materials,
            materials_sig: data.materials_sig,
            materials_changed: previous.is_none_or(|p| p.materials_sig != data.materials_sig),
            instances_buf,
            resident: stats,
            entity_ids: data.instance_entity_ids.clone(),
            instance_slots: data.instance_def_slots.clone(),
            cpu_instances: instances,
            traced,
            has_nonzero_motion: moving > 0,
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

    fn create_materials(
        device: &wgpu::Device,
        data: &InstancedSceneData,
        stats: &mut ResidentStats,
    ) -> wgpu::Buffer {
        let contents = bytemuck::cast_slice(&data.materials);
        stats.material_upload_bytes += contents.len() as u64;
        stats.allocations += 1;
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio rt hw materials"),
            contents,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        })
    }

    pub fn resident_range(&self, def: &RtDefinition, density: f32) -> Option<DefinitionMeshRange> {
        let previous = &self.definitions[*self.def_id_to_slot.get(&def.definition_id)?];
        (Arc::ptr_eq(&previous.source, &def.local)
            && (density == self.density
                || def.local.bands.iter().all(|b| {
                    definition_band_segments(b, density)
                        == definition_band_segments(b, self.density)
                })))
        .then_some(previous.range)
    }

    fn corresponds(&self, data: &InstancedSceneData) -> bool {
        self.entity_ids == data.instance_entity_ids
            && self.instance_slots == data.instance_def_slots
            && self
                .cpu_instances
                .iter()
                .zip(&data.instances)
                .all(|(a, b)| a.body_id == b.body_id)
    }

    /// Reuse all geometry when every visible instance still refers to its original slot.
    pub fn try_update_resident(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &InstancedSceneData,
    ) -> Option<InstancedUpdateKind> {
        if data.uploads.iter().any(Option::is_some)
            || self.def_id_to_slot != data.def_id_to_slot
            || !self.corresponds(data)
        {
            return None;
        }
        let mut instances = data.instances.clone();
        let moving_instances =
            apply_motion(&mut instances, &self.traced, &data.instance_transforms);
        let mut rebuild = false;
        for (i, (old, next)) in self.cpu_instances.iter().zip(&instances).enumerate() {
            if old.model_row0 == next.model_row0
                && old.model_row1 == next.model_row1
                && old.model_row2 == next.model_row2
            {
                continue;
            }
            let blas = self.definitions[self.instance_slots[i]].blas.as_ref()?;
            *self.tlas.get_mut_single(i)? = Some(wgpu::TlasInstance::new(
                blas,
                data.instance_transforms[i],
                i as u32,
                0xff,
            ));
            rebuild = true;
        }
        let materials_changed = self.materials_sig != data.materials_sig;
        self.materials_changed = materials_changed;
        if materials_changed {
            let bytes = bytemuck::cast_slice(&data.materials);
            if bytes.len() as u64 == self.materials.size() {
                queue.write_buffer(&self.materials, 0, bytes);
                self.resident.material_upload_bytes += bytes.len() as u64;
            } else {
                let next = Self::create_materials(device, data, &mut self.resident);
                self.resident.peak_transition_bytes = self
                    .resident
                    .peak_transition_bytes
                    .max(self.resident.buffer_bytes + next.size());
                self.resident.buffer_bytes =
                    self.resident.buffer_bytes - self.materials.size() + next.size();
                self.materials = next;
            }
            self.materials_sig = data.materials_sig;
            self.has_transmissive = data.has_transmissive;
        }
        write_instances(
            queue,
            &self.instances_buf,
            &self.cpu_instances,
            &instances,
            &mut self.resident,
        );
        if rebuild {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cadio rt hw tlas-only kinematic update"),
            });
            encoder.build_acceleration_structures(std::iter::empty(), std::iter::once(&self.tlas));
            queue.submit(Some(encoder.finish()));
            self.tlas_update_count += 1;
        }
        self.resident.reprojectable_instances = if materials_changed {
            0
        } else {
            self.traced.iter().flatten().count()
        };
        self.cpu_instances = instances;
        self.bounds_min = data.bounds_min;
        self.bounds_max = data.bounds_max;
        self.has_nonzero_motion = moving_instances > 0;
        self.motion_consumed = false;
        Some(if materials_changed {
            InstancedUpdateKind::Resident {
                changed_definitions: 0,
                materials_changed,
            }
        } else {
            InstancedUpdateKind::TlasOnly { moving_instances }
        })
    }

    /// Publish motion against the last traced transform, never an intermediate, skipped pose.
    pub fn prepare_motion_for_trace(&mut self, queue: &wgpu::Queue) {
        if self.has_nonzero_motion && self.motion_consumed {
            let next: Vec<_> = self
                .cpu_instances
                .iter()
                .map(|inst| inst.with_identity_motion())
                .collect();
            write_instances(
                queue,
                &self.instances_buf,
                &self.cpu_instances,
                &next,
                &mut self.resident,
            );
            self.cpu_instances = next;
            self.has_nonzero_motion = false;
        } else if self.has_nonzero_motion {
            for (traced, inst) in self.traced.iter_mut().zip(&self.cpu_instances) {
                *traced = Some(bytemuck::cast([
                    inst.model_row0,
                    inst.model_row1,
                    inst.model_row2,
                ]));
            }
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

    pub fn materials_changed(&self) -> bool {
        self.materials_changed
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
            resident: self.resident,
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
                    include_str!("pathtrace_primary.wgsl"),
                    "\n",
                    include_str!("pathtrace_finish.wgsl")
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
                super::pathtrace::finish::layout(24),
                super::pathtrace::finish::layout(25),
                super::pathtrace::finish::layout(26),
                super::pathtrace::finish::layout(27),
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
