//! Real-time `wgpu` Zebra reflection-stripe surface quality diagnostic pass.
//!
//! Shares the main scene vertex layout, depth buffer, and section-plane clip uniform while
//! holding its own lightweight bind group for stripe count, orientation angle, and reflection axis.

use std::cell::{Cell, OnceCell};

use super::{DEPTH, Renderer, SAMPLES, SCENE_FORMAT, VERTEX_LAYOUT, normalize};
use crate::session::{ZebraAxis, ZebraConfig};

const ZEBRA_SHADER: &str = include_str!("zebra.wgsl");

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct ZebraUniforms {
    stripe_dir: [f32; 4],
    params: [f32; 4],
}

struct ZebraResources {
    pipeline: wgpu::RenderPipeline,
    pipeline_section: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

pub(super) struct ZebraPass {
    resources: OnceCell<ZebraResources>,
    config: Cell<ZebraConfig>,
    camera_right: Cell<[f32; 3]>,
    camera_up: Cell<[f32; 3]>,
}

impl ZebraPass {
    pub(super) fn new() -> Self {
        Self {
            resources: OnceCell::new(),
            config: Cell::new(ZebraConfig::default()),
            camera_right: Cell::new([1.0, 0.0, 0.0]),
            camera_up: Cell::new([0.0, 1.0, 0.0]),
        }
    }

    #[cfg(test)]
    pub(super) fn is_initialized(&self) -> bool {
        self.resources.get().is_some()
    }

    fn resources(
        &self,
        device: &wgpu::Device,
        scene_bind_group_layout: &wgpu::BindGroupLayout,
    ) -> &ZebraResources {
        self.resources.get_or_init(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("cadio zebra shader"),
                source: wgpu::ShaderSource::Wgsl(ZEBRA_SHADER.into()),
            });
            let zebra_bind_group_layout =
                device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("cadio zebra uniforms"),
                    entries: &[wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    }],
                });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cadio zebra layout"),
                bind_group_layouts: &[
                    Some(scene_bind_group_layout),
                    Some(&zebra_bind_group_layout),
                ],
                immediate_size: 0,
            });

            let make_pipeline =
                |label: &'static str, entry: &'static str, cull_mode: Option<wgpu::Face>| {
                    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some(label),
                        layout: Some(&pipeline_layout),
                        vertex: wgpu::VertexState {
                            module: &shader,
                            entry_point: Some("vs_zebra"),
                            compilation_options: Default::default(),
                            buffers: &[Some(VERTEX_LAYOUT)],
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
                            cull_mode,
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

            let pipeline = make_pipeline("cadio zebra", "fs_zebra", Some(wgpu::Face::Back));
            let pipeline_section = make_pipeline("cadio zebra section", "fs_zebra_section", None);

            let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cadio zebra uniform buffer"),
                size: std::mem::size_of::<ZebraUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cadio zebra bind group"),
                layout: &zebra_bind_group_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                }],
            });

            ZebraResources {
                pipeline,
                pipeline_section,
                uniform_buffer,
                bind_group,
            }
        })
    }

    pub(super) fn enabled(&self) -> bool {
        self.config.get().enabled
    }

    pub(super) fn set_camera_basis(&self, right: [f32; 3], up: [f32; 3]) {
        self.camera_right.set(normalize(right));
        self.camera_up.set(normalize(up));
    }

    pub(super) fn write_uniforms(
        &self,
        device: &wgpu::Device,
        scene_bind_group_layout: &wgpu::BindGroupLayout,
        queue: &wgpu::Queue,
    ) {
        let res = self.resources(device, scene_bind_group_layout);
        let cfg = self.config.get();
        let (u_axis, v_axis) = match cfg.axis {
            ZebraAxis::View => (self.camera_right.get(), self.camera_up.get()),
            ZebraAxis::X => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ZebraAxis::Y => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            ZebraAxis::Z => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        };
        let radians = cfg.orientation_deg.to_radians();
        let (sin, cos) = radians.sin_cos();
        let dir = normalize([
            u_axis[0] * cos + v_axis[0] * sin,
            u_axis[1] * cos + v_axis[1] * sin,
            u_axis[2] * cos + v_axis[2] * sin,
        ]);
        let payload = ZebraUniforms {
            stripe_dir: [dir[0], dir[1], dir[2], 0.0],
            params: [cfg.stripe_count.max(1) as f32, radians, 0.0, 0.0],
        };
        queue.write_buffer(&res.uniform_buffer, 0, bytemuck::bytes_of(&payload));
    }

    pub(super) fn bind_for_draw(
        &self,
        device: &wgpu::Device,
        scene_bind_group_layout: &wgpu::BindGroupLayout,
        pass: &mut wgpu::RenderPass<'_>,
        scene_bg: &wgpu::BindGroup,
        section_active: bool,
    ) {
        let res = self.resources(device, scene_bind_group_layout);
        pass.set_pipeline(if section_active {
            &res.pipeline_section
        } else {
            &res.pipeline
        });
        pass.set_bind_group(0, scene_bg, &[]);
        pass.set_bind_group(1, &res.bind_group, &[]);
    }
}

impl Renderer {
    /// Update the real-time Zebra reflection-stripe shading configuration.
    pub fn set_zebra(&self, config: ZebraConfig) {
        self.zebra.config.set(config);
    }

    /// Active Zebra reflection-stripe shading configuration.
    pub fn zebra_config(&self) -> ZebraConfig {
        self.zebra.config.get()
    }
}
