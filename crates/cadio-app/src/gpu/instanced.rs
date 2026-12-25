//! Shared `DefinitionId` GPU mesh instancing and per-occurrence ID-buffer picking.
//!
//! Each active `(DefinitionId, LodTier)` entry in [`cadio_viewer::DefinitionMeshBank`] is uploaded
//! to its own local-space vertex/edge buffer exactly once. Repeated assembly occurrences contribute
//! only a compact [`GpuInstanceRecord`] (136 bytes), and the `R32Uint` identity pass encodes
//! `((occurrence_id + 1) << 16) | (local_face_owner & 0xffff)` for exact picking parity with the
//! uninstanced renderer.

use std::collections::BTreeMap;

use cadio_viewer::{DefinitionId, EntityId, InstancedScene, LocalEdgeSegment, LodTier};
use wgpu::util::DeviceExt as _;

use super::*;

const INSTANCED_SHADER: &str = include_str!("instanced.wgsl");

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct GpuLocalVertex {
    position: [f32; 3],
    normal: [f32; 3],
    local_face_owner: u32,
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct GpuLocalEdgeVertex {
    position: [f32; 3],
    other: [f32; 3],
    side: f32,
    local_face_owner: u32,
    local_edge_owner: u32,
}

/// Compact GPU per-occurrence instance record (136 bytes) bound at vertex slot 1.
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuInstanceRecord {
    pub model_col0: [f32; 4],
    pub model_col1: [f32; 4],
    pub model_col2: [f32; 4],
    pub model_col3: [f32; 4],
    pub normal_col0: [f32; 4],
    pub normal_col1: [f32; 4],
    pub normal_col2: [f32; 4],
    pub occurrence_id: u32,
    pub emphasis_flags: u32,
    pub color_tint: [f32; 4],
}

const LOCAL_FACE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: std::mem::size_of::<GpuLocalVertex>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &[
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 12,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32,
            offset: 24,
            shader_location: 2,
        },
    ],
};

const LOCAL_EDGE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: std::mem::size_of::<GpuLocalEdgeVertex>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &[
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 12,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32,
            offset: 24,
            shader_location: 2,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32,
            offset: 28,
            shader_location: 3,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32,
            offset: 32,
            shader_location: 4,
        },
    ],
};

const INSTANCE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: std::mem::size_of::<GpuInstanceRecord>() as u64,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &[
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 0,
            shader_location: 5,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 16,
            shader_location: 6,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 32,
            shader_location: 7,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 48,
            shader_location: 8,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 64,
            shader_location: 9,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 80,
            shader_location: 10,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 96,
            shader_location: 11,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32x2,
            offset: 112,
            shader_location: 12,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 120,
            shader_location: 13,
        },
    ],
};

/// Measured GPU vertex/instance buffer footprint for an uploaded [`InstancedMesh`].
#[derive(Clone, Debug, PartialEq)]
pub struct InstancedMemoryReport {
    pub definition_batches: usize,
    pub unique_definitions: usize,
    pub instance_count: usize,
    pub shared_face_vertex_bytes: usize,
    pub shared_edge_vertex_bytes: usize,
    pub instance_buffer_bytes: usize,
    pub total_instanced_bytes: usize,
    pub uninstanced_face_vertex_bytes: usize,
    /// `shared_face_vertex_bytes / uninstanced_face_vertex_bytes`.
    pub vertex_memory_ratio: f64,
    /// `(shared_face_vertex_bytes + instance_buffer_bytes) / uninstanced_face_vertex_bytes`.
    pub total_memory_ratio: f64,
}

struct GpuDefinitionBatch {
    definition_id: DefinitionId,
    lod: LodTier,
    face_buffer: wgpu::Buffer,
    face_vertex_count: u32,
    edge_buffer: Option<wgpu::Buffer>,
    edge_vertex_count: u32,
    instance_start: u32,
    instance_count: u32,
}

struct InstancedPipelines {
    surface: wgpu::RenderPipeline,
    surface_section: wgpu::RenderPipeline,
    edges: wgpu::RenderPipeline,
    picking: wgpu::RenderPipeline,
    picking_section: wgpu::RenderPipeline,
}

