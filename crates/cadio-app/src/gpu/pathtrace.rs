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

use super::bvh::{BvhScene, GpuTriGeom, GpuTriShade};
use super::pathtrace_gbuffer::{PrimaryGBuffer, PtUniforms};
use super::pathtrace_present::{Rgba8Readback, RtPresenter, RtTargets, read_rgba32f_texture};
use super::pathtrace_svgf::{
    CameraProjectionBasis, SvgfPipeline, storage_ro_entry, storage_tex_entry,
    unfilterable_tex_entry, uniform_entry,
};
use super::{pathtrace_hw, pathtrace_oidn, pathtrace_unet, shared_device, srgb_byte_to_linear};
use crate::session::{Capture, CaptureStyle};
use std::sync::Arc;
use wgpu::util::DeviceExt as _;

const WORKGROUP_SIZE: u32 = 8;
const DEFAULT_EXPOSURE: f32 = 1.05;
const OFFLINE_MAX_BATCH_SPP: u32 = 8;
/// Target primary rays per GPU submission so older GPUs / WDDM 2s TDR never time out.
const OFFLINE_RAY_BUDGET_PER_SUBMIT: u64 = 2_500_000;

static LAST_RT_BACKEND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Clear the last recorded Studio RT execution backend before starting a new render sequence.
pub fn clear_last_rt_backend() {
    LAST_RT_BACKEND.store(0, std::sync::atomic::Ordering::Relaxed);
}

/// Return the Studio RT backend actually executed by the most recent `render_spp` call.
pub fn last_rt_backend_name() -> Option<&'static str> {
    match LAST_RT_BACKEND.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Some("software_bvh"),
        2 => Some("hardware_ray_query"),
        _ => None,
    }
}

/// Whether Cadio's shared process GPU device supports hardware ray queries.
///
/// Desktop shells like `nsh-engine` strip `wgpu::Features::all_experimental_mask()` when opening
/// their presentation device; inspecting `shared_device()` lets progressive Studio RT run on the
/// hardware ray-query device when available and copy the tonemapped RGBA8 frame into the viewport.
pub fn shared_device_has_hw_ray_query() -> bool {
    shared_device().is_some_and(|(device, _)| {
        device
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
    })
}

fn offline_batch_spp(width: u32, height: u32) -> u32 {
    let pixels = u64::from(width.max(1)) * u64::from(height.max(1));
    let budget = (OFFLINE_RAY_BUDGET_PER_SUBMIT / pixels) as u32;
    budget.clamp(1, OFFLINE_MAX_BATCH_SPP)
}

/// Outcome of a single progressive Studio RT viewport frame tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressiveStep {
    /// Camera or scene is actively being manipulated without interactive SVGF; caller should
    /// display the interactive rasterizer.
    InteractiveFallback,
    /// Interactive camera motion stayed in Studio RT via motion vectors + SVGF reprojection.
    InteractiveSvgf { history_frames: u32 },
    /// Progressive unbiased `1/N` samples were accumulated, denoised, and tonemapped.
    Accumulated { sample_count: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SvgfStyleSignature {
    ortho: bool,
    z_up: bool,
    clip_plane: [u32; 4],
    ground_shadow: bool,
    dark_theme: Option<bool>,
    background: [u8; 3],
}

impl SvgfStyleSignature {
    fn from_state(
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
    ) -> Self {
        Self {
            ortho: camera.projection() == cadio_viewer::Projection::Orthographic,
            z_up: camera.z_up(),
            clip_plane: style.section_plane.map(f32::to_bits),
            ground_shadow: style.ground_shadow,
            dark_theme: style.dark_theme,
            background,
        }
    }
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
    dark_theme: Option<bool>,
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
            dark_theme: style.dark_theme,
            background,
        }
    }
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
    tri_geom: wgpu::Buffer,
    tri_shade: wgpu::Buffer,
    materials: wgpu::Buffer,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
    triangle_count: u32,
    has_transmissive: bool,
}

