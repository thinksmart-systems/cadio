//! Offscreen visual showcase renderer (360° Turntable GIF, Motion Sweep GIF,
//! Section Cutaway GIF, Studio RT Still PNG).
//!
//! Operates strictly on an immutable [`ShareSnapshot`] captured from `&Session`
//! and runs on a background thread with `Arc<AtomicBool>` cooperative
//! cancellation so the live document revision, active parameter values, camera,
//! section plane, and undo stack are never mutated.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use cadio_viewer::{Bounds, CameraState, RenderMode, SceneEntity, Viewport};
use serde_json::json;

use crate::session::{
    CaptureStyle, Registry, SectionAxis, SectionPlane, Session, UiSnapshot,
    program::ReplayLocation,
    rebuild::{RebuildError, RebuildSink, replay_document_cancellable_with_prior_scope},
};

use super::super::motion_bar::{MotionKind, MotionTarget, collect_targets};

/// Visual showcase presets offered in the top-bar `Share` popover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharePreset {
    TurntableGif,
    MotionSweepGif,
    SectionCutawayGif,
    StudioRtStillPng,
}

impl SharePreset {
    pub const ALL: [Self; 4] = [
        Self::TurntableGif,
        Self::MotionSweepGif,
        Self::SectionCutawayGif,
        Self::StudioRtStillPng,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::TurntableGif => "turntable_gif",
            Self::MotionSweepGif => "motion_sweep_gif",
            Self::SectionCutawayGif => "section_cutaway_gif",
            Self::StudioRtStillPng => "studio_rt_still_png",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::TurntableGif => "360° Turntable GIF",
            Self::MotionSweepGif => "Motion Sweep GIF",
            Self::SectionCutawayGif => "Section Cutaway GIF",
            Self::StudioRtStillPng => "Studio RT Still PNG",
        }
    }

    pub const fn glyph(self) -> &'static str {
        match self {
            Self::TurntableGif => "↻",
            Self::MotionSweepGif => "⇄",
            Self::SectionCutawayGif => "◫",
            Self::StudioRtStillPng => "◎",
        }
    }

    pub const fn format_badge(self) -> &'static str {
        match self {
            Self::TurntableGif | Self::MotionSweepGif | Self::SectionCutawayGif => "GIF",
            Self::StudioRtStillPng => "PNG",
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::TurntableGif | Self::MotionSweepGif | Self::SectionCutawayGif => "gif",
            Self::StudioRtStillPng => "png",
        }
    }

    pub fn default_config(self) -> ShareRenderConfig {
        match self {
            Self::TurntableGif => ShareRenderConfig {
                width: 800,
                height: 600,
                frames: 36,
                fps: 12,
                spp: 16,
            },
            Self::MotionSweepGif => ShareRenderConfig {
                width: 800,
                height: 600,
                frames: 24,
                fps: 12,
                spp: 16,
            },
            Self::SectionCutawayGif => ShareRenderConfig {
                width: 800,
                height: 600,
                frames: 24,
                fps: 12,
                spp: 16,
            },
            Self::StudioRtStillPng => ShareRenderConfig {
                width: 1280,
                height: 800,
                frames: 1,
                fps: 12,
                spp: 16,
            },
        }
    }
}

/// Resolution, frame count, framerate, and path-tracing samples for a showcase job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShareRenderConfig {
    pub width: u32,
    pub height: u32,
    pub frames: usize,
    pub fps: u16,
    pub spp: u32,
}

/// Per-preset availability and monospace spec readout derived from the live session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharePresetRow {
    pub preset: SharePreset,
    pub enabled: bool,
    pub spec: String,
}

/// Immutable shadow snapshot captured synchronously from `&Session` before
/// spawning a background render thread. Guarantees zero mutation to live state.
#[derive(Clone)]
pub struct ShareSnapshot {
    pub document_name: String,
    pub document: cadio_model::Document,
    pub location: ReplayLocation,
    pub scene: Vec<SceneEntity>,
    rt_scene: crate::session::CaptureInstances,
    pub bounds: Option<Bounds>,
    pub camera: CameraState,
    pub style: CaptureStyle,
    pub background: [u8; 3],
    pub section: SectionPlane,
    pub isolated: Option<String>,
    pub explode: f32,
    pub rollback: usize,
    pub(crate) motion_target: Option<MotionTarget>,
}

