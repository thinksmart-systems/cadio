//! Lightweight Z-sweep 3D print preview driven by the existing GPU section plane.
//!
//! Sweeps a live section plane along the selected build axis from `min_proj` to `max_proj`
//! without mutating document state or undo history, while overlaying cached
//! `cadio_kernel::dfm::evaluate_overhang` offending faces in the viewport warning tint.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{Point3, Tolerance, Vector3};
use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::controls::{Window, button, pane};
use super::state::Workbench;
use crate::gpu;
use crate::session::{
    CallOutcome, CommandError, Feature, Placement, SectionAxis, SectionPlane, Session,
    builtin::{PrintPreviewInfo, PrintPreviewParams},
};

const DEFAULT_LIMIT_DEG: f64 = 45.0;
const TICK_MS: u64 = 16;
const SWEEP_DURATION_SECS: f64 = 4.0;
const SCRUBBER_TRACK_WIDTH: f32 = 168.0;
const OVERHANG_TINT_ALPHA: f32 = 0.58;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CacheKey {
    document_revision: u64,
    scene_key: u64,
    build_axis: SectionAxis,
    limit_deg_bits: u64,
}

#[derive(Clone, Debug)]
struct OverhangCache {
    key: CacheKey,
    min_proj: f64,
    max_proj: f64,
    worst_overhang_deg: f64,
    offending_faces: usize,
    offending_entities: BTreeMap<String, Vec<u32>>,
}

/// Per-tab lightweight Z-sweep print preview state (never persisted as model geometry).
#[derive(Clone, Debug)]
pub(super) struct PrintPreviewState {
    enabled: bool,
    progress: f64,
    playing: bool,
    build_axis: SectionAxis,
    limit_deg: f64,
    saved_section: Option<SectionPlane>,
    cache: Option<OverhangCache>,
    eval_count: u64,
}

impl Default for PrintPreviewState {
    fn default() -> Self {
        Self {
            enabled: false,
            progress: 1.0,
            playing: false,
            build_axis: SectionAxis::Z,
            limit_deg: DEFAULT_LIMIT_DEG,
            saved_section: None,
            cache: None,
            eval_count: 0,
        }
    }
}

impl PrintPreviewState {
    pub(super) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn eval_count(&self) -> u64 {
        self.eval_count
    }

    /// Execute the `ui.print_preview` typed command against `session`.
    pub(super) fn command(
        &mut self,
        session: &mut Session,
        raw: Value,
    ) -> Result<CallOutcome, CommandError> {
        let params: PrintPreviewParams =
            serde_json::from_value(if raw.is_null() { json!({}) } else { raw })
                .map_err(|e| CommandError::InvalidParams(e.to_string()))?;

        if let Some(progress) = params.progress
            && !(progress.is_finite() && (0.0..=1.0).contains(&progress))
        {
            return Err(CommandError::InvalidParams(
                "`progress` must be finite and within 0.0..=1.0".to_owned(),
            ));
        }
        if let Some(limit_deg) = params.limit_deg
            && !(limit_deg.is_finite() && (0.0..=90.0).contains(&limit_deg))
        {
            return Err(CommandError::InvalidParams(
                "`limit_deg` must be finite and within 0.0..=90.0".to_owned(),
            ));
        }

        let all_none = params.enabled.is_none()
            && params.progress.is_none()
            && params.playing.is_none()
            && params.build_axis.is_none()
            && params.limit_deg.is_none();

        let next_enabled = if all_none {
            !self.enabled
        } else {
            params.enabled.unwrap_or(true)
        };

        if let Some(axis) = params.build_axis {
            self.build_axis = axis;
        }
        if let Some(limit_deg) = params.limit_deg {
            self.limit_deg = limit_deg;
        }
        if let Some(progress) = params.progress {
            self.progress = progress;
        }

        if next_enabled && !self.enabled {
            self.saved_section = Some(session.view().section());
            self.enabled = true;
            self.playing = params.playing.unwrap_or(false);
        } else if !next_enabled && self.enabled {
            self.enabled = false;
            self.playing = false;
            if let Some(previous) = self.saved_section.take() {
                session.view_mut().set_section(previous);
            }
        } else if self.enabled {
            if let Some(playing) = params.playing {
                self.playing = playing;
            }
        } else {
            self.playing = false;
        }

        if self.enabled {
            let (min_proj, max_proj) = {
                let cache = self.ensure_cache(session);
                (cache.min_proj, cache.max_proj)
            };
            let offset = sweep_offset(min_proj, max_proj, self.progress);
            session.view_mut().set_section(SectionPlane {
                enabled: true,
                axis: self.build_axis,
                offset: offset as f32,
                flip: false,
            });
        }

        let info = self.info(session);
        let result = serde_json::to_value(info).map_err(|e| {
            CommandError::Refused(format!("print preview serialization failed: {e}"))
        })?;
        Ok(CallOutcome {
            result,
            warnings: Vec::new(),
        })
    }

