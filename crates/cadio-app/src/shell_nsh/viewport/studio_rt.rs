//! Progressive Studio RT viewport controller with GPU-paced adaptive batching and automatic
//! cross-device hardware ray-query offload when the shell swapchain device omits experimental RT.
//!
//! Keeps [`super::ModelRenderer`] thin and below the 1,500-line file-size ratchet while
//! eliminating per-frame scene/material cloning and `set_timeout(16ms)` round-trip stalls.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use cadio_viewer::{CameraState, Projection, RenderMode, Viewport};
use nsh_gpu::{GpuContext, GpuFrame, GpuWaker};
use serde_json::json;

use super::{
    Geometry, MAX_PROGRESSIVE_RT_SPP, Snapshot,
    studio_rt_offload::{HwOffloadWorker, OffloadJob, should_use_hw_offload},
};
use crate::{gpu, session::CaptureStyle};

/// Target GPU frame duration (160 ms) for direct same-device progressive Studio RT batches:
/// amortizes 3-pass A-Trous denoising + tonemap + present across 2-8 spp per submission while
/// keeping drag cancellation responsive.
const DIRECT_TARGET_RT_FRAME_US: u64 = 160_000;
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

pub(super) fn trace_rt_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("CADIO_RT_TRACE").is_some())
}

fn rt_full_res_enabled() -> bool {
    static FULL_RES: OnceLock<bool> = OnceLock::new();
    *FULL_RES.get_or_init(|| std::env::var("CADIO_RT_FULL_RES").as_deref() == Ok("1"))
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
    HwOffload(Box<HwOffloadWorker>),
}

/// Viewport-side state driving progressive Studio RT convergence on the NSH render thread.
pub(super) struct StudioRtViewport {
    backend: RtBackend,
    waker: Option<GpuWaker>,
    active_rt_key: Option<RtViewKey>,
    offload_job_gen: u64,
    presented_gen: u64,
    in_flight: Arc<AtomicBool>,
    in_flight_since: Option<Instant>,
    last_gpu_us: Arc<AtomicU64>,
    last_batch_spp: Arc<AtomicU32>,
    active_gen: Arc<AtomicU64>,
}

impl StudioRtViewport {
    pub(super) fn new() -> Self {
        Self {
            backend: RtBackend::Uninitialized,
            waker: None,
            active_rt_key: None,
            offload_job_gen: 0,
            presented_gen: 0,
            in_flight: Arc::new(AtomicBool::new(false)),
            in_flight_since: None,
            last_gpu_us: Arc::new(AtomicU64::new(0)),
            last_batch_spp: Arc::new(AtomicU32::new(1)),
            active_gen: Arc::new(AtomicU64::new(1)),
        }
    }

    pub(super) fn prepare(&mut self, cx: &GpuContext<'_>) {
        self.waker = Some(cx.waker());
    }

