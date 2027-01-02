//! Progressive Studio RT viewport controller. Native GPU views negotiate ray queries
//! on the host device. Compatibility hosts can still use the older worker.
//!
//! Keeps [`super::ModelRenderer`] thin and below the 1,500-line file-size ratchet while
//! eliminating per-frame scene/material cloning and `set_timeout(16ms)` round-trip stalls.
mod device;
mod pacing;

use std::{
    collections::BTreeMap,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
};

use crate::time::{Duration, Instant};

use cadio_viewer::{CameraState, Projection, RenderMode, Viewport};
use nsh_gpu::{GpuContext, GpuFrame, GpuWaker};
use serde_json::json;

#[cfg(not(target_arch = "wasm32"))]
use super::studio_rt_offload::{HwOffloadWorker, OffloadJob, should_use_hw_offload};
use super::{Geometry, MAX_PROGRESSIVE_RT_SPP, Snapshot, glint_trace as trace};
use crate::{gpu, session::CaptureStyle};

/// Bound progressive work so orbit can interrupt after one short batch.
const DIRECT_TARGET_RT_FRAME_US: u64 = 16_667;
const MAX_PROGRESSIVE_BATCH_SPP: u32 = 8;
const IN_FLIGHT_WATCHDOG: Duration = Duration::from_millis(1_500);
/// Interactive HiDPI pixel budget on software Compute BVH (~1.5M pixels, e.g. ~1616×928 on a 2×
/// Retina 1440×900 window): avoids 4× Retina ray/VRAM bloat (890 MB -> ~275 MB) while staying
/// above 1× logical density and upscaling cleanly via linear UV blit.
const MAX_HIDPI_RT_PIXELS_SW: u64 = 1_500_000;
/// Higher HiDPI pixel budget when hardware ray queries are active (~2.0M pixels, e.g. ~1866×1072
/// on 2× Retina): delivers ~1.30× logical linear sharpness while converging to 64/64 spp in
/// ~2.2 seconds on Apple Silicon.
const MAX_HIDPI_RT_PIXELS_HW: u64 = 2_000_000;
/// Adaptive interactive orbit pixel budget (~0.65M pixels, e.g. ~1044×622): targets <= 20 ms/frame
/// (50+ FPS) during live camera orbit/pan/zoom with 1-spp + SVGF temporal reprojection and linear
/// swapchain upscaling before stepping up smoothly to full settled resolution.
const MAX_INTERACTIVE_ORBIT_PIXELS_HW: u64 = 650_000;
/// Consecutive camera-change detection window for programmatic/socket `view.orbit` streams.
const RAPID_ORBIT_WINDOW: Duration = Duration::from_millis(250);
/// Idle settle delay (ms) before an auto-detected rapid orbit promotes to settled 64/64 spp.
#[cfg(not(target_arch = "wasm32"))]
const RAPID_ORBIT_AUTO_SETTLE_MS: u64 = 180;

pub(super) fn trace_rt_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("CADIO_RT_TRACE").is_some())
}

fn rt_full_res_enabled() -> bool {
    static FULL_RES: OnceLock<bool> = OnceLock::new();
    *FULL_RES.get_or_init(|| std::env::var("CADIO_RT_FULL_RES").as_deref() == Ok("1"))
}

fn host_ray_query(device: &wgpu::Device) -> bool {
    device
        .features()
        .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
        && std::env::var("CADIO_RT_FORCE_SW").as_deref() != Ok("1")
}

fn interactive_raster_forced() -> bool {
    std::env::var("CADIO_RT_INTERACTIVE_RASTER").as_deref() == Ok("1")
}

/// Pure policy check deciding whether interactive camera motion stays in Studio RT via SVGF.
pub(super) fn interactive_orbit_allowed(
    hw_available: bool,
    clip_active: bool,
    software_adapter: bool,
    force_raster: bool,
) -> bool {
    hw_available && !clip_active && !software_adapter && !force_raster
}

/// Pure policy deciding whether the HW `Direct` `on_gpu_done` callback must wake the render loop
/// after an interactive SVGF submission completes (either to promote a rapid orbit to settled
/// convergence, or to flush a newer camera pose that arrived while the previous GPU batch ran).
pub(super) fn should_wake_after_direct_orbit(
    wake_for_settle: bool,
    had_pending_pose: bool,
) -> bool {
    wake_for_settle || had_pending_pose
}

/// Pure policy deciding whether the HW `Direct` interactive-orbit path may safely re-present the
/// previous completed RT texture while a submission is still in flight (never across a resize or
/// scene change, where `targets.output` would be stale or freshly uninitialized).
pub(super) fn can_reuse_in_flight_direct_orbit(
    needs_scene: bool,
    resized: bool,
    in_flight: bool,
    watchdog_ok: bool,
    same_scene_epoch: bool,
) -> bool {
    !needs_scene && !resized && in_flight && watchdog_ok && same_scene_epoch
}

/// Whether a section clipping plane is active (matches `StudioPathTracer::use_hardware`).
fn section_plane_active(plane: [f32; 4]) -> bool {
    plane[0] * plane[0] + plane[1] * plane[1] + plane[2] * plane[2] > 1.0e-8
}

/// Content-addressed key for every input that affects Studio RT output.
///
/// Deliberately excludes raster-only overlay state (`highlights`, `gizmos`, `paint_revision`) so
/// hovering faces or updating selection overlays never spuriously resets converged accumulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RtViewKey {
    rt_scene_rev: u64,
    width: u32,
    height: u32,
    target: [u32; 3],
    distance: u32,
    yaw: u32,
    pitch: u32,
    ortho: bool,
    z_up: bool,
    section_plane: [u32; 4],
    unit_scale_mm: u32,
}

impl RtViewKey {
    pub(super) fn from_inputs(
        rt_scene_rev: u64,
        width: u32,
        height: u32,
        camera: &CameraState,
        section_plane: [f32; 4],
        unit_scale_mm: f32,
    ) -> Self {
        let t = camera.target();
        Self {
            rt_scene_rev,
            width,
            height,
            target: [t.x.to_bits(), t.y.to_bits(), t.z.to_bits()],
            distance: camera.distance().to_bits(),
            yaw: camera.yaw().to_bits(),
            pitch: camera.pitch().to_bits(),
            ortho: camera.projection() == Projection::Orthographic,
            z_up: camera.z_up(),
            section_plane: section_plane.map(f32::to_bits),
            unit_scale_mm: unit_scale_mm.to_bits(),
        }
    }
}