impl InstancedPipelines {
    fn new(device: &wgpu::Device, bind_group_layout: &wgpu::BindGroupLayout) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio instanced shader"),
            source: wgpu::ShaderSource::Wgsl(INSTANCED_SHADER.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadio instanced layout"),
            bind_group_layouts: &[Some(bind_group_layout)],
            immediate_size: 0,
        });
        let make_surface = |label: &str, entry: &str, cull: Option<wgpu::Face>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_instanced_surface"),
                    compilation_options: Default::default(),
                    buffers: &[Some(LOCAL_FACE_LAYOUT), Some(INSTANCE_LAYOUT)],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: SCENE_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: cull,
                    front_face: wgpu::FrontFace::Ccw,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 5,
                        slope_scale: 2.5,
                        clamp: 0.0,
                    },
                }),
                multisample: wgpu::MultisampleState {
                    count: SAMPLES,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        };
        let make_picking = |label: &str, cull: Option<wgpu::Face>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_instanced_id"),
                    compilation_options: Default::default(),
                    buffers: &[Some(LOCAL_FACE_LAYOUT), Some(INSTANCE_LAYOUT)],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_instanced_id"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::R32Uint,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: cull,
                    front_face: wgpu::FrontFace::Ccw,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: PICK_DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 5,
                        slope_scale: 2.5,
                        clamp: 0.0,
                    },
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let edges = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadio instanced edges"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_instanced_edge"),
                compilation_options: Default::default(),
                buffers: &[Some(LOCAL_EDGE_LAYOUT), Some(INSTANCE_LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_instanced_edge"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        Self {
            surface: make_surface(
                "cadio instanced surface",
                "fs_instanced_surface",
                Some(wgpu::Face::Back),
            ),
            surface_section: make_surface(
                "cadio instanced surface section",
                "fs_instanced_surface_section",
                None,
            ),
            edges,
            picking: make_picking("cadio instanced picking", Some(wgpu::Face::Back)),
            picking_section: make_picking("cadio instanced picking section", None),
        }
    }
}

/// GPU-resident shared-definition instanced scene ready for shaded drawing and exact picking.
pub struct InstancedMesh {
    generation: u64,
    batches: Vec<GpuDefinitionBatch>,
    instance_buffer: wgpu::Buffer,
    entity_ids: Vec<EntityId>,
    lod_counts: BTreeMap<LodTier, usize>,
    memory: InstancedMemoryReport,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
    z_up: bool,
    pipelines: InstancedPipelines,
}

impl InstancedMesh {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn batch_count(&self) -> usize {
        self.batches.len()
    }

    pub fn entity_count(&self) -> usize {
        self.entity_ids.len()
    }

    pub fn entity_id(&self, index: u32) -> Option<&EntityId> {
        self.entity_ids.get(index as usize)
    }

    pub fn lod_counts(&self) -> &BTreeMap<LodTier, usize> {
        &self.lod_counts
    }

    pub fn memory_report(&self) -> &InstancedMemoryReport {
        &self.memory
    }

    /// World-space bounding box of all uploaded instances.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        (self.bounds_min, self.bounds_max)
    }

    /// Inspect uploaded `(DefinitionId, LodTier, instance_count)` batches in deterministic order.
    pub fn batch_summaries(&self) -> Vec<(DefinitionId, LodTier, u32)> {
        self.batches
            .iter()
            .map(|b| (b.definition_id.clone(), b.lod, b.instance_count))
            .collect()
    }
}

fn expand_edge_segments(segments: &[LocalEdgeSegment]) -> Vec<GpuLocalEdgeVertex> {
    let mut out = Vec::with_capacity(segments.len() * 6);
    for seg in segments {
        for (pos, other, side) in [
            (seg.start, seg.end, -1.0),
            (seg.start, seg.end, 1.0),
            (seg.end, seg.start, -1.0),
            (seg.start, seg.end, -1.0),
            (seg.end, seg.start, -1.0),
            (seg.end, seg.start, 1.0),
        ] {
            out.push(GpuLocalEdgeVertex {
                position: pos,
                other,
                side,
                local_face_owner: seg.face_owner,
                local_edge_owner: seg.edge_owner,
            });
        }
    }
    out
}