impl ShareSnapshot {
    /// Capture an immutable snapshot from `session` using only a shared `&Session` reference.
    pub fn capture_from(session: &Session, dark: bool) -> Self {
        let tokens = crate::theme::tokens(dark);
        let to_byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        let background = [
            to_byte(tokens.viewport.r),
            to_byte(tokens.viewport.g),
            to_byte(tokens.viewport.b),
        ];
        let view = session.view();
        let section = view.section();
        let style = CaptureStyle {
            display: view.display(),
            material: view.material(),
            material_override: view.material_override().map(str::to_owned),
            entity_materials: session.entity_materials().clone(),
            pbr_packs: view.pbr_packs().clone(),
            unit_scale_mm: session.unit().millimetres_per_unit() as f32,
            section_plane: section.clip_plane_equation(),
            ground_shadow: view.display().paints_faces()
                && !view.display().see_through()
                && !section.enabled,
            dark_theme: Some(dark),
            render_mode: RenderMode::Interactive,
            spp: 16,
        };
        let motion_target = collect_targets(session).into_iter().next();
        Self {
            document_name: sanitize_stem(session.name()),
            document: crate::session::program::save(session),
            location: ReplayLocation::of(session),
            scene: session.scene(),
            rt_scene: session.rt_scene_shared(),
            bounds: session.scene_bounds(),
            camera: *session.view().camera(),
            style,
            background,
            section,
            isolated: view.isolated().map(str::to_owned),
            explode: view.explode(),
            rollback: session.rollback(),
            motion_target,
        }
    }

    pub fn suggested_filename(&self, preset: SharePreset) -> String {
        let stem = if self.document_name.is_empty() {
            "cadio-showcase"
        } else {
            self.document_name.as_str()
        };
        format!("{stem}_{}.{}", preset.id(), preset.extension())
    }
}

/// Live progress reported by a background showcase render job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareProgress {
    pub preset: SharePreset,
    pub completed: usize,
    pub total: usize,
    pub stage: &'static str,
}

impl ShareProgress {
    pub fn percent(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            ((self.completed as f64 / self.total as f64) * 100.0).clamp(0.0, 100.0)
        }
    }

    pub fn label(&self) -> String {
        if self.total <= 1 {
            format!("{} · {}", self.stage, self.preset.title())
        } else {
            format!("{} {}/{}", self.stage, self.completed, self.total)
        }
    }
}

/// Completed visual showcase bytes produced on the background worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareArtifact {
    pub preset: SharePreset,
    pub bytes: Vec<u8>,
    pub suggested_filename: String,
    pub frame_count: usize,
}

/// Failure or cooperative cancellation of a background showcase render job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShareError {
    Cancelled,
    Failed(String),
}

impl std::fmt::Display for ShareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Cancelled · Document untouched"),
            Self::Failed(msg) => f.write_str(msg),
        }
    }
}

/// Events pushed from the background showcase worker to the UI thread.
#[derive(Clone, Debug)]
pub enum ShareWorkerEvent {
    Progress(ShareProgress),
    Finished(Result<ShareArtifact, ShareError>),
}

/// Handle to a running background showcase render job with cooperative cancellation.
pub struct ShareJobHandle {
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<ShareProgress>>,
    #[cfg(not(target_arch = "wasm32"))]
    join: Option<std::thread::JoinHandle<Result<ShareArtifact, ShareError>>>,
}

impl ShareJobHandle {
    /// Request cooperative cancellation of the background render thread.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Return whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Read the latest progress snapshot.
    pub fn progress(&self) -> ShareProgress {
        match self.progress.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// Block until the background worker finishes and return its outcome.
    pub fn join(
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))] mut self,
    ) -> Result<ShareArtifact, ShareError> {
        #[cfg(target_arch = "wasm32")]
        {
            Err(ShareError::Failed(
                "background showcase render worker is unavailable on wasm32".to_owned(),
            ))
        }
        #[cfg(not(target_arch = "wasm32"))]
        match self.join.take() {
            Some(handle) => match handle.join() {
                Ok(outcome) => outcome,
                Err(_) => Err(ShareError::Failed(
                    "background showcase render thread panicked".to_owned(),
                )),
            },
            None => Err(ShareError::Failed(
                "background showcase render handle already joined".to_owned(),
            )),
        }
    }
}