    /// Keep print preview coherent after a workbench command: manual `view.section` exits
    /// print preview cleanly (preserving the user's manual section plane), while other edits
    /// refresh cached overhangs and re-apply the sweep plane.
    pub(super) fn on_command(&mut self, id: &str, ok: bool, session: &mut Session) {
        if ok && id == "view.section" {
            self.enabled = false;
            self.playing = false;
            self.saved_section = None;
        } else {
            self.sync(session);
        }
    }

    /// Refresh cached overhang evaluation and re-apply the live section plane when preview is
    /// enabled and the document or scene changed since the last evaluation.
    pub(super) fn sync(&mut self, session: &mut Session) {
        if !self.enabled {
            return;
        }
        let key = self.cache_key(session);
        if self.cache.as_ref().is_some_and(|c| c.key == key) {
            return;
        }
        let (min_proj, max_proj) = {
            let cache = self.ensure_cache(session);
            (cache.min_proj, cache.max_proj)
        };
        let offset = sweep_offset(min_proj, max_proj, self.progress);
        session.view_mut().set_section(SectionPlane {
            enabled: true,
            axis: self.build_axis,
            offset: offset as f32,
            flip: false,
        });
    }

    /// Snapshot current print preview telemetry without mutating document state.
    pub(super) fn info(&self, session: &Session) -> PrintPreviewInfo {
        let (min_proj, max_proj, worst_overhang_deg, offending_faces, offending_entities) =
            if let Some(cache) = self
                .cache
                .as_ref()
                .filter(|c| c.key == self.cache_key(session))
            {
                (
                    cache.min_proj,
                    cache.max_proj,
                    cache.worst_overhang_deg,
                    cache.offending_faces,
                    cache.offending_entities.clone(),
                )
            } else {
                let (min_proj, max_proj) = axis_bounds(session, self.build_axis);
                (min_proj, max_proj, 0.0, 0, BTreeMap::new())
            };
        let current_height = sweep_offset(min_proj, max_proj, self.progress);
        let mm_per_unit = session.unit().millimetres_per_unit();
        let layer_height_mm = ((current_height - min_proj).max(0.0)) * mm_per_unit;
        let total_height_mm = ((max_proj - min_proj).max(0.0)) * mm_per_unit;
        PrintPreviewInfo {
            enabled: self.enabled,
            progress: self.progress,
            playing: self.playing,
            build_axis: self.build_axis,
            limit_deg: self.limit_deg,
            min_proj,
            max_proj,
            current_height,
            layer_height_mm,
            total_height_mm,
            worst_overhang_deg,
            offending_faces,
            offending_entities,
        }
    }

    /// Append semantic warning face highlights for offending overhangs when active.
    pub(super) fn append_highlights(
        &self,
        session: &Session,
        entity_ids: &[String],
        tokens: &crate::theme::Tokens,
        highlights: &mut Vec<gpu::Highlight>,
    ) {
        if !self.enabled {
            return;
        }
        let Some(cache) = self
            .cache
            .as_ref()
            .filter(|c| c.key == self.cache_key(session))
        else {
            return;
        };
        if cache.offending_entities.is_empty() {
            return;
        }
        let c = tokens.warning;
        let rgba = gpu::linear(c.r, c.g, c.b, OVERHANG_TINT_ALPHA);
        for (entity_index, id) in entity_ids.iter().enumerate() {
            let Some(faces) = cache.offending_entities.get(id) else {
                continue;
            };
            let Ok(entity) = u32::try_from(entity_index) else {
                continue;
            };
            for &face_index in faces {
                highlights.push(gpu::Highlight {
                    kind: gpu::HighlightKind::Face,
                    entity,
                    index: face_index,
                    rgba,
                });
            }
        }
    }

