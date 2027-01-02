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

pub(super) mod finish;
pub mod primary;
#[cfg(not(target_arch = "wasm32"))]
pub mod reference;
pub(super) mod timing;

use super::bvh::BvhScene;
use super::pathtrace_gbuffer::{PrimaryGBuffer, PtUniforms};
use super::pathtrace_instancing::{
    HwInstancingStats, InstancedSceneData, InstancedUpdateKind, RtScene,
};
use super::pathtrace_present::{
    CameraSignature, DenoiseUniforms, GpuBvhBuffers, Rgba8Readback, RtPresenter, RtTargets,
    SvgfStyleSignature, TonemapUniforms, build_pt_uniforms, encode_atrous_denoise_passes,
    encode_tonemap_pass, read_rgba32f_texture,
};
use super::pathtrace_restir::{RestirDiPipeline, create_fallback_direct_view};
use super::pathtrace_svgf::{
    CameraProjectionBasis, SvgfPipeline, storage_ro_entry, storage_tex_entry,
    unfilterable_tex_entry, uniform_entry,
};
#[cfg(not(target_arch = "wasm32"))]
use super::pathtrace_unet;
use super::{pathtrace_hw, pathtrace_oidn, shared_device};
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

struct PendingSwSource {
    rt_scene: Arc<RtScene>,
    camera: cadio_viewer::CameraState,
    viewport: cadio_viewer::Viewport,
    style: CaptureStyle,
}

/// Progressive Studio RT GPU path tracer with two-level TLAS/BLAS instancing, ReSTIR DI,
/// SVGF temporal denoising, A-Trous filtering, and ACES tonemapping.
pub struct StudioPathTracer {
    device: wgpu::Device,
    #[cfg(feature = "nsh-workbench")]
    host: Option<std::sync::Arc<()>>,
    cpu_adapter: bool,
    queue: wgpu::Queue,
    trace_bgl: wgpu::BindGroupLayout,
    finishes: finish::FinishMaps,
    atrous_bgl: wgpu::BindGroupLayout,
    tonemap_bgl: wgpu::BindGroupLayout,
    timing: timing::Timing,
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
    restir: Option<RestirDiPipeline>,
    visibility: primary::Visibility,
    _fallback_direct_tex: wgpu::Texture,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    fallback_direct_view: wgpu::TextureView,
    gbuffer_dirty: bool,
    use_gbuffer: bool,
    interactive_svgf: bool,
    restir_di: bool,
    bvh: Option<GpuBvhBuffers>,
    hw_scene: Option<pathtrace_hw::HardwareScene>,
    pending_sw_source: Option<PendingSwSource>,
    cumulative_blas_builds: u64,
    cumulative_tlas_updates: u64,
    width: u32,
    height: u32,
    accum_index: usize,
    sample_count: u32,
    active_backend: &'static str,
    last_camera: Option<CameraSignature>,
    last_svgf_style: Option<SvgfStyleSignature>,
    last_scene_generation: Option<u64>,
    #[cfg(not(target_arch = "wasm32"))]
    unet: Option<pathtrace_unet::GpuUnetDenoiser>,
    readback: Rgba8Readback,
}