impl Renderer {
    /// Upload a host-neutral [`InstancedScene`] once per active `(DefinitionId, LodTier)` batch.
    pub fn upload_instanced(
        &self,
        scene: &InstancedScene,
        camera: &cadio_viewer::CameraState,
    ) -> InstancedMesh {
        let grouped = scene.batches();
        let mut batches = Vec::with_capacity(grouped.len());
        let mut ordered_instances: Vec<GpuInstanceRecord> =
            Vec::with_capacity(scene.instances.len());
        let mut shared_face_vertex_bytes = 0usize;
        let mut shared_edge_vertex_bytes = 0usize;
        let mut uninstanced_face_vertex_bytes = 0usize;

        for ((def_id, lod), indices) in grouped {
            let Some(def_mesh) = scene.bank.get(&def_id, lod) else {
                continue;
            };
            if def_mesh.face_vertices.is_empty() || indices.is_empty() {
                continue;
            }
            let gpu_verts: Vec<GpuLocalVertex> = def_mesh
                .face_vertices
                .iter()
                .map(|v| GpuLocalVertex {
                    position: v.position,
                    normal: v.normal,
                    local_face_owner: v.face_owner,
                })
                .collect();
            let face_bytes = std::mem::size_of_val(gpu_verts.as_slice());
            shared_face_vertex_bytes += face_bytes;
            uninstanced_face_vertex_bytes +=
                def_mesh.face_vertices.len() * std::mem::size_of::<Vertex>() * indices.len();

            let face_buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("cadio instanced definition faces"),
                    contents: bytemuck::cast_slice(&gpu_verts),
                    usage: wgpu::BufferUsages::VERTEX,
                });