/// Progressive Studio RT GPU path tracer with A-Trous denoiser and ACES tonemapping.
pub struct StudioPathTracer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    trace_bgl: wgpu::BindGroupLayout,
    atrous_bgl: wgpu::BindGroupLayout,
    tonemap_bgl: wgpu::BindGroupLayout,
    presenter: RtPresenter,
    trace_pipeline: wgpu::ComputePipeline,
    trace_hw: Option<pathtrace_hw::HwTrace>,
    atrous_pipeline: wgpu::ComputePipeline,
    tonemap_pipeline: wgpu::ComputePipeline,
    pt_uniforms: wgpu::Buffer,
    denoise_uniforms: [wgpu::Buffer; 3],
    tonemap_uniforms: wgpu::Buffer,
    targets: RtTargets,
    gbuffer: PrimaryGBuffer,
    svgf: SvgfPipeline,
    gbuffer_dirty: bool,
    use_gbuffer: bool,
    interactive_svgf: bool,
    bvh: Option<GpuBvhBuffers>,
    hw_scene: Option<pathtrace_hw::HardwareScene>,
    width: u32,
    height: u32,
    accum_index: usize,
    sample_count: u32,
    active_backend: &'static str,
    last_camera: Option<CameraSignature>,
    last_svgf_style: Option<SvgfStyleSignature>,
    last_scene_generation: Option<u64>,
    unet: Option<pathtrace_unet::GpuUnetDenoiser>,
    readback: Rgba8Readback,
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
                unfilterable_tex_entry(15),
                unfilterable_tex_entry(16),
                unfilterable_tex_entry(17),
                storage_ro_entry(18),
                storage_tex_entry(19, wgpu::TextureFormat::Rgba32Float),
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

        let presenter = RtPresenter::new(&device);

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
        let trace_hw = if device
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
        {
            pathtrace_hw::HwTrace::new(&device)
        } else {
            None
        };
        let active_backend = if trace_hw.is_some() {
            "hardware_ray_query"
        } else {
            "software_bvh"
        };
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
                    sigma_normal: 0.10,
                    sigma_depth: 0.025,
                    remodulate_output: 0,
                }),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        };
        let denoise_uniforms = [make_dn_buf(1), make_dn_buf(2), make_dn_buf(4)];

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
        let gbuffer = PrimaryGBuffer::new(&device, width, height);
        let svgf = SvgfPipeline::new(&device, width, height);

        Self {
            device,
            queue,
            trace_bgl,
            atrous_bgl,
            tonemap_bgl,
            presenter,
            trace_pipeline,
            trace_hw,
            atrous_pipeline,
            tonemap_pipeline,
            pt_uniforms,
            denoise_uniforms,
            tonemap_uniforms,
            targets,
            gbuffer,
            svgf,
            gbuffer_dirty: true,
            use_gbuffer: true,
            interactive_svgf: true,
            bvh: None,
            hw_scene: None,
            width,
            height,
            accum_index: 0,
            sample_count: 0,
            active_backend,
            last_camera: None,
            last_svgf_style: None,
            last_scene_generation: None,
            unet: None,
            readback: Rgba8Readback::default(),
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
        self.gbuffer = PrimaryGBuffer::new(&self.device, width, height);
        self.svgf.resize(&self.device, width, height);
        self.readback.clear();
        self.gbuffer_dirty = true;
        self.reset_accumulation();
    }

    /// Enable or disable zero-raster-fallback interactive SVGF during camera manipulation.
    pub fn set_interactive_svgf(&mut self, enabled: bool) {
        self.interactive_svgf = enabled;
        if !enabled {
            self.svgf.invalidate_history();
            self.last_svgf_style = None;
        }
    }

    /// Whether interactive SVGF is enabled and backed by a non-CPU hardware ray-query device.
    pub fn supports_interactive_svgf(&self, style: &CaptureStyle) -> bool {
        self.interactive_svgf
            && self.use_hardware(style)
            && !super::is_software_adapter()
            && std::env::var("CADIO_RT_INTERACTIVE_RASTER").as_deref() != Ok("1")
    }

    /// Number of consecutive SVGF temporal history frames integrated at the current resolution.
    pub fn svgf_history_frames(&self) -> u32 {
        self.svgf.history_frames()
    }

    /// Enable or disable the rasterized primary G-buffer hybrid first-bounce path.
    pub fn set_hybrid_gbuffer(&mut self, enabled: bool) {
        if self.use_gbuffer != enabled {
            self.use_gbuffer = enabled;
            self.gbuffer_dirty = true;
        }
    }

    /// Whether the hybrid raster G-buffer path is enabled.
    pub fn hybrid_gbuffer_enabled(&self) -> bool {
        self.use_gbuffer
    }

    /// Reset progressive accumulation (e.g. when camera moves or scene changes).
    pub fn reset_accumulation(&mut self) {
        self.sample_count = 0;
        self.accum_index = 0;
        self.svgf.invalidate_history();
        self.last_svgf_style = None;
    }

    /// Number of progressive samples accumulated since the last reset.
    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    /// Active Studio RT tracing backend selected for the last scene/style.
    pub fn backend_name(&self) -> &'static str {
        self.active_backend
    }

    fn use_hardware(&self, style: &CaptureStyle) -> bool {
        let plane = style.section_plane;
        let clip_active = plane[0] * plane[0] + plane[1] * plane[1] + plane[2] * plane[2] > 1.0e-8;
        self.trace_hw.is_some()
            && self.hw_scene.is_some()
            && self.bvh.as_ref().is_some_and(|bvh| bvh.triangle_count > 0)
            && !clip_active
    }

    fn select_backend(&mut self, style: &CaptureStyle) -> bool {
        let use_hw = self.use_hardware(style);
        self.active_backend = if use_hw {
            "hardware_ray_query"
        } else {
            "software_bvh"
        };
        use_hw
    }

    /// Output `rgba8unorm` tonemapped texture view for viewport presentation.
    pub fn output_view(&self) -> &wgpu::TextureView {
        &self.targets.output_view
    }

    /// Whether the uploaded GPU BVH is stale for `scene_generation` (or not yet built).
    pub fn needs_scene_update(&self, scene_generation: u64) -> bool {
        self.last_scene_generation != Some(scene_generation) || self.bvh.is_none()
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
        if !self.needs_scene_update(scene_generation) {
            return;
        }
        let cpu_bvh = BvhScene::from_scene(scene, camera, viewport, style);
        self.upload_bvh(&cpu_bvh);
        let _ = self.select_backend(style);
        self.last_scene_generation = Some(scene_generation);
        self.reset_accumulation();
    }

    /// Upload scene BVH buffers directly from shared `Arc<SceneEntity>` references without cloning.
    pub fn update_scene_shared(
        &mut self,
        scene: &[Arc<cadio_viewer::SceneEntity>],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        style: &CaptureStyle,
        scene_generation: u64,
    ) {
        if !self.needs_scene_update(scene_generation) {
            return;
        }
        let cpu_bvh = BvhScene::from_scene_shared(scene, camera, viewport, style);
        self.upload_bvh(&cpu_bvh);
        let _ = self.select_backend(style);
        self.last_scene_generation = Some(scene_generation);
        self.reset_accumulation();
    }

    fn upload_bvh(&mut self, cpu_bvh: &BvhScene) {
        let mut geom_data: Vec<GpuTriGeom> = Vec::with_capacity(cpu_bvh.triangles.len());
        let mut shade_data: Vec<GpuTriShade> = Vec::with_capacity(cpu_bvh.triangles.len());
        for tri in &cpu_bvh.triangles {
            let (g, s) = tri.split();
            geom_data.push(g);
            shade_data.push(s);
        }
        let wide_nodes = cpu_bvh.pack_bvh2();
        let nodes = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio rt bvh2 nodes"),
                contents: bytemuck::cast_slice(&wide_nodes),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let tri_geom = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio rt tri geom"),
                contents: bytemuck::cast_slice(&geom_data),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let tri_shade = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio rt tri shade"),
                contents: bytemuck::cast_slice(&shade_data),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let materials = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio rt materials"),
                contents: bytemuck::cast_slice(&cpu_bvh.materials),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let hw_scene = if self.trace_hw.is_some() {
            pathtrace_hw::build_hardware_scene(&self.device, &self.queue, cpu_bvh)
        } else {
            None
        };
        let has_transmissive = cpu_bvh.has_transmissive_materials();
        self.bvh = Some(GpuBvhBuffers {
            nodes,
            tri_geom,
            tri_shade,
            materials,
            bounds_min: cpu_bvh.bounds_min,
            bounds_max: cpu_bvh.bounds_max,
            triangle_count: cpu_bvh.triangle_count,
            has_transmissive,
        });
        self.hw_scene = hw_scene;
        self.gbuffer_dirty = true;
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
        self.encode_progressive_batch(encoder, camera, background, style, is_interacting, 1)
    }

    /// Encode `batch_spp` progressive Studio RT samples into `encoder` in a single trace dispatch
    /// followed by one A-Trous denoise + tonemap pass, amortizing post-processing across samples.
    pub fn encode_progressive_batch(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        is_interacting: bool,
        batch_spp: u32,
    ) -> ProgressiveStep {
        if is_interacting {
            if self.supports_interactive_svgf(style) {
                return self
                    .encode_interactive_svgf_batch(encoder, camera, background, style, batch_spp);
            }
            self.reset_accumulation();
            self.last_camera = None;
            return ProgressiveStep::InteractiveFallback;
        }

        self.svgf.invalidate_history();
        self.last_svgf_style = None;

        let sig = CameraSignature::from_state(camera, background, style);
        if self.last_camera != Some(sig) {
            self.sample_count = 0;
            self.accum_index = 0;
            self.gbuffer_dirty = true;
            self.last_camera = Some(sig);
        }

        if self.bvh.is_none() {
            return ProgressiveStep::InteractiveFallback;
        }

        let batch = batch_spp.clamp(1, OFFLINE_MAX_BATCH_SPP);
        let Some((uniforms, _)) =
            self.build_uniforms(camera, background, style, self.sample_count, batch, false)
        else {
            return ProgressiveStep::InteractiveFallback;
        };
        self.queue
            .write_buffer(&self.pt_uniforms, 0, bytemuck::bytes_of(&uniforms));

        let use_hw = self.select_backend(style);
        LAST_RT_BACKEND.store(
            if use_hw { 2 } else { 1 },
            std::sync::atomic::Ordering::Relaxed,
        );
        self.encode_gbuffer_if_dirty(encoder);
        self.encode_trace_pass(encoder, use_hw);
        self.sample_count = self.sample_count.saturating_add(batch);
        self.encode_denoise_and_tonemap(encoder);

        ProgressiveStep::Accumulated {
            sample_count: self.sample_count,
        }
    }

    /// Encode one interactive Studio RT frame with screen-space motion vectors, SVGF temporal
    /// reprojection, 3x3 spatial variance bootstrapping, variance-guided A-Trous, and tonemapping.
    pub fn encode_interactive_svgf_batch(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        batch_spp: u32,
    ) -> ProgressiveStep {
        if self.bvh.is_none() {
            return ProgressiveStep::InteractiveFallback;
        }
        let style_sig = SvgfStyleSignature::from_state(camera, background, style);
        if self.last_svgf_style != Some(style_sig) {
            self.svgf.invalidate_history();
            self.last_svgf_style = Some(style_sig);
        }
        let cam_sig = CameraSignature::from_state(camera, background, style);
        if self.last_camera != Some(cam_sig) {
            self.gbuffer_dirty = true;
            self.last_camera = Some(cam_sig);
        }
        self.sample_count = 0;

        let batch = batch_spp.clamp(1, 4);
        let frame_seed = self.svgf.next_interactive_seed();
        let Some((uniforms, cur_basis)) =
            self.build_uniforms(camera, background, style, frame_seed, batch, true)
        else {
            return ProgressiveStep::InteractiveFallback;
        };
        self.queue
            .write_buffer(&self.pt_uniforms, 0, bytemuck::bytes_of(&uniforms));

        let use_hw = self.select_backend(style);
        LAST_RT_BACKEND.store(
            if use_hw { 2 } else { 1 },
            std::sync::atomic::Ordering::Relaxed,
        );
        self.encode_gbuffer_if_dirty(encoder);
        self.encode_trace_pass(encoder, use_hw);
        let cur_idx = self.accum_index;
        self.svgf.encode_svgf(
            &self.device,
            &self.queue,
            encoder,
            &self.targets.accum_views[cur_idx],
            &self.targets.guide_views[cur_idx],
            &self.targets.albedo_views[cur_idx],
            &self.targets.denoise_views,
            cur_basis,
            true,
        );
        pathtrace_oidn::record_denoiser_used("atrous_svgf");
        self.encode_tonemap(encoder);

        ProgressiveStep::InteractiveSvgf {
            history_frames: self.svgf.history_frames(),
        }
    }

    /// Advance progressive Studio RT accumulation by 1 sample when idle, or run interactive SVGF
    /// on hardware ray-query devices during active camera manipulation.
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
        if !matches!(step, ProgressiveStep::InteractiveFallback) {
            self.queue.submit(Some(encoder.finish()));
        }
        step
    }

    /// Execute one interactive SVGF frame and read back tightly packed RGBA8 bytes into `dst_rgba`.
    pub fn step_interactive_svgf_rgba(
        &mut self,
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        batch_spp: u32,
        dst_rgba: &mut Vec<u8>,
    ) -> ProgressiveStep {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cadio rt interactive svgf + readback"),
            });
        let step =
            self.encode_interactive_svgf_batch(&mut encoder, camera, background, style, batch_spp);
        if matches!(step, ProgressiveStep::InteractiveFallback) {
            return step;
        }
        if self.finish_rgba_readback(encoder, dst_rgba) {
            step
        } else {
            ProgressiveStep::InteractiveFallback
        }
    }

    /// Advance progressive Studio RT accumulation by `batch_spp` samples, copy the tonemapped
    /// `Rgba8Unorm` frame through a reusable staging buffer, and write tightly packed RGBA8 bytes
    /// into `dst_rgba`. Intended for background cross-device hardware ray-query workers.
    pub fn step_progressive_batch_rgba(
        &mut self,
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        is_interacting: bool,
        batch_spp: u32,
        dst_rgba: &mut Vec<u8>,
    ) -> ProgressiveStep {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cadio rt progressive batch + readback"),
            });
        let step = self.encode_progressive_batch(
            &mut encoder,
            camera,
            background,
            style,
            is_interacting,
            batch_spp,
        );
        if matches!(step, ProgressiveStep::InteractiveFallback) {
            return step;
        }
        if self.finish_rgba_readback(encoder, dst_rgba) {
            step
        } else {
            ProgressiveStep::InteractiveFallback
        }
    }

    fn finish_rgba_readback(
        &mut self,
        encoder: wgpu::CommandEncoder,
        dst_rgba: &mut Vec<u8>,
    ) -> bool {
        self.readback.submit_and_read(
            &self.device,
            &self.queue,
            encoder,
            &self.targets.output,
            self.width,
            self.height,
            dst_rgba,
        )
    }

    /// Read back the current frame's `Rgba32Float` motion-vector texture (for GPU diagnostics/tests).
    pub fn read_motion_vectors(&self) -> Option<Vec<f32>> {
        read_rgba32f_texture(
            &self.device,
            &self.queue,
            self.svgf.motion_texture(),
            self.width,
            self.height,
        )
    }

    /// Blit the tonemapped Studio RT output texture onto a desktop viewport swapchain target.
    pub fn encode_present(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) {
        self.presenter.encode_present(
            &self.device,
            encoder,
            &self.targets.output_view,
            target,
            format,
        );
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
        let use_hw = self.select_backend(style);
        LAST_RT_BACKEND.store(
            if use_hw { 2 } else { 1 },
            std::sync::atomic::Ordering::Relaxed,
        );

        // Dispatch progressive samples deterministically in TDR-safe batches.
        let max_batch = offline_batch_spp(self.width, self.height);
        let mut rendered: u32 = 0;
        while rendered < spp {
            let batch = (spp - rendered).min(max_batch);
            let (uniforms, _) =
                self.build_uniforms(camera, background, style, rendered, batch, false)?;
            self.queue
                .write_buffer(&self.pt_uniforms, 0, bytemuck::bytes_of(&uniforms));
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("cadio rt sample batch"),
                });
            self.encode_gbuffer_if_dirty(&mut encoder);
            self.encode_trace_pass(&mut encoder, use_hw);
            self.queue.submit(Some(encoder.finish()));
            rendered += batch;
            self.sample_count = rendered;
        }

        // Optional external Intel OIDN AI denoiser before falling back to GPU A-Trous.
        if pathtrace_oidn::oidn_requested()
            && let Some(binary) = pathtrace_oidn::find_oidn_binary()
            && let (Some(color), Some(albedo), Some(guide)) = (
                read_rgba32f_texture(
                    &self.device,
                    &self.queue,
                    &self.targets.accum[self.accum_index],
                    self.width,
                    self.height,
                ),
                read_rgba32f_texture(
                    &self.device,
                    &self.queue,
                    &self.targets.albedo[self.accum_index],
                    self.width,
                    self.height,
                ),
                read_rgba32f_texture(
                    &self.device,
                    &self.queue,
                    &self.targets.guide[self.accum_index],
                    self.width,
                    self.height,
                ),
            )
            && let Some(rgba) = pathtrace_oidn::denoise_oidn(
                &binary,
                self.width,
                self.height,
                &pathtrace_oidn::pack_rgb(&color),
                &pathtrace_oidn::pack_rgb(&albedo),
                &pathtrace_oidn::pack_rgb(&guide),
            )
        {
            pathtrace_oidn::record_denoiser_used("oidn");
            return Some(rgba);
        }

        // Run the selected GPU denoiser + ACES tonemap + readback in one final submission.
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cadio rt postprocess + readback"),
            });
        match pathtrace_oidn::denoiser_preference() {
            pathtrace_oidn::DenoiserPreference::AtrousSvgf => {
                self.encode_atrous_denoise(&mut encoder);
                pathtrace_oidn::record_denoiser_used("atrous_svgf");
            }
            _ => {
                if self.encode_unet_denoise() {
                    pathtrace_oidn::record_denoiser_used("oidn_gpu");
                } else {
                    self.encode_atrous_denoise(&mut encoder);
                    pathtrace_oidn::record_denoiser_used("atrous_svgf");
                }
            }
        }
        self.encode_tonemap(&mut encoder);
        let mut rgba = Vec::new();
        self.finish_rgba_readback(encoder, &mut rgba)
            .then_some(rgba)
    }

    fn build_uniforms(
        &self,
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        sample_index: u32,
        samples_per_dispatch: u32,
        fresh_frame: bool,
    ) -> Option<(PtUniforms, CameraProjectionBasis)> {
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

        let (bounds_min, bounds_max, tri_count, has_transmissive) = match &self.bvh {
            Some(bvh) => (
                bvh.bounds_min,
                bvh.bounds_max,
                bvh.triangle_count,
                bvh.has_transmissive,
            ),
            None => ([0.0; 3], [0.0; 3], 0, false),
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

        let cur_basis = CameraProjectionBasis::from_basis(
            [eye.x, eye.y, eye.z],
            [forward.x, forward.y, forward.z],
            [right.x, right.y, right.z],
            [up.x, up.y, up.z],
            fwd_w,
            right_w,
            is_ortho,
            self.width,
            self.height,
        );
        let (prev_view_proj, prev_cam_eye, prev_cam_forward) =
            self.svgf.prev_camera_uniforms(is_ortho);

        Some((
            PtUniforms {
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
                batch_info: [
                    samples_per_dispatch,
                    u32::from(self.use_gbuffer),
                    u32::from(has_transmissive),
                    u32::from(fresh_frame),
                ],
                prev_view_proj,
                prev_cam_eye,
                prev_cam_forward,
            },
            cur_basis,
        ))
    }

    fn encode_trace_pass(&mut self, encoder: &mut wgpu::CommandEncoder, use_hw: bool) {
        let Some(ref bvh) = self.bvh else {
            return;
        };
        let read_idx = self.accum_index;
        let write_idx = 1 - self.accum_index;

        let mut entries = Vec::with_capacity(10);
        entries.push(wgpu::BindGroupEntry {
            binding: 0,
            resource: self.pt_uniforms.as_entire_binding(),
        });
        let (layout, pipeline) = if use_hw {
            let (Some(hw_trace), Some(hw_scene)) = (&self.trace_hw, &self.hw_scene) else {
                return;
            };
            entries.push(wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::AccelerationStructure(hw_scene.tlas()),
            });
            (&hw_trace.bgl, &hw_trace.pipeline)
        } else {
            entries.push(wgpu::BindGroupEntry {
                binding: 1,
                resource: bvh.nodes.as_entire_binding(),
            });
            (&self.trace_bgl, &self.trace_pipeline)
        };
        entries.push(wgpu::BindGroupEntry {
            binding: 2,
            resource: bvh.tri_geom.as_entire_binding(),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 3,
            resource: bvh.materials.as_entire_binding(),
        });
        let texture_entries = [
            (4u32, &self.targets.accum_views[read_idx]),
            (5, &self.targets.accum_views[write_idx]),
            (6, &self.targets.guide_views[write_idx]),
            (7, &self.targets.guide_views[read_idx]),
            (8, &self.targets.albedo_views[write_idx]),
            (9, &self.targets.albedo_views[read_idx]),
        ];
        for (binding, view) in texture_entries {
            entries.push(wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            });
        }
        entries.push(wgpu::BindGroupEntry {
            binding: 15,
            resource: wgpu::BindingResource::TextureView(self.gbuffer.pos_view()),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 16,
            resource: wgpu::BindingResource::TextureView(self.gbuffer.norm_mat_view()),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 17,
            resource: wgpu::BindingResource::TextureView(self.gbuffer.geom_n_view()),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 18,
            resource: bvh.tri_shade.as_entire_binding(),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 19,
            resource: wgpu::BindingResource::TextureView(self.svgf.motion_view()),
        });
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(if use_hw {
                "cadio rt trace hw bg"
            } else {
                "cadio rt trace bg"
            }),
            layout,
            entries: &entries,
        });

        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cadio rt trace pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups(
            self.width.div_ceil(WORKGROUP_SIZE),
            self.height.div_ceil(WORKGROUP_SIZE),
            1,
        );
        drop(pass);

        self.accum_index = write_idx;
    }

    fn encode_gbuffer_if_dirty(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if !self.gbuffer_dirty || !self.use_gbuffer {
            return;
        }
        let Some(ref bvh) = self.bvh else {
            return;
        };
        self.gbuffer.render(
            &self.device,
            encoder,
            &self.pt_uniforms,
            &bvh.tri_geom,
            &bvh.tri_shade,
            bvh.triangle_count,
        );
        self.gbuffer_dirty = false;
    }

    fn encode_unet_denoise(&mut self) -> bool {
        if self.unet.is_none() {
            self.unet =
                pathtrace_unet::GpuUnetDenoiser::new(self.device.clone(), self.queue.clone());
        }
        let Some(unet) = self.unet.as_ref() else {
            return false;
        };
        let read_idx = self.accum_index;
        unet.encode_denoise(
            self.width,
            self.height,
            &self.targets.accum_views[read_idx],
            &self.targets.albedo_views[read_idx],
            &self.targets.guide_views[read_idx],
            &self.targets.denoise_views[0],
        );
        true
    }

    fn encode_denoise_and_tonemap(&self, encoder: &mut wgpu::CommandEncoder) {
        pathtrace_oidn::record_denoiser_used("atrous_svgf");
        self.encode_atrous_denoise(encoder);
        self.encode_tonemap(encoder);
    }

    fn encode_atrous_denoise(&self, encoder: &mut wgpu::CommandEncoder) {
        let wg_x = self.width.div_ceil(WORKGROUP_SIZE);
        let wg_y = self.height.div_ceil(WORKGROUP_SIZE);
        let spp = self.sample_count.max(1);

        // Adaptive 3-pass edge-preserving A-Trous denoiser (steps 1, 2, 4), working in
        // albedo-demodulated radiance space so albedo detail is preserved. sigma_color widens at
        // low spp to filter Monte Carlo specular variance, while the smooth-normal and depth
        // edge stoppers keep geometric silhouettes razor sharp even through 128 spp micro-noise.
        let sigma_color = (0.34 / (1.0 + (spp as f32).sqrt() * 0.10)).clamp(0.14, 0.28);
        let configs = [
            (1i32, sigma_color, 0.10f32, 0.025f32, 1u32, 0u32),
            (2i32, sigma_color * 0.88, 0.10f32, 0.025f32, 0u32, 0u32),
            (4i32, sigma_color * 0.76, 0.10f32, 0.025f32, 0u32, 1u32),
        ];
        for (i, &(step, sig_col, sigma_normal, sigma_depth, demod, remod)) in
            configs.iter().enumerate()
        {
            let dn = DenoiseUniforms {
                width: self.width,
                height: self.height,
                step_size: step,
                demodulate_input: demod,
                sigma_color: sig_col,
                sigma_normal,
                sigma_depth,
                remodulate_output: remod,
            };
            self.queue
                .write_buffer(&self.denoise_uniforms[i], 0, bytemuck::bytes_of(&dn));
        }
        let src_views = [
            &self.targets.accum_views[self.accum_index],
            &self.targets.denoise_views[0],
            &self.targets.denoise_views[1],
        ];
        let dst_views = [
            &self.targets.denoise_views[0],
            &self.targets.denoise_views[1],
            &self.targets.denoise_views[0],
        ];
        for i in 0..3 {
            self.encode_atrous_pass(encoder, src_views[i], dst_views[i], i, wg_x, wg_y);
        }
    }

    fn encode_tonemap(&self, encoder: &mut wgpu::CommandEncoder) {
        let wg_x = self.width.div_ceil(WORKGROUP_SIZE);
        let wg_y = self.height.div_ceil(WORKGROUP_SIZE);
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

        // ACES Filmic tonemap: denoise output -> output (rgba8unorm)
        let hdr_view: &wgpu::TextureView = &self.targets.denoise_views[0];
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
