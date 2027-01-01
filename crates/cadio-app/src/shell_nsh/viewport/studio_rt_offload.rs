//! Cross-device hardware ray-query worker for desktop Studio RT.
//!
//! `nsh-engine` strips `wgpu::Features::all_experimental_mask()` when opening its swapchain
//! presentation device, so `frame.device()` never carries `EXPERIMENTAL_RAY_QUERY`. When Cadio's
//! shared GPU device (`gpu::shared_device()`) supports hardware ray queries (e.g., Apple Silicon
//! Metal `MTLAccelerationStructure`), this worker runs [`gpu::pathtrace::StudioPathTracer`] on
//! that device off the NSH render thread, continuously pipelines progressive batches, and uploads
//! each tonemapped `Rgba8Unorm` frame to a presentation texture on `frame.device()`.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use cadio_viewer::{RenderMode, Viewport};
use nsh_gpu::GpuWaker;

use super::{
    MAX_PROGRESSIVE_RT_SPP, Snapshot,
    studio_rt::{adaptive_batch_spp, trace_rt_enabled},
};
use crate::{
    gpu::{
        self,
        pathtrace::{ProgressiveStep, StudioPathTracer},
        pathtrace_instancing::InstancedUpdateKind,
        pathtrace_present::RtPresenter,
    },
    session::CaptureStyle,
};

/// Target GPU batch duration (200 ms) for off-thread hardware ray-query accumulation: delivers
/// ~5 progressive visual refinements per second while amortizing A-Trous denoising and readback
/// across 2-8 spp per batch and keeping UI/drag cancellation instantaneous (`< 1 ms`).
const OFFLOAD_TARGET_BATCH_US: u64 = 200_000;

/// Immutable progressive or interactive-SVGF render request handed to the HW RT worker.
pub(super) struct OffloadJob {
    pub generation: u64,
    pub scene_epoch: u64,
    pub snapshot: Arc<Snapshot>,
    pub width: u32,
    pub height: u32,
    pub settled_width: u32,
    pub settled_height: u32,
    pub phys_width: u32,
    pub phys_height: u32,
    pub bg: [u8; 3],
    pub target_spp: u32,
    pub interactive: bool,
    pub auto_settle_ms: u64,
    pub waker: Option<GpuWaker>,
}

impl OffloadJob {
    fn full_style(&self) -> CaptureStyle {
        CaptureStyle {
            display: self.snapshot.display,
            material: self.snapshot.material,
            material_override: self.snapshot.material_override.clone(),
            entity_materials: (*self.snapshot.entity_materials).clone(),
            pbr_packs: (*self.snapshot.pbr_packs).clone(),
            unit_scale_mm: self.snapshot.unit_scale_mm,
            section_plane: self.snapshot.view.plane,
            ground_shadow: self.snapshot.view.plane == [0.; 4],
            dark_theme: Some(self.snapshot.dark),
            render_mode: RenderMode::StudioRt,
            spp: self.target_spp,
        }
    }

    fn frame_style(&self) -> CaptureStyle {
        CaptureStyle {
            display: self.snapshot.display,
            material: self.snapshot.material,
            material_override: None,
            entity_materials: BTreeMap::new(),
            pbr_packs: BTreeMap::new(),
            unit_scale_mm: self.snapshot.unit_scale_mm,
            section_plane: self.snapshot.view.plane,
            ground_shadow: self.snapshot.view.plane == [0.; 4],
            dark_theme: Some(self.snapshot.dark),
            render_mode: RenderMode::StudioRt,
            spp: self.target_spp,
        }
    }
}

/// Completed tonemapped RGBA8 frame ready to upload onto `frame.device()`.
pub(super) struct CompletedRtFrame {
    pub snapshot: Arc<Snapshot>,
    pub generation: u64,
    pub scene_epoch: u64,
    pub width: u32,
    pub height: u32,
    pub spp: u32,
    pub interactive: bool,
    pub rgba: Vec<u8>,
}

struct OffloadMailbox {
    desired_job: Option<OffloadJob>,
    ready_frame: Option<CompletedRtFrame>,
    recycled_rgba: Option<Vec<u8>>,
    active_scene_epoch: u64,
    latest_published: (u64, bool, u32),
    reset_history: bool,
    shutdown: bool,
}