/// Inspect `session` (read-only) and return the 4 Share preset rows with live availability.
pub fn preset_rows(session: &Session) -> Vec<SharePresetRow> {
    let has_scene = !session.scene().is_empty();
    let motion_target = collect_targets(session).into_iter().next();
    SharePreset::ALL
        .into_iter()
        .map(|preset| match preset {
            SharePreset::TurntableGif => SharePresetRow {
                preset,
                enabled: has_scene,
                spec: if has_scene {
                    "36F · 12 FPS · 800×600".to_owned()
                } else {
                    "EMPTY SCENE".to_owned()
                },
            },
            SharePreset::MotionSweepGif => match &motion_target {
                Some(target) if has_scene => SharePresetRow {
                    preset,
                    enabled: true,
                    spec: format!("{} · 24F · 12 FPS", target.name),
                },
                _ => SharePresetRow {
                    preset,
                    enabled: false,
                    spec: "NO MOTION TARGET".to_owned(),
                },
            },
            SharePreset::SectionCutawayGif => SharePresetRow {
                preset,
                enabled: has_scene,
                spec: if has_scene {
                    "CLIP SWEEP · 24F · 12 FPS".to_owned()
                } else {
                    "EMPTY SCENE".to_owned()
                },
            },
            SharePreset::StudioRtStillPng => SharePresetRow {
                preset,
                enabled: has_scene,
                spec: if has_scene {
                    "PATH-TRACED · 16 SPP · 1280×800".to_owned()
                } else {
                    "EMPTY SCENE".to_owned()
                },
            },
        })
        .collect()
}

/// Spawn a background thread rendering `preset` against `snapshot` with cooperative cancellation.
pub fn spawn_share_job(
    snapshot: ShareSnapshot,
    preset: SharePreset,
    config: ShareRenderConfig,
    cancel: Arc<AtomicBool>,
    events: Option<async_channel::Sender<ShareWorkerEvent>>,
) -> Result<ShareJobHandle, ShareError> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (snapshot, preset, config, cancel, events);
        Err(ShareError::Failed(
            "background showcase thread rendering is only available on native desktop builds"
                .to_owned(),
        ))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let total = if preset == SharePreset::StudioRtStillPng {
            1
        } else {
            config.frames.max(2)
        };
        let progress = Arc::new(Mutex::new(ShareProgress {
            preset,
            completed: 0,
            total,
            stage: "PREPARING",
        }));
        let progress_thread = progress.clone();
        let cancel_thread = cancel.clone();
        let handle = std::thread::Builder::new()
            .name("cadio-share-render".to_owned())
            .spawn(move || {
                let outcome =
                    render_share_preset(&snapshot, preset, config, &cancel_thread, |update| {
                        if let Ok(mut guard) = progress_thread.lock() {
                            *guard = update.clone();
                        }
                        if let Some(tx) = &events {
                            let _ = tx.try_send(ShareWorkerEvent::Progress(update));
                        }
                    });
                if let Some(tx) = &events {
                    let _ = tx.send_blocking(ShareWorkerEvent::Finished(outcome.clone()));
                }
                outcome
            })
            .map_err(|err| ShareError::Failed(format!("failed to spawn showcase worker: {err}")))?;

        Ok(ShareJobHandle {
            cancel,
            progress,
            join: Some(handle),
        })
    }
}

fn encode_gif_frames(png_frames: &[Vec<u8>], fps: u16) -> Result<Vec<u8>, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::eval_cli::gif::encode_png_frames_to_gif(png_frames, fps)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (png_frames, fps);
        Err("GIF showcase encoding is only available on native desktop builds".to_owned())
    }
}

/// Execute `preset` offscreen against `snapshot` without touching any live session.
pub fn render_share_preset(
    snapshot: &ShareSnapshot,
    preset: SharePreset,
    config: ShareRenderConfig,
    cancel: &Arc<AtomicBool>,
    mut on_progress: impl FnMut(ShareProgress),
) -> Result<ShareArtifact, ShareError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(ShareError::Cancelled);
    }
    if snapshot.scene.is_empty() {
        return Err(ShareError::Failed(
            "cannot render showcase for an empty scene".to_owned(),
        ));
    }
    let width = config.width.max(16);
    let height = config.height.max(16);
    let frames = config.frames.max(2);
    let fps = config.fps.clamp(1, 60);

    match preset {
        SharePreset::TurntableGif => render_turntable_gif(
            snapshot,
            width,
            height,
            frames,
            fps,
            cancel,
            &mut on_progress,
        ),
        SharePreset::MotionSweepGif => render_motion_sweep_gif(
            snapshot,
            width,
            height,
            frames,
            fps,
            cancel,
            &mut on_progress,
        ),
        SharePreset::SectionCutawayGif => render_section_cutaway_gif(
            snapshot,
            width,
            height,
            frames,
            fps,
            cancel,
            &mut on_progress,
        ),
        SharePreset::StudioRtStillPng => render_studio_rt_still(
            snapshot,
            width,
            height,
            config.spp,
            cancel,
            &mut on_progress,
        ),
    }
}

