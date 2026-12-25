//! Full-screen Studio RT swapchain presenter.
//!
//! Shared between same-device zero-copy [`super::pathtrace::StudioPathTracer::encode_present`]
//! and cross-device hardware ray-query offload presentation onto the NSH swapchain target.

use std::cell::RefCell;

const RT_BLIT_WGSL: &str = r#"
@group(0) @binding(0) var rt_tex: texture_2d<f32>;
@group(0) @binding(1) var rt_sampler: sampler;

struct BlitVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> BlitVsOut {
    let xy = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    let uv = array(vec2(0.0, 1.0), vec2(2.0, 1.0), vec2(0.0, -1.0));
    return BlitVsOut(vec4<f32>(xy[i], 0.0, 1.0), uv[i]);
}

fn srgb_to_linear(v: f32) -> f32 {
    let c = clamp(v, 0.0, 1.0);
    return select(pow((c + 0.055) / 1.055, 2.4), c / 12.92, c <= 0.04045);
}

@fragment
fn fs_direct(in: BlitVsOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(rt_tex, rt_sampler, in.uv, 0.0).rgb;
    return vec4<f32>(c, 1.0);
}

@fragment
fn fs_to_linear(in: BlitVsOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(rt_tex, rt_sampler, in.uv, 0.0).rgb;
    return vec4<f32>(srgb_to_linear(c.r), srgb_to_linear(c.g), srgb_to_linear(c.b), 1.0);
}
"#;

/// Cached full-screen linear-filtered blit pipeline for presenting `Rgba8Unorm` Studio RT output
/// onto any swapchain `TextureFormat` (converting sRGB -> linear when targeting an sRGB surface).
pub(crate) struct RtPresenter {
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipelines: RefCell<Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>>,
}

impl RtPresenter {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio rt blit bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cadio rt blit sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            bgl,
            sampler,
            pipelines: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn encode_present(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        src_view: &wgpu::TextureView,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) {
        let mut pipelines = self.pipelines.borrow_mut();
        let pipeline = match pipelines.iter().position(|(f, _)| *f == format) {
            Some(idx) => &pipelines[idx].1,
            None => {
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("cadio rt blit shader"),
                    source: wgpu::ShaderSource::Wgsl(RT_BLIT_WGSL.into()),
                });
                let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("cadio rt blit layout"),
                    bind_group_layouts: &[Some(&self.bgl)],
                    immediate_size: 0,
                });
                let fs_entry = if format.is_srgb() {
                    "fs_to_linear"
                } else {
                    "fs_direct"
                };
                let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("cadio rt blit pipeline"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_main"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fs_entry),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    cache: None,
                    multiview_mask: None,
                });
                pipelines.push((format, pipeline));
                &pipelines[pipelines.len() - 1].1
            }
        };

        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio rt blit bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cadio rt present"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }
}