impl OffloadMailbox {
    fn new() -> Self {
        Self {
            desired_job: None,
            ready_frame: None,
            recycled_rgba: None,
            active_scene_epoch: 0,
            latest_published: (0, false, 0),
            reset_history: false,
            shutdown: false,
        }
    }

    fn recycle_buffer(&mut self, mut buf: Vec<u8>) {
        buf.clear();
        let keep = self
            .recycled_rgba
            .as_ref()
            .is_none_or(|existing| buf.capacity() >= existing.capacity());
        if keep {
            self.recycled_rgba = Some(buf);
        }
    }

    fn take_buffer(&mut self, min_bytes: usize) -> Vec<u8> {
        let mut buf = self.recycled_rgba.take().unwrap_or_default();
        buf.clear();
        if buf.capacity() < min_bytes {
            buf.reserve(min_bytes - buf.len());
        }
        buf
    }

    fn take_ready_for_scene(
        &mut self,
        scene_epoch: u64,
        fallback: Option<u64>,
    ) -> Option<CompletedRtFrame> {
        if self
            .ready_frame
            .as_ref()
            .is_some_and(|f| f.scene_epoch == scene_epoch)
        {
            return self.ready_frame.take();
        }
        // No texture to repeat: raster will show this pose. Advance under the same lock
        // as the empty-slot check so a late worker can't rewind the image or its pick IDs.
        // Zero samples still admits the first RT upload for this generation.
        if let Some(generation) = fallback {
            self.latest_published = self.latest_published.max((generation, false, 0));
        }
        None
    }

    fn publish_frame(&mut self, frame: CompletedRtFrame, current_gen: u64) -> bool {
        if self.shutdown || frame.scene_epoch != self.active_scene_epoch {
            self.recycle_buffer(frame.rgba);
            return false;
        }
        if !frame.interactive && frame.generation != current_gen {
            self.recycle_buffer(frame.rgba);
            return false;
        }
        // Interactive SVGF frames stay valid even if a newer pointer pose arrived while the
        // GPU batch was executing. Never regress to an older pose or earlier refinement,
        // including after the ready slot was consumed. Settling may restart at one sample.
        let progress = (frame.generation, !frame.interactive, frame.spp);
        if progress <= self.latest_published {
            self.recycle_buffer(frame.rgba);
            return false;
        }
        self.latest_published = progress;
        if let Some(stale) = self.ready_frame.replace(frame) {
            self.recycle_buffer(stale.rgba);
        }
        true
    }
}

/// Uploaded `Rgba8Unorm` presentation texture owned by the NSH swapchain device (`frame.device()`).
pub(super) struct UploadedRtTexture {
    width: u32,
    height: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl UploadedRtTexture {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cadio rt offload present"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            width,
            height,
            texture,
            view,
        }
    }

    pub(super) fn upload(
        slot: &mut Option<Self>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        let needs_new = !matches!(slot, Some(tex) if tex.width == width && tex.height == height);
        if needs_new {
            *slot = Some(Self::new(device, width, height));
        }
        if let Some(tex) = slot.as_ref() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    pub(super) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
}

/// Persistent lazy worker executing Studio RT on `gpu::shared_device()` (hardware ray query).
pub(super) struct HwOffloadWorker {
    shared: Arc<(Mutex<OffloadMailbox>, Condvar)>,
    active_gen: Arc<AtomicU64>,
    alive: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    presenter: RtPresenter,
    uploaded: Option<UploadedRtTexture>,
}

impl HwOffloadWorker {
    pub(super) fn spawn(present_device: &wgpu::Device) -> Option<Self> {
        let shared = Arc::new((Mutex::new(OffloadMailbox::new()), Condvar::new()));
        let active_gen = Arc::new(AtomicU64::new(1));
        let alive = Arc::new(AtomicBool::new(true));

        let worker_shared = Arc::clone(&shared);
        let worker_gen = Arc::clone(&active_gen);
        let worker_alive = Arc::clone(&alive);
        let handle = std::thread::Builder::new()
            .name("cadio-studio-rt".into())
            .spawn(move || {
                worker_loop(worker_shared, worker_gen, Arc::clone(&worker_alive));
                worker_alive.store(false, Ordering::Release);
            })
            .ok()?;

        Some(Self {
            shared,
            active_gen,
            alive,
            handle: Some(handle),
            presenter: RtPresenter::new(present_device),
            uploaded: None,
        })
    }