fn fitted_camera(snapshot: &ShareSnapshot, width: u32, height: u32) -> CameraState {
    let mut cam = snapshot.camera;
    if let Some(bounds) = snapshot.bounds {
        cam.fit(bounds, Viewport::new(width as f32, height as f32));
    }
    cam
}

/// Expand `bounds` horizontally around its centre to enclose the full 360° yaw
/// sweep so elongated bodies viewed end-on are never clipped at broadside.
fn turntable_rotation_bounds(bounds: Bounds, z_up: bool) -> Bounds {
    let c = bounds.center();
    let max_r = bounds
        .corners()
        .into_iter()
        .map(|p| {
            let d = p - c;
            if z_up { d.x.hypot(d.y) } else { d.x.hypot(d.z) }
        })
        .fold(0.0_f32, f32::max);
    if z_up {
        Bounds::new(
            cadio_viewer::Vec3::new(c.x - max_r, c.y - max_r, bounds.min.z),
            cadio_viewer::Vec3::new(c.x + max_r, c.y + max_r, bounds.max.z),
        )
    } else {
        Bounds::new(
            cadio_viewer::Vec3::new(c.x - max_r, bounds.min.y, c.z - max_r),
            cadio_viewer::Vec3::new(c.x + max_r, bounds.max.y, c.z + max_r),
        )
    }
}

fn fitted_turntable_camera(snapshot: &ShareSnapshot, width: u32, height: u32) -> CameraState {
    let mut cam = snapshot.camera;
    if let Some(bounds) = snapshot.bounds {
        let swept = turntable_rotation_bounds(bounds, cam.z_up());
        cam.fit(swept, Viewport::new(width as f32, height as f32));
    }
    cam
}

fn render_turntable_gif(
    snapshot: &ShareSnapshot,
    width: u32,
    height: u32,
    frames: usize,
    fps: u16,
    cancel: &AtomicBool,
    on_progress: &mut impl FnMut(ShareProgress),
) -> Result<ShareArtifact, ShareError> {
    let base_cam = fitted_turntable_camera(snapshot, width, height);
    let mut png_frames = Vec::with_capacity(frames);
    for idx in 0..frames {
        if cancel.load(Ordering::Relaxed) {
            return Err(ShareError::Cancelled);
        }
        on_progress(ShareProgress {
            preset: SharePreset::TurntableGif,
            completed: idx,
            total: frames,
            stage: "RENDERING",
        });
        let yaw_delta = std::f32::consts::TAU * (idx as f32) / (frames as f32);
        let mut cam = base_cam;
        cam.orbit(yaw_delta, 0.0);
        let capture = crate::gpu::capture_styled(
            &snapshot.scene,
            &cam,
            width,
            height,
            snapshot.background,
            snapshot.style.clone(),
        )
        .ok_or_else(|| ShareError::Failed(format!("GPU capture failed on frame {idx}")))?;
        png_frames.push(capture.png);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(ShareError::Cancelled);
    }
    on_progress(ShareProgress {
        preset: SharePreset::TurntableGif,
        completed: frames,
        total: frames,
        stage: "ENCODING",
    });
    let bytes = encode_gif_frames(&png_frames, fps).map_err(ShareError::Failed)?;
    Ok(ShareArtifact {
        preset: SharePreset::TurntableGif,
        bytes,
        suggested_filename: snapshot.suggested_filename(SharePreset::TurntableGif),
        frame_count: frames,
    })
}

