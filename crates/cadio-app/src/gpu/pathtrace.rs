//! Progressive Monte Carlo GPU Path Tracer (Studio RT Mode).
//!
//! Runs a 3-stage `wgpu` compute pipeline (`@workgroup_size(8, 8, 1)`):
//! 1. `trace_main`: SAH-BVH ray tracing with GGX microfacet BRDF importance sampling, 4-bounce GI,
//!    metal-on-metal reflections, procedural studio HDRI environment, and infinite studio
//!    shadow-catcher ground plane, accumulating progressively into `rgba32float` textures.
//! 2. `atrous_main`: 3-pass edge-preserving A-Trous wavelet spatial denoiser guided by primary-hit
//!    world normals and depth/surface-class masks.
//! 3. `tonemap_main`: ACES Filmic tonemapping and sRGB encoding to an `rgba8unorm` output texture.
//!
//! Dual-mode contract:
//! - [`cadio_viewer::RenderMode::Interactive`] stays 100% on the 120fps rasterizer.
//! - [`cadio_viewer::RenderMode::StudioRt`] accumulates progressive samples when the camera is
//!   idle (resetting on camera or scene changes and falling back to interactive rasterization
//!   during active drags), and supports deterministic headless `spp` convergence for `view.capture`.

use super::bvh::BvhScene;
use super::{shared_device, srgb_byte_to_linear};
use crate::session::{Capture, CaptureStyle};
use wgpu::util::DeviceExt as _;

const WORKGROUP_SIZE: u32 = 8;
const DEFAULT_EXPOSURE: f32 = 1.05;

const RT_BLIT_WGSL: &str = r#"
@group(0) @binding(0) var rt_tex: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let xy = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4<f32>(xy[i], 0.0, 1.0);
}

fn srgb_to_linear(v: f32) -> f32 {
    let c = clamp(v, 0.0, 1.0);
    return select(pow((c + 0.055) / 1.055, 2.4), c / 12.92, c <= 0.04045);
}

@fragment
fn fs_direct(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(rt_tex));
    let coord = clamp(vec2<i32>(pos.xy), vec2<i32>(0), dims - vec2<i32>(1));
    return vec4<f32>(textureLoad(rt_tex, coord, 0).rgb, 1.0);
}

@fragment
fn fs_to_linear(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(rt_tex));
    let coord = clamp(vec2<i32>(pos.xy), vec2<i32>(0), dims - vec2<i32>(1));
    let c = textureLoad(rt_tex, coord, 0).rgb;
    return vec4<f32>(srgb_to_linear(c.r), srgb_to_linear(c.g), srgb_to_linear(c.b), 1.0);
}
"#;