    pub(super) fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    /// Submit a new render job, superseding any queued unstarted pose.
    pub(super) fn submit(&self, mut job: OffloadJob) -> u64 {
        let next_gen = self.active_gen.fetch_add(1, Ordering::AcqRel) + 1;
        job.generation = next_gen;
        let scene_epoch = job.scene_epoch;
        let (lock, cvar) = &*self.shared;
        let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
        let epoch_changed = mailbox.active_scene_epoch != scene_epoch;
        mailbox.active_scene_epoch = scene_epoch;
        mailbox.reset_history |= epoch_changed;
        if (epoch_changed || mailbox.ready_frame.as_ref().is_some_and(|f| !f.interactive))
            && let Some(stale) = mailbox.ready_frame.take()
        {
            mailbox.recycle_buffer(stale.rgba);
        }
        mailbox.desired_job = Some(job);
        cvar.notify_one();
        next_gen
    }

    /// Cancel any active job (e.g. switching back to Interactive mode or software fallback).
    pub(super) fn cancel(&self) {
        self.active_gen.fetch_add(1, Ordering::AcqRel);
        let (lock, cvar) = &*self.shared;
        let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
        mailbox.active_scene_epoch = 0;
        mailbox.reset_history = true;
        mailbox.desired_job = None;
        if let Some(stale) = mailbox.ready_frame.take() {
            mailbox.recycle_buffer(stale.rgba);
        }
        cvar.notify_one();
    }

    /// Take the latest completed frame belonging to `scene_epoch` (preserving zero-flash RT
    /// presentation across camera orbits and settle transitions).
    pub(super) fn take_ready_for_scene(
        &self,
        scene_epoch: u64,
        fallback: Option<u64>,
    ) -> Option<CompletedRtFrame> {
        let (lock, _) = &*self.shared;
        let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
        mailbox.take_ready_for_scene(scene_epoch, fallback)
    }

    /// Return a consumed RGBA buffer back to the worker pool to avoid per-frame allocations.
    pub(super) fn recycle(&self, rgba: Vec<u8>) {
        let (lock, _) = &*self.shared;
        let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
        mailbox.recycle_buffer(rgba);
    }

    /// Upload a completed frame into the swapchain device's presentation texture.
    pub(super) fn upload_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &CompletedRtFrame,
    ) {
        UploadedRtTexture::upload(
            &mut self.uploaded,
            device,
            queue,
            frame.width,
            frame.height,
            &frame.rgba,
        );
    }

    /// Blit the latest uploaded Studio RT texture onto `target`. Returns `false` if nothing has
    /// been uploaded yet.
    pub(super) fn encode_present(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
    ) -> bool {
        let Some(uploaded) = self.uploaded.as_ref() else {
            return false;
        };
        self.presenter
            .encode_present(device, encoder, uploaded.view(), target, format);
        true
    }
}