/// Compute a geometry-safe sweep range for `target`.
///
/// Positive non-angular dimensional parameters (e.g. `width`, `radius`, `height`)
/// cannot sweep through `0.0` without producing degenerate B-Rep geometry, so any
/// zero-anchored default range is narrowed to `[0.5 * value, 1.5 * value]`.
pub(crate) fn sweep_range_for_target(target: &MotionTarget) -> (f64, f64) {
    let (start, end) = target.default_range;
    if target.kind == MotionKind::Param
        && target.unit != "°"
        && target.value.is_finite()
        && target.value > 0.0
        && start <= 0.0
    {
        return (target.value * 0.5, target.value * 1.5);
    }
    (start, end)
}

fn render_motion_sweep_gif(
    snapshot: &ShareSnapshot,
    width: u32,
    height: u32,
    frames: usize,
    fps: u16,
    cancel: &Arc<AtomicBool>,
    on_progress: &mut impl FnMut(ShareProgress),
) -> Result<ShareArtifact, ShareError> {
    let target = snapshot.motion_target.as_ref().ok_or_else(|| {
        ShareError::Failed("no ranged parameter or driven mate available to sweep".to_owned())
    })?;
    if cancel.load(Ordering::Relaxed) {
        return Err(ShareError::Cancelled);
    }
    on_progress(ShareProgress {
        preset: SharePreset::MotionSweepGif,
        completed: 0,
        total: frames,
        stage: "REPLAYING",
    });
    let registry = Registry::new(crate::session::builtin::builtin());
    let sink = RebuildSink::new_for_test(0, cancel.clone());
    let mut shadow = replay_document_cancellable_with_prior_scope(
        &registry,
        &snapshot.document,
        &sink,
        0,
        None,
        snapshot.location.clone(),
    )
    .map_err(|err| match err {
        RebuildError::Cancelled { .. } => ShareError::Cancelled,
        other => ShareError::Failed(format!("shadow replay failed: {other}")),
    })?;
    shadow.view_mut().set_isolated(snapshot.isolated.clone());
    shadow.view_mut().set_explode(snapshot.explode);
    shadow.set_rollback(snapshot.rollback);

    let ui = UiSnapshot::default();
    let (start, end) = sweep_range_for_target(target);
    let denom = (frames.saturating_sub(1)).max(1) as f64;
    let mut frame_scenes = Vec::with_capacity(frames);
    let mut union_bounds = snapshot.bounds;

    for idx in 0..frames {
        if cancel.load(Ordering::Relaxed) {
            return Err(ShareError::Cancelled);
        }
        on_progress(ShareProgress {
            preset: SharePreset::MotionSweepGif,
            completed: idx,
            total: frames * 2,
            stage: "SOLVING",
        });
        let t = idx as f64 / denom;
        let value = start + (end - start) * t;
        match target.kind {
            MotionKind::Param => {
                registry
                    .call(
                        "doc.set_parameter",
                        json!({ "name": target.name, "expr": value.to_string() }),
                        &mut shadow,
                        &ui,
                    )
                    .map_err(|err| {
                        ShareError::Failed(format!("shadow parameter sweep failed: {err}"))
                    })?;
            }
            MotionKind::Mate => {
                registry
                    .call(
                        cadio_model::commands::SET_MATE_VALUE,
                        json!({ "id": target.name, "value": value }),
                        &mut shadow,
                        &ui,
                    )
                    .map_err(|err| {
                        ShareError::Failed(format!("shadow mate sweep failed: {err}"))
                    })?;
            }
        }
        shadow.set_rollback(snapshot.rollback);
        if let Some(frame_bounds) = shadow.scene_bounds() {
            union_bounds = Some(match union_bounds {
                Some(acc) => acc.union(frame_bounds),
                None => frame_bounds,
            });
        }
        frame_scenes.push(shadow.scene());
    }

    let mut base_cam = snapshot.camera;
    if let Some(bounds) = union_bounds {
        base_cam.fit(bounds, Viewport::new(width as f32, height as f32));
    }

    let mut png_frames = Vec::with_capacity(frames);
    for (idx, scene) in frame_scenes.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(ShareError::Cancelled);
        }
        on_progress(ShareProgress {
            preset: SharePreset::MotionSweepGif,
            completed: frames + idx,
            total: frames * 2,
            stage: "RENDERING",
        });
        let capture = crate::gpu::capture_styled(
            scene,
            &base_cam,
            width,
            height,
            snapshot.background,
            snapshot.style.clone(),
        )
        .ok_or_else(|| ShareError::Failed(format!("GPU capture failed on motion frame {idx}")))?;
        png_frames.push(capture.png);
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(ShareError::Cancelled);
    }
    on_progress(ShareProgress {
        preset: SharePreset::MotionSweepGif,
        completed: frames * 2,
        total: frames * 2,
        stage: "ENCODING",
    });
    let bytes = encode_gif_frames(&png_frames, fps).map_err(ShareError::Failed)?;
    Ok(ShareArtifact {
        preset: SharePreset::MotionSweepGif,
        bytes,
        suggested_filename: snapshot.suggested_filename(SharePreset::MotionSweepGif),
        frame_count: frames,
    })
}

