//! Map a model check's result to the bodies shown by both native presenters,
//! and record structured 120 FPS viewport frame-budget telemetry.
use super::*;
use crate::time::{Duration, Instant};
use std::collections::{BTreeMap, BTreeSet};

/// Target frame budget for 120 FPS rendering (8.333... ms).
pub(super) const FRAME_BUDGET_120FPS_MS: f64 = 1_000.0 / 120.0;
const FRAME_BUDGET_120FPS_US: u64 = 8_333;
const FRAME_WINDOW_CAPACITY: usize = 120;

/// Summary of a fixed-size CPU viewport-encoding timing window against the 120 FPS (8.33 ms) budget.
///
/// Measures CPU-side viewport command encoding latency (`ModelRenderer::render_inner`); asynchronous
/// GPU execution and compositor presentation are outside this measurement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FrameBudgetSummary {
    pub(super) count: usize,
    pub(super) cpu_encode_p50_ms: f64,
    pub(super) cpu_encode_p95_ms: f64,
    pub(super) cpu_encode_p99_ms: f64,
    pub(super) cpu_encode_max_ms: f64,
    pub(super) cpu_encode_over_budget_count: usize,
    pub(super) budget_ms: f64,
}

/// Zero-overhead-when-disabled ring buffer tracking CPU-side viewport-encoding durations
/// against the 120 FPS (8.33 ms) frame budget.
///
/// When `RUST_LOG` is unset, no `tracing` subscriber is installed, so `tracing::enabled!`
/// short-circuits before `Instant::now()` is even called. Because `wgpu` command buffers
/// execute asynchronously on the GPU, these percentiles track CPU encoding latency only.
pub(super) struct FrameBudgetRecorder {
    samples_us: [u64; FRAME_WINDOW_CAPACITY],
    len: usize,
    cursor: usize,
    since_emit: usize,
}

impl Default for FrameBudgetRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameBudgetRecorder {
    pub(super) const fn new() -> Self {
        Self {
            samples_us: [0; FRAME_WINDOW_CAPACITY],
            len: 0,
            cursor: 0,
            since_emit: 0,
        }
    }

    /// Returns `Some(Instant::now())` only when the `cadio::perf::frame_budget` tracing
    /// target is enabled at `DEBUG` or higher (i.e. `RUST_LOG` activates it).
    #[inline]
    pub(super) fn begin_frame(&self) -> Option<Instant> {
        tracing::enabled!(target: "cadio::perf::frame_budget", tracing::Level::DEBUG)
            .then(Instant::now)
    }

    /// Completes a frame started by [`Self::begin_frame`], emitting structured `tracing`
    /// metrics every [`FRAME_WINDOW_CAPACITY`] frames.
    #[inline]
    pub(super) fn finish_frame(&mut self, started: Option<Instant>) {
        let Some(start) = started else {
            return;
        };
        if let Some(summary) = self.record_sample(start.elapsed()) {
            Self::emit_summary(&summary);
        }
    }

    /// Record one frame duration into the fixed ring buffer.
    ///
    /// Returns `Some(FrameBudgetSummary)` once every [`FRAME_WINDOW_CAPACITY`] frames.
    pub(super) fn record_sample(&mut self, duration: Duration) -> Option<FrameBudgetSummary> {
        let us = u64::try_from(duration.as_micros()).unwrap_or(u64::MAX);
        self.samples_us[self.cursor] = us;
        self.cursor = (self.cursor + 1) % FRAME_WINDOW_CAPACITY;
        if self.len < FRAME_WINDOW_CAPACITY {
            self.len += 1;
        }
        self.since_emit += 1;
        if self.since_emit >= FRAME_WINDOW_CAPACITY {
            self.since_emit = 0;
            return self.summary();
        }
        None
    }

