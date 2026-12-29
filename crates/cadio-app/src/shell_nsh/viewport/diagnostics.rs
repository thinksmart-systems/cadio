//! Map a model check's result to the bodies shown by both native presenters,
//! and record structured 120 FPS viewport frame-budget telemetry.
use super::*;
use crate::time::{Duration, Instant};
use std::collections::BTreeSet;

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

#[derive(Clone, Copy)]
struct ScreenBounds {
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

impl ScreenBounds {
    fn of_polygon(points: &[cadio_viewer::Point2]) -> Option<Self> {
        let first = points.first()?;
        let mut bounds = Self {
            min_x: first.x,
            max_x: first.x,
            min_y: first.y,
            max_y: first.y,
        };
        for p in &points[1..] {
            bounds.min_x = bounds.min_x.min(p.x);
            bounds.max_x = bounds.max_x.max(p.x);
            bounds.min_y = bounds.min_y.min(p.y);
            bounds.max_y = bounds.max_y.max(p.y);
        }
        Some(bounds)
    }

    fn union(self, other: Self) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            max_x: self.max_x.max(other.max_x),
            min_y: self.min_y.min(other.min_y),
            max_y: self.max_y.max(other.max_y),
        }
    }

    fn overlaps(self, other: Self) -> bool {
        const EPS: f32 = 1.0e-3;
        self.max_x > other.min_x + EPS
            && other.max_x > self.min_x + EPS
            && self.max_y > other.min_y + EPS
            && other.max_y > self.min_y + EPS
    }
}

/// Separating-axis test for strict 2D interior overlap between two convex screen polygons.
/// Polygons that only touch along a shared edge or vertex return `false`.
fn polygons_overlap_interior(a: &[cadio_viewer::Point2], b: &[cadio_viewer::Point2]) -> bool {
    const EPS: f32 = 1.0e-3;
    if a.len() < 3 || b.len() < 3 {
        return false;
    }
    let separated_by_edges = |poly: &[cadio_viewer::Point2]| {
        for i in 0..poly.len() {
            let p0 = poly[i];
            let p1 = poly[(i + 1) % poly.len()];
            let nx = -(p1.y - p0.y);
            let ny = p1.x - p0.x;
            let len = nx.hypot(ny);
            if len <= EPS {
                continue;
            }
            let (nx, ny) = (nx / len, ny / len);
            let mut min_a = f32::INFINITY;
            let mut max_a = f32::NEG_INFINITY;
            for p in a {
                let d = p.x * nx + p.y * ny;
                min_a = min_a.min(d);
                max_a = max_a.max(d);
            }
            let mut min_b = f32::INFINITY;
            let mut max_b = f32::NEG_INFINITY;
            for p in b {
                let d = p.x * nx + p.y * ny;
                min_b = min_b.min(d);
                max_b = max_b.max(d);
            }
            if max_a <= min_b + EPS || max_b <= min_a + EPS {
                return true;
            }
        }
        false
    };
    !separated_by_edges(a) && !separated_by_edges(b)
}

/// Coalesced set of projected polygons sharing a model face and quantized shade.
///
/// Built from back-to-front depth-sorted polygons by only merging polygons across
/// intervening batches that have zero 2D screen-space interior overlap, guaranteeing
/// exact per-polygon occlusion order while eliminating internal seams on planar faces.
pub(super) struct SoftwareFaceBatch {
    pub(super) face_index: usize,
    pub(super) shade_key: i32,
    pub(super) shade: f32,
    pub(super) faces: Vec<cadio_viewer::FaceOutline>,
    bounds: ScreenBounds,
}

impl SoftwareFaceBatch {
    fn overlaps_polygon(&self, points: &[cadio_viewer::Point2], bounds: ScreenBounds) -> bool {
        if !self.bounds.overlaps(bounds) {
            return false;
        }
        self.faces
            .iter()
            .any(|f| polygons_overlap_interior(&f.points, points))
    }

    fn overlaps_batch(&self, other: &Self) -> bool {
        if !self.bounds.overlaps(other.bounds) {
            return false;
        }
        self.faces.iter().any(|a| {
            other
                .faces
                .iter()
                .any(|b| polygons_overlap_interior(&a.points, &b.points))
        })
    }
}