fn render_section_cutaway_gif(
    snapshot: &ShareSnapshot,
    width: u32,
    height: u32,
    frames: usize,
    fps: u16,
    cancel: &AtomicBool,
    on_progress: &mut impl FnMut(ShareProgress),
) -> Result<ShareArtifact, ShareError> {
    let base_cam = fitted_camera(snapshot, width, height);
    let axis = if snapshot.section.enabled {
        snapshot.section.axis
    } else {
        SectionAxis::Y
    };
    let (min_coord, max_coord) = snapshot
        .bounds
        .map(|b| match axis {
            SectionAxis::X => (b.min.x, b.max.x),
            SectionAxis::Y => (b.min.y, b.max.y),
            SectionAxis::Z => (b.min.z, b.max.z),
        })
        .unwrap_or((-50.0, 50.0));
    let span = (max_coord - min_coord).max(1.0);
    let start = max_coord + span * 0.05;
    let end = min_coord + span * 0.15;
    let denom = (frames.saturating_sub(1)).max(1) as f32;
    let mut png_frames = Vec::with_capacity(frames);

    for idx in 0..frames {
        if cancel.load(Ordering::Relaxed) {
            return Err(ShareError::Cancelled);
        }
        on_progress(ShareProgress {
            preset: SharePreset::SectionCutawayGif,
            completed: idx,
            total: frames,
            stage: "RENDERING",
        });
        let phase = idx as f32 / denom;
        let offset = start + (end - start) * phase;
        let plane = SectionPlane {
            enabled: true,
            axis,
            offset,
            flip: false,
        };
        let mut style = snapshot.style.clone();
        style.section_plane = plane.clip_plane_equation();
        style.ground_shadow = false;
        let capture = crate::gpu::capture_styled(
            &snapshot.scene,
            &base_cam,
            width,
            height,
            snapshot.background,
            style,
        )
        .ok_or_else(|| ShareError::Failed(format!("GPU capture failed on section frame {idx}")))?;
        png_frames.push(capture.png);
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(ShareError::Cancelled);
    }
    on_progress(ShareProgress {
        preset: SharePreset::SectionCutawayGif,
        completed: frames,
        total: frames,
        stage: "ENCODING",
    });
    let bytes = encode_gif_frames(&png_frames, fps).map_err(ShareError::Failed)?;
    Ok(ShareArtifact {
        preset: SharePreset::SectionCutawayGif,
        bytes,
        suggested_filename: snapshot.suggested_filename(SharePreset::SectionCutawayGif),
        frame_count: frames,
    })
}

fn render_studio_rt_still(
    snapshot: &ShareSnapshot,
    width: u32,
    height: u32,
    spp: u32,
    cancel: &AtomicBool,
    on_progress: &mut impl FnMut(ShareProgress),
) -> Result<ShareArtifact, ShareError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(ShareError::Cancelled);
    }
    on_progress(ShareProgress {
        preset: SharePreset::StudioRtStillPng,
        completed: 0,
        total: 1,
        stage: "RAYTRACING",
    });
    let cam = fitted_camera(snapshot, width, height);
    let mut style = snapshot.style.clone();
    style.render_mode = RenderMode::StudioRt;
    style.spp = spp.clamp(1, 512);
    let capture = crate::gpu::pathtrace::render_instanced_still(
        snapshot.rt_scene.clone(),
        &cam,
        width,
        height,
        snapshot.background,
        &style,
        style.spp,
    )
    .ok_or_else(|| ShareError::Failed("Studio RT still capture failed".to_owned()))?;
    if cancel.load(Ordering::Relaxed) {
        return Err(ShareError::Cancelled);
    }
    on_progress(ShareProgress {
        preset: SharePreset::StudioRtStillPng,
        completed: 1,
        total: 1,
        stage: "READY",
    });
    Ok(ShareArtifact {
        preset: SharePreset::StudioRtStillPng,
        bytes: capture.png,
        suggested_filename: snapshot.suggested_filename(SharePreset::StudioRtStillPng),
        frame_count: 1,
    })
}