    fn cache_key(&self, session: &Session) -> CacheKey {
        CacheKey {
            document_revision: session.revision(),
            scene_key: session.scene_key(),
            build_axis: self.build_axis,
            limit_deg_bits: self.limit_deg.to_bits(),
        }
    }

    fn ensure_cache(&mut self, session: &Session) -> &OverhangCache {
        let key = self.cache_key(session);
        let hit = self.cache.as_ref().is_some_and(|c| c.key == key);
        if !hit {
            let computed = evaluate_scene_overhangs(session, key, self.build_axis, self.limit_deg);
            self.eval_count = self.eval_count.wrapping_add(1);
            self.cache = Some(computed);
        }
        // The branch above guarantees `self.cache` is populated; fall back defensively without unwrap.
        self.cache.get_or_insert_with(|| {
            evaluate_scene_overhangs(session, key, self.build_axis, self.limit_deg)
        })
    }
}

/// Append print-preview overhang face highlights for the active tab to the viewport highlight list.
pub(super) fn append_highlights(
    wb: &Workbench,
    entity_ids: &[String],
    tokens: &crate::theme::Tokens,
    highlights: &mut Vec<gpu::Highlight>,
) {
    wb.print_preview()
        .append_highlights(wb.session(), entity_ids, tokens, highlights);
}

impl Workbench {
    /// Number of times `evaluate_overhang` has run for the active tab's print preview cache.
    pub fn print_preview_eval_count(&self) -> u64 {
        self.print_preview().eval_count()
    }

    /// Snapshot current print preview telemetry for the active tab.
    pub fn print_preview_info(&self) -> PrintPreviewInfo {
        self.print_preview().info(self.session())
    }

    /// Face highlights currently emitted by the active tab's print preview overhang overlay.
    pub fn print_preview_highlights(&self) -> Vec<gpu::Highlight> {
        let entity_ids: Vec<String> = self
            .session()
            .scene()
            .iter()
            .filter(|e| gpu::drawn(e))
            .map(|e| e.id.to_string())
            .collect();
        let tokens = crate::theme::tokens(self.dark);
        let mut highlights = Vec::new();
        append_highlights(self, &entity_ids, &tokens, &mut highlights);
        highlights
    }
}

fn sweep_offset(min_proj: f64, max_proj: f64, progress: f64) -> f64 {
    let clamped = progress.clamp(0.0, 1.0);
    min_proj + clamped * (max_proj - min_proj)
}

fn axis_bounds(session: &Session, axis: SectionAxis) -> (f64, f64) {
    session
        .scene_bounds()
        .map(|bounds| match axis {
            SectionAxis::X => (f64::from(bounds.min.x), f64::from(bounds.max.x)),
            SectionAxis::Y => (f64::from(bounds.min.y), f64::from(bounds.max.y)),
            SectionAxis::Z => (f64::from(bounds.min.z), f64::from(bounds.max.z)),
        })
        .unwrap_or((0.0, 0.0))
}

fn world_axis_vector(axis: SectionAxis) -> Vector3 {
    let [x, y, z] = axis.unit_vector();
    Vector3::new(f64::from(x), f64::from(y), f64::from(z))
}

/// Transform a world-space unit direction into a body's local frame using the transpose of
/// `placement`'s rotation matrix.
fn local_build_dir(placement: Placement, world_dir: Vector3) -> Vector3 {
    if placement.spin == 0.0 && placement.tilt == 0.0 && placement.roll == 0.0 {
        return world_dir;
    }
    let origin = placement.apply(Point3::new(0.0, 0.0, 0.0));
    let ex = placement.apply(Point3::new(1.0, 0.0, 0.0)) - origin;
    let ey = placement.apply(Point3::new(0.0, 1.0, 0.0)) - origin;
    let ez = placement.apply(Point3::new(0.0, 0.0, 1.0)) - origin;
    Vector3::new(ex.dot(world_dir), ey.dot(world_dir), ez.dot(world_dir))
}