    /// Compute nearest-rank P50/P95/P99 and budget-overrun counts over the active window.
    pub(super) fn summary(&self) -> Option<FrameBudgetSummary> {
        if self.len == 0 {
            return None;
        }
        let mut sorted = [0u64; FRAME_WINDOW_CAPACITY];
        sorted[..self.len].copy_from_slice(&self.samples_us[..self.len]);
        let window = &mut sorted[..self.len];
        window.sort_unstable();

        let over_budget_count = window
            .iter()
            .filter(|&&us| us > FRAME_BUDGET_120FPS_US)
            .count();
        let max_us = window[self.len - 1];

        Some(FrameBudgetSummary {
            count: self.len,
            cpu_encode_p50_ms: percentile_us(window, 50) as f64 / 1_000.0,
            cpu_encode_p95_ms: percentile_us(window, 95) as f64 / 1_000.0,
            cpu_encode_p99_ms: percentile_us(window, 99) as f64 / 1_000.0,
            cpu_encode_max_ms: max_us as f64 / 1_000.0,
            cpu_encode_over_budget_count: over_budget_count,
            budget_ms: FRAME_BUDGET_120FPS_MS,
        })
    }

    fn emit_summary(summary: &FrameBudgetSummary) {
        if summary.cpu_encode_p99_ms > summary.budget_ms {
            tracing::warn!(
                target: "cadio::perf::frame_budget",
                count = summary.count,
                cpu_encode_p50_ms = summary.cpu_encode_p50_ms,
                cpu_encode_p95_ms = summary.cpu_encode_p95_ms,
                cpu_encode_p99_ms = summary.cpu_encode_p99_ms,
                cpu_encode_max_ms = summary.cpu_encode_max_ms,
                cpu_encode_over_budget_count = summary.cpu_encode_over_budget_count,
                budget_ms = summary.budget_ms,
                cpu_encode_within_budget = false,
                "viewport 120fps cpu-encode budget exceeded"
            );
        } else {
            tracing::debug!(
                target: "cadio::perf::frame_budget",
                count = summary.count,
                cpu_encode_p50_ms = summary.cpu_encode_p50_ms,
                cpu_encode_p95_ms = summary.cpu_encode_p95_ms,
                cpu_encode_p99_ms = summary.cpu_encode_p99_ms,
                cpu_encode_max_ms = summary.cpu_encode_max_ms,
                cpu_encode_over_budget_count = summary.cpu_encode_over_budget_count,
                budget_ms = summary.budget_ms,
                cpu_encode_within_budget = true,
                "viewport 120fps cpu-encode budget summary"
            );
        }
    }
}

fn percentile_us(sorted: &[u64], pct: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (sorted.len() * pct).div_ceil(100);
    let idx = rank.saturating_sub(1).min(sorted.len() - 1);
    sorted[idx]
}

pub(super) struct Diagnostics {
    clashes: BTreeSet<String>,
    warnings: BTreeSet<String>,
}

impl Diagnostics {
    pub(super) fn read<'a>(w: &Workbench, ids: impl Iterator<Item = Cow<'a, str>>) -> Self {
        let mut clashes: BTreeSet<_> = w.session().interfering_entities().into_iter().collect();
        clashes.extend(w.sweep_clashes().iter().cloned());
        let mut warnings = BTreeSet::new();
        if let Some(card) = w.refusal_card() {
            warnings.extend(card.targets.iter().cloned());
        }
        if !w.findings_dismissed()
            && let Some(project) = w.session().design()
        {
            let drawn: Vec<_> = ids.collect();
            for finding in project.findings.iter().filter(|f| f.outcome != "ok") {
                let set = if finding.subject == "interference" {
                    &mut clashes
                } else {
                    &mut warnings
                };
                for id in &drawn {
                    if check_names_entity(&finding.entity, id) {
                        set.insert(id.as_ref().to_owned());
                    }
                }
            }
        }
        Self { clashes, warnings }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.clashes.is_empty() && self.warnings.is_empty()
    }

    pub(super) fn tint(&self, id: &str, t: &crate::theme::Tokens) -> Option<(nsh_core::Rgba, f32)> {
        if self.clashes.contains(id) {
            Some((color!(t, axis_x), 0.45))
        } else if self.warnings.contains(id) {
            Some((color!(t, warning), 0.42))
        } else {
            None
        }
    }
}