pub(super) fn batch_software_faces(
    mut faces: Vec<cadio_viewer::FaceOutline>,
) -> Vec<SoftwareFaceBatch> {
    faces.sort_by(|a, b| {
        b.depth
            .total_cmp(&a.depth)
            .then_with(|| a.face_index.cmp(&b.face_index))
    });
    let mut batches: Vec<SoftwareFaceBatch> = Vec::new();
    for face in faces {
        let Some(bounds) = ScreenBounds::of_polygon(&face.points) else {
            continue;
        };
        let shade_key = (face.shade * 255.0).round() as i32;
        if let Some(pos) = batches
            .iter()
            .rposition(|b| b.face_index == face.face_index && b.shade_key == shade_key)
        {
            let intervening = &batches[pos + 1..];
            // Safe to move `face` back into `batches[pos]` if it does not overlap any intervening batch.
            if !intervening
                .iter()
                .any(|other| other.overlaps_polygon(&face.points, bounds))
            {
                let batch = &mut batches[pos];
                batch.bounds = batch.bounds.union(bounds);
                batch.faces.push(face);
                continue;
            }
            // Otherwise, safe to slide `batches[pos]` forward to the end if it does not overlap
            // any intervening batch (e.g. a far top-cap triangle sliding past a bore wall).
            if !intervening
                .iter()
                .any(|other| other.overlaps_batch(&batches[pos]))
            {
                let mut batch = batches.remove(pos);
                batch.bounds = batch.bounds.union(bounds);
                batch.faces.push(face);
                batches.push(batch);
                continue;
            }
        }
        batches.push(SoftwareFaceBatch {
            face_index: face.face_index,
            shade_key,
            shade: face.shade,
            faces: vec![face],
            bounds,
        });
    }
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
            // Coalesce polygons of the same model face and quantized shade across
            // non-overlapping intervening batches so planar faces paint in one compound
            // path while preserving exact per-polygon occlusion when faces overlap.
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
    fn software_face_batching_preserves_occlusion_for_overlapping_intervening_faces() {
        let tri = |face_index, shade, depth, x0: f32, y0: f32| cadio_viewer::FaceOutline {
            face_index,
            points: vec![
                cadio_viewer::Point2::new(x0, y0),
                cadio_viewer::Point2::new(x0 + 10.0, y0),
                cadio_viewer::Point2::new(x0, y0 + 10.0),
            ],
            depth,
            anchor: cadio_viewer::Vec3::ZERO,
            normal: cadio_viewer::Vec3::new(0.0, 0.0, 1.0),
            shade,
        };

        // Case 1: Face 0 has far (depth 30, overlapping Face 1 at [0..10]) and near (depth 10,
        // disjoint at [50..60]). Moving the near piece back into Face 0 keeps Face 1 painted
        // OVER the overlapped depth-30 piece (Face 0 batch before Face 1).
        let batches = batch_software_faces(vec![
            tri(0, 0.85, 30.0, 0.0, 0.0),
            tri(1, 0.65, 22.0, 1.0, 1.0),
            tri(0, 0.85, 10.0, 50.0, 50.0),
        ]);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].face_index, 0);
        assert_eq!(batches[0].faces.len(), 2);
        assert_eq!(batches[1].face_index, 1);

        // Case 2: Face 1 (depth 22) overlaps BOTH the depth-30 and depth-10 triangles of Face 0.
        // Neither piece may cross Face 1, so painter order [Face 0 far, Face 1, Face 0 near] holds.
        let split = batch_software_faces(vec![
            tri(0, 0.85, 30.0, 0.0, 0.0),
            tri(1, 0.65, 22.0, 1.0, 1.0),
            tri(0, 0.85, 10.0, 0.5, 0.5),
        ]);
        assert_eq!(split.len(), 3);
        assert_eq!(
            split.iter().map(|b| b.face_index).collect::<Vec<_>>(),
            vec![0, 1, 0]
        );
    }

    #[test]
    fn software_face_batching_coalesces_motor_plate_cap_without_reversing_occlusion() {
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
        let raw_faces = frame.items.into_iter().next().unwrap().faces;
        let raw_count = raw_faces.len();
        assert!(
            raw_count > 10,
            "holed motor plate should triangulate into many pieces, got {raw_count}"
        );
        // Count naive post-sort chunk_by batches for comparison.
        let mut naive = raw_faces.clone();
        naive.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        let naive_top_chunks = naive
            .chunk_by(|a, b| {
                a.face_index == b.face_index
                    && (a.shade * 255.0).round() == (b.shade * 255.0).round()
            })
            .filter(|g| g.first().is_some_and(|f| f.face_index == 5))
            .count();

        let batches = batch_software_faces(raw_faces);
        let top_batches: Vec<_> = batches.iter().filter(|b| b.face_index == 5).collect();
        assert!(
            top_batches.len() <= 2 && top_batches.len() < naive_top_chunks,
            "holed top cap should coalesce cleanly (got {} batches vs {} naive chunks)",
            top_batches.len(),
            naive_top_chunks
        );
        assert!(
            top_batches.iter().any(|b| b.faces.len() >= 10),
            "triangulated planar cap should coalesce into multi-triangle batches"
        );
        // Invariant: for every pair of overlapping polygons from distinct faces in distinct
        // batches (i < j), the earlier batch's polygon must be at least as far as the later one.
        for (i, earlier) in batches.iter().enumerate() {
            for later in &batches[i + 1..] {
                if earlier.face_index == later.face_index {
                    continue;
                }
                if !earlier.bounds.overlaps(later.bounds) {
                    continue;
                }
                for a in &earlier.faces {
                    for b in &later.faces {
                        if polygons_overlap_interior(&a.points, &b.points) {
                            assert!(
                                a.depth >= b.depth,
                                "occlusion reversal between face {} (depth {}) and face {} (depth {})",
                                earlier.face_index,
                                a.depth,
                                later.face_index,
                                b.depth
                            );
                        }
                    }
                }
            }
        }
    }
}