            let edge_verts = expand_edge_segments(&def_mesh.edge_segments);
            let edge_vertex_count = edge_verts.len() as u32;
            let edge_buffer = if edge_verts.is_empty() {
                None
            } else {
                shared_edge_vertex_bytes += std::mem::size_of_val(edge_verts.as_slice());
                Some(
                    self.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("cadio instanced definition edges"),
                            contents: bytemuck::cast_slice(&edge_verts),
                            usage: wgpu::BufferUsages::VERTEX,
                        }),
                )
            };

            let instance_start = ordered_instances.len() as u32;
            for idx in &indices {
                let rec = &scene.instances[*idx];
                ordered_instances.push(GpuInstanceRecord {
                    model_col0: rec.model_mat[0],
                    model_col1: rec.model_mat[1],
                    model_col2: rec.model_mat[2],
                    model_col3: rec.model_mat[3],
                    normal_col0: rec.normal_mat[0],
                    normal_col1: rec.normal_mat[1],
                    normal_col2: rec.normal_mat[2],
                    occurrence_id: rec.occurrence_id,
                    emphasis_flags: rec.emphasis_flags,
                    color_tint: rec.color_tint,
                });
            }
            batches.push(GpuDefinitionBatch {
                definition_id: def_id,
                lod,
                face_buffer,
                face_vertex_count: gpu_verts.len() as u32,
                edge_buffer,
                edge_vertex_count,
                instance_start,
                instance_count: indices.len() as u32,
            });
        }

        let instance_buffer_bytes =
            ordered_instances.len() * std::mem::size_of::<GpuInstanceRecord>();
        if ordered_instances.is_empty() {
            ordered_instances.push(bytemuck::Zeroable::zeroed());
        }
        let instance_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio instanced occurrences"),
                contents: bytemuck::cast_slice(&ordered_instances),
                usage: wgpu::BufferUsages::VERTEX,
            });

        let mut entity_ids = vec![EntityId::new(""); scene.instances.len()];
        for inst in &scene.instances {
            if let Some(slot) = entity_ids.get_mut(inst.occurrence_id as usize) {
                *slot = inst.entity_id.clone();
            }
        }
        let (bounds_min, bounds_max) = scene
            .world_bounds()
            .map(|b| ([b.min.x, b.min.y, b.min.z], [b.max.x, b.max.y, b.max.z]))
            .unwrap_or(([0.0; 3], [0.0; 3]));
        let total_instanced_bytes = shared_face_vertex_bytes + instance_buffer_bytes;
        let denom = uninstanced_face_vertex_bytes.max(1) as f64;
        let memory = InstancedMemoryReport {
            definition_batches: batches.len(),
            unique_definitions: scene.unique_definition_count(),
            instance_count: scene.instances.len(),
            shared_face_vertex_bytes,
            shared_edge_vertex_bytes,
            instance_buffer_bytes,
            total_instanced_bytes,
            uninstanced_face_vertex_bytes,
            vertex_memory_ratio: shared_face_vertex_bytes as f64 / denom,
            total_memory_ratio: total_instanced_bytes as f64 / denom,
        };
        let pipelines = InstancedPipelines::new(&self.device, &self.bind_group_layout);
        InstancedMesh {
            generation: NEXT_MESH_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            batches,
            instance_buffer,
            entity_ids,
            lod_counts: scene.lod_histogram(),
            memory,
            bounds_min,
            bounds_max,
            z_up: camera.z_up(),
            pipelines,
        }
    }

    fn instanced_uniforms(&self, mesh: &InstancedMesh, view_projection: [[f32; 4]; 4]) -> Uniforms {
        let (material, metallic) = self.material.get().studio_uniforms();
        let half_line = 0.625 * self.line_scale.get();
        let light_dir = if mesh.z_up {
            [0.36, 0.30, 0.88]
        } else {
            [0.56, 0.76, 0.33]
        };
        Uniforms {
            view_projection: transpose(view_projection),
            light: [light_dir[0], light_dir[1], light_dir[2], 0.0],
            edge_colour: studio::edge_colour(self),
            viewport: [self.width as f32, self.height as f32, half_line, 0.0],
            clip_plane: self.section_plane.get(),
            camera_eye: self.camera_eye.get(),
            material,
            metallic,
            highlight_count: 0,
            shadow_enabled: 0,
            studio_flags: u32::from(!self.dark_theme.get()) << 1,
            light_view_projection: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            highlights: [bytemuck::Zeroable::zeroed(); MAX_HIGHLIGHTS],
        }
    }

    fn encode_instanced_ids(&self, mesh: &InstancedMesh, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cadio instanced ids"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.targets.ids,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.targets.pick_depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(if self.section_active() {
            &mesh.pipelines.picking_section
        } else {
            &mesh.pipelines.picking
        });
        pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
        pass.set_vertex_buffer(1, mesh.instance_buffer.slice(..));
        for batch in &mesh.batches {
            pass.set_vertex_buffer(0, batch.face_buffer.slice(..));
            pass.draw(
                0..batch.face_vertex_count,
                batch.instance_start..(batch.instance_start + batch.instance_count),
            );
        }
    }

    /// Resolve `(occurrence_id, local_face_owner)` at device pixel `(x, y)` using instanced GPU IDs.
    pub fn pick_instanced(
        &self,
        mesh: &InstancedMesh,
        view_projection: [[f32; 4]; 4],
        x: u32,
        y: u32,
    ) -> Option<(u32, u32)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let bits = matrix_bits(view_projection);
        let clip_bits = self.section_plane.get().map(f32::to_bits);
        let pixels = (self.width as usize) * (self.height as usize);
        let pixel_index = (y as usize) * (self.width as usize) + (x as usize);
        if let Some(cache) = self.pick_cache.borrow().as_ref()
            && cache.mesh_generation == mesh.generation
            && cache.matrix_bits == bits
            && cache.clip_bits == clip_bits
        {
            return unpack_pick(cache.ids[pixel_index]);
        }

        let mut ids = self
            .pick_cache
            .borrow_mut()
            .take()
            .map_or_else(Vec::new, |mut c| {
                c.ids.clear();
                c.ids
            });
        let answer = if mesh.batches.is_empty() {
            ids.resize(pixels, 0);
            None
        } else {
            self.sync_pbr();
            self.queue.write_buffer(
                &self.uniforms,
                0,
                bytemuck::bytes_of(&self.instanced_uniforms(mesh, view_projection)),
            );
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("cadio instanced ids"),
                });
            self.encode_instanced_ids(mesh, &mut encoder);
            ids.reserve(pixels);
            self.readback_texture(
                self.targets.ids.texture(),
                &self.pick_readback,
                "cadio instanced id readback",
                encoder,
                |row| ids.extend_from_slice(bytemuck::cast_slice(row)),
            );
            self.pick_passes.set(self.pick_passes.get() + 1);
            ids.get(pixel_index).copied().and_then(unpack_pick)
        };
        *self.pick_cache.borrow_mut() = Some(PickCache {
            mesh_generation: mesh.generation,
            matrix_bits: bits,
            clip_bits,
            ids,
        });
        answer
    }

    /// Resolve the visible [`GpuPickHit`] at device pixel `(x, y)` from the instanced ID buffer.
    pub fn pick_instanced_entity(
        &self,
        mesh: &InstancedMesh,
        view_projection: [[f32; 4]; 4],
        x: u32,
        y: u32,
    ) -> Option<GpuPickHit> {
        let (entity_index, face_index) = self.pick_instanced(mesh, view_projection, x, y)?;
        let entity_id = mesh.entity_id(entity_index)?.clone();
        Some(GpuPickHit {
            entity_index,
            entity_id,
            face_index,
        })
    }

    /// Resolve the visible [`GpuPickHit`] at logical viewport point `point` inside `bounds`.
    pub fn pick_instanced_logical(
        &self,
        mesh: &InstancedMesh,
        view_projection: [[f32; 4]; 4],
        point: [f32; 2],
        bounds: [f32; 2],
    ) -> Option<GpuPickHit> {
        let [x, y] = self.logical_to_pixel(point, bounds)?;
        self.pick_instanced_entity(mesh, view_projection, x, y)
    }

    /// Render the instanced scene headlessly to BGRA8 pixels.
    pub fn render_instanced(
        &self,
        mesh: &InstancedMesh,
        view_projection: [[f32; 4]; 4],
    ) -> Vec<u8> {
        let (width, height) = self.size();
        self.sync_pbr();
        self.queue.write_buffer(
            &self.uniforms,
            0,
            bytemuck::bytes_of(&self.instanced_uniforms(mesh, view_projection)),
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadio instanced colour"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.colour,
                    resolve_target: Some(&self.targets.resolved),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let bg = self.bind_group.borrow();
            if self.faces.get() && !mesh.batches.is_empty() {
                pass.set_pipeline(if self.section_active() {
                    &mesh.pipelines.surface_section
                } else {
                    &mesh.pipelines.surface
                });
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(1, mesh.instance_buffer.slice(..));
                for batch in &mesh.batches {
                    pass.set_vertex_buffer(0, batch.face_buffer.slice(..));
                    pass.draw(
                        0..batch.face_vertex_count,
                        batch.instance_start..(batch.instance_start + batch.instance_count),
                    );
                }
            }
            if self.edges_on.get() && !mesh.batches.is_empty() {
                pass.set_pipeline(&mesh.pipelines.edges);
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(1, mesh.instance_buffer.slice(..));
                for batch in &mesh.batches {
                    if let Some(ref edge_buffer) = batch.edge_buffer
                        && batch.edge_vertex_count > 0
                    {
                        pass.set_vertex_buffer(0, edge_buffer.slice(..));
                        pass.draw(
                            0..batch.edge_vertex_count,
                            batch.instance_start..(batch.instance_start + batch.instance_count),
                        );
                    }
                }
            }
        }
        let target = self
            .capture_target
            .get_or_init(|| presentation::capture_target(&self.device, width, height));
        self.presentation.encode(
            &self.device,
            &mut encoder,
            &target.create_view(&Default::default()),
            presentation::CAPTURE_FORMAT,
        );
        let mut frame = Vec::with_capacity((width * height * 4) as usize);
        self.readback_texture(
            target,
            &self.frame_readback,
            "cadio instanced frame readback",
            encoder,
            |chunk| frame.extend_from_slice(chunk),
        );
        frame
    }
}