fn sanitize_stem(raw: &str) -> String {
    raw.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_session_with_param() -> Session {
        let mut session = Session::new();
        let registry = Registry::new(crate::session::builtin::builtin());
        let ui = UiSnapshot::default();
        registry
            .call(
                "doc.set_parameter",
                json!({ "name": "width", "expr": "40" }),
                &mut session,
                &ui,
            )
            .expect("set parameter");
        let created = registry
            .call(
                "doc.create_body",
                json!({ "width": 40.0, "height": 28.0, "above": 18.0 }),
                &mut session,
                &ui,
            )
            .expect("create body");
        let record_id = created.result["id"]
            .as_str()
            .expect("created body id")
            .to_owned();
        registry
            .call(
                "doc.bind_parameter",
                json!({ "record_id": record_id, "field": "width", "expr": "width" }),
                &mut session,
                &ui,
            )
            .expect("bind width parameter to body");
        session
    }

    fn fast_gif_config() -> ShareRenderConfig {
        ShareRenderConfig {
            width: 64,
            height: 48,
            frames: 3,
            fps: 12,
            spp: 1,
        }
    }

    #[test]
    fn turntable_gif_renders_valid_gif89a_and_leaves_live_session_untouched() {
        let session = sample_session_with_param();
        let rev_before = session.revision();
        let params_before = session.parameters().clone();
        let undo_before = session.undo_depth();
        let camera_before = *session.view().camera();

        let snapshot = ShareSnapshot::capture_from(&session, false);
        let cancel = Arc::new(AtomicBool::new(false));
        let job = spawn_share_job(
            snapshot,
            SharePreset::TurntableGif,
            fast_gif_config(),
            cancel,
            None,
        )
        .expect("spawn turntable job");
        let artifact = job.join().expect("turntable GIF renders cleanly");

        assert!(
            artifact.bytes.starts_with(b"GIF89a"),
            "expected valid GIF89a header"
        );
        assert_eq!(artifact.bytes.last(), Some(&0x3B), "expected GIF trailer");
        assert!(artifact.bytes.len() > 800, "GIF payload must be non-empty");
        assert_eq!(artifact.frame_count, 3);
        assert_eq!(session.revision(), rev_before);
        assert_eq!(session.parameters(), &params_before);
        assert_eq!(session.undo_depth(), undo_before);
        assert_eq!(session.view().camera().yaw(), camera_before.yaw());
        assert_eq!(session.view().camera().pitch(), camera_before.pitch());
    }

    #[test]
    fn motion_sweep_gif_detects_parameter_and_preserves_live_session() {
        let session = sample_session_with_param();
        let rows = preset_rows(&session);
        let motion_row = rows
            .iter()
            .find(|r| r.preset == SharePreset::MotionSweepGif)
            .expect("motion sweep preset row");
        assert!(
            motion_row.enabled,
            "motion sweep should be enabled when a numeric parameter exists"
        );
        assert!(motion_row.spec.contains("width"), "{}", motion_row.spec);

        let rev_before = session.revision();
        let params_before = session.parameters().clone();
        let undo_before = session.undo_depth();

        let snapshot = ShareSnapshot::capture_from(&session, true);
        let cancel = Arc::new(AtomicBool::new(false));
        let job = spawn_share_job(
            snapshot,
            SharePreset::MotionSweepGif,
            fast_gif_config(),
            cancel,
            None,
        )
        .expect("spawn motion sweep job");
        let artifact = job.join().expect("motion sweep GIF renders cleanly");

        assert!(artifact.bytes.starts_with(b"GIF89a"));
        assert_eq!(artifact.bytes.last(), Some(&0x3B));
        assert_eq!(session.revision(), rev_before);
        assert_eq!(session.parameters(), &params_before);
        assert_eq!(
            session.parameters().get("width").map(String::as_str),
            Some("40")
        );
        assert_eq!(session.undo_depth(), undo_before);
    }

    #[test]
    fn section_cutaway_gif_renders_valid_gif89a_and_preserves_live_section() {
        let session = sample_session_with_param();
        let section_before = session.view().section();
        let rev_before = session.revision();
        let undo_before = session.undo_depth();

        let snapshot = ShareSnapshot::capture_from(&session, false);
        let cancel = Arc::new(AtomicBool::new(false));
        let job = spawn_share_job(
            snapshot,
            SharePreset::SectionCutawayGif,
            fast_gif_config(),
            cancel,
            None,
        )
        .expect("spawn section cutaway job");
        let artifact = job.join().expect("section cutaway GIF renders cleanly");

        assert!(artifact.bytes.starts_with(b"GIF89a"));
        assert_eq!(artifact.bytes.last(), Some(&0x3B));
        assert_eq!(session.view().section(), section_before);
        assert_eq!(session.revision(), rev_before);
        assert_eq!(session.undo_depth(), undo_before);
    }

    #[test]
    fn share_job_cancellation_stops_background_render_cleanly() {
        let session = sample_session_with_param();
        let rev_before = session.revision();
        let params_before = session.parameters().clone();
        let undo_before = session.undo_depth();

        let snapshot = ShareSnapshot::capture_from(&session, false);
        let cancel = Arc::new(AtomicBool::new(false));
        let mut rendered_frames = 0usize;
        let outcome = render_share_preset(
            &snapshot,
            SharePreset::TurntableGif,
            ShareRenderConfig {
                width: 64,
                height: 48,
                frames: 8,
                fps: 12,
                spp: 1,
            },
            &cancel,
            |progress| {
                rendered_frames += 1;
                if progress.completed >= 1 {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        );

        assert_eq!(outcome, Err(ShareError::Cancelled));
        assert!(
            rendered_frames < 8,
            "cancellation must stop before rendering all frames (saw {rendered_frames})"
        );
        assert_eq!(session.revision(), rev_before);
        assert_eq!(session.parameters(), &params_before);
        assert_eq!(session.undo_depth(), undo_before);
    }

    #[test]
    fn studio_rt_still_png_renders_valid_png_and_preserves_live_session() {
        let session = sample_session_with_param();
        let rev_before = session.revision();
        let undo_before = session.undo_depth();

        let snapshot = ShareSnapshot::capture_from(&session, true);
        let cancel = Arc::new(AtomicBool::new(false));
        let job = spawn_share_job(
            snapshot,
            SharePreset::StudioRtStillPng,
            ShareRenderConfig {
                width: 48,
                height: 36,
                frames: 1,
                fps: 12,
                spp: 1,
            },
            cancel,
            None,
        )
        .expect("spawn studio rt still job");
        let artifact = job.join().expect("studio RT PNG renders cleanly");

        assert!(
            artifact.bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "expected valid PNG signature"
        );
        assert_eq!(session.revision(), rev_before);
        assert_eq!(session.undo_depth(), undo_before);
    }

    #[test]
    fn turntable_camera_fits_elongated_body_across_full_rotation() {
        let mut session = sample_session_with_param();
        let registry = Registry::new(crate::session::builtin::builtin());
        let ui = UiSnapshot::default();
        registry
            .call(
                "doc.set_parameter",
                json!({ "name": "width", "expr": "200" }),
                &mut session,
                &ui,
            )
            .expect("elongate body");
        session
            .view_mut()
            .camera_mut()
            .set_projection(cadio_viewer::Projection::Orthographic);
        session
            .view_mut()
            .camera_mut()
            .set_named_view(cadio_viewer::NamedView::Right);
        let snapshot = ShareSnapshot::capture_from(&session, false);
        let end_on = fitted_camera(&snapshot, 800, 600);
        let full_rot = fitted_turntable_camera(&snapshot, 800, 600);
        assert!(
            full_rot.distance() > end_on.distance() * 1.5,
            "turntable distance {} must exceed end-on distance {} for elongated body",
            full_rot.distance(),
            end_on.distance()
        );
    }

    #[test]
    fn snapshot_preserves_isolated_and_explode_display_state() {
        let mut session = sample_session_with_param();
        let body_id = session.features()[0].id.clone();
        session.view_mut().set_isolated(Some(body_id.clone()));
        session.view_mut().set_explode(35.0);
        let snapshot = ShareSnapshot::capture_from(&session, false);
        assert_eq!(snapshot.isolated.as_deref(), Some(body_id.as_str()));
        assert!((snapshot.explode - 35.0).abs() < f32::EPSILON);
    }
}
