//! Map a model check's result to the bodies shown by both native presenters,
//! and record structured 120 FPS viewport frame-budget telemetry.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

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

/// Coalesced set of projected polygons sharing a model face and quantized shade,
/// sorted back-to-front by representative depth so one planar face is painted in a
/// single compound path without interleaved depth-sort splits.
pub(super) struct SoftwareFaceBatch {
    pub(super) face_index: usize,
    pub(super) shade_key: i32,
    pub(super) shade: f32,
    pub(super) depth: f32,
    pub(super) faces: Vec<cadio_viewer::FaceOutline>,
}

pub(super) fn batch_software_faces(
    faces: Vec<cadio_viewer::FaceOutline>,
) -> Vec<SoftwareFaceBatch> {
    let mut grouped: BTreeMap<(usize, i32), Vec<cadio_viewer::FaceOutline>> = BTreeMap::new();
    for face in faces {
        let shade_key = (face.shade * 255.0).round() as i32;
        grouped
            .entry((face.face_index, shade_key))
            .or_default()
            .push(face);
    }
    let mut batches: Vec<SoftwareFaceBatch> = grouped
        .into_iter()
        .map(|((face_index, shade_key), group)| {
            let shade = group.first().map_or(1.0, |f| f.shade);
            let count = group.len() as f32;
            let depth = group.iter().map(|f| f.depth).sum::<f32>() / count;
            SoftwareFaceBatch {
                face_index,
                shade_key,
                shade,
                depth,
                faces: group,
            }
        })
        .collect();
    batches.sort_by(|a, b| {
        b.depth
            .total_cmp(&a.depth)
            .then_with(|| a.face_index.cmp(&b.face_index))
            .then_with(|| a.shade_key.cmp(&b.shade_key))
    });
    batches
}