fn feature_visible(feature: &Feature, isolated: Option<&str>) -> bool {
    match isolated {
        Some(target) => !feature.suppressed && feature.id == target,
        None => !feature.suppressed && !feature.hidden,
    }
}

fn evaluate_scene_overhangs(
    session: &Session,
    key: CacheKey,
    build_axis: SectionAxis,
    limit_deg: f64,
) -> OverhangCache {
    let (min_proj, max_proj) = axis_bounds(session, build_axis);
    let world_dir = world_axis_vector(build_axis);
    let tolerance = Tolerance::default();
    let isolated = session
        .view()
        .isolated()
        .filter(|id| session.document_feature(id).is_some());

    let mut worst_overhang_deg = 0.0_f64;
    let mut offending_faces = 0_usize;
    let mut offending_entities: BTreeMap<String, Vec<u32>> = BTreeMap::new();

    for feature in session.computed_features() {
        if !feature_visible(feature, isolated) {
            continue;
        }
        let Some(placed) = crate::session::links::placed_body(session, feature, |f| f.placement)
        else {
            continue;
        };
        let build_dir = local_build_dir(placed.placement, world_dir);
        let Ok(report) =
            cadio_kernel::dfm::evaluate_overhang(placed.body, build_dir, limit_deg, tolerance)
        else {
            continue;
        };
        if report.worst_overhang_deg > worst_overhang_deg {
            worst_overhang_deg = report.worst_overhang_deg;
        }
        if report.offending_faces.is_empty() {
            continue;
        }
        offending_faces += report.offending_faces.len();
        let offending_ids: BTreeSet<cadio_model::EntityId> =
            report.offending_faces.into_iter().collect();
        let mut face_indices = BTreeSet::new();
        for shell in &placed.body.shells {
            for (face_index, face) in shell.faces.iter().enumerate() {
                if offending_ids.contains(&face.id)
                    && let Ok(idx) = u32::try_from(face_index)
                {
                    face_indices.insert(idx);
                }
            }
        }
        if !face_indices.is_empty() {
            offending_entities.insert(feature.id.clone(), face_indices.into_iter().collect());
        }
    }

    OverhangCache {
        key,
        min_proj,
        max_proj,
        worst_overhang_deg,
        offending_faces,
        offending_entities,
    }
}

fn step_progress(current: f64, dt_secs: f64) -> f64 {
    let next = current + (dt_secs / SWEEP_DURATION_SECS);
    if next > 1.0 {
        next - 1.0
    } else {
        next.clamp(0.0, 1.0)
    }
}