impl Drop for HwOffloadWorker {
    fn drop(&mut self) {
        self.active_gen.fetch_add(1, Ordering::AcqRel);
        {
            let (lock, cvar) = &*self.shared;
            let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
            mailbox.shutdown = true;
            mailbox.desired_job = None;
            mailbox.ready_frame = None;
            cvar.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Mark the offload worker dead *before* waking the render thread so the next render immediately
/// observes `!worker.is_alive()` and falls back to same-device Studio RT without stalling.
fn mark_failed_and_wake(alive: &AtomicBool, wake: impl FnOnce()) {
    alive.store(false, Ordering::Release);
    wake();
}

/// Decide whether a `ProgressiveStep::InteractiveFallback` result represents an uncancelled worker
/// failure (e.g. readback timeout or shared GPU device loss) that should trigger Direct fallback.
fn should_abort_offload_on_fallback(active_gen: &AtomicU64, job_generation: u64) -> bool {
    active_gen.load(Ordering::Acquire) == job_generation
}

fn worker_loop(
    shared: Arc<(Mutex<OffloadMailbox>, Condvar)>,
    active_gen: Arc<AtomicU64>,
    alive: Arc<AtomicBool>,
) {
    let mut tracer: Option<StudioPathTracer> = None;
    let mut last_gpu_us: u64 = 0;
    let mut last_batch_spp: u32 = 1;
    let mut pending_reset = false;

    loop {
        let (mut job, force_reset) = {
            let (lock, cvar) = &*shared;
            let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if mailbox.shutdown {
                    return;
                }
                if let Some(job) = mailbox.desired_job.take() {
                    let reset = std::mem::take(&mut mailbox.reset_history);
                    break (job, reset);
                }
                mailbox = cvar.wait(mailbox).unwrap_or_else(|e| e.into_inner());
            }
        };

        pending_reset |= force_reset;
        if !job.interactive && active_gen.load(Ordering::Acquire) != job.generation {
            continue;
        }

        let trace_rt = trace_rt_enabled();
        let job_started = Instant::now();
        let mut init_ms = 0.0f64;
        if tracer.is_none() {
            let t0 = Instant::now();
            tracer = StudioPathTracer::new(job.width, job.height);
            init_ms = t0.elapsed().as_secs_f64() * 1000.0;
        }
        let Some(tr) = tracer.as_mut() else {
            mark_failed_and_wake(&alive, || {
                if let Some(waker) = job.waker.as_ref() {
                    waker.wake();
                }
            });
            return;
        };

        tr.resize(job.width, job.height);

        let mut scene_ms = 0.0f64;
        let mut scene_kind = "cached";
        if tr.needs_scene_update(job.snapshot.rt_scene_rev) {
            let t0 = Instant::now();
            let rt_vp = Viewport::new(job.width as f32, job.height as f32);
            let full_style = job.full_style();
            let update_kind = tr.update_scene_instanced(
                Arc::clone(&job.snapshot.geometry.rt_scene),
                &job.snapshot.view.camera,
                rt_vp,
                &full_style,
                job.snapshot.rt_scene_rev,
            );
            scene_ms = t0.elapsed().as_secs_f64() * 1000.0;
            scene_kind = match update_kind {
                InstancedUpdateKind::TlasOnly { .. } => "tlas_only",
                InstancedUpdateKind::FullBuild => "full_build",
                InstancedUpdateKind::Empty => "empty",
            };
            if trace_rt && let Some(stats) = tr.hw_instancing_stats() {
                eprintln!(
                    "CADIO_RT_TRACE scene_update kind={scene_kind} time={scene_ms:.2}ms blas={} inst={} blas_builds={} tlas_updates={} uniq_tris={} flat_tris={}",
                    stats.unique_blas_count,
                    stats.instance_count,
                    stats.blas_build_count,
                    stats.tlas_update_count,
                    stats.unique_triangle_count,
                    stats.total_instanced_triangle_count,
                );
            }
            if matches!(update_kind, InstancedUpdateKind::TlasOnly { .. })
                && (pending_reset || !job.interactive)
            {
                tr.reset_accumulation();
            }
            pending_reset = false;
        } else if pending_reset || !job.interactive {
            tr.reset_accumulation();
            pending_reset = false;
        }

        let frame_style = job.frame_style();

        if job.interactive {
            let pixel_bytes = (job.width as usize) * (job.height as usize) * 4;
            let mut rgba = {
                let (lock, _) = &*shared;
                let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
                if mailbox.shutdown {
                    return;
                }
                mailbox.take_buffer(pixel_bytes)
            };
            let t_svgf = Instant::now();
            let step = tr.step_interactive_svgf_rgba(
                &job.snapshot.view.camera,
                job.bg,
                &frame_style,
                1,
                &mut rgba,
            );
            let elapsed_us = u64::try_from(t_svgf.elapsed().as_micros()).unwrap_or(u64::MAX);
            let ProgressiveStep::InteractiveSvgf { history_frames } = step else {
                let (lock, _) = &*shared;
                let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
                mailbox.recycle_buffer(rgba);
                drop(mailbox);
                if should_abort_offload_on_fallback(&active_gen, job.generation) {
                    mark_failed_and_wake(&alive, || {
                        if let Some(waker) = job.waker.as_ref() {
                            waker.wake();
                        }
                    });
                    return;
                }
                continue;
            };
            super::glint_trace::event("readback", || {
                serde_json::json!({
                    "generation":job.generation, "stats":super::glint_trace::stats(tr),
                    "spp":1, "moving":true, "readback_bytes":rgba.len(),
                    "scene_ms":scene_ms, "render_readback_us":elapsed_us
                })
            });
            if trace_rt {
                let backend = tr.backend_name();
                eprintln!(
                    "CADIO_RT_TRACE offload interactive {}x{} (phys {}x{}) backend={backend} restir={} hist={history_frames} init={init_ms:.1}ms scene={scene_ms:.2}ms({scene_kind}) frame={:.1}ms ({:.1}fps)",
                    job.width,
                    job.height,
                    job.phys_width,
                    job.phys_height,
                    tr.restir_di_enabled(),
                    elapsed_us as f64 / 1000.0,
                    1_000_000.0 / (elapsed_us.max(1) as f64),
                );
            }
            let published = {
                let (lock, _) = &*shared;
                let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
                let cur_gen = active_gen.load(Ordering::Acquire);
                mailbox.publish_frame(
                    CompletedRtFrame {
                        snapshot: job.snapshot.clone(),
                        generation: job.generation,
                        scene_epoch: job.scene_epoch,
                        width: job.width,
                        height: job.height,
                        spp: 1,
                        interactive: true,
                        rgba,
                    },
                    cur_gen,
                )
            };
            if published && let Some(waker) = job.waker.as_ref() {
                waker.wake();
            }

            // Rapid programmatic orbits (`view.orbit` streams without pointer drag release) wait
            // briefly for the next pose; once motion pauses, promote seamlessly to settled 64 spp.
            if job.auto_settle_ms == 0 || active_gen.load(Ordering::Acquire) != job.generation {
                continue;
            }
            let should_promote = {
                let (lock, cvar) = &*shared;
                let mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
                if mailbox.shutdown
                    || mailbox.desired_job.is_some()
                    || active_gen.load(Ordering::Acquire) != job.generation
                {
                    false
                } else {
                    let (mailbox, _) = cvar
                        .wait_timeout(mailbox, Duration::from_millis(job.auto_settle_ms))
                        .unwrap_or_else(|e| e.into_inner());
                    !mailbox.shutdown
                        && mailbox.desired_job.is_none()
                        && active_gen.load(Ordering::Acquire) == job.generation
                }
            };
            if !should_promote {
                continue;
            }
            job.interactive = false;
            job.width = job.settled_width;
            job.height = job.settled_height;
            tr.resize(job.width, job.height);
            tr.reset_accumulation();
            init_ms = 0.0;
            scene_ms = 0.0;
        }

        if active_gen.load(Ordering::Acquire) != job.generation {
            continue;
        }

        let target_spp = job.target_spp.clamp(1, MAX_PROGRESSIVE_RT_SPP);
        let pixel_bytes = (job.width as usize) * (job.height as usize) * 4;
        let mut current_spp: u32 = 0;

        while current_spp < target_spp {
            if active_gen.load(Ordering::Acquire) != job.generation {
                break;
            }
            let batch_spp = adaptive_batch_spp(
                current_spp,
                target_spp,
                last_gpu_us,
                last_batch_spp,
                OFFLOAD_TARGET_BATCH_US,
            );

            let mut rgba = {
                let (lock, _) = &*shared;
                let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
                if mailbox.shutdown {
                    return;
                }
                mailbox.take_buffer(pixel_bytes)
            };

            let t_batch = Instant::now();
            let step = tr.step_progressive_batch_rgba(
                &job.snapshot.view.camera,
                job.bg,
                &frame_style,
                false,
                batch_spp,
                &mut rgba,
            );
            let elapsed_us = u64::try_from(t_batch.elapsed().as_micros()).unwrap_or(u64::MAX);
            let ProgressiveStep::Accumulated { sample_count } = step else {
                let (lock, _) = &*shared;
                let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
                mailbox.recycle_buffer(rgba);
                drop(mailbox);
                if should_abort_offload_on_fallback(&active_gen, job.generation) {
                    mark_failed_and_wake(&alive, || {
                        if let Some(waker) = job.waker.as_ref() {
                            waker.wake();
                        }
                    });
                    return;
                }
                break;
            };

            last_gpu_us = elapsed_us.max(1);
            last_batch_spp = batch_spp.max(1);
            current_spp = sample_count;

            super::glint_trace::event("readback", || {
                serde_json::json!({
                    "generation":job.generation, "stats":super::glint_trace::stats(tr),
                    "spp":sample_count, "moving":false, "readback_bytes":rgba.len(),
                    "scene_ms":scene_ms, "render_readback_us":elapsed_us
                })
            });
            if trace_rt {
                let backend = tr.backend_name();
                tracing::debug!(
                    target: "cadio::studio_rt",
                    elapsed_s = job_started.elapsed().as_secs_f64(),
                    width = job.width,
                    height = job.height,
                    phys_width = job.phys_width,
                    phys_height = job.phys_height,
                    backend,
                    spp = sample_count,
                    target_spp,
                    batch = batch_spp,
                    init_ms,
                    scene_ms,
                    gpu_ms = elapsed_us as f64 / 1000.0,
                    ms_per_spp = (elapsed_us as f64 / 1000.0) / f64::from(batch_spp.max(1)),
                    "CADIO_RT_TRACE offload"
                );
                init_ms = 0.0;
                scene_ms = 0.0;
            }

            let published = {
                let (lock, _) = &*shared;
                let mut mailbox = lock.lock().unwrap_or_else(|e| e.into_inner());
                let cur_gen = active_gen.load(Ordering::Acquire);
                mailbox.publish_frame(
                    CompletedRtFrame {
                        snapshot: job.snapshot.clone(),
                        generation: job.generation,
                        scene_epoch: job.scene_epoch,
                        width: job.width,
                        height: job.height,
                        spp: sample_count,
                        interactive: false,
                        rgba,
                    },
                    cur_gen,
                )
            };
            if !published {
                break;
            }
            if let Some(waker) = job.waker.as_ref() {
                waker.wake();
            }
        }
    }
}

/// Whether desktop Studio RT should prefer cross-device hardware ray-query offload over running
/// directly on `frame_device`.
pub(super) fn should_use_hw_offload(frame_device: &wgpu::Device) -> bool {
    if frame_device
        .features()
        .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
    {
        return false;
    }
    if std::env::var("CADIO_RT_FORCE_SW").as_deref() == Ok("1") {
        return false;
    }
    gpu::pathtrace::shared_device_has_hw_ray_query()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raster_fallback_advances_pose_without_starving_interactive_uploads() {
        let mut mailbox = OffloadMailbox::new();
        mailbox.active_scene_epoch = 1;
        let snapshot = Arc::new(Snapshot::new(
            &crate::shell_nsh::state::Workbench::new(),
            [4., 4.],
            None,
        ));
        let frame = |generation, interactive| CompletedRtFrame {
            snapshot: snapshot.clone(),
            generation,
            scene_epoch: 1,
            width: 4,
            height: 4,
            spp: 1,
            interactive,
            rgba: vec![0; 64],
        };
        // Two raster poses were queued before the first worker completion.
        assert!(mailbox.take_ready_for_scene(1, Some(1)).is_none());
        assert!(mailbox.take_ready_for_scene(1, Some(2)).is_none());
        assert!(!mailbox.publish_frame(frame(1, true), 2));
        assert!(mailbox.publish_frame(frame(2, true), 2));
        // Pose 3 is requested, but the pending upload wins over another fallback.
        let first = mailbox.take_ready_for_scene(1, Some(3)).unwrap();
        assert_eq!(first.generation, 2);
        assert!(!mailbox.publish_frame(frame(2, false), 3));
        // Repeating that texture at pose 4 allows a still useful pose 3 to arrive.
        assert!(mailbox.take_ready_for_scene(1, None).is_none());
        assert!(mailbox.publish_frame(frame(3, true), 4));
        assert_eq!(mailbox.take_ready_for_scene(1, None).unwrap().generation, 3);
    }

    #[test]
    fn mailbox_drops_stale_generations_and_recycles_buffers() {
        let mut mailbox = OffloadMailbox::new();
        let snapshot = Arc::new(Snapshot::new(
            &crate::shell_nsh::state::Workbench::new(),
            [4., 4.],
            None,
        ));
        mailbox.active_scene_epoch = 1;

        // Settled frame whose generation no longer matches is rejected and recycled.
        let stale = CompletedRtFrame {
            snapshot: snapshot.clone(),
            generation: 1,
            scene_epoch: 1,
            width: 4,
            height: 4,
            spp: 2,
            interactive: false,
            rgba: vec![255u8; 64],
        };
        assert!(!mailbox.publish_frame(stale, 2));
        assert!(mailbox.ready_frame.is_none());
        assert!(
            mailbox
                .recycled_rgba
                .as_ref()
                .is_some_and(|b| b.capacity() >= 64)
        );

        // Interactive SVGF frame on the active scene epoch IS accepted even when `current_gen`
        // advanced during continuous dragging (preventing drag livelock), while older frames
        // never overwrite newer ones.
        let mut live1 = mailbox.take_buffer(64);
        live1.resize(64, 12);
        assert!(mailbox.publish_frame(
            CompletedRtFrame {
                snapshot: snapshot.clone(),
                generation: 2,
                scene_epoch: 1,
                width: 4,
                height: 4,
                spp: 1,
                interactive: true,
                rgba: live1,
            },
            3
        ));
        assert_eq!(mailbox.ready_frame.as_ref().map(|f| f.generation), Some(2));
        // A UI upload drains the slot. A delayed older result must still be rejected.
        let uploaded = mailbox.ready_frame.take().unwrap();
        assert!(Arc::ptr_eq(&uploaded.snapshot, &snapshot));
        let stale_older = CompletedRtFrame {
            snapshot: snapshot.clone(),
            generation: 1,
            scene_epoch: 1,
            width: 4,
            height: 4,
            spp: 1,
            interactive: true,
            rgba: vec![9u8; 64],
        };
        assert!(!mailbox.publish_frame(stale_older, 3));
        assert!(mailbox.ready_frame.is_none());

        // Mismatched scene epoch is always rejected even for interactive frames.
        assert!(!mailbox.publish_frame(
            CompletedRtFrame {
                snapshot: snapshot.clone(),
                generation: 4,
                scene_epoch: 99,
                width: 4,
                height: 4,
                spp: 1,
                interactive: true,
                rgba: vec![7u8; 64],
            },
            4
        ));

        // Publishing two settled frames for the active generation keeps the newest and recycles.
        let mut buf1 = mailbox.take_buffer(64);
        buf1.resize(64, 10);
        assert!(mailbox.publish_frame(
            CompletedRtFrame {
                snapshot: snapshot.clone(),
                generation: 5,
                scene_epoch: 1,
                width: 4,
                height: 4,
                spp: 3,
                interactive: false,
                rgba: buf1,
            },
            5
        ));
        let mut buf2 = Vec::with_capacity(64);
        buf2.resize(64, 20);
        assert!(mailbox.publish_frame(
            CompletedRtFrame {
                snapshot: snapshot.clone(),
                generation: 5,
                scene_epoch: 1,
                width: 4,
                height: 4,
                spp: 7,
                interactive: false,
                rgba: buf2,
            },
            5
        ));
        let mut finished = mailbox.ready_frame.take().unwrap();
        assert_eq!(finished.spp, 7);
        finished.spp = 3;
        assert!(!mailbox.publish_frame(finished, 5));
        assert!(
            mailbox
                .recycled_rgba
                .as_ref()
                .is_some_and(|b| b.capacity() >= 64)
        );
    }

    #[test]
    fn worker_failure_marks_dead_before_waking_and_ignores_cancelled_generations() {
        let active_gen = AtomicU64::new(5);
        assert!(should_abort_offload_on_fallback(&active_gen, 5));
        assert!(!should_abort_offload_on_fallback(&active_gen, 4));

        let alive = AtomicBool::new(true);
        let mut observed_alive_on_wake = true;
        mark_failed_and_wake(&alive, || {
            observed_alive_on_wake = alive.load(Ordering::Acquire);
        });
        assert!(!alive.load(Ordering::Acquire));
        assert!(
            !observed_alive_on_wake,
            "alive must be cleared before waking the render thread so fallback triggers immediately"
        );
    }
}
