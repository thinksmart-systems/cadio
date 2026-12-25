//! Rasterized primary G-buffer for Studio RT hybrid first-bounce tracing.
//!
//! Renders the scene's [`BvhScene`] triangles once per scene/camera into three `Rgba32Float`
//! targets plus a `Depth32Float` depth buffer using the same [`PtUniforms`] camera basis as the
//! path tracer, so primary interior/background pixels can skip software BVH or hardware
//! ray-query traversal while silhouettes still fall back to exact jittered rays.

/// Camera/scene uniform block shared with `pathtrace.wgsl` and `pathtrace_gbuffer.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct PtUniforms {
    pub cam_eye: [f32; 4],
    pub cam_forward: [f32; 4],
    pub cam_right: [f32; 4],
    pub cam_up: [f32; 4],
    pub background: [f32; 4],
    pub ground_info: [f32; 4],
    pub scene_center: [f32; 4],
    pub clip_plane: [f32; 4],
    pub dims: [u32; 4],
    pub batch_info: [u32; 4],
    pub prev_view_proj: [[f32; 4]; 4],
    pub prev_cam_eye: [f32; 4],
    pub prev_cam_forward: [f32; 4],
}

use super::pathtrace_instancing::GpuInstance;

/// Raster target bundle and pipeline for the primary G-buffer.
pub(super) struct PrimaryGBuffer {
    pipeline: wgpu::RenderPipeline,
    pipeline_geom: wgpu::RenderPipeline,
    pipeline_instanced: wgpu::RenderPipeline,
    pipeline_geom_instanced: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    bgl_instanced: wgpu::BindGroupLayout,
    _pos: wgpu::Texture,
    pos_view: wgpu::TextureView,
    _norm_mat: wgpu::Texture,
    norm_mat_view: wgpu::TextureView,
    _geom_n: wgpu::Texture,
    geom_n_view: wgpu::TextureView,
    _depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
}