enum RtBackend {
    Uninitialized,
    Direct(Box<gpu::pathtrace::StudioPathTracer>),
    #[cfg(not(target_arch = "wasm32"))]
    HwOffload(Box<HwOffloadWorker>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SceneEpochKey {
    tab: u64,
    document: u64,
    output: [u32; 3],
    bounds: [u32; 2],
    orthographic: bool,
    /// Structural/definition topology signature — stays invariant across placement-only kinematic
    /// updates so scrubbing `crank_deg` or Motion playback never flashes back to the rasterizer.
    rt_structure_sig: u64,
    rt_material_rev: u64,
    section_plane: [u32; 4],
    unit_scale_mm: u32,
    dark: bool,
}

impl SceneEpochKey {
    fn from_snapshot(snapshot: &Snapshot, frame: &GpuFrame<'_>) -> Self {
        Self {
            tab: snapshot.view.tab,
            document: snapshot.view.document,
            output: [frame.width(), frame.height(), frame.scale().to_bits()],
            bounds: snapshot.view.bounds.map(f32::to_bits),
            orthographic: snapshot.view.camera.projection() == Projection::Orthographic,
            rt_structure_sig: snapshot.geometry.rt_structure_sig,
            rt_material_rev: snapshot.rt_material_rev,
            section_plane: snapshot.view.plane.map(f32::to_bits),
            unit_scale_mm: snapshot.unit_scale_mm.to_bits(),
            dark: snapshot.dark,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CameraPoseKey {
    target: [u32; 3],
    distance: u32,
    yaw: u32,
    pitch: u32,
    ortho: bool,
    z_up: bool,
}

impl CameraPoseKey {
    fn from_camera(camera: &CameraState) -> Self {
        let t = camera.target();
        Self {
            target: [t.x.to_bits(), t.y.to_bits(), t.z.to_bits()],
            distance: camera.distance().to_bits(),
            yaw: camera.yaw().to_bits(),
            pitch: camera.pitch().to_bits(),
            ortho: camera.projection() == Projection::Orthographic,
            z_up: camera.z_up(),
        }
    }
}

/// Viewport-side state driving progressive Studio RT convergence on the NSH render thread.
pub(super) struct StudioRtViewport {
    pacing: pacing::Pacing,
    backend: RtBackend,
    cpu_adapter: bool,
    waker: Option<GpuWaker>,
    active_rt_key: Option<RtViewKey>,
    scene_epoch_key: Option<SceneEpochKey>,
    scene_epoch: u64,
    texture_scene_epoch: u64,
    last_camera_pose: Option<CameraPoseKey>,
    last_rt_scene_rev: Option<u64>,
    last_camera_change: Option<Instant>,
    rapid_orbit_active: bool,
    last_explicit_interacting: bool,
    #[cfg(not(target_arch = "wasm32"))]
    offload_job_gen: u64,
    encoded: Option<Arc<Snapshot>>,
    in_flight: Arc<AtomicBool>,
    pending_orbit_pose: Arc<AtomicBool>,
    in_flight_since: Option<Instant>,
    last_gpu_us: Arc<AtomicU64>,
    last_batch_spp: Arc<AtomicU32>,
    active_gen: Arc<AtomicU64>,
}

impl StudioRtViewport {
    pub(super) fn new() -> Self {
        Self {
            pacing: pacing::Pacing::default(),
            backend: RtBackend::Uninitialized,
            cpu_adapter: false,
            waker: None,
            active_rt_key: None,
            scene_epoch_key: None,
            scene_epoch: 0,
            texture_scene_epoch: 0,
            last_camera_pose: None,
            last_rt_scene_rev: None,
            last_camera_change: None,
            rapid_orbit_active: false,
            last_explicit_interacting: false,
            #[cfg(not(target_arch = "wasm32"))]
            offload_job_gen: 0,
            encoded: None,
            in_flight: Arc::new(AtomicBool::new(false)),
            pending_orbit_pose: Arc::new(AtomicBool::new(false)),
            in_flight_since: None,
            last_gpu_us: Arc::new(AtomicU64::new(0)),
            last_batch_spp: Arc::new(AtomicU32::new(1)),
            active_gen: Arc::new(AtomicU64::new(1)),
        }
    }

    pub(super) fn prepare(&mut self, cx: &GpuContext<'_>) {
        // Release any device-bound presenter, uploaded texture, or direct tracer bound to a
        // previous GPU device before storing the new waker.
        self.backend = RtBackend::Uninitialized;
        self.reset();
        self.cpu_adapter = cx.device().adapter_info().device_type == wgpu::DeviceType::Cpu;
        self.waker = Some(cx.waker());
    }

    /// Whether Studio RT can stay active during interactive camera orbit/pan/zoom via SVGF
    /// without falling back to the rasterizer on this host and snapshot.
    pub(super) fn supports_interactive_orbit(
        &self,
        device: &wgpu::Device,
        snapshot: &Snapshot,
    ) -> bool {
        // The window adapter may be a software presenter for a hardware Vulkan worker.
        let (hw_available, cpu_adapter) = match &self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            RtBackend::HwOffload(worker) => (worker.is_alive(), gpu::is_software_adapter()),
            #[cfg(not(target_arch = "wasm32"))]
            RtBackend::Uninitialized if self.waker.is_some() && should_use_hw_offload(device) => {
                (true, gpu::is_software_adapter())
            }
            RtBackend::Uninitialized | RtBackend::Direct(_) => {
                (host_ray_query(device), self.cpu_adapter)
            }
        };
        interactive_orbit_allowed(
            hw_available,
            section_plane_active(snapshot.view.plane),
            cpu_adapter,
            interactive_raster_forced(),
        )
    }

    /// The pose actually bound for the last successful encode, including a reused texture.
    pub(super) fn encoded_snapshot(&self) -> Option<&Arc<Snapshot>> {
        self.encoded.as_ref()
    }

    fn sync_scene_epoch(&mut self, snapshot: &Snapshot, frame: &GpuFrame<'_>) -> u64 {
        let key = SceneEpochKey::from_snapshot(snapshot, frame);
        if self.scene_epoch_key != Some(key) {
            // A changing spring mesh still belongs to the same motion stream. Advance
            // the publication barrier but let the GPU validate individual correspondences.
            let shape_only = self.scene_epoch_key.is_some_and(|previous| {
                SceneEpochKey {
                    rt_structure_sig: key.rt_structure_sig,
                    ..previous
                } == key
            });
            self.scene_epoch = self.scene_epoch.wrapping_add(1).max(1);
            self.scene_epoch_key = Some(key);
            self.pacing = pacing::Pacing::default();
            self.active_rt_key = None;
            self.encoded = None;
            if shape_only {
                return self.scene_epoch;
            }
            if let RtBackend::Direct(tracer) = &mut self.backend {
                tracer.reset_accumulation();
            }
            self.rapid_orbit_active = false;
            self.last_camera_change = None;
            self.last_rt_scene_rev = None;
        }
        self.scene_epoch
    }

    fn update_motion_state(
        &mut self,
        camera: &CameraState,
        rt_scene_rev: u64,
        explicit_interacting: bool,
    ) -> bool {
        let pose = CameraPoseKey::from_camera(camera);
        let camera_changed = self.last_camera_pose.is_some_and(|prev| prev != pose);
        let kinematic_changed = self
            .last_rt_scene_rev
            .is_some_and(|prev| prev != rt_scene_rev);
        let pose_changed = camera_changed || kinematic_changed;
        self.last_camera_pose = Some(pose);
        self.last_rt_scene_rev = Some(rt_scene_rev);
        if explicit_interacting {
            self.rapid_orbit_active = false;
            if pose_changed {
                self.last_camera_change = Some(Instant::now());
            }
            return true;
        }
        if pose_changed {
            let now = Instant::now();
            if self
                .last_camera_change
                .is_some_and(|prev| now.duration_since(prev) <= RAPID_ORBIT_WINDOW)
            {
                self.rapid_orbit_active = true;
            }
            self.last_camera_change = Some(now);
        } else if self.rapid_orbit_active
            && self
                .last_camera_change
                .is_some_and(|prev| prev.elapsed() >= RAPID_ORBIT_WINDOW)
        {
            self.rapid_orbit_active = false;
        }
        self.rapid_orbit_active
    }

    /// Reset progressive accumulation and invalidate any in-flight completion wake.
    pub(super) fn reset(&mut self) {
        self.pacing = pacing::Pacing::default();
        self.scene_epoch_key = None;
        self.active_rt_key = None;
        self.encoded = None;
        self.texture_scene_epoch = 0;
        self.rapid_orbit_active = false;
        self.last_explicit_interacting = false;
        self.last_camera_pose = None;
        self.last_rt_scene_rev = None;
        self.last_camera_change = None;
        self.active_gen.fetch_add(1, Ordering::AcqRel);
        self.in_flight.store(false, Ordering::SeqCst);
        self.pending_orbit_pose.store(false, Ordering::SeqCst);
        self.in_flight_since = None;
        match &mut self.backend {
            RtBackend::Direct(tracer) => tracer.reset_accumulation(),
            #[cfg(not(target_arch = "wasm32"))]
            RtBackend::HwOffload(worker) => worker.cancel(),
            RtBackend::Uninitialized => {}
        }
    }

    /// Render or present the Studio RT viewport for this frame. Returns `true` when RT presented
    /// directly into `frame.target()`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render(
        &mut self,
        frame: &mut GpuFrame<'_>,
        snapshot: &Arc<Snapshot>,
        geometry: &Geometry,
        camera: &CameraState,
        vp: Viewport,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        interacting: bool,
    ) -> bool {
        let (phys_w, phys_h) = (frame.width(), frame.height());
        let scale = frame.scale();
        let clip_active = section_plane_active(snapshot.view.plane);
        if matches!(self.backend, RtBackend::Uninitialized) {
            #[cfg(not(target_arch = "wasm32"))]
            if self.waker.is_some()
                && should_use_hw_offload(frame.device())
                && let Some(worker) = HwOffloadWorker::spawn(frame.device())
            {
                self.backend = RtBackend::HwOffload(Box::new(worker));
            }
            if matches!(self.backend, RtBackend::Uninitialized) {
                let hw_direct = !clip_active && host_ray_query(frame.device());
                let (w, h) = interactive_rt_dimensions(phys_w, phys_h, scale, hw_direct);
                let tracer = gpu::pathtrace::StudioPathTracer::for_viewport(frame, w, h);
                self.backend = RtBackend::Direct(Box::new(tracer));
            }
        }

        // If the offload worker unexpectedly exited (e.g. shared device unavailable or readback
        // failure), fall back transparently to same-device Studio RT on this render.
        #[cfg(not(target_arch = "wasm32"))]
        if matches!(&self.backend, RtBackend::HwOffload(worker) if !worker.is_alive()) {
            let hw_direct = !clip_active && host_ray_query(frame.device());
            let (w, h) = interactive_rt_dimensions(phys_w, phys_h, scale, hw_direct);
            let tracer = gpu::pathtrace::StudioPathTracer::for_viewport(frame, w, h);
            self.backend = RtBackend::Direct(Box::new(tracer));
            self.active_rt_key = None;
            self.encoded = None;
            self.texture_scene_epoch = 0;
        }

        let _ = vp;
        match &mut self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            RtBackend::HwOffload(_) => {
                self.render_offload(frame, snapshot, camera, target, format, interacting)
            }
            RtBackend::Direct(_) => self.render_direct(
                frame,
                snapshot,
                geometry,
                camera,
                target,
                format,
                interacting,
            ),
            RtBackend::Uninitialized => false,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::too_many_arguments)]
    fn render_offload(
        &mut self,
        frame: &mut GpuFrame<'_>,
        snapshot: &Arc<Snapshot>,
        camera: &CameraState,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        explicit_interacting: bool,
    ) -> bool {
        let scene_epoch = self.sync_scene_epoch(snapshot, frame);
        let can_orbit = self.supports_interactive_orbit(frame.device(), snapshot);
        let in_motion =
            self.update_motion_state(camera, snapshot.rt_scene_rev, explicit_interacting);
        let interactive_orbit = can_orbit && in_motion;
        let released_drag = self.last_explicit_interacting && !explicit_interacting;
        self.last_explicit_interacting = explicit_interacting;

        let RtBackend::HwOffload(worker) = &mut self.backend else {
            return false;
        };
        let (phys_w, phys_h) = (frame.width(), frame.height());
        let hw_active = !section_plane_active(snapshot.view.plane);
        let (settled_w, settled_h) =
            interactive_rt_dimensions(phys_w, phys_h, frame.scale(), hw_active);
        let (width, height) = if interactive_orbit {
            interactive_orbit_rt_dimensions(phys_w, phys_h)
        } else {
            (settled_w, settled_h)
        };
        let rt_key = RtViewKey::from_inputs(
            snapshot.rt_scene_rev,
            settled_w,
            settled_h,
            camera,
            snapshot.view.plane,
            snapshot.unit_scale_mm,
        );

        let needs_submit = self.active_rt_key != Some(rt_key) || released_drag;
        if needs_submit {
            let bg_tok = crate::theme::tokens(snapshot.dark).viewport;
            let byte = |x: f32| (255. * x).round() as u8;
            let bg = [byte(bg_tok.r), byte(bg_tok.g), byte(bg_tok.b)];
            let auto_settle_ms = if interactive_orbit && !explicit_interacting {
                RAPID_ORBIT_AUTO_SETTLE_MS
            } else {
                0
            };
            let job = OffloadJob {
                generation: 0,
                scene_epoch,
                snapshot: snapshot.clone(),
                width,
                height,
                settled_width: settled_w,
                settled_height: settled_h,
                phys_width: phys_w,
                phys_height: phys_h,
                bg,
                target_spp: MAX_PROGRESSIVE_RT_SPP,
                interactive: interactive_orbit,
                auto_settle_ms,
                waker: self.waker.clone(),
            };
            self.offload_job_gen = worker.submit(job);
            trace::event(
                "job",
                || json!({"generation":self.offload_job_gen,"state":trace::pose(snapshot)}),
            );
            self.active_rt_key = Some(rt_key);
        }

        let mut uploaded = None;
        let fallback = (self.texture_scene_epoch != scene_epoch).then_some(self.offload_job_gen);
        if let Some(ready) = worker.take_ready_for_scene(scene_epoch, fallback) {
            uploaded = Some((
                ready.generation,
                ready.spp,
                ready.interactive,
                ready.rgba.len(),
                [ready.width, ready.height],
            ));
            let t_up = trace_rt_enabled().then(Instant::now);
            worker.upload_frame(frame.device(), frame.queue(), &ready);
            if let Some(t0) = t_up {
                eprintln!(
                    "CADIO_RT_TRACE upload {}x{} interactive={} upload={:.2}ms",
                    ready.width,
                    ready.height,
                    ready.interactive,
                    t0.elapsed().as_secs_f64() * 1000.0
                );
            }
            let spp = ready.spp;
            let is_interactive = ready.interactive;
            let ready_epoch = ready.scene_epoch;
            worker.recycle(ready.rgba);
            self.encoded = Some(ready.snapshot);
            self.texture_scene_epoch = ready_epoch;
            if !is_interactive {
                self.rapid_orbit_active = false;
            }
            frame.emit(
                "rt_progress",
                json!({
                    "spp": spp,
                    "target": MAX_PROGRESSIVE_RT_SPP,
                    "auto_wake": self.waker.is_some(),
                    "interactive": is_interactive,
                }),
            );
        }

        if self.texture_scene_epoch == scene_epoch {
            let device = frame.device().clone();
            if worker.encode_present(&device, frame.encoder(), target, format) {
                trace::encoded(frame, || match uploaded {
                    Some((generation, spp, moving, bytes, size)) => {
                        json!({"path":"offload","generation":generation,
                        "spp":spp,"moving":moving,"upload_bytes":bytes,"internal":size})
                    }
                    None => json!({"path":"repeat"}),
                });
                return true;
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn render_direct(
        &mut self,
        frame: &mut GpuFrame<'_>,
        snapshot: &Arc<Snapshot>,
        geometry: &Geometry,
        camera: &CameraState,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        explicit_interacting: bool,
    ) -> bool {
        let scene_epoch = self.sync_scene_epoch(snapshot, frame);
        let can_orbit = self.supports_interactive_orbit(frame.device(), snapshot);
        let in_motion =
            self.update_motion_state(camera, snapshot.rt_scene_rev, explicit_interacting);
        let interactive_orbit = can_orbit && in_motion;
        let released_drag = self.last_explicit_interacting && !explicit_interacting;
        self.last_explicit_interacting = explicit_interacting;

        let RtBackend::Direct(tracer) = &mut self.backend else {
            return false;
        };
        let trace_rt = trace_rt_enabled();
        let t_frame = (trace_rt || trace::enabled()).then(Instant::now);
        let (phys_w, phys_h) = (frame.width(), frame.height());
        tracer.set_primary_drawable(phys_w, phys_h);
        let hw_direct =
            !section_plane_active(snapshot.view.plane) && host_ray_query(frame.device());
        let (width, height) = if interactive_orbit {
            orbit_dimensions(phys_w, phys_h, self.pacing.budget())
        } else {
            interactive_rt_dimensions(phys_w, phys_h, frame.scale(), hw_direct)
        };
        // Internal tracing tiers must not retessellate the model.
        let rt_vp = Viewport::new(phys_w as f32, phys_h as f32);
        let rt_key = RtViewKey::from_inputs(
            snapshot.rt_scene_rev,
            width,
            height,
            camera,
            snapshot.view.plane,
            snapshot.unit_scale_mm,
        );
        let paint_changed = self.active_rt_key != Some(rt_key) || released_drag;
        let resized = self
            .active_rt_key
            .is_none_or(|k| (k.width, k.height) != (width, height));
        let size_changed = tracer.sample_count() > 0 && paint_changed;

        let bg_tok = crate::theme::tokens(snapshot.dark).viewport;
        let byte = |x: f32| (255. * x).round() as u8;
        let bg = [byte(bg_tok.r), byte(bg_tok.g), byte(bg_tok.b)];

        let mut scene_ms = 0.0f64;
        let needs_scene = tracer.needs_scene_update(snapshot.rt_scene_rev);
        // NSH holds just the latest snapshot. Until this batch completes, keep
        // the encoded pose (including its picking data) and coalesce updates.
        // Never stretch an old scene across a structural or native size change.
        if paint_changed
            && self.texture_scene_epoch == scene_epoch
            && self.encoded.is_some()
            && self
                .in_flight_since
                .is_some_and(|t| t.elapsed() < IN_FLIGHT_WATCHDOG)
            && self.in_flight.load(Ordering::SeqCst)
        {
            self.pending_orbit_pose.store(true, Ordering::SeqCst);
            if self.in_flight.load(Ordering::SeqCst) {
                tracer.encode_present(frame.encoder(), target, format);
                trace::encoded(frame, || {
                    json!({"path":"repeat", "pending":snapshot.trace_input,
                    "prior":self.encoded.as_deref().map(trace::pose)})
                });
                device::report(frame, tracer, None);
                return true;
            }
        }
        if needs_scene {
            let t0 = Instant::now();
            let full_style = CaptureStyle {
                display: snapshot.display,
                material: snapshot.material,
                material_override: snapshot.material_override.clone(),
                entity_materials: (*snapshot.entity_materials).clone(),
                pbr_packs: (*snapshot.pbr_packs).clone(),
                unit_scale_mm: snapshot.unit_scale_mm,
                section_plane: snapshot.view.plane,
                ground_shadow: snapshot.view.plane == [0.; 4],
                dark_theme: Some(snapshot.dark),
                render_mode: RenderMode::StudioRt,
                spp: MAX_PROGRESSIVE_RT_SPP,
            };
            let _ = tracer.update_scene_instanced(
                Arc::clone(&geometry.rt_scene),
                camera,
                rt_vp,
                &full_style,
                snapshot.rt_scene_rev,
            );
            scene_ms = t0.elapsed().as_secs_f64() * 1000.0;
            self.active_gen.fetch_add(1, Ordering::AcqRel);
            self.in_flight.store(false, Ordering::SeqCst);
            self.pending_orbit_pose.store(false, Ordering::SeqCst);
            self.in_flight_since = None;
        }

        // Steady-state accumulation frames only inspect camera/section/ground/theme fields; avoid
        // cloning 500+ entity material entries and PBR packs every progressive tick.
        let frame_style = CaptureStyle {
            display: snapshot.display,
            material: snapshot.material,
            material_override: None,
            entity_materials: BTreeMap::new(),
            pbr_packs: BTreeMap::new(),
            unit_scale_mm: snapshot.unit_scale_mm,
            section_plane: snapshot.view.plane,
            ground_shadow: snapshot.view.plane == [0.; 4],
            dark_theme: Some(snapshot.dark),
            render_mode: RenderMode::StudioRt,
            spp: MAX_PROGRESSIVE_RT_SPP,
        };

        if interactive_orbit {
            let watchdog_ok = self
                .in_flight_since
                .is_some_and(|t| t.elapsed() < IN_FLIGHT_WATCHDOG);
            if can_reuse_in_flight_direct_orbit(
                needs_scene,
                resized,
                self.in_flight.load(Ordering::SeqCst),
                watchdog_ok,
                self.texture_scene_epoch == scene_epoch,
            ) {
                if self.active_rt_key != Some(rt_key) {
                    // Dekker store-load pair with `on_gpu_done`: record the newer pose before
                    // re-checking `in_flight` so `on_gpu_done` cannot finish without waking us.
                    self.pending_orbit_pose.store(true, Ordering::SeqCst);
                }
                if self.in_flight.load(Ordering::SeqCst) {
                    tracer.encode_present(frame.encoder(), target, format);
                    trace::encoded(frame, || json!({"path":"repeat"}));
                    device::report(frame, tracer, None);
                    return true;
                }
            }
            self.pending_orbit_pose.store(false, Ordering::SeqCst);
            tracer.resize(width, height);
            tracer.start_timing();
            let gpu::pathtrace::ProgressiveStep::InteractiveSvgf { history_frames } =
                tracer.encode_interactive_svgf_batch(frame.encoder(), camera, bg, &frame_style, 1)
            else {
                return false;
            };
            tracer.encode_present(frame.encoder(), target, format);
            let id = trace::encoded(frame, || {
                json!({"path":"direct","state":trace::pose(snapshot),
            "stats":trace::stats(tracer),"internal":[width,height],"spp":1,
            "moving":true,"history":history_frames,"renderer_readback_bytes":0,
            "scene_ms":scene_ms,"encode_ns":t_frame.map(|t| t.elapsed().as_nanos())})
            });
            self.pacing.finish(tracer, frame.encoder(), id, true);
            device::report(frame, tracer, Some((true, snapshot.epoch)));
            self.active_rt_key = Some(rt_key);
            self.texture_scene_epoch = scene_epoch;
            self.encoded = Some(snapshot.clone());
            frame.emit(
                "rt_progress",
                json!({
                    "spp": 1,
                    "target": MAX_PROGRESSIVE_RT_SPP,
                    "auto_wake": self.waker.is_some(),
                    "interactive": true,
                    "history_frames": history_frames,
                }),
            );
            if let Some(waker) = self.waker.clone() {
                let generation = self.active_gen.fetch_add(1, Ordering::AcqRel) + 1;
                let submitted_at = Instant::now();
                self.in_flight.store(true, Ordering::SeqCst);
                self.in_flight_since = Some(submitted_at);
                let in_flight = Arc::clone(&self.in_flight);
                let pending_orbit_pose = Arc::clone(&self.pending_orbit_pose);
                let active_gen = Arc::clone(&self.active_gen);
                let wake_for_settle = !explicit_interacting;
                frame.on_gpu_done(move || {
                    if active_gen.load(Ordering::Acquire) == generation {
                        in_flight.store(false, Ordering::SeqCst);
                        let had_pending = pending_orbit_pose.swap(false, Ordering::SeqCst);
                        if should_wake_after_direct_orbit(wake_for_settle, had_pending) {
                            waker.wake();
                        }
                    }
                });
            }
            return true;
        }

        if !paint_changed && !resized && tracer.sample_count() >= MAX_PROGRESSIVE_RT_SPP {
            tracer.encode_present(frame.encoder(), target, format);
            trace::encoded(frame, || json!({"path":"repeat"}));
            device::report(frame, tracer, None);
            return true;
        }

        // Never queue multiple heavy RT batches concurrently: re-present the latest completed image
        // while the active GPU batch finishes, then let `on_gpu_done` wake the next batch immediately.
        if !paint_changed && !resized && !needs_scene && self.in_flight.load(Ordering::Acquire) {
            if self
                .in_flight_since
                .is_some_and(|t| t.elapsed() < IN_FLIGHT_WATCHDOG)
            {
                tracer.encode_present(frame.encoder(), target, format);
                trace::encoded(frame, || json!({"path":"repeat"}));
                device::report(frame, tracer, None);
                return true;
            }
            // Watchdog expired: advance `active_gen` so the late `on_gpu_done` callback from the
            // stalled batch cannot clear `in_flight` for the replacement submission.
            retire_in_flight_generation(
                &self.active_gen,
                &self.in_flight,
                &mut self.in_flight_since,
            );
        }

        tracer.resize(width, height);
        if paint_changed || size_changed {
            self.active_gen.fetch_add(1, Ordering::AcqRel);
            self.in_flight.store(false, Ordering::SeqCst);
            self.pending_orbit_pose.store(false, Ordering::SeqCst);
            self.in_flight_since = None;
            tracer.reset_accumulation();
        }

        let current_spp = if paint_changed {
            0
        } else {
            tracer.sample_count()
        };
        let batch_spp = adaptive_batch_spp(
            current_spp,
            MAX_PROGRESSIVE_RT_SPP,
            self.last_gpu_us.load(Ordering::Relaxed),
            self.last_batch_spp.load(Ordering::Relaxed),
            DIRECT_TARGET_RT_FRAME_US,
        );

        tracer.start_timing();
        let gpu::pathtrace::ProgressiveStep::Accumulated { sample_count } = tracer
            .encode_progressive_batch(frame.encoder(), camera, bg, &frame_style, false, batch_spp)
        else {
            return false;
        };

        tracer.encode_present(frame.encoder(), target, format);
        let id = trace::encoded(frame, || {
            json!({"path":"direct","state":trace::pose(snapshot),
            "stats":trace::stats(tracer),"internal":[width,height],"spp":sample_count,
            "moving":false,"history":0,"renderer_readback_bytes":0,
            "scene_ms":scene_ms,"encode_ns":t_frame.map(|t| t.elapsed().as_nanos())})
        });
        self.active_rt_key = Some(rt_key);
        self.texture_scene_epoch = scene_epoch;
        self.encoded = Some(snapshot.clone());

        self.pacing.finish(tracer, frame.encoder(), id, false);
        device::report(frame, tracer, Some((false, snapshot.epoch)));
        let has_waker = self.waker.is_some();
        frame.emit(
            "rt_progress",
            json!({
                "spp": sample_count,
                "target": MAX_PROGRESSIVE_RT_SPP,
                "auto_wake": has_waker,
                "interactive": false,
            }),
        );

        let backend = tracer.backend_name();
        if let Some(t0) = t_frame {
            tracing::debug!(
                target: "cadio::studio_rt",
                width,
                height,
                phys_w,
                phys_h,
                backend,
                spp = sample_count,
                target_spp = MAX_PROGRESSIVE_RT_SPP,
                batch = batch_spp,
                scene_ms,
                encode_ms = t0.elapsed().as_secs_f64() * 1000.0,
                "CADIO_RT_TRACE submit"
            );
        }

        if sample_count < MAX_PROGRESSIVE_RT_SPP
            && let Some(waker) = self.waker.clone()
        {
            let generation = self.active_gen.load(Ordering::Acquire);
            let submitted_at = Instant::now();
            self.in_flight.store(true, Ordering::Release);
            self.in_flight_since = Some(submitted_at);
            let in_flight = Arc::clone(&self.in_flight);
            let last_gpu_us = Arc::clone(&self.last_gpu_us);
            let last_batch_spp = Arc::clone(&self.last_batch_spp);
            let active_gen = Arc::clone(&self.active_gen);
            frame.on_gpu_done(move || {
                let elapsed_us =
                    u64::try_from(submitted_at.elapsed().as_micros()).unwrap_or(u64::MAX);
                if trace_rt {
                    tracing::debug!(
                        target: "cadio::studio_rt",
                        spp = sample_count,
                        batch = batch_spp,
                        completion_ms = elapsed_us as f64 / 1000.0,
                        ms_per_spp = (elapsed_us as f64 / 1000.0) / f64::from(batch_spp.max(1)),
                        "CADIO_RT_TRACE done"
                    );
                }
                if active_gen.load(Ordering::Acquire) == generation {
                    last_gpu_us.store(elapsed_us.max(1), Ordering::Relaxed);
                    last_batch_spp.store(batch_spp.max(1), Ordering::Relaxed);
                    in_flight.store(false, Ordering::Release);
                    waker.wake();
                }
            });
        }
        true
    }

    #[cfg(test)]
    fn retire_in_flight_generation(&mut self) {
        retire_in_flight_generation(&self.active_gen, &self.in_flight, &mut self.in_flight_since);
    }
}

fn retire_in_flight_generation(
    active_gen: &AtomicU64,
    in_flight: &AtomicBool,
    in_flight_since: &mut Option<Instant>,
) {
    active_gen.fetch_add(1, Ordering::AcqRel);
    in_flight.store(false, Ordering::Release);
    *in_flight_since = None;
}

/// Compute internal progressive Studio RT dimensions for a physical viewport `(width, height)`
/// at display `scale`. Non-HiDPI displays (`scale <= 1.0`) render 1:1; HiDPI displays cap pixel
/// count to [`MAX_HIDPI_RT_PIXELS_HW`] (hardware ray query) or [`MAX_HIDPI_RT_PIXELS_SW`]
/// (software BVH), preserving aspect ratio unless `CADIO_RT_FULL_RES=1` is set.
pub(super) fn interactive_rt_dimensions(
    width: u32,
    height: u32,
    scale: f32,
    hw_ray_query: bool,
) -> (u32, u32) {
    let w = width.max(1);
    let h = height.max(1);
    if !scale.is_finite() || scale <= 1.05 || rt_full_res_enabled() {
        return (w, h);
    }
    let max_pixels = if hw_ray_query {
        MAX_HIDPI_RT_PIXELS_HW
    } else {
        MAX_HIDPI_RT_PIXELS_SW
    };
    let pixels = u64::from(w) * u64::from(h);
    if pixels <= max_pixels {
        return (w, h);
    }
    let ratio = (max_pixels as f64 / pixels as f64).sqrt();
    let rt_w = ((f64::from(w) * ratio).round() as u32).clamp(1, w);
    let rt_h = ((f64::from(h) * ratio).round() as u32).clamp(1, h);
    // Keep even dimensions so compute tiles align cleanly with the viewport aspect ratio.
    ((rt_w & !1).max(2).min(w), (rt_h & !1).max(2).min(h))
}

/// Compute adaptive interactive-orbit Studio RT dimensions targeting <= 20-30 ms/frame during live
/// camera manipulation while keeping aspect ratio and even tile-aligned dimensions.
#[cfg(any(test, not(target_arch = "wasm32")))]
pub(super) fn interactive_orbit_rt_dimensions(width: u32, height: u32) -> (u32, u32) {
    orbit_dimensions(width, height, MAX_INTERACTIVE_ORBIT_PIXELS_HW)
}

fn orbit_dimensions(width: u32, height: u32, budget: u64) -> (u32, u32) {
    let w = width.max(1);
    let h = height.max(1);
    if std::env::var("CADIO_RT_FULL_RES").as_deref() == Ok("1") {
        return (w, h);
    }
    let pixels = u64::from(w) * u64::from(h);
    if pixels <= budget {
        return (w, h);
    }
    let ratio = (budget as f64 / pixels as f64).sqrt();
    let rt_w = ((f64::from(w) * ratio).round() as u32).clamp(1, w);
    let rt_h = ((f64::from(h) * ratio).round() as u32).clamp(1, h);
    ((rt_w & !1).max(2).min(w), (rt_h & !1).max(2).min(h))
}

/// Choose the progressive batch size (`1..=8`) from the previous GPU batch duration so sample 0
/// lands immediately at 1 spp while subsequent batches pack multiple samples within `target_us`.
pub(super) fn adaptive_batch_spp(
    current_spp: u32,
    target_spp: u32,
    last_gpu_us: u64,
    last_batch_spp: u32,
    target_us: u64,
) -> u32 {
    let remaining = target_spp.saturating_sub(current_spp);
    if remaining <= 1 || current_spp == 0 {
        return 1;
    }
    let prev_batch = last_batch_spp.clamp(1, MAX_PROGRESSIVE_BATCH_SPP);
    if last_gpu_us == 0 {
        return 2.min(remaining);
    }
    let us_per_spp = (last_gpu_us / u64::from(prev_batch)).max(1_000);
    let desired = (target_us / us_per_spp) as u32;
    let ramp_cap = prev_batch.saturating_mul(2).min(MAX_PROGRESSIVE_BATCH_SPP);
    desired.clamp(1, ramp_cap).min(remaining)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_batch_starts_at_one_and_scales_within_frame_budget() {
        // First sample always dispatches 1 spp for immediate visual feedback.
        assert_eq!(
            adaptive_batch_spp(0, 64, 5_000, 4, DIRECT_TARGET_RT_FRAME_US),
            1
        );

        // Fast GPU (~2 ms/spp) ramps smoothly 1 -> 2 -> 4 -> 8 within 16.67 ms budget.
        assert_eq!(
            adaptive_batch_spp(1, 64, 2_000, 1, DIRECT_TARGET_RT_FRAME_US),
            2
        );
        assert_eq!(
            adaptive_batch_spp(3, 64, 4_000, 2, DIRECT_TARGET_RT_FRAME_US),
            4
        );
        assert_eq!(
            adaptive_batch_spp(7, 64, 8_000, 4, DIRECT_TARGET_RT_FRAME_US),
            8
        );
        assert_eq!(
            adaptive_batch_spp(15, 64, 16_000, 8, DIRECT_TARGET_RT_FRAME_US),
            8
        );

        // Medium GPU (~7 ms/spp) packs 2 spp per denoised frame within 16.67 ms budget.
        assert_eq!(
            adaptive_batch_spp(1, 64, 7_000, 1, DIRECT_TARGET_RT_FRAME_US),
            2
        );

        assert_eq!(
            adaptive_batch_spp(1, 64, 12_000, 1, DIRECT_TARGET_RT_FRAME_US),
            1
        );

        // Slow GPU (~180 ms/spp) stays at 1 spp per frame so interaction remains responsive.
        assert_eq!(
            adaptive_batch_spp(1, 64, 180_000, 1, DIRECT_TARGET_RT_FRAME_US),
            1
        );

        // Tail clamp never overshoots target_spp.
        assert_eq!(
            adaptive_batch_spp(61, 64, 16_000, 8, DIRECT_TARGET_RT_FRAME_US),
            3
        );
    }

    #[test]
    fn interactive_rt_dimensions_keeps_1x_native_and_caps_retina_budget() {
        assert_eq!(
            interactive_rt_dimensions(1440, 840, 1.0, false),
            (1440, 840)
        );
        assert_eq!(
            interactive_rt_dimensions(1920, 1080, 1.0, true),
            (1920, 1080)
        );

        let (sw_w, sw_h) = interactive_rt_dimensions(2880, 1680, 2.0, false);
        assert!(
            (1440..2880).contains(&sw_w),
            "expected SW Retina cap above logical width, got {sw_w}x{sw_h}"
        );
        assert!(u64::from(sw_w) * u64::from(sw_h) <= MAX_HIDPI_RT_PIXELS_SW + 4_096);

        let (hw_w, hw_h) = interactive_rt_dimensions(2880, 1680, 2.0, true);
        assert!(
            hw_w > sw_w && hw_w < 2880,
            "expected HW Retina cap above SW cap, got {hw_w}x{hw_h} vs {sw_w}x{sw_h}"
        );
        assert!(u64::from(hw_w) * u64::from(hw_h) <= MAX_HIDPI_RT_PIXELS_HW + 4_096);

        let orig_aspect = 2880.0 / 1680.0;
        let scaled_aspect = f64::from(hw_w) / f64::from(hw_h);
        assert!((orig_aspect - scaled_aspect).abs() < 0.01);
    }

    #[test]
    fn rt_view_key_ignores_unrelated_state_and_tracks_camera_scene_and_size() {
        let cam = CameraState::default();
        let base = RtViewKey::from_inputs(10, 1866, 1072, &cam, [0.0; 4], 1.0);
        assert_eq!(
            base,
            RtViewKey::from_inputs(10, 1866, 1072, &cam, [0.0; 4], 1.0)
        );

        // Changing scene revision, viewport size, section plane, unit scale, or camera invalidates.
        assert_ne!(
            base,
            RtViewKey::from_inputs(11, 1866, 1072, &cam, [0.0; 4], 1.0)
        );
        assert_ne!(
            base,
            RtViewKey::from_inputs(10, 1616, 928, &cam, [0.0; 4], 1.0)
        );
        assert_ne!(
            base,
            RtViewKey::from_inputs(10, 1866, 1072, &cam, [0.0, 0.0, 1.0, 0.0], 1.0)
        );
        assert_ne!(
            base,
            RtViewKey::from_inputs(10, 1866, 1072, &cam, [0.0; 4], 1000.0)
        );
        let mut orbited = cam;
        orbited.orbit(0.25, 0.0);
        assert_ne!(
            base,
            RtViewKey::from_inputs(10, 1866, 1072, &orbited, [0.0; 4], 1.0)
        );
        assert!(!section_plane_active([0.0; 4]));
        assert!(!section_plane_active([0.0, 0.0, 0.0, 5.0]));
        assert!(section_plane_active([0.0, 0.0, 1.0, 0.0]));
    }

    #[test]
    fn watchdog_retirement_advances_active_gen_so_stale_gpu_done_cannot_clear_in_flight() {
        let mut ctrl = StudioRtViewport::new();
        let batch1_gen = ctrl.active_gen.load(Ordering::Acquire);
        ctrl.in_flight.store(true, Ordering::Release);
        ctrl.in_flight_since =
            Some(Instant::now() - IN_FLIGHT_WATCHDOG - Duration::from_millis(50));

        // Watchdog retires batch 1 before batch 2 is submitted.
        ctrl.retire_in_flight_generation();
        let batch2_gen = ctrl.active_gen.load(Ordering::Acquire);
        assert!(batch2_gen > batch1_gen);
        assert!(!ctrl.in_flight.load(Ordering::Acquire));
        assert!(ctrl.in_flight_since.is_none());

        // Batch 2 marks in_flight=true; late batch 1 completion check must NOT clear it.
        ctrl.in_flight.store(true, Ordering::Release);
        if ctrl.active_gen.load(Ordering::Acquire) == batch1_gen {
            ctrl.in_flight.store(false, Ordering::Release);
        }
        assert!(
            ctrl.in_flight.load(Ordering::Acquire),
            "stale batch1 callback must not clear batch2 in_flight flag"
        );
    }

    #[test]
    fn interactive_orbit_budget_and_fallback_policy_match_wave2_contract() {
        // Hardware ray-query on real GPU stays in Studio RT; CPU software adapter, section clip,
        // or explicit `CADIO_RT_INTERACTIVE_RASTER=1` preserve rasterizer fallback.
        assert!(interactive_orbit_allowed(true, false, false, false));
        assert!(!interactive_orbit_allowed(false, false, false, false));
        assert!(!interactive_orbit_allowed(true, true, false, false));
        assert!(!interactive_orbit_allowed(true, false, true, false));
        assert!(!interactive_orbit_allowed(true, false, false, true));

        // Interactive orbit resolution stays <= ~0.65M px on Retina and preserves aspect ratio.
        let (ow, oh) = interactive_orbit_rt_dimensions(2880, 1680);
        assert!(u64::from(ow) * u64::from(oh) <= MAX_INTERACTIVE_ORBIT_PIXELS_HW + 4_096);
        assert_eq!(ow % 2, 0);
        assert_eq!(oh % 2, 0);
        let orig_aspect = 2880.0 / 1680.0;
        let scaled_aspect = f64::from(ow) / f64::from(oh);
        assert!((orig_aspect - scaled_aspect).abs() < 0.01);

        // Small viewports are not upscaled.
        assert_eq!(interactive_orbit_rt_dimensions(640, 480), (640, 480));
    }

    #[test]
    fn direct_orbit_wakes_on_dropped_pose_and_never_reuses_resized_target() {
        // Explicit drag with no dropped pose stays quiet; any dropped pose or auto-settle wakes.
        assert!(!should_wake_after_direct_orbit(false, false));
        assert!(should_wake_after_direct_orbit(false, true));
        assert!(should_wake_after_direct_orbit(true, false));
        assert!(should_wake_after_direct_orbit(true, true));

        // Only reuse an in-flight Direct RT target when dimensions, scene, and epoch are unchanged.
        assert!(can_reuse_in_flight_direct_orbit(
            false, false, true, true, true
        ));
        assert!(!can_reuse_in_flight_direct_orbit(
            false, true, true, true, true
        ));
        assert!(!can_reuse_in_flight_direct_orbit(
            true, false, true, true, true
        ));
        assert!(!can_reuse_in_flight_direct_orbit(
            false, false, false, true, true
        ));
        assert!(!can_reuse_in_flight_direct_orbit(
            false, false, true, false, true
        ));
        assert!(!can_reuse_in_flight_direct_orbit(
            false, false, true, true, false
        ));
    }
}