fn check_names_entity(query: &str, id: &str) -> bool {
    let pair = query.contains(" ↔ ");
    query.split(" ↔ ").any(|part| {
        let part = part.split('#').next().unwrap_or("").trim();
        if part.is_empty() {
            return false;
        }
        let prefix =
            |key: &str| id == key || id.strip_prefix(key).is_some_and(|s| s.starts_with('/'));
        let leaf = part.rsplit('/').next().unwrap_or(part);
        prefix(part) || (pair && (prefix(leaf) || id.rsplit('/').next() == Some(leaf)))
    })
}

/// Maximum internal raster pixel count for interactive software fallback (~1.6 MP),
/// keeping standard desktop viewports (`<= 1600x1000`) at 1:1 CSS resolution while scaling
/// ultra-wide / 4K windows smoothly with exact aspect ratio so WASM orbit stays responsive.
const MAX_SOFTWARE_PIXELS: f32 = 1_600_000.0;

pub(super) fn software_raster_size(bounds: [f32; 2]) -> Option<(u32, u32)> {
    let [w, h] = bounds;
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let pixels = w * h;
    let scale = if pixels > MAX_SOFTWARE_PIXELS {
        (MAX_SOFTWARE_PIXELS / pixels).sqrt()
    } else {
        1.0
    };
    let rw = (w * scale).round().max(1.0) as u32;
    let rh = (h * scale).round().max(1.0) as u32;
    Some((rw, rh))
}