fn toolbar_button(
    w: Window,
    name: impl Into<String>,
    label: impl Into<String>,
    params: Value,
    selected: bool,
) -> View {
    let t = w.colors();
    button(w, name, label, "ui.print_preview", params)
        .rounded(px(t.radius_control))
        .bg(move || {
            if selected {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
}

/// Compact floating Z-sweep Print Preview toolbar/scrubber shown in the viewport when active.
pub(super) fn overlay(w: Window) -> View {
    let playback_running = signal(false);

    let state = computed(move || {
        w.changed.get();
        w.read(|wb| wb.print_preview().info(wb.session()))
    });

    view()
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .bottom(px(58.))
        .flex()
        .flex_col()
        .items_center()
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(dynamic(move || {
            let info = state.get();
            if !info.enabled {
                playback_running.set(false);
                return view().pointer_events(nsh_core::PointerEvents::None);
            }

            if info.playing && !playback_running.get_untracked() {
                playback_running.set(true);
                spawn(async move {
                    let mut last = crate::time::Instant::now();
                    loop {
                        let active = w.read(|wb| {
                            let pp = wb.print_preview();
                            (pp.enabled, pp.playing, pp.progress)
                        });
                        if !active.0 || !active.1 {
                            playback_running.set(false);
                            break;
                        }
                        let now = crate::time::Instant::now();
                        let dt = now.duration_since(last).as_secs_f64();
                        last = now;
                        let next = step_progress(active.2, dt);
                        let _ = w.run("ui.print_preview", json!({ "progress": next }));
                        nsh_core::element::timer(std::time::Duration::from_millis(TICK_MS)).await;
                    }
                });
            }

            let t = w.colors();
            let scrub = move |x: f32| {
                let width = w
                    .read(|wb| wb.handles.get("print_preview:scrubber").map(|h| h.width))
                    .unwrap_or(SCRUBBER_TRACK_WIDTH);
                if width > 0.0 {
                    let ratio = f64::from((x / width).clamp(0.0, 1.0));
                    let _ = w.run(
                        "ui.print_preview",
                        json!({ "progress": ratio, "playing": false }),
                    );
                }
            };
            let scrub_drag = scrub;

            let fill_px = (info.progress.clamp(0.0, 1.0) as f32) * SCRUBBER_TRACK_WIDTH;
            let scrubber = pane(
                w,
                "print_preview:scrubber",
                view()
                    .relative()
                    .w(px(SCRUBBER_TRACK_WIDTH))
                    .h(px(20.))
                    .rounded(px(t.radius_control))
                    .border(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .bg(crate::theme::nsh::secondary)
                    .cursor(Cursor::Pointer)
                    .child(
                        view()
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .bottom(px(0.))
                            .w(px(fill_px))
                            .rounded(px(t.radius_control))
                            .bg(crate::theme::nsh::accent_soft),
                    )
                    .on_press_down(move |e: &PressEvent| scrub(e.position.x.0))
                    .on_mouse_move(move |e: &MouseEvent| {
                        if e.pressed_button == Some(MouseButton::Left) {
                            scrub_drag(e.position.x.0);
                        }
                    }),
            );

            let height_label = format!(
                "{} {:.1} / {:.1} mm",
                info.build_axis.as_str().to_uppercase(),
                info.layer_height_mm,
                info.total_height_mm,
            );
            let overhang_label = if info.offending_faces == 0 {
                format!("≤{:.0}° · 0 overhangs", info.limit_deg)
            } else {
                format!(
                    "≤{:.0}° · {} overhang{} ({:.1}°)",
                    info.limit_deg,
                    info.offending_faces,
                    if info.offending_faces == 1 { "" } else { "s" },
                    info.worst_overhang_deg,
                )
            };
            let has_overhangs = info.offending_faces > 0;

            let mut bar = view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .px(px(6.))
                .py(px(4.))
                .rounded(px(t.radius_card))
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(crate::theme::nsh::card)
                .child(
                    text("PRINT")
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(crate::theme::nsh::muted_foreground)
                        .px(px(3.)),
                )
                .child(toolbar_button(
                    w,
                    "print_preview:play",
                    if info.playing { "Pause" } else { "Play" },
                    json!({ "playing": !info.playing }),
                    info.playing,
                ));

            for axis in ["x", "y", "z"] {
                bar = bar.child(toolbar_button(
                    w,
                    format!("print_preview:axis:{axis}"),
                    axis.to_uppercase(),
                    json!({ "build_axis": axis }),
                    info.build_axis.as_str() == axis,
                ));
            }

            bar = bar
                .child(scrubber)
                .child(
                    text(height_label)
                        .text_size(px(t.text_caption))
                        .text_color(crate::theme::nsh::foreground)
                        .px(px(4.)),
                )
                .child(
                    view()
                        .h(px(22.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .rounded(px(t.radius_control))
                        .border(px(1.))
                        .border_color(move || {
                            if has_overhangs {
                                crate::theme::nsh::warning()
                            } else {
                                crate::theme::nsh::border()
                            }
                        })
                        .child(
                            text(overhang_label)
                                .text_size(px(t.text_caption))
                                .text_color(move || {
                                    if has_overhangs {
                                        crate::theme::nsh::warning()
                                    } else {
                                        crate::theme::nsh::muted_foreground()
                                    }
                                }),
                        ),
                )
                .child(toolbar_button(
                    w,
                    "print_preview:close",
                    "Done",
                    json!({ "enabled": false }),
                    false,
                ));

            pane(w, "viewport:print_preview", bar)
        }))
}