pub(super) fn software_model(
    mut paint: Painter,
    wb: &Workbench,
    vp: Viewport,
    dark: bool,
) -> Painter {
    let v = wb.session().view();
    let style = v.display();
    let patch = wb.review().pending.as_ref();
    let scene = displayed_scene(wb);
    let diagnostics = Diagnostics::read(
        wb,
        scene
            .iter()
            .filter(|e| gpu::drawn(e))
            .map(|e| Cow::Owned(e.id.to_string())),
    );
    let frame = if style.paints_faces() {
        cadio_viewer::Frame::build(&scene, v.camera(), vp)
    } else {
        cadio_viewer::Frame::wireframe(&scene, v.camera(), vp)
    };
    let Some(frame) = frame else {
        return paint;
    };
    let t = crate::theme::tokens(dark);
    for item in frame.items {
        let id = item.entity.to_string();
        let diff = source_tint(wb, &id, &t)
            .or_else(|| patch.and_then(|p| patch_tint(p, &id, &t)))
            .map(|(c, _)| c);
        let tint = |kind, index| {
            let matches = |p: &cadio_viewer::Pick| {
                wb.previewed_task().is_none()
                    && p.entity == item.entity
                    && (p.kind == PickKind::Entity || (p.kind == kind && p.index == index))
            };
            if let Some((c, _)) = diagnostics.tint(&id, &t) {
                Some(c)
            } else if v.selection().picks().iter().any(matches)
                || wb
                    .review()
                    .rollback_preview
                    .as_ref()
                    .and_then(|p| p.bore)
                    .is_some_and(|b| kind == PickKind::Face && index == b.face)
            {
                Some(color!(t, accent))
            } else if v.selection().preselect().is_some_and(matches) {
                Some(color!(t, accent_ink))
            } else {
                diff
            }
        };
        if style.paints_faces() {
            // Group every polygon belonging to the same model face and quantized
            // shade BEFORE painter depth sorting. Sorting raw triangles first
            // interleaves neighboring faces (e.g. a cylindrical bore wall) between
            // triangles of a single planar face, splitting one face into separate
            // antialiased fills that bleed the light viewport through internal edges.
            for batch in batch_software_faces(item.faces) {
                let base = tint(PickKind::Face, batch.face_index).unwrap_or(color!(t, body_face));
                let color = nsh_core::Rgba {
                    r: base.r * batch.shade,
                    g: base.g * batch.shade,
                    b: base.b * batch.shade,
                    a: if style.see_through() { 0.36 } else { base.a },
                };
                paint = paint.begin_path().fill_color(color);
                for face in &batch.faces {
                    if let Some((a, rest)) = face.points.split_first() {
                        paint = paint.move_to(a.x, a.y);
                        for p in rest {
                            paint = paint.line_to(p.x, p.y);
                        }
                        paint = paint.close_path();
                    }
                }
                if style.see_through() {
                    paint = paint.fill();
                } else {
                    // Seal subpixel AA seams between adjacent curved strips or neighboring
                    // faces with a hairline same-color stroke before sharp edges paint on top.
                    paint = paint.stroke_color(color).line_width(0.6).fill().stroke();
                }
            }
        }
        if style.paints_edges() {
            for edge in item.edges {
                let ink =
                    tint(PickKind::Edge, edge.edge_index).unwrap_or(if style.paints_faces() {
                        color!(t, body_edge)
                    } else {
                        color!(t, ink)
                    });
                paint = paint.begin_path().stroke_color(ink).line_width(1.0);
                if let Some((a, rest)) = edge.points.split_first() {
                    paint = paint.move_to(a.x, a.y);
                    for p in rest {
                        paint = paint.line_to(p.x, p.y);
                    }
                    paint = paint.stroke();
                }
            }
        }
    }
    paint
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
    fn software_face_batching_coalesces_interleaved_triangles_by_mean_depth() {
        let mk = |face_index, shade, depth| cadio_viewer::FaceOutline {
            face_index,
            points: vec![
                cadio_viewer::Point2::new(0.0, 0.0),
                cadio_viewer::Point2::new(10.0, 0.0),
                cadio_viewer::Point2::new(0.0, 10.0),
            ],
            depth,
            anchor: cadio_viewer::Vec3::ZERO,
            normal: cadio_viewer::Vec3::new(0.0, 0.0, 1.0),
            shade,
        };
        // Face 0 spans depths [10, 30] (mean 20); Face 1 sits at 22 between them.
        // Grouping before depth sorting keeps Face 0 in one compound path painted after Face 1.
        let batches = batch_software_faces(vec![
            mk(0, 0.85, 30.0),
            mk(1, 0.65, 22.0),
            mk(0, 0.85, 10.0),
        ]);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].face_index, 1);
        assert_eq!(batches[0].faces.len(), 1);
        assert_eq!(batches[1].face_index, 0);
        assert_eq!(batches[1].faces.len(), 2);
        assert!((batches[1].depth - 20.0).abs() < 1e-6);
    }

    #[test]
    fn software_face_batching_keeps_planar_holed_motor_plate_face_unsplit() {
        let mut wb = Workbench::new();
        let plate = include_str!("../../../../../examples/gallery/motor_plate.cadio");
        wb.call("doc.load_text", json!({ "text": plate })).unwrap();
        wb.resize_viewport(1440.0, 827.0);
        wb.call("view.named", json!({ "name": "iso" })).unwrap();
        wb.call("view.fit", json!({})).unwrap();
        let scene = displayed_scene(&wb);
        let frame = cadio_viewer::Frame::build(
            &scene,
            wb.session().view().camera(),
            Viewport::new(1440.0, 827.0),
        )
        .expect("motor plate frame builds");
        assert_eq!(frame.items.len(), 1);
        let raw_count = frame.items[0].faces.len();
        assert!(
            raw_count > 10,
            "holed motor plate should triangulate into many pieces, got {raw_count}"
        );
        let batches = batch_software_faces(frame.items.into_iter().next().unwrap().faces);
        let mut seen = BTreeSet::new();
        for batch in &batches {
            assert!(
                seen.insert((batch.face_index, batch.shade_key)),
                "face {} shade {} must not be split across multiple paint batches",
                batch.face_index,
                batch.shade_key
            );
        }
        for pair in batches.windows(2) {
            assert!(
                pair[0].depth >= pair[1].depth,
                "batches must remain sorted back-to-front: {} < {}",
                pair[0].depth,
                pair[1].depth
            );
        }
        assert!(
            batches.iter().any(|b| b.faces.len() > 4),
            "triangulated planar cap should coalesce into one multi-triangle batch"
        );
    }
}