#[cfg(feature = "nsh-workbench")]
mod viewport;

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
        Self::create(device, queue, width, height, false, true)
    }

    fn create(
        device: wgpu::Device,
        queue: wgpu::Queue,
        width: u32,
        height: u32,
        reference: bool,
        rays: bool,
    ) -> Self {
        let width = width.max(1);
        let height = height.max(1);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio studio pathtrace shader"),
            source: wgpu::ShaderSource::Wgsl(finish::SOFTWARE_SHADER.into()),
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
                finish::layout(24),
                finish::layout(25),
                finish::layout(26),
                finish::layout(27),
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
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: if reference && entry == "trace_main" {
                        &[("REFERENCE", 1.0)]
                    } else {
                        &[]
                    },
                    ..Default::default()
                },
                cache: None,
            })
        };

        let trace_pipeline = make_pipeline("cadio rt trace", &trace_bgl, "trace_main");
        let trace_hw = if !reference
            && rays
            && device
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
        let restir = if trace_hw.is_some() {
            RestirDiPipeline::new(&device, width, height)
        } else {
            None
        };
        let (fallback_direct_tex, fallback_direct_view) =
            create_fallback_direct_view(&device, &queue);

        Self {
            #[cfg(feature = "nsh-workbench")]
            host: None,
            finishes: finish::FinishMaps::new(&device, &queue, Default::default()),
            cpu_adapter: device.adapter_info().device_type == wgpu::DeviceType::Cpu,
            device,
            queue,
            trace_bgl,
            atrous_bgl,
            tonemap_bgl,
            timing: timing::Timing::default(),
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
            restir,
            visibility: primary::Visibility::default(),
            _fallback_direct_tex: fallback_direct_tex,
            fallback_direct_view,
            gbuffer_dirty: true,
            use_gbuffer: true,
            interactive_svgf: true,
            restir_di: true,
            bvh: None,
            hw_scene: None,
            pending_sw_source: None,
            cumulative_blas_builds: 0,
            cumulative_tlas_updates: 0,
            width,
            height,
            accum_index: 0,
            sample_count: 0,
            active_backend,
            last_camera: None,
            last_svgf_style: None,
            last_scene_generation: None,
            #[cfg(not(target_arch = "wasm32"))]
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
        self.visibility.release();
        self.width = width;
        self.height = height;
        self.targets = RtTargets::new(&self.device, width, height);
        self.gbuffer = PrimaryGBuffer::new(&self.device, width, height);
        self.svgf.resize(&self.device, width, height);
        if let Some(restir) = self.restir.as_mut() {
            restir.resize(&self.device, width, height);
        }
        self.readback.clear();
        self.gbuffer_dirty = true;
        self.reset_accumulation();
    }

    /// Enable or disable zero-raster-fallback interactive SVGF during camera manipulation.
    pub fn set_interactive_svgf(&mut self, enabled: bool) {
        self.interactive_svgf = enabled;
        if !enabled {
            self.svgf.invalidate_history();
            if let Some(restir) = self.restir.as_mut() {
                restir.invalidate_history();
            }
            self.last_svgf_style = None;
        }
    }

    /// Enable or disable ReSTIR DI direct-lighting reservoir resampling on hardware ray-query passes.
    pub fn set_restir_di(&mut self, enabled: bool) {
        if self.restir_di != enabled {
            self.restir_di = enabled;
            if let Some(restir) = self.restir.as_mut() {
                restir.invalidate_history();
            }
        }
    }

    /// Whether ReSTIR DI is enabled and its hardware ray-query pipeline is compiled.
    pub fn restir_di_enabled(&self) -> bool {
        self.restir_di && self.restir.is_some() && self.primary_fits()
    }

    /// Whether the hardware ReSTIR DI compute pipeline compiled cleanly on this device.
    pub fn restir_pipeline_ready(&self) -> bool {
        self.restir.is_some()
    }

    /// Telemetry for the active two-level TLAS/BLAS hardware scene (unique BLASes, instances,
    /// rebuild counts, and VRAM footprint). Returns `None` on software BVH or empty scenes.
    pub fn hw_instancing_stats(&self) -> Option<HwInstancingStats> {
        self.hw_scene
            .as_ref()
            .map(pathtrace_hw::HardwareScene::stats)
    }

    /// Read back the linear HDR `Rgba32Float` accumulation texture (for GPU variance/energy tests).
    pub fn read_hdr_accum(&self) -> Option<Vec<f32>> {
        read_rgba32f_texture(
            &self.device,
            &self.queue,
            &self.targets.accum[self.accum_index],
            self.width,
            self.height,
        )
    }

    /// Whether interactive SVGF is enabled and backed by a non-CPU hardware ray-query device.
    pub fn supports_interactive_svgf(&self, style: &CaptureStyle) -> bool {
        self.interactive_svgf
            && self.use_hardware(style)
            && !self.cpu_adapter
            && std::env::var("CADIO_RT_INTERACTIVE_RASTER").as_deref() != Ok("1")
    }

    /// Consecutive frames eligible for display-colour reuse, before per-pixel rejection.
    pub fn filtered_history_frames(&self) -> u32 {
        self.svgf.radiance_frames
    }

    /// Consecutive compatible surface frames, independent of mixed-radiance invalidation.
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
        self.visibility.published = false;
        self.sample_count = 0;
        self.accum_index = 0;
        self.svgf.invalidate_history();
        if let Some(restir) = self.restir.as_mut() {
            restir.invalidate_history();
        }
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
            && self
                .hw_scene
                .as_ref()
                .is_some_and(|hw| hw.unique_triangle_count() > 0)
            && !clip_active
    }

    fn has_scene(&self) -> bool {
        self.hw_scene.is_some() || self.bvh.is_some()
    }

    fn ensure_software_bvh(&mut self) -> bool {
        if self.bvh.is_some() {
            return true;
        }
        let Some(src) = self.pending_sw_source.as_ref() else {
            return false;
        };
        let data =
            InstancedSceneData::from_rt_scene(&src.rt_scene, &src.camera, src.viewport, &src.style);
        let cpu_bvh = data.to_software_bvh();
        self.upload_sw_bvh(&cpu_bvh);
        true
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

    /// Whether the uploaded GPU scene is stale for `scene_generation` (or not yet built).
    pub fn needs_scene_update(&self, scene_generation: u64) -> bool {
        self.last_scene_generation != Some(scene_generation) || !self.has_scene()
    }

    /// Upload or fast-update a two-level per-definition instanced [`RtScene`].
    ///
    /// On hardware ray-query devices, when only occurrence transforms changed (`crank_deg` slider,
    /// `commit_focus_parameter`, Motion playback), skips tessellation, BLAS builds, and CPU BVH
    /// builds — rebuilding only the TLAS and updating per-instance `cur_to_prev` motion transforms
    /// while preserving SVGF and ReSTIR temporal history.
    pub fn update_scene_instanced(
        &mut self,
        rt_scene: Arc<RtScene>,
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        style: &CaptureStyle,
        scene_generation: u64,
    ) -> InstancedUpdateKind {
        if !self.sync_finishes(style) {
            return InstancedUpdateKind::Empty;
        }
        if !self.needs_scene_update(scene_generation) {
            return if self.has_scene() {
                InstancedUpdateKind::TlasOnly {
                    moving_instances: 0,
                }
            } else {
                InstancedUpdateKind::Empty
            };
        }

        self.visibility.published = false;
        if self.trace_hw.is_some() {
            let data =
                InstancedSceneData::prepare(&rt_scene, camera, viewport, style, |def, density| {
                    self.hw_scene.as_ref()?.resident_range(def, density)
                });
            if data.instances.is_empty() || data.unique_triangle_count == 0 {
                let empty_bvh = BvhScene::from_triangles(Vec::new(), data.materials);
                self.hw_scene = None;
                self.pending_sw_source = None;
                self.upload_sw_bvh(&empty_bvh);
                let _ = self.select_backend(style);
                self.last_scene_generation = Some(scene_generation);
                self.reset_accumulation();
                return InstancedUpdateKind::Empty;
            }
            let update = self
                .hw_scene
                .as_mut()
                .and_then(|hw| hw.try_update_resident(&self.device, &self.queue, &data))
                .or_else(|| {
                    let hw = pathtrace_hw::HardwareScene::build(
                        &self.device,
                        &self.queue,
                        &data,
                        self.cumulative_blas_builds,
                        self.cumulative_tlas_updates,
                        self.hw_scene.as_ref(),
                    )?;
                    let changed_definitions = data.uploads.iter().flatten().count();
                    let kind = if changed_definitions == data.definitions.len() {
                        InstancedUpdateKind::FullBuild
                    } else {
                        InstancedUpdateKind::Resident {
                            changed_definitions,
                            materials_changed: hw.materials_changed(),
                        }
                    };
                    self.hw_scene = Some(hw);
                    Some(kind)
                });
            if let (Some(kind), Some(hw)) = (update, self.hw_scene.as_ref()) {
                self.cumulative_blas_builds = hw.blas_build_count();
                self.cumulative_tlas_updates = hw.tlas_update_count();
                if hw.stats().resident.reprojectable_instances == 0 {
                    self.reset_accumulation();
                } else {
                    // Keep validated DI proposals and surface motion. The mixed radiance
                    // signal has no dependency map for shadows or secondary paths yet.
                    if hw.has_nonzero_motion() {
                        self.svgf.discard_radiance();
                    }
                    self.sample_count = 0;
                    self.accum_index = 0;
                }
                self.bvh = None;
                self.pending_sw_source = Some(PendingSwSource {
                    rt_scene,
                    camera: *camera,
                    viewport,
                    style: style.clone(),
                });
                self.gbuffer_dirty = true;
                let _ = self.select_backend(style);
                self.last_scene_generation = Some(scene_generation);
                return kind;
            }
            // A failed hardware build needs a dense CPU scene, never sparse GPU staging data.
        }

        let data = InstancedSceneData::from_rt_scene(&rt_scene, camera, viewport, style);
        let cpu_bvh = data.to_software_bvh();
        self.hw_scene = None;
        self.pending_sw_source = None;
        self.upload_sw_bvh(&cpu_bvh);
        let _ = self.select_backend(style);
        self.last_scene_generation = Some(scene_generation);
        self.reset_accumulation();
        if cpu_bvh.triangle_count == 0 {
            InstancedUpdateKind::Empty
        } else {
            InstancedUpdateKind::FullBuild
        }
    }

    /// Upload scene buffers when `scene_generation` changes (or on first build).
    pub fn update_scene(
        &mut self,
        scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        style: &CaptureStyle,
        scene_generation: u64,
    ) {
        if !self.sync_finishes(style) || !self.needs_scene_update(scene_generation) {
            return;
        }
        if self.trace_hw.is_some() {
            let _ = self.update_scene_instanced(
                Arc::new(RtScene::from_flat(scene)),
                camera,
                viewport,
                style,
                scene_generation,
            );
            return;
        }
        let cpu_bvh = BvhScene::from_scene(scene, camera, viewport, style);
        self.hw_scene = None;
        self.pending_sw_source = None;
        self.upload_sw_bvh(&cpu_bvh);
        let _ = self.select_backend(style);
        self.last_scene_generation = Some(scene_generation);
        self.reset_accumulation();
    }

    /// Upload scene buffers directly from shared `Arc<SceneEntity>` references without cloning.
    pub fn update_scene_shared(
        &mut self,
        scene: &[Arc<cadio_viewer::SceneEntity>],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        style: &CaptureStyle,
        scene_generation: u64,
    ) {
        if !self.sync_finishes(style) || !self.needs_scene_update(scene_generation) {
            return;
        }
        if self.trace_hw.is_some() {
            let _ = self.update_scene_instanced(
                Arc::new(RtScene::from_flat_shared(scene)),
                camera,
                viewport,
                style,
                scene_generation,
            );
            return;
        }
        let cpu_bvh = BvhScene::from_scene_shared(scene, camera, viewport, style);
        self.hw_scene = None;
        self.pending_sw_source = None;
        self.upload_sw_bvh(&cpu_bvh);
        let _ = self.select_backend(style);
        self.last_scene_generation = Some(scene_generation);
        self.reset_accumulation();
    }

    fn upload_sw_bvh(&mut self, cpu_bvh: &BvhScene) {
        self.bvh = Some(GpuBvhBuffers::upload(&self.device, cpu_bvh));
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
        if let Some(restir) = self.restir.as_mut() {
            restir.invalidate_history();
        }
        self.last_svgf_style = None;

        let sig = CameraSignature::from_state(camera, background, style);
        if self.last_camera != Some(sig) {
            self.sample_count = 0;
            self.accum_index = 0;
            self.gbuffer_dirty = true;
            self.last_camera = Some(sig);
        }

        if !self.has_scene() {
            return ProgressiveStep::InteractiveFallback;
        }

        let use_hw = self.select_backend(style);
        if !use_hw && !self.ensure_software_bvh() {
            return ProgressiveStep::InteractiveFallback;
        }
        let batch = batch_spp.clamp(1, OFFLINE_MAX_BATCH_SPP);
        let use_restir = use_hw && self.sample_count == 0 && batch == 1 && self.restir_di_enabled();
        let Some((uniforms, _)) = self.build_uniforms(
            camera,
            background,
            style,
            self.sample_count,
            batch,
            false,
            use_hw,
            use_restir,
        ) else {
            return ProgressiveStep::InteractiveFallback;
        };
        self.queue
            .write_buffer(&self.pt_uniforms, 0, bytemuck::bytes_of(&uniforms));

        LAST_RT_BACKEND.store(
            if use_hw { 2 } else { 1 },
            std::sync::atomic::Ordering::Relaxed,
        );
        if !use_restir {
            self.encode_gbuffer_if_dirty(encoder, use_hw);
        }
        self.encode_trace_pass(encoder, use_hw, use_restir, self.sample_count, false);
        self.sample_count = self.sample_count.saturating_add(batch);
        self.encode_denoise_and_tonemap(encoder);

        ProgressiveStep::Accumulated {
            sample_count: self.sample_count,
        }
    }

    /// Encode one interactive Studio RT frame with per-instance motion vectors, ReSTIR DI
    /// direct-lighting reservoir resampling, SVGF temporal reprojection, 3x3 spatial variance
    /// bootstrapping, variance-guided A-Trous, and tonemapping.
    pub fn encode_interactive_svgf_batch(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        batch_spp: u32,
    ) -> ProgressiveStep {
        if !self.has_scene() {
            return ProgressiveStep::InteractiveFallback;
        }
        let style_sig = SvgfStyleSignature::from_state(camera, background, style);
        if self.last_svgf_style != Some(style_sig) {
            self.svgf.invalidate_history();
            if let Some(restir) = self.restir.as_mut() {
                restir.invalidate_history();
            }
            self.last_svgf_style = Some(style_sig);
        }
        let cam_sig = CameraSignature::from_state(camera, background, style);
        if self.last_camera != Some(cam_sig) {
            self.gbuffer_dirty = true;
            self.last_camera = Some(cam_sig);
        }
        self.sample_count = 0;

        let use_hw = self.select_backend(style);
        if !use_hw && !self.ensure_software_bvh() {
            return ProgressiveStep::InteractiveFallback;
        }
        let batch = batch_spp.clamp(1, 4);
        let frame_seed = self.svgf.next_interactive_seed();
        let use_restir = use_hw && batch == 1 && self.restir_di_enabled();
        let Some((uniforms, cur_basis)) = self.build_uniforms(
            camera, background, style, frame_seed, batch, true, use_hw, use_restir,
        ) else {
            return ProgressiveStep::InteractiveFallback;
        };
        self.queue
            .write_buffer(&self.pt_uniforms, 0, bytemuck::bytes_of(&uniforms));

        LAST_RT_BACKEND.store(
            if use_hw { 2 } else { 1 },
            std::sync::atomic::Ordering::Relaxed,
        );
        let hw_motion = use_hw
            && self
                .hw_scene
                .as_ref()
                .is_some_and(|hw| hw.has_nonzero_motion());
        if !use_restir && !hw_motion {
            self.encode_gbuffer_if_dirty(encoder, use_hw);
        }
        self.encode_trace_pass(encoder, use_hw, use_restir, frame_seed, true);
        let cur_idx = self.accum_index;
        self.svgf.encode_svgf(
            &self.timing,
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
            self.timing.composition(),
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
        self.render_spp_instanced(
            Arc::new(RtScene::from_flat(scene)),
            camera,
            background,
            style,
            spp,
        )
    }

    /// Deterministically render `spp` samples from a two-level instanced [`RtScene`].
    pub fn render_spp_instanced(
        &mut self,
        rt_scene: Arc<RtScene>,
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        spp: u32,
    ) -> Option<Vec<u8>> {
        let spp = spp.clamp(1, 512);
        let viewport = cadio_viewer::Viewport::new(self.width as f32, self.height as f32);
        self.last_scene_generation = None;
        let _ = self.update_scene_instanced(rt_scene, camera, viewport, style, 0);
        self.reset_accumulation();
        let use_hw = self.select_backend(style);
        if !use_hw && !self.ensure_software_bvh() {
            return None;
        }
        LAST_RT_BACKEND.store(
            if use_hw { 2 } else { 1 },
            std::sync::atomic::Ordering::Relaxed,
        );

        // Dispatch progressive samples deterministically in TDR-safe batches.
        let max_batch = offline_batch_spp(self.width, self.height);
        let mut rendered: u32 = 0;
        while rendered < spp {
            let batch = (spp - rendered).min(max_batch);
            let use_restir = use_hw && spp == 1 && batch == 1 && self.restir_di_enabled();
            let (uniforms, _) = self.build_uniforms(
                camera, background, style, rendered, batch, false, use_hw, use_restir,
            )?;
            self.queue
                .write_buffer(&self.pt_uniforms, 0, bytemuck::bytes_of(&uniforms));
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("cadio rt sample batch"),
                });
            if !use_restir {
                self.encode_gbuffer_if_dirty(&mut encoder, use_hw);
            }
            self.encode_trace_pass(&mut encoder, use_hw, use_restir, rendered, false);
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

    #[allow(clippy::too_many_arguments)]
    fn build_uniforms(
        &mut self,
        camera: &cadio_viewer::CameraState,
        background: [u8; 3],
        style: &CaptureStyle,
        sample_index: u32,
        samples_per_dispatch: u32,
        fresh_frame: bool,
        use_hw: bool,
        use_restir: bool,
    ) -> Option<(PtUniforms, CameraProjectionBasis)> {
        let (bounds_min, bounds_max, tri_count, has_transmissive) = if use_hw {
            match &self.hw_scene {
                Some(hw) => (
                    hw.bounds_min(),
                    hw.bounds_max(),
                    hw.unique_triangle_count(),
                    hw.has_transmissive(),
                ),
                None => ([0.0; 3], [0.0; 3], 0, false),
            }
        } else {
            match &self.bvh {
                Some(bvh) => (
                    bvh.bounds_min,
                    bvh.bounds_max,
                    bvh.triangle_count,
                    bvh.has_transmissive,
                ),
                None => ([0.0; 3], [0.0; 3], 0, false),
            }
        };
        let is_ortho = camera.projection() == cadio_viewer::Projection::Orthographic;
        let prev_cam = self.svgf.prev_camera_uniforms(is_ortho);
        let hw_motion = use_hw
            && self
                .hw_scene
                .as_ref()
                .is_some_and(|hw| hw.has_nonzero_motion());
        let (mut pt, basis) = build_pt_uniforms(
            self.width,
            self.height,
            camera,
            background,
            style,
            bounds_min,
            bounds_max,
            tri_count,
            has_transmissive,
            sample_index,
            samples_per_dispatch,
            // Only interactive motion needs the exact hit for reprojection. Settled
            // and offline samples must choose the same primary path as a cold upload.
            self.use_gbuffer && (!fresh_frame || !hw_motion),
            fresh_frame,
            use_restir,
            DEFAULT_EXPOSURE,
            prev_cam,
        )?;
        self.prepare_primary(&mut pt, use_hw);
        Some((pt, basis))
    }

    fn encode_trace_pass(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        use_hw: bool,
        use_restir: bool,
        frame_seed: u32,
        allow_restir_temporal: bool,
    ) {
        if use_hw && let Some(hw_scene) = self.hw_scene.as_mut() {
            hw_scene.prepare_motion_for_trace(&self.queue);
        }

        let restir_view = if use_hw && use_restir {
            if let (Some(restir), Some(hw_scene)) = (self.restir.as_mut(), self.hw_scene.as_ref()) {
                let Some(primary) = &self.visibility.buffer else {
                    return;
                };
                Some(restir.encode(
                    &self.timing,
                    &self.device,
                    &self.queue,
                    encoder,
                    &self.pt_uniforms,
                    hw_scene,
                    self.svgf.motion_view(),
                    primary,
                    frame_seed,
                    allow_restir_temporal,
                ))
            } else {
                None
            }
        } else {
            None
        };

        let read_idx = self.accum_index;
        let write_idx = 1 - self.accum_index;

        let mut entries = Vec::with_capacity(21);
        self.finishes.bind(&mut entries);
        entries.push(wgpu::BindGroupEntry {
            binding: 0,
            resource: self.pt_uniforms.as_entire_binding(),
        });
        let (layout, pipeline, materials_buf, tri_shade_buf) = if use_hw {
            #[cfg(target_arch = "wasm32")]
            {
                let _ = restir_view;
                return;
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let (Some(hw_trace), Some(hw_scene)) = (&self.trace_hw, &self.hw_scene) else {
                    return;
                };
                entries.push(wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::AccelerationStructure(hw_scene.tlas()),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 2,
                    resource: hw_scene.instances_buf().as_entire_binding(),
                });
                let Some(primary) = &self.visibility.buffer else {
                    return;
                };
                entries.push(wgpu::BindGroupEntry {
                    binding: 23,
                    resource: primary.as_entire_binding(),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::TextureView(
                        restir_view.unwrap_or(&self.fallback_direct_view),
                    ),
                });
                (
                    &hw_trace.bgl,
                    &hw_trace.pipeline,
                    hw_scene.materials(),
                    hw_scene.tri_shade(),
                )
            }
        } else {
            let Some(ref bvh) = self.bvh else {
                return;
            };
            entries.push(wgpu::BindGroupEntry {
                binding: 1,
                resource: bvh.nodes.as_entire_binding(),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 2,
                resource: bvh.tri_geom.as_entire_binding(),
            });
            (
                &self.trace_bgl,
                &self.trace_pipeline,
                &bvh.materials,
                &bvh.tri_shade,
            )
        };
        entries.push(wgpu::BindGroupEntry {
            binding: 3,
            resource: materials_buf.as_entire_binding(),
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
            resource: tri_shade_buf.as_entire_binding(),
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
            timestamp_writes: self.timing.pass("transport"),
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

    fn encode_gbuffer_if_dirty(&mut self, encoder: &mut wgpu::CommandEncoder, use_hw: bool) {
        if self.visibility.published || !self.gbuffer_dirty || !self.use_gbuffer {
            return;
        }
        if use_hw {
            let Some(ref hw) = self.hw_scene else {
                return;
            };
            self.gbuffer.render_instanced(
                &self.device,
                encoder,
                &self.pt_uniforms,
                hw.tri_geom(),
                hw.tri_shade(),
                hw.instances_buf(),
                hw.cpu_instances(),
            );
        } else {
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
        }
        self.gbuffer_dirty = false;
    }

    #[cfg(not(target_arch = "wasm32"))]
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

    #[cfg(target_arch = "wasm32")]
    fn encode_unet_denoise(&mut self) -> bool {
        false
    }

    fn encode_denoise_and_tonemap(&self, encoder: &mut wgpu::CommandEncoder) {
        pathtrace_oidn::record_denoiser_used("atrous_svgf");
        self.encode_atrous_denoise(encoder);
        self.encode_tonemap(encoder);
    }

    fn encode_atrous_denoise(&self, encoder: &mut wgpu::CommandEncoder) {
        encode_atrous_denoise_passes(
            &self.timing,
            &self.device,
            &self.queue,
            encoder,
            &self.atrous_bgl,
            &self.atrous_pipeline,
            &self.denoise_uniforms,
            &self.targets,
            self.accum_index,
            self.width,
            self.height,
            self.sample_count,
        );
    }

    fn encode_tonemap(&self, encoder: &mut wgpu::CommandEncoder) {
        encode_tonemap_pass(
            &self.timing,
            &self.device,
            &self.queue,
            encoder,
            &self.tonemap_bgl,
            &self.tonemap_pipeline,
            &self.tonemap_uniforms,
            &self.targets,
            self.width,
            self.height,
            DEFAULT_EXPOSURE,
        );
    }
}

mod still;
pub(crate) use still::render_instanced_still;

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
    let rt = Arc::new(RtScene::from_flat(scene));
    render_instanced_still(rt, camera, width, height, background, style, spp)
}