#[inline]
fn rgba_to_rgb_bytes(c: nsh_core::Rgba) -> [u8; 3] {
    [
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

/// Render the live software-fallback 3D viewport into a Z-buffered RGBA8 image with a
/// transparent background so the Focus dot-grid canvas shines through untouched pixels.
pub(super) fn software_viewport_image(
    wb: &Workbench,
    bounds: [f32; 2],
    dark: bool,
) -> Option<cadio_viewer::SoftwareImage> {
    let (width, height) = software_raster_size(bounds)?;
    let scene = displayed_scene(wb);
    let visible_entities: Vec<&SceneEntity> = scene.iter().filter(|e| gpu::drawn(e)).collect();
    if visible_entities.is_empty() {
        return None;
    }

    let v = wb.session().view();
    let style = v.display();
    let review = wb.review();
    let patch = review.pending.as_ref();
    let t = crate::theme::tokens(dark);
    let id_strings: Vec<String> = visible_entities.iter().map(|e| e.id.to_string()).collect();
    let diagnostics = Diagnostics::read(wb, id_strings.iter().map(|s| Cow::Borrowed(s.as_str())));

    let mut styles = cadio_viewer::software_render::SoftwareStyleOverrides {
        transparent_background: true,
        entity_colors: BTreeMap::new(),
        face_colors: BTreeMap::new(),
        edge_colors: BTreeMap::new(),
        entity_edge_colors: BTreeMap::new(),
    };

    let wireframe = !style.paints_faces();
    let mut diagnostic_entities = BTreeSet::new();
    for (entity, id_str) in visible_entities.iter().zip(&id_strings) {
        if let Some((c, _)) = diagnostics.tint(id_str, &t) {
            let rgb = rgba_to_rgb_bytes(c);
            styles.entity_colors.insert(entity.id.clone(), rgb);
            if wireframe {
                styles.entity_edge_colors.insert(entity.id.clone(), rgb);
            }
            diagnostic_entities.insert(entity.id.clone());
        } else if let Some((c, _)) =
            source_tint(wb, id_str, &t).or_else(|| patch.and_then(|p| patch_tint(p, id_str, &t)))
        {
            let rgb = rgba_to_rgb_bytes(c);
            styles.entity_colors.insert(entity.id.clone(), rgb);
            if wireframe {
                styles.entity_edge_colors.insert(entity.id.clone(), rgb);
            }
        }
    }

    let mut pp_highlights = Vec::new();
    super::super::print_preview::append_highlights(wb, &id_strings, &t, &mut pp_highlights);
    if !pp_highlights.is_empty() {
        let warning_rgb = rgba_to_rgb_bytes(color!(t, warning));
        for h in pp_highlights {
            if h.kind == gpu::HighlightKind::Face
                && let Some(entity) = visible_entities.get(h.entity as usize)
                && !diagnostic_entities.contains(&entity.id)
            {
                styles
                    .face_colors
                    .insert((entity.id.clone(), h.index as usize), warning_rgb);
            }
        }
    }

    let accent_rgb = rgba_to_rgb_bytes(color!(t, accent));
    let accent_ink_rgb = rgba_to_rgb_bytes(color!(t, accent_ink));

    if let Some(bore) = review.rollback_preview.as_ref().and_then(|p| p.bore) {
        for entity in &visible_entities {
            if !diagnostic_entities.contains(&entity.id) {
                styles
                    .face_colors
                    .insert((entity.id.clone(), bore.face), accent_rgb);
            }
        }
    } else if wb.previewed_task().is_none() {
        let selection = v.selection();
        let mut selected_entities = BTreeSet::new();
        for pick in selection.picks() {
            if diagnostic_entities.contains(&pick.entity) {
                continue;
            }
            match pick.kind {
                PickKind::Entity => {
                    selected_entities.insert(pick.entity.clone());
                    styles.entity_colors.insert(pick.entity.clone(), accent_rgb);
                    if wireframe {
                        styles
                            .entity_edge_colors
                            .insert(pick.entity.clone(), accent_rgb);
                    }
                }
                PickKind::Face => {
                    styles
                        .face_colors
                        .insert((pick.entity.clone(), pick.index), accent_rgb);
                }
                PickKind::Edge => {
                    styles
                        .edge_colors
                        .insert((pick.entity.clone(), pick.index), accent_rgb);
                }
            }
        }
        if let Some(pre) = selection.preselect()
            && !diagnostic_entities.contains(&pre.entity)
            && !selected_entities.contains(&pre.entity)
        {
            match pre.kind {
                PickKind::Entity => {
                    styles
                        .entity_colors
                        .insert(pre.entity.clone(), accent_ink_rgb);
                    if wireframe {
                        styles
                            .entity_edge_colors
                            .insert(pre.entity.clone(), accent_ink_rgb);
                    }
                }
                PickKind::Face => {
                    styles
                        .face_colors
                        .entry((pre.entity.clone(), pre.index))
                        .or_insert(accent_ink_rgb);
                }
                PickKind::Edge => {
                    styles
                        .edge_colors
                        .entry((pre.entity.clone(), pre.index))
                        .or_insert(accent_ink_rgb);
                }
            }
        }
    }

    let options = cadio_viewer::SoftwareRenderOptions {
        width,
        height,
        background: rgba_to_rgb_bytes(color!(t, viewport)),
        view: cadio_viewer::SoftwareView::Current,
        draw_faces: style.paints_faces(),
        draw_edges: style.paints_edges(),
        surface_color: rgba_to_rgb_bytes(color!(t, body_face)),
        edge_color: rgba_to_rgb_bytes(if style.paints_faces() {
            color!(t, body_edge)
        } else {
            color!(t, ink)
        }),
        section_plane: v.section().clip_plane_equation(),
        see_through: style.see_through(),
    };
    cadio_viewer::software_render::render_scene_styled(&scene, v.camera(), options, Some(&styles))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct MeshLodKey {
    distance_bucket: i32,
    viewport_width_bucket: u32,
    viewport_height_bucket: u32,
    ortho: bool,
}

impl MeshLodKey {
    pub(super) fn from(camera: &CameraState, vp: Viewport) -> Self {
        let dist = camera.distance().max(1.0e-4);
        Self {
            distance_bucket: (dist.log2() * 2.0).round() as i32,
            viewport_width_bucket: vp.width.round() as u32 / 64,
            viewport_height_bucket: vp.height.round() as u32 / 64,
            ortho: camera.projection() == cadio_viewer::Projection::Orthographic,
        }
    }
}

/// Fast fallback window when `nsh-engine` never opens a GPU adapter/device (`prepare` not called).
pub(super) const GPU_DEVICE_OPEN_TIMEOUT: Duration = Duration::from_secs(3);

/// Generous safety net if a host opens a GPU device (`prepare` called) yet never delivers frame 1.
pub(super) const GPU_READY_SAFETY_TIMEOUT: Duration = Duration::from_secs(15);

/// Decide whether the 2D software canvas presenter should activate at `elapsed` since viewport mount.
///
/// Hosts with no GPU adapter never call `GpuRenderer::prepare()`, so `!device_opened` falls back
/// quickly at [`GPU_DEVICE_OPEN_TIMEOUT`]. Hosts that opened a GPU device wait up to
/// [`GPU_READY_SAFETY_TIMEOUT`] instead of racing shader compilation.
pub(super) fn should_activate_software_fallback(
    ready: bool,
    device_opened: bool,
    elapsed: Duration,
) -> bool {
    if ready {
        return false;
    }
    if device_opened {
        elapsed >= GPU_READY_SAFETY_TIMEOUT
    } else {
        elapsed >= GPU_DEVICE_OPEN_TIMEOUT
    }
}

pub(super) fn viewport_status_caption(
    ready: bool,
    fallback: bool,
    base: String,
    rt_on: bool,
    rt_spp: Option<(u32, u32)>,
) -> String {
    if ready {
        if rt_on {
            let rt_label = match rt_spp {
                Some((0, _)) => "Studio RT · Live SVGF".into(),
                Some((spp, target)) if spp >= target => format!("Studio RT · {spp} spp"),
                Some((spp, target)) => format!("Studio RT · {spp}/{target} spp"),
                None => "Studio RT".into(),
            };
            if base.is_empty() {
                rt_label
            } else {
                format!("{base} · {rt_label}")
            }
        } else {
            base
        }
    } else if fallback {
        if base.is_empty() {
            "Software".into()
        } else {
            format!("{base} · Software")
        }
    } else {
        "Starting graphics…".into()
    }
}

pub(super) fn geometry_caption(session: &crate::session::Session) -> String {
    if let Some(pending) = session.pending() {
        return match pending.error.as_deref() {
            Some(error) => format!("cannot build: {error}"),
            None => {
                let size = pending.size();
                format!("preview · {size:.2} · not in the document yet")
            }
        };
    }
    let count = session.features().len();
    if count == 0 {
        return "empty document · nothing built yet".into();
    }
    let bodies = if count == 1 { "body" } else { "bodies" };
    match session.source() {
        Source::Empty => format!("no geometry yet · {count} {bodies}"),
        Source::Kernel => String::new(),
        Source::Fixture => format!("fixture geometry · {count} {bodies} · not a modelled solid"),
        Source::Mixed => format!("kernel + fixture · {count} {bodies}"),
    }
}

pub(super) fn source_tint(
    wb: &Workbench,
    id: &str,
    t: &crate::theme::Tokens,
) -> Option<(nsh_core::Rgba, f32)> {
    let (affected, refused) = wb.source_tints();
    if affected.iter().any(|entity| entity == id) {
        Some((
            if refused {
                color!(t, axis_x)
            } else {
                color!(t, ok)
            },
            0.38,
        ))
    } else if wb.source_hover_ids().iter().any(|entity| entity == id) {
        Some((color!(t, accent), 0.32))
    } else {
        None
    }
}

pub(super) fn patch_tint(
    patch: &crate::review::PendingPatchReview,
    id: &str,
    t: &crate::theme::Tokens,
) -> Option<(nsh_core::Rgba, f32)> {
    if id.starts_with(crate::review::PATCH_ADDED_PREFIX) {
        Some((color!(t, ok), 0.34))
    } else if id.starts_with(crate::review::PATCH_MODIFIED_PREFIX) {
        Some((color!(t, warning), 0.34))
    } else if patch.removed_ids.iter().any(|removed| removed == id) {
        Some((color!(t, axis_x), 0.28))
    } else {
        None
    }
}

pub(in crate::shell_nsh) fn displayed_scene_shared(wb: &Workbench) -> Arc<Vec<Arc<SceneEntity>>> {
    if wb.review().rollback_preview.is_none()
        && wb.review().pending.is_none()
        && wb.source_preview_scene().is_none()
        && wb.gizmo_preview_scene().is_none()
        && wb.task_preview_scene().is_none()
        && wb.sweep_scene().is_none()
    {
        return wb.session().scene_shared();
    }
    let mut scene = displayed_scene_base(wb).into_owned();
    if let Some(patch) = &wb.review().pending {
        patch.project_opaque(&mut scene);
    }
    Arc::new(scene.into_iter().map(Arc::new).collect())
}

pub(super) fn displayed_scene_with_rt(
    wb: &Workbench,
) -> (
    Arc<Vec<Arc<SceneEntity>>>,
    Arc<crate::gpu::pathtrace_instancing::RtScene>,
) {
    if wb.review().rollback_preview.is_none()
        && wb.review().pending.is_none()
        && wb.source_preview_scene().is_none()
        && wb.gizmo_preview_scene().is_none()
        && wb.task_preview_scene().is_none()
        && wb.sweep_scene().is_none()
    {
        return (wb.session().scene_shared(), wb.session().rt_scene_shared());
    }
    let shared = displayed_scene_shared(wb);
    let rt_scene = Arc::new(crate::gpu::pathtrace_instancing::RtScene::from_flat_shared(
        &shared,
    ));
    (shared, rt_scene)
}

fn displayed_scene_base(wb: &Workbench) -> Cow<'_, [SceneEntity]> {
    if let Some(p) = &wb.review().rollback_preview {
        return Cow::Borrowed(&p.scene);
    }
    wb.source_preview_scene()
        .or_else(|| wb.gizmo_preview_scene())
        .or_else(|| wb.task_preview_scene())
        .or_else(|| wb.sweep_scene())
        .map(Cow::Borrowed)
        .unwrap_or_else(|| Cow::Owned(wb.session().scene()))
}

/// Both presenters must display the same non-mutating preview.
pub(in crate::shell_nsh) fn displayed_scene(wb: &Workbench) -> Cow<'_, [SceneEntity]> {
    let mut scene = displayed_scene_base(wb);
    if let Some(patch) = &wb.review().pending {
        patch.project(scene.to_mut());
    }
    scene
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clashes_colour_both_bodies_in_both_presenters_until_separated_or_dismissed() {
        let mut w = Workbench::new();
        for _ in 0..2 {
            w.call(
                "doc.create_body",
                json!({"width":20.,"height":20.,"below":10.,"above":10.}),
            )
            .unwrap();
        }
        w.call("doc.place", json!({"id":"f2","x":8.})).unwrap();
        let size = [600., 400.];
        let before = Snapshot::new(&w, size, None);
        w.call("observe.clash", json!({})).unwrap();
        let clash = Snapshot::new(&w, size, Some(&before));
        assert!(Arc::ptr_eq(&before.geometry, &clash.geometry));
        assert_ne!(before.paint_revision, clash.paint_revision);
        let red = |s: &Snapshot| {
            s.highlights
                .iter()
                .filter(|h| {
                    h.kind == gpu::HighlightKind::Entity
                        && h.rgba[0] > h.rgba[2]
                        && h.rgba[0] > h.rgba[1]
                })
                .count()
        };
        assert_eq!(red(&clash), 2);
        w.call("ui.escape", json!({})).unwrap();
        let clear = Snapshot::new(&w, size, Some(&clash));
        assert_eq!(red(&clear), 0);
        w.call("observe.clash", json!({})).unwrap();
        w.call("doc.place", json!({"id":"f2","x":60.})).unwrap();
        assert_eq!(red(&Snapshot::new(&w, size, None)), 0);
        w.call("doc.place", json!({"id":"f2","x":8.})).unwrap();
        w.call(
            "doc.fit",
            json!({"a":"f1","b":"f2","declared":0.5,"tolerance":0.05}),
        )
        .unwrap();
        assert_eq!(red(&Snapshot::new(&w, size, None)), 2);
    }

    #[test]
    fn frame_budget_recorder_computes_percentiles_and_overruns() {
        let mut recorder = FrameBudgetRecorder::new();
        assert!(recorder.summary().is_none());

        // 100 samples: 1ms..=100ms in 100us increments (1000us..=10000us)
        // Wait: use 120 samples: 1..=120 * 100us (0.1ms .. 12.0ms).
        let mut emitted = None;
        for i in 1..=120u64 {
            let step = recorder.record_sample(Duration::from_micros(i * 100));
            if i < 120 {
                assert!(step.is_none());
            } else {
                emitted = step;
            }
        }

        let summary = emitted.expect("window emits summary at 120 frames");
        assert_eq!(summary.count, 120);
        // Nearest-rank on 120 sorted elements (100..=12000us):
        // P50 -> idx 59 (60th = 6.0ms), P95 -> idx 113 (114th = 11.4ms), P99 -> idx 118 (119th = 11.9ms)
        assert!((summary.cpu_encode_p50_ms - 6.0).abs() < 1e-6);
        assert!((summary.cpu_encode_p95_ms - 11.4).abs() < 1e-6);
        assert!((summary.cpu_encode_p99_ms - 11.9).abs() < 1e-6);
        assert!((summary.cpu_encode_max_ms - 12.0).abs() < 1e-6);
        // Samples > 8333us are 8400us..=12000us -> 120 - 83 = 37 frames over budget.
        assert_eq!(summary.cpu_encode_over_budget_count, 37);
        assert!((summary.budget_ms - FRAME_BUDGET_120FPS_MS).abs() < 1e-9);
    }

    #[test]
    fn frame_budget_recorder_wraps_ring_buffer_and_skips_when_disabled() {
        let mut recorder = FrameBudgetRecorder::new();
        // When no subscriber is installed for cadio::perf::frame_budget, finish_frame(None) is a no-op.
        recorder.finish_frame(None);
        assert!(recorder.summary().is_none());

        // Fill with slow frames, then overwrite entire window with fast 2ms frames.
        for _ in 0..120 {
            let _ = recorder.record_sample(Duration::from_millis(20));
        }
        let mut latest = None;
        for _ in 0..120 {
            latest = recorder.record_sample(Duration::from_millis(2));
        }
        let summary = latest.expect("second window emits summary");
        assert_eq!(summary.cpu_encode_over_budget_count, 0);
        assert!((summary.cpu_encode_p99_ms - 2.0).abs() < 1e-6);
    }

    #[test]
    fn software_raster_size_keeps_standard_viewports_native_and_caps_4k() {
        assert_eq!(software_raster_size([0.0, 600.0]), None);
        assert_eq!(software_raster_size([800.0, f32::NAN]), None);
        assert_eq!(software_raster_size([1440.0, 827.0]), Some((1440, 827)));
        assert_eq!(software_raster_size([1600.0, 940.0]), Some((1600, 940)));
        let (w, h) = software_raster_size([2560.0, 1440.0]).expect("4k bounds");
        assert!(u64::from(w) * u64::from(h) <= 1_650_000);
        let orig_aspect = 2560.0 / 1440.0;
        let scaled_aspect = (w as f32) / (h as f32);
        assert!((orig_aspect - scaled_aspect).abs() < 0.01);
    }

    #[test]
    fn software_viewport_image_renders_motor_plate_transparent_and_accent_selection() {
        let mut wb = Workbench::new();
        assert!(
            software_viewport_image(&wb, [320.0, 240.0], true).is_none(),
            "empty document should skip allocating a software frame"
        );
        let plate = include_str!("../../../../../examples/gallery/motor_plate.cadio");
        wb.call("doc.load_text", json!({ "text": plate })).unwrap();
        wb.resize_viewport(320.0, 240.0);
        wb.call("view.named", json!({ "name": "iso" })).unwrap();
        wb.call("view.fit", json!({})).unwrap();

        let base =
            software_viewport_image(&wb, [320.0, 240.0], true).expect("motor plate software image");
        assert_eq!((base.width, base.height), (320, 240));
        assert_eq!(
            base.pixel(0, 0),
            Some([0, 0, 0, 0]),
            "background outside geometry must be transparent"
        );
        let opaque_pixels = base
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] == 255)
            .count();
        assert!(opaque_pixels > 2000);

        let entity_id = wb.session().scene()[0].id.to_string();
        wb.call("select.entity", json!({ "entity": entity_id }))
            .unwrap();
        let selected = software_viewport_image(&wb, [320.0, 240.0], true)
            .expect("selected motor plate software image");
        let warm_accent_pixels = selected
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] == 255 && px[0] > px[2].saturating_add(60))
            .count();
        assert!(
            warm_accent_pixels > 1500,
            "selected body should render with warm accent highlight, found {warm_accent_pixels}"
        );
    }
}