    /// Reset progressive accumulation and invalidate any in-flight completion wake.
    pub(super) fn reset(&mut self) {
        self.active_rt_key = None;
        self.presented_gen = 0;
        self.active_gen.fetch_add(1, Ordering::AcqRel);
        self.in_flight.store(false, Ordering::Release);
        self.in_flight_since = None;
        match &mut self.backend {
            RtBackend::Direct(tracer) => tracer.reset_accumulation(),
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
        snapshot: &Snapshot,
        geometry: &Geometry,
        camera: &CameraState,
        vp: Viewport,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) -> bool {
        let (phys_w, phys_h) = (frame.width(), frame.height());
        let scale = frame.scale();
        let clip_active = section_plane_active(snapshot.view.plane);
        if matches!(self.backend, RtBackend::Uninitialized) {
            if self.waker.is_some()
                && should_use_hw_offload(frame.device())
                && let Some(worker) = HwOffloadWorker::spawn(frame.device())
            {
                self.backend = RtBackend::HwOffload(Box::new(worker));
            } else {
                let hw_direct = !clip_active
                    && frame
                        .device()
                        .features()
                        .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
                let (w, h) = interactive_rt_dimensions(phys_w, phys_h, scale, hw_direct);
                let tracer = gpu::pathtrace::StudioPathTracer::on_device(
                    frame.device().clone(),
                    frame.queue().clone(),
                    w,
                    h,
                );
                self.backend = RtBackend::Direct(Box::new(tracer));
            }
        }

        // If the offload worker unexpectedly exited (e.g. shared device unavailable or readback
        // failure), fall back transparently to same-device Studio RT on this render.
        if matches!(&self.backend, RtBackend::HwOffload(worker) if !worker.is_alive()) {
            let hw_direct = !clip_active
                && frame
                    .device()
                    .features()
                    .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
            let (w, h) = interactive_rt_dimensions(phys_w, phys_h, scale, hw_direct);
            let tracer = gpu::pathtrace::StudioPathTracer::on_device(
                frame.device().clone(),
                frame.queue().clone(),
                w,
                h,
            );
            self.backend = RtBackend::Direct(Box::new(tracer));
            self.active_rt_key = None;
            self.presented_gen = 0;
        }

        let _ = vp;
        match &mut self.backend {
            RtBackend::HwOffload(_) => {
                self.render_offload(frame, snapshot, geometry, camera, target, format)
            }
            RtBackend::Direct(_) => {
                self.render_direct(frame, snapshot, geometry, camera, target, format)
            }
            RtBackend::Uninitialized => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_offload(
        &mut self,
        frame: &mut GpuFrame<'_>,
        snapshot: &Snapshot,
        geometry: &Geometry,
        camera: &CameraState,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) -> bool {
        let RtBackend::HwOffload(worker) = &mut self.backend else {
            return false;
        };
        let (phys_w, phys_h) = (frame.width(), frame.height());
        let hw_active = !section_plane_active(snapshot.view.plane);
        let (width, height) = interactive_rt_dimensions(phys_w, phys_h, frame.scale(), hw_active);
        let rt_key = RtViewKey::from_inputs(
            snapshot.rt_scene_rev,
            width,
            height,
            camera,
            snapshot.view.plane,
            snapshot.unit_scale_mm,
        );

        if self.active_rt_key != Some(rt_key) {
            let bg_tok = crate::theme::tokens(snapshot.dark).viewport;
            let byte = |x: f32| (255. * x).round() as u8;
            let bg = [byte(bg_tok.r), byte(bg_tok.g), byte(bg_tok.b)];
            let job = OffloadJob {
                generation: 0,
                rt_scene_rev: snapshot.rt_scene_rev,
                scene: Arc::clone(&geometry.scene),
                camera: *camera,
                width,
                height,
                phys_width: phys_w,
                phys_height: phys_h,
                bg,
                display: snapshot.display,
                material: snapshot.material,
                material_override: snapshot.material_override.clone(),
                entity_materials: Arc::clone(&snapshot.entity_materials),
                pbr_packs: Arc::clone(&snapshot.pbr_packs),
                unit_scale_mm: snapshot.unit_scale_mm,
                section_plane: snapshot.view.plane,
                dark: snapshot.dark,
                target_spp: MAX_PROGRESSIVE_RT_SPP,
                waker: self.waker.clone(),
            };
            self.offload_job_gen = worker.submit(job);
            self.active_rt_key = Some(rt_key);
        }

        let job_gen = self.offload_job_gen;
        if let Some(ready) = worker.take_ready(job_gen) {
            worker.upload_frame(frame.device(), frame.queue(), &ready);
            let spp = ready.spp;
            worker.recycle(ready.rgba);
            self.presented_gen = job_gen;
            frame.emit(
                "rt_progress",
                json!({
                    "spp": spp,
                    "target": MAX_PROGRESSIVE_RT_SPP,
                    "auto_wake": self.waker.is_some(),
                }),
            );
        }

        if self.presented_gen == job_gen && worker.current_generation() == job_gen {
            let device = frame.device().clone();
            if worker.encode_present(&device, frame.encoder(), target, format) {
                return true;
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn render_direct(
        &mut self,
        frame: &mut GpuFrame<'_>,
        snapshot: &Snapshot,
        geometry: &Geometry,
        camera: &CameraState,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) -> bool {
        let RtBackend::Direct(tracer) = &mut self.backend else {
            return false;
        };
        let trace_rt = trace_rt_enabled();
        let t_frame = trace_rt.then(Instant::now);
        let (phys_w, phys_h) = (frame.width(), frame.height());
        let hw_direct = !section_plane_active(snapshot.view.plane)
            && frame
                .device()
                .features()
                .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
        let (width, height) = interactive_rt_dimensions(phys_w, phys_h, frame.scale(), hw_direct);
        let rt_vp = Viewport::new(width as f32, height as f32);
        let rt_key = RtViewKey::from_inputs(
            snapshot.rt_scene_rev,
            width,
            height,
            camera,
            snapshot.view.plane,
            snapshot.unit_scale_mm,
        );
        let paint_changed = self.active_rt_key != Some(rt_key);
        let size_changed = tracer.sample_count() > 0 && paint_changed;
        tracer.resize(width, height);

        let bg_tok = crate::theme::tokens(snapshot.dark).viewport;
        let byte = |x: f32| (255. * x).round() as u8;
        let bg = [byte(bg_tok.r), byte(bg_tok.g), byte(bg_tok.b)];

        let mut scene_ms = 0.0f64;
        let needs_scene = tracer.needs_scene_update(snapshot.rt_scene_rev);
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
            tracer.update_scene_shared(
                &geometry.scene,
                camera,
                rt_vp,
                &full_style,
                snapshot.rt_scene_rev,
            );
            scene_ms = t0.elapsed().as_secs_f64() * 1000.0;
            self.active_gen.fetch_add(1, Ordering::AcqRel);
            self.in_flight.store(false, Ordering::Release);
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

        if !paint_changed && tracer.sample_count() >= MAX_PROGRESSIVE_RT_SPP {
            tracer.encode_present(frame.encoder(), target, format);
            return true;
        }

        // Never queue multiple heavy RT batches concurrently: re-present the latest completed image
        // while the active GPU batch finishes, then let `on_gpu_done` wake the next batch immediately.
        if !paint_changed && !needs_scene && self.in_flight.load(Ordering::Acquire) {
            if self
                .in_flight_since
                .is_some_and(|t| t.elapsed() < IN_FLIGHT_WATCHDOG)
            {
                tracer.encode_present(frame.encoder(), target, format);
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

        if paint_changed || size_changed {
            self.active_gen.fetch_add(1, Ordering::AcqRel);
            self.in_flight.store(false, Ordering::Release);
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

        let gpu::pathtrace::ProgressiveStep::Accumulated { sample_count } = tracer
            .encode_progressive_batch(frame.encoder(), camera, bg, &frame_style, false, batch_spp)
        else {
            return false;
        };

        tracer.encode_present(frame.encoder(), target, format);
        self.active_rt_key = Some(rt_key);

        let has_waker = self.waker.is_some();
        frame.emit(
            "rt_progress",
            json!({
                "spp": sample_count,
                "target": MAX_PROGRESSIVE_RT_SPP,
                "auto_wake": has_waker,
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
                        gpu_ms = elapsed_us as f64 / 1000.0,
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

        // Fast GPU (~12 ms/spp) ramps smoothly 1 -> 2 -> 4 -> 8 within 110 ms budget.
        assert_eq!(
            adaptive_batch_spp(1, 64, 12_000, 1, DIRECT_TARGET_RT_FRAME_US),
            2
        );
        assert_eq!(
            adaptive_batch_spp(3, 64, 24_000, 2, DIRECT_TARGET_RT_FRAME_US),
            4
        );
        assert_eq!(
            adaptive_batch_spp(7, 64, 48_000, 4, DIRECT_TARGET_RT_FRAME_US),
            8
        );
        assert_eq!(
            adaptive_batch_spp(15, 64, 96_000, 8, DIRECT_TARGET_RT_FRAME_US),
            8
        );

        // Medium GPU (~70 ms/spp) packs 2 spp per denoised frame within 160 ms budget.
        assert_eq!(
            adaptive_batch_spp(1, 64, 70_000, 1, DIRECT_TARGET_RT_FRAME_US),
            2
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
}