/// Outcome of a single progressive Studio RT viewport frame tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressiveStep {
    /// Camera or scene is actively being manipulated; caller should display interactive rasterizer.
    InteractiveFallback,
    /// One progressive path-traced sample was accumulated, denoised, and tonemapped.
    Accumulated { sample_count: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CameraSignature {
    target: [u32; 3],
    distance: u32,
    yaw: u32,
    pitch: u32,
    ortho: bool,
    z_up: bool,
    clip_plane: [u32; 4],
    ground_shadow: bool,
    background: [u8; 3],
}

impl CameraSignature {
    fn from_state(
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
    ) -> Self {
        let t = camera.target();
        Self {
            target: [t.x.to_bits(), t.y.to_bits(), t.z.to_bits()],
            distance: camera.distance().to_bits(),
            yaw: camera.yaw().to_bits(),
            pitch: camera.pitch().to_bits(),
            ortho: camera.projection() == cadio_viewer::Projection::Orthographic,
            z_up: camera.z_up(),
            clip_plane: style.section_plane.map(f32::to_bits),
            ground_shadow: style.ground_shadow,
            background,
        }
    }
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct PtUniforms {
    cam_eye: [f32; 4],
    cam_forward: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    background: [f32; 4],
    ground_info: [f32; 4],
    scene_center: [f32; 4],
    clip_plane: [f32; 4],
    dims: [u32; 4],
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct DenoiseUniforms {
    width: u32,
    height: u32,
    step_size: i32,
    demodulate_input: u32,
    sigma_color: f32,
    sigma_normal: f32,
    sigma_depth: f32,
    remodulate_output: u32,
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct TonemapUniforms {
    width: u32,
    height: u32,
    _pad0: u32,
    _pad1: u32,
    exposure: f32,
    _pad2: f32,
    _pad3: f32,
    _pad4: f32,
}

struct GpuBvhBuffers {
    nodes: wgpu::Buffer,
    triangles: wgpu::Buffer,
    materials: wgpu::Buffer,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
    triangle_count: u32,
}

struct RtTargets {
    _accum: [wgpu::Texture; 2],
    accum_views: [wgpu::TextureView; 2],
    _guide: [wgpu::Texture; 2],
    guide_views: [wgpu::TextureView; 2],
    _albedo: [wgpu::Texture; 2],
    albedo_views: [wgpu::TextureView; 2],
    _denoise: [wgpu::Texture; 2],
    denoise_views: [wgpu::TextureView; 2],
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
}

impl RtTargets {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let size = wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        };
        let hdr_usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING;
        let make_hdr = |label: &str| {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: hdr_usage,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (tex, view)
        };
        let (a0, av0) = make_hdr("cadio rt accum 0");
        let (a1, av1) = make_hdr("cadio rt accum 1");
        let (g0, gv0) = make_hdr("cadio rt guide 0");
        let (g1, gv1) = make_hdr("cadio rt guide 1");
        let (al0, alv0) = make_hdr("cadio rt albedo 0");
        let (al1, alv1) = make_hdr("cadio rt albedo 1");
        let (d0, dv0) = make_hdr("cadio rt denoise 0");
        let (d1, dv1) = make_hdr("cadio rt denoise 1");

        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cadio rt output"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let output_view = output.create_view(&wgpu::TextureViewDescriptor::default());

        Self {
            _accum: [a0, a1],
            accum_views: [av0, av1],
            _guide: [g0, g1],
            guide_views: [gv0, gv1],
            _albedo: [al0, al1],
            albedo_views: [alv0, alv1],
            _denoise: [d0, d1],
            denoise_views: [dv0, dv1],
            output,
            output_view,
        }
    }
}

/// Progressive Studio RT GPU path tracer with A-Trous denoiser and ACES tonemapping.
pub struct StudioPathTracer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    trace_bgl: wgpu::BindGroupLayout,
    atrous_bgl: wgpu::BindGroupLayout,
    tonemap_bgl: wgpu::BindGroupLayout,
    blit_bgl: wgpu::BindGroupLayout,
    blit_pipelines: std::cell::RefCell<Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>>,
    trace_pipeline: wgpu::ComputePipeline,
    atrous_pipeline: wgpu::ComputePipeline,
    tonemap_pipeline: wgpu::ComputePipeline,
    pt_uniforms: wgpu::Buffer,
    denoise_uniforms: [wgpu::Buffer; 2],
    tonemap_uniforms: wgpu::Buffer,
    targets: RtTargets,
    bvh: Option<GpuBvhBuffers>,
    width: u32,
    height: u32,
    accum_index: usize,
    sample_count: u32,
    last_camera: Option<CameraSignature>,
    last_scene_generation: Option<u64>,
}

impl StudioPathTracer {
    /// Create a new Studio RT path tracer on the shared process GPU device.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        let (device, queue) = shared_device()?;
        Some(Self::on_device(
            device.clone(),
            queue.clone(),
            width,
            height,
        ))
    }

    /// Create a new Studio RT path tracer on an existing `wgpu` device and queue.
    pub fn on_device(device: wgpu::Device, queue: wgpu::Queue, width: u32, height: u32) -> Self {
        let width = width.max(1);
        let height = height.max(1);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio studio pathtrace shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pathtrace.wgsl").into()),
        });

        let trace_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio rt trace bgl"),
            entries: &[
                uniform_entry(0),
                storage_ro_entry(1),
                storage_ro_entry(2),
                storage_ro_entry(3),
                unfilterable_tex_entry(4),
                storage_tex_entry(5, wgpu::TextureFormat::Rgba32Float),
                storage_tex_entry(6, wgpu::TextureFormat::Rgba32Float),
                unfilterable_tex_entry(7),
                storage_tex_entry(8, wgpu::TextureFormat::Rgba32Float),
                unfilterable_tex_entry(9),
            ],
        });

        let atrous_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio rt atrous bgl"),
            entries: &[
                uniform_entry(10),
                unfilterable_tex_entry(11),
                unfilterable_tex_entry(12),
                storage_tex_entry(13, wgpu::TextureFormat::Rgba32Float),
                unfilterable_tex_entry(14),
            ],
        });

        let tonemap_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio rt tonemap bgl"),
            entries: &[
                uniform_entry(20),
                unfilterable_tex_entry(21),
                storage_tex_entry(22, wgpu::TextureFormat::Rgba8Unorm),
            ],
        });

        let blit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio rt blit bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });

        let make_pipeline = |label: &str, bgl: &wgpu::BindGroupLayout, entry: &str| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(bgl)],
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };

        let trace_pipeline = make_pipeline("cadio rt trace", &trace_bgl, "trace_main");
        let atrous_pipeline = make_pipeline("cadio rt atrous", &atrous_bgl, "atrous_main");
        let tonemap_pipeline = make_pipeline("cadio rt tonemap", &tonemap_bgl, "tonemap_main");

        let pt_uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadio rt pt uniforms"),
            size: std::mem::size_of::<PtUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let make_dn_buf = |step: i32| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio rt denoise uniforms"),
                contents: bytemuck::bytes_of(&DenoiseUniforms {
                    width,
                    height,
                    step_size: step,
                    demodulate_input: 0,
                    sigma_color: 0.20,
                    sigma_normal: 0.08,
                    sigma_depth: 0.02,
                    remodulate_output: 0,
                }),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        };
        let denoise_uniforms = [make_dn_buf(1), make_dn_buf(2)];

        let tonemap_uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio rt tonemap uniforms"),
            contents: bytemuck::bytes_of(&TonemapUniforms {
                width,
                height,
                _pad0: 0,
                _pad1: 0,
                exposure: DEFAULT_EXPOSURE,
                _pad2: 0.0,
                _pad3: 0.0,
                _pad4: 0.0,
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let targets = RtTargets::new(&device, width, height);

        Self {
            device,
            queue,
            trace_bgl,
            atrous_bgl,
            tonemap_bgl,
            blit_bgl,
            blit_pipelines: std::cell::RefCell::new(Vec::new()),
            trace_pipeline,
            atrous_pipeline,
            tonemap_pipeline,
            pt_uniforms,
            denoise_uniforms,
            tonemap_uniforms,
            targets,
            bvh: None,
            width,
            height,
            accum_index: 0,
            sample_count: 0,
            last_camera: None,
            last_scene_generation: None,
        }
    }

    /// Resize path-tracer targets and reset progressive accumulation.
    pub fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        self.targets = RtTargets::new(&self.device, width, height);
        self.reset_accumulation();
    }

    /// Reset progressive accumulation (e.g. when camera moves or scene changes).
    pub fn reset_accumulation(&mut self) {
        self.sample_count = 0;
        self.accum_index = 0;
    }

    /// Number of progressive samples accumulated since the last reset.
    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    /// Output `rgba8unorm` tonemapped texture view for viewport presentation.
    pub fn output_view(&self) -> &wgpu::TextureView {
        &self.targets.output_view
    }

    /// Upload scene BVH buffers when `scene_generation` changes (or on first build).
    pub fn update_scene(
        &mut self,
        scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        style: &CaptureStyle,
        scene_generation: u64,
    ) {
        if self.last_scene_generation == Some(scene_generation) && self.bvh.is_some() {
            return;
        }
        let cpu_bvh = BvhScene::from_scene(scene, camera, viewport, style);
        self.upload_bvh(&cpu_bvh);
        self.last_scene_generation = Some(scene_generation);
        self.reset_accumulation();
    }

    fn upload_bvh(&mut self, cpu_bvh: &BvhScene) {
        let nodes = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio rt bvh nodes"),
                contents: bytemuck::cast_slice(&cpu_bvh.nodes),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let triangles = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio rt triangles"),
                contents: bytemuck::cast_slice(&cpu_bvh.triangles),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let materials = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio rt materials"),
                contents: bytemuck::cast_slice(&cpu_bvh.materials),
                usage: wgpu::BufferUsages::STORAGE,
            });
        self.bvh = Some(GpuBvhBuffers {
            nodes,
            triangles,
            materials,
            bounds_min: cpu_bvh.bounds_min,
            bounds_max: cpu_bvh.bounds_max,
            triangle_count: cpu_bvh.triangle_count,
        });
    }

    /// Encode one progressive Studio RT sample into `encoder` when idle, or signal interactive
    /// rasterizer fallback during active camera manipulation.
    pub fn encode_progressive_step(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        is_interacting: bool,
    ) -> ProgressiveStep {
        if is_interacting {
            self.reset_accumulation();
            self.last_camera = None;
            return ProgressiveStep::InteractiveFallback;
        }

        let sig = CameraSignature::from_state(camera, background, style);
        if self.last_camera != Some(sig) {
            self.reset_accumulation();
            self.last_camera = Some(sig);
        }

        if self.bvh.is_none() {
            return ProgressiveStep::InteractiveFallback;
        }

        let Some(uniforms) = self.build_uniforms(camera, background, style, self.sample_count)
        else {
            return ProgressiveStep::InteractiveFallback;
        };
        self.queue
            .write_buffer(&self.pt_uniforms, 0, bytemuck::bytes_of(&uniforms));

        self.encode_trace_pass(encoder);
        self.sample_count = self.sample_count.saturating_add(1);
        self.encode_denoise_and_tonemap(encoder);

        ProgressiveStep::Accumulated {
            sample_count: self.sample_count,
        }
    }

    /// Advance progressive Studio RT accumulation by 1 sample when idle, or signal interactive
    /// rasterizer fallback during active camera manipulation.
    pub fn step_progressive(
        &mut self,
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        is_interacting: bool,
    ) -> ProgressiveStep {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cadio rt progressive frame"),
            });
        let step =
            self.encode_progressive_step(&mut encoder, camera, background, style, is_interacting);
        if matches!(step, ProgressiveStep::Accumulated { .. }) {
            self.queue.submit(Some(encoder.finish()));
        }
        step
    }

    /// Blit the tonemapped Studio RT output texture onto a desktop viewport swapchain target.
    pub fn encode_present(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) {
        let mut pipelines = self.blit_pipelines.borrow_mut();
        let pipeline = match pipelines.iter().position(|(f, _)| *f == format) {
            Some(idx) => &pipelines[idx].1,
            None => {
                let shader = self
                    .device
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("cadio rt blit shader"),
                        source: wgpu::ShaderSource::Wgsl(RT_BLIT_WGSL.into()),
                    });
                let layout = self
                    .device
                    .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("cadio rt blit layout"),
                        bind_group_layouts: &[Some(&self.blit_bgl)],
                        immediate_size: 0,
                    });
                let fs_entry = if format.is_srgb() {
                    "fs_to_linear"
                } else {
                    "fs_direct"
                };
                let pipeline =
                    self.device
                        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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

        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio rt blit bg"),
            layout: &self.blit_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&self.targets.output_view),
            }],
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

    /// Deterministically render `spp` samples for headless `view.capture` and read back RGBA8 bytes.
    pub fn render_spp(
        &mut self,
        scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        spp: u32,
    ) -> Option<Vec<u8>> {
        let spp = spp.clamp(1, 512);
        let viewport = cadio_viewer::Viewport::new(self.width as f32, self.height as f32);
        let cpu_bvh = BvhScene::from_scene(scene, camera, viewport, style);
        self.upload_bvh(&cpu_bvh);
        self.reset_accumulation();

        // Dispatch progressive samples deterministically (sample_index = 0..spp).
        for sample_idx in 0..spp {
            let uniforms = self.build_uniforms(camera, background, style, sample_idx)?;
            self.queue
                .write_buffer(&self.pt_uniforms, 0, bytemuck::bytes_of(&uniforms));
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("cadio rt sample"),
                });
            self.encode_trace_pass(&mut encoder);
            self.queue.submit(Some(encoder.finish()));
            self.sample_count = sample_idx + 1;
        }

        // Run A-Trous denoiser + ACES tonemap + readback in one final submission.
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cadio rt postprocess + readback"),
            });
        self.encode_denoise_and_tonemap(&mut encoder);

        let unpadded = self.width * 4;
        let bytes_per_row = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadio rt readback"),
            size: u64::from(bytes_per_row) * u64::from(self.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.targets.output,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());

        let mut rgba = Vec::with_capacity((unpadded * self.height) as usize);
        if let Ok(mapped) = slice.get_mapped_range() {
            if bytes_per_row == unpadded {
                rgba.extend_from_slice(&mapped[..(unpadded * self.height) as usize]);
            } else {
                for row in 0..self.height as usize {
                    let start = row * (bytes_per_row as usize);
                    rgba.extend_from_slice(&mapped[start..start + unpadded as usize]);
                }
            }
        }
        readback.unmap();
        (rgba.len() == (unpadded * self.height) as usize).then_some(rgba)
    }

    fn build_uniforms(
        &self,
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        sample_index: u32,
    ) -> Option<PtUniforms> {
        let viewport = cadio_viewer::Viewport::new(self.width as f32, self.height as f32);
        let center_ray = camera.ray(
            cadio_viewer::Point2::new(viewport.width * 0.5, viewport.height * 0.5),
            viewport,
        )?;
        let right_ray = camera.ray(
            cadio_viewer::Point2::new(viewport.width, viewport.height * 0.5),
            viewport,
        )?;
        let top_ray = camera.ray(
            cadio_viewer::Point2::new(viewport.width * 0.5, 0.0),
            viewport,
        )?;

        let eye = center_ray.0;
        let forward = center_ray.1.normalize()?;
        let is_ortho = camera.projection() == cadio_viewer::Projection::Orthographic;

        let (right, up, fwd_w, right_w) = if is_ortho {
            let r_off = right_ray.0 - eye;
            let u_off = top_ray.0 - eye;
            let half_w = r_off.length().max(1.0e-5);
            let half_h = u_off.length().max(1.0e-5);
            (r_off.normalize()?, u_off.normalize()?, half_h, half_w)
        } else {
            let r_raw = right_ray.1 - forward * right_ray.1.dot(forward);
            let u_raw = top_ray.1 - forward * top_ray.1.dot(forward);
            let tan_half_fov = (cadio_viewer::FIELD_OF_VIEW_Y * 0.5).tan();
            let aspect = viewport.width / viewport.height;
            (r_raw.normalize()?, u_raw.normalize()?, tan_half_fov, aspect)
        };

        let bg_lin = [
            srgb_byte_to_linear(background[0]),
            srgb_byte_to_linear(background[1]),
            srgb_byte_to_linear(background[2]),
        ];
        let dark_theme = style.dark_theme.unwrap_or_else(|| {
            ((u16::from(background[0]) + u16::from(background[1]) + u16::from(background[2])) / 3)
                < 128
        });

        let (bounds_min, bounds_max, tri_count) = match &self.bvh {
            Some(bvh) => (bvh.bounds_min, bvh.bounds_max, bvh.triangle_count),
            None => ([0.0; 3], [0.0; 3], 0),
        };
        let center = [
            (bounds_min[0] + bounds_max[0]) * 0.5,
            (bounds_min[1] + bounds_max[1]) * 0.5,
            (bounds_min[2] + bounds_max[2]) * 0.5,
        ];
        let dx = bounds_max[0] - bounds_min[0];
        let dy = bounds_max[1] - bounds_min[1];
        let dz = bounds_max[2] - bounds_min[2];
        let scene_radius = ((dx * dx + dy * dy + dz * dz).sqrt() * 0.5).max(0.5);
        let ground_eps = (scene_radius * 0.002).clamp(1.0e-4, 0.05);
        let ground_height = if camera.z_up() {
            bounds_min[2] - ground_eps
        } else {
            bounds_min[1] - ground_eps
        };

        Some(PtUniforms {
            cam_eye: [eye.x, eye.y, eye.z, if is_ortho { 1.0 } else { 0.0 }],
            cam_forward: [forward.x, forward.y, forward.z, fwd_w],
            cam_right: [right.x, right.y, right.z, right_w],
            cam_up: [up.x, up.y, up.z, if camera.z_up() { 1.0 } else { 0.0 }],
            background: [
                bg_lin[0],
                bg_lin[1],
                bg_lin[2],
                if dark_theme { 1.0 } else { 0.0 },
            ],
            ground_info: [
                ground_height,
                if style.ground_shadow { 1.0 } else { 0.0 },
                scene_radius,
                DEFAULT_EXPOSURE,
            ],
            scene_center: [center[0], center[1], center[2], 0.0],
            clip_plane: style.section_plane,
            dims: [self.width, self.height, sample_index, tri_count],
        })
    }

    fn encode_trace_pass(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let Some(ref bvh) = self.bvh else {
            return;
        };
        let read_idx = self.accum_index;
        let write_idx = 1 - self.accum_index;

        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio rt trace bg"),
            layout: &self.trace_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.pt_uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: bvh.nodes.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: bvh.triangles.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: bvh.materials.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(
                        &self.targets.accum_views[read_idx],
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(
                        &self.targets.accum_views[write_idx],
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(
                        &self.targets.guide_views[write_idx],
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(
                        &self.targets.guide_views[read_idx],
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(
                        &self.targets.albedo_views[write_idx],
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::TextureView(
                        &self.targets.albedo_views[read_idx],
                    ),
                },
            ],
        });

        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cadio rt trace pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.trace_pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups(
            self.width.div_ceil(WORKGROUP_SIZE),
            self.height.div_ceil(WORKGROUP_SIZE),
            1,
        );
        drop(pass);

        self.accum_index = write_idx;
    }

    fn encode_denoise_and_tonemap(&self, encoder: &mut wgpu::CommandEncoder) {
        let wg_x = self.width.div_ceil(WORKGROUP_SIZE);
        let wg_y = self.height.div_ceil(WORKGROUP_SIZE);
        let spp = self.sample_count.max(1);

        let tm = TonemapUniforms {
            width: self.width,
            height: self.height,
            _pad0: 0,
            _pad1: 0,
            exposure: DEFAULT_EXPOSURE,
            _pad2: 0.0,
            _pad3: 0.0,
            _pad4: 0.0,
        };
        self.queue
            .write_buffer(&self.tonemap_uniforms, 0, bytemuck::bytes_of(&tm));

        // Adaptive edge-preserving A-Trous denoiser schedule:
        // - spp >= 128: skip spatial blur entirely (converged Monte Carlo is razor-sharp)
        // - spp >= 32:  1 tight pass (step_size = 1, sigma_color = 0.08, sigma_normal = 0.08, sigma_depth = 0.015)
        // - spp < 32:   2 passes (step_size = 1, 2) with adaptive sigma_color and strict normal/depth edges
        let hdr_view: &wgpu::TextureView = if spp >= 128 {
            &self.targets.accum_views[self.accum_index]
        } else if spp >= 32 {
            let dn = DenoiseUniforms {
                width: self.width,
                height: self.height,
                step_size: 1,
                demodulate_input: 1,
                sigma_color: 0.08,
                sigma_normal: 0.08,
                sigma_depth: 0.015,
                remodulate_output: 1,
            };
            self.queue
                .write_buffer(&self.denoise_uniforms[0], 0, bytemuck::bytes_of(&dn));
            self.encode_atrous_pass(
                encoder,
                &self.targets.accum_views[self.accum_index],
                &self.targets.denoise_views[0],
                0,
                wg_x,
                wg_y,
            );
            &self.targets.denoise_views[0]
        } else {
            let base_sigma = (0.26 / (1.0 + (spp as f32).sqrt() * 0.25)).clamp(0.09, 0.24);
            let configs = [
                (1i32, base_sigma, 0.08f32, 0.02f32, 1u32, 0u32),
                (2i32, base_sigma * 0.70, 0.08f32, 0.02f32, 0u32, 1u32),
            ];
            for (i, &(step, sigma_color, sigma_normal, sigma_depth, demod, remod)) in
                configs.iter().enumerate()
            {
                let dn = DenoiseUniforms {
                    width: self.width,
                    height: self.height,
                    step_size: step,
                    demodulate_input: demod,
                    sigma_color,
                    sigma_normal,
                    sigma_depth,
                    remodulate_output: remod,
                };
                self.queue
                    .write_buffer(&self.denoise_uniforms[i], 0, bytemuck::bytes_of(&dn));
            }
            self.encode_atrous_pass(
                encoder,
                &self.targets.accum_views[self.accum_index],
                &self.targets.denoise_views[0],
                0,
                wg_x,
                wg_y,
            );
            self.encode_atrous_pass(
                encoder,
                &self.targets.denoise_views[0],
                &self.targets.denoise_views[1],
                1,
                wg_x,
                wg_y,
            );
            &self.targets.denoise_views[1]
        };

        // ACES Filmic tonemap: hdr_view -> output (rgba8unorm)
        let tm_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio rt tonemap bg"),
            layout: &self.tonemap_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 20,
                    resource: self.tonemap_uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 21,
                    resource: wgpu::BindingResource::TextureView(hdr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 22,
                    resource: wgpu::BindingResource::TextureView(&self.targets.output_view),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cadio rt tonemap pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.tonemap_pipeline);
        pass.set_bind_group(0, &tm_bg, &[]);
        pass.dispatch_workgroups(wg_x, wg_y, 1);
    }

    fn encode_atrous_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        src_view: &wgpu::TextureView,
        dst_view: &wgpu::TextureView,
        uniform_idx: usize,
        wg_x: u32,
        wg_y: u32,
    ) {
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio rt atrous bg"),
            layout: &self.atrous_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: self.denoise_uniforms[uniform_idx].as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::TextureView(src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: wgpu::BindingResource::TextureView(
                        &self.targets.guide_views[self.accum_index],
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 13,
                    resource: wgpu::BindingResource::TextureView(dst_view),
                },
                wgpu::BindGroupEntry {
                    binding: 14,
                    resource: wgpu::BindingResource::TextureView(
                        &self.targets.albedo_views[self.accum_index],
                    ),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cadio rt atrous pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.atrous_pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups(wg_x, wg_y, 1);
    }
}

/// Render a deterministic headless Studio RT path-traced capture at `spp` samples per pixel.
pub fn render_studio_rt(
    scene: &[cadio_viewer::SceneEntity],
    camera: &cadio_viewer::CameraState,
    width: u32,
    height: u32,
    background: [u8; 3],
    style: &CaptureStyle,
    spp: u32,
) -> Option<Capture> {
    let mut tracer = StudioPathTracer::new(width, height)?;
    let rgba = tracer.render_spp(scene, camera, background, style, spp)?;
    let image = image::RgbaImage::from_raw(width, height, rgba)?;
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(Capture { png, width, height })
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