impl PrimaryGBuffer {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio rt gbuffer shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pathtrace_gbuffer.wgsl").into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio rt gbuffer bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let bgl_instanced = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio rt gbuffer instanced bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadio rt gbuffer layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let layout_instanced = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadio rt gbuffer instanced layout"),
            bind_group_layouts: &[Some(&bgl_instanced)],
            immediate_size: 0,
        });
        let target = || wgpu::ColorTargetState {
            format: wgpu::TextureFormat::Rgba32Float,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        };
        let make_pipeline =
            |label: &str,
             pipe_layout: &wgpu::PipelineLayout,
             vs_entry: &str,
             fs_entry: &str,
             targets: &[Option<wgpu::ColorTargetState>]| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(pipe_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some(vs_entry),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fs_entry),
                        compilation_options: Default::default(),
                        targets,
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };
        let pipeline = make_pipeline(
            "cadio rt gbuffer pipeline",
            &layout,
            "vs_main",
            "fs_main",
            &[Some(target()), Some(target())],
        );
        let pipeline_geom = make_pipeline(
            "cadio rt gbuffer geom pipeline",
            &layout,
            "vs_main",
            "fs_geom",
            &[Some(target())],
        );
        let pipeline_instanced = make_pipeline(
            "cadio rt gbuffer instanced pipeline",
            &layout_instanced,
            "vs_main_instanced",
            "fs_main",
            &[Some(target()), Some(target())],
        );
        let pipeline_geom_instanced = make_pipeline(
            "cadio rt gbuffer geom instanced pipeline",
            &layout_instanced,
            "vs_main_instanced",
            "fs_geom",
            &[Some(target())],
        );

        let size = wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        };
        let make_float = |label: &str| {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (tex, view)
        };
        let (pos, pos_view) = make_float("cadio rt gbuffer pos");
        let (norm_mat, norm_mat_view) = make_float("cadio rt gbuffer norm_mat");
        let (geom_n, geom_n_view) = make_float("cadio rt gbuffer geom_n");
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cadio rt gbuffer depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            pipeline,
            pipeline_geom,
            pipeline_instanced,
            pipeline_geom_instanced,
            bgl,
            bgl_instanced,
            _pos: pos,
            pos_view,
            _norm_mat: norm_mat,
            norm_mat_view,
            _geom_n: geom_n,
            geom_n_view,
            _depth: depth,
            depth_view,
        }
    }

    pub fn pos_view(&self) -> &wgpu::TextureView {
        &self.pos_view
    }

    pub fn norm_mat_view(&self) -> &wgpu::TextureView {
        &self.norm_mat_view
    }

    pub fn geom_n_view(&self) -> &wgpu::TextureView {
        &self.geom_n_view
    }

    /// Rasterize `tri_geom`/`tri_shade` into the G-buffer targets, clearing misses to zero.
    pub fn render(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        pt_uniforms: &wgpu::Buffer,
        tri_geom: &wgpu::Buffer,
        tri_shade: &wgpu::Buffer,
        triangle_count: u32,
    ) {
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio rt gbuffer bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: pt_uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: tri_geom.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: tri_shade.as_entire_binding(),
                },
            ],
        });
        let clear = wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        };
        let clear_depth = wgpu::Operations {
            load: wgpu::LoadOp::Clear(1.0),
            store: wgpu::StoreOp::Store,
        };
        // Split into two passes because downlevel_defaults caps color attachment bytes per
        // sample at 32 (two Rgba32Float targets), while all three G-buffer planes stay 32-bit.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadio rt gbuffer pos+norm"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.pos_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: clear,
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.norm_mat_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: clear,
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(clear_depth),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if triangle_count > 0 {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &bind_group, &[]);
                pass.draw(0..triangle_count * 3, 0..1);
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadio rt gbuffer geom"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.geom_n_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: clear,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(clear_depth),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if triangle_count > 0 {
                pass.set_pipeline(&self.pipeline_geom);
                pass.set_bind_group(0, &bind_group, &[]);
                pass.draw(0..triangle_count * 3, 0..1);
            }
        }
    }

    /// Rasterize two-level instanced definitions (`tri_geom`/`tri_shade` + `instances`) into the
    /// primary G-buffer targets without flattening world-space geometry on the CPU.
    #[allow(clippy::too_many_arguments)]
    pub fn render_instanced(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        pt_uniforms: &wgpu::Buffer,
        tri_geom: &wgpu::Buffer,
        tri_shade: &wgpu::Buffer,
        instances_buf: &wgpu::Buffer,
        cpu_instances: &[GpuInstance],
    ) {
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio rt gbuffer instanced bg"),
            layout: &self.bgl_instanced,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: pt_uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: tri_geom.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: tri_shade.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: instances_buf.as_entire_binding(),
                },
            ],
        });
        let clear = wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        };
        let clear_depth = wgpu::Operations {
            load: wgpu::LoadOp::Clear(1.0),
            store: wgpu::StoreOp::Store,
        };
        // Batch consecutive instances sharing the same triangle count to minimize draw calls.
        let draw_batches = |pass: &mut wgpu::RenderPass<'_>| {
            let mut idx = 0usize;
            while idx < cpu_instances.len() {
                let tri_count = cpu_instances[idx].tri_count;
                let mut end = idx + 1;
                while end < cpu_instances.len() && cpu_instances[end].tri_count == tri_count {
                    end += 1;
                }
                if tri_count > 0 {
                    pass.draw(0..tri_count * 3, idx as u32..end as u32);
                }
                idx = end;
            }
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadio rt gbuffer instanced pos+norm"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.pos_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: clear,
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.norm_mat_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: clear,
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(clear_depth),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !cpu_instances.is_empty() {
                pass.set_pipeline(&self.pipeline_instanced);
                pass.set_bind_group(0, &bind_group, &[]);
                draw_batches(&mut pass);
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadio rt gbuffer instanced geom"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.geom_n_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: clear,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(clear_depth),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !cpu_instances.is_empty() {
                pass.set_pipeline(&self.pipeline_geom_instanced);
                pass.set_bind_group(0, &bind_group, &[]);
                draw_batches(&mut pass);
            }
        }
    }
}
