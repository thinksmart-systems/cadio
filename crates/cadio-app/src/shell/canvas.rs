//! Viewport canvas, GPU/CPU frame rendering, picking, pointer gestures, compass, and diagnostic highlights.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use cadio_viewer::{CameraState, Emphasis, Frame, PickKind, Point2, SceneEntity, Selection, Vec3};
use gpui_kit::{
    AnyElement, FontWeight, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PathBuilder, Pixels, Point, Rgba, ScrollDelta, ScrollWheelEvent, Window, canvas, div, fill,
    prelude::*, px,
};
use serde_json::{Value, json};

use crate::handles::{self, named, named_command, pane};
use crate::session::{DisplayStyle, Source};
use crate::theme::{self, Tokens};

use super::gizmo::{GizmoHandle, GizmoPaintItem, GizmoPaintState, build_paint_items, paint_gizmos};
use super::grid::ground_grid;
use super::sketch::{Sketch, SketchSnapKind, SketchTool};
use super::task_preview::TaskPreviewState;
use super::viewport_hud;
use super::{Outcome, Shell};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DragMode {
    Orbit,
    Pan,
    Marquee,
    SketchVertex(usize),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    pub mode: DragMode,
    pub last: Point<Pixels>,
    /// Set once the pointer travels far enough to be a drag rather than a click.
    pub moved: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct MarqueeDrag {
    pub start: Point2,
    pub current: Point2,
    pub additive: bool,
}

/// Pointer travel, in device pixels, that turns a press into a drag.
const DRAG_THRESHOLD: f32 = 3.0;

pub(super) const PATCH_ADDED_PREFIX: &str = "patch_add:";
pub(super) const PATCH_MODIFIED_PREFIX: &str = "patch_mod:";

#[derive(Clone, Debug)]
pub(super) struct PendingPatchReview {
    pub path: String,
    pub review: crate::session::builtin::PatchReview,
    pub base_revision: u64,
    pub base_digest: String,
    pub added_entities: Vec<SceneEntity>,
    pub modified_entities: Vec<SceneEntity>,
    pub hidden_sources: Vec<String>,
    pub added_ids: Vec<String>,
    pub removed_ids: Vec<String>,
    pub modified_ids: Vec<String>,
    pub removed_wireframes: Vec<Vec<Vec3>>,
    pub record_to_entity: BTreeMap<String, String>,
}

impl PendingPatchReview {
    pub fn has_drift(&self, session: &crate::session::Session) -> bool {
        !self.review.drift.is_empty()
            || session.revision() != self.base_revision
            || crate::session::program::save(session).digest().to_string() != self.base_digest
    }

    pub fn drift_reasons(&self, session: &crate::session::Session) -> Vec<String> {
        let mut reasons = self.review.drift.clone();
        let current_rev = session.revision();
        let current_digest = crate::session::program::save(session).digest().to_string();
        if current_rev != self.base_revision || current_digest != self.base_digest {
            reasons.push(format!(
                "document mutated since patch creation (rev {} -> {current_rev})",
                self.base_revision
            ));
        }
        reasons
    }
}

/// The GPU viewport: a renderer, the scene it last uploaded, and the frame it last drew.
pub(super) struct GpuView {
    pub renderer: crate::gpu::Renderer,
    pub size: (u32, u32),
    /// The scene's entity ids, in the order the mesh was built: the identity pass answers with
    /// an index into the mesh, and a person selects a body by name.
    pub ids: Vec<String>,
    pub uploaded: Option<(u64, crate::gpu::Mesh)>,
    /// The band fineness the mesh was built at. A zoom changes it, and a mesh built for a
    /// different fineness shows facets where the projection asked for more chords.
    pub segments: usize,
    /// The edge curve fineness the uploaded edge buffer was built at, tracked separately from
    /// `segments` so circular rims/holes still refine when band density stays constant.
    pub edge_segments: usize,
    pub image: Option<std::sync::Arc<gpui_kit::RenderImage>>,
}

impl Shell {
    /// Monotonic generation of the uploaded GPU mesh currently resident, if any.
    pub fn gpu_mesh_generation(&self) -> Option<u64> {
        self.gpu
            .as_ref()
            .and_then(|gpu| gpu.uploaded.as_ref().map(|(_, mesh)| mesh.generation()))
    }

    /// The picture the viewport last painted. A test watches its lifetime: the atlas keeps a texture
    /// per image id, so a frame that stops being painted must have its entry taken back.
    pub fn gpu_image(&self) -> Option<std::sync::Arc<gpui_kit::RenderImage>> {
        self.gpu.as_ref().and_then(|gpu| gpu.image.clone())
    }

    /// The frame this shell would paint at `viewport`, built from the document
    /// and the camera. Painting needs nothing else, and a test can inspect it
    /// without a window.
    pub fn frame(&self, viewport: cadio_viewer::Viewport) -> Option<Frame> {
        Frame::build(&self.scene(), self.session.view().camera(), viewport)
    }

    #[doc(hidden)]
    pub fn cpu_diff_overlay_summary(
        &self,
        viewport: cadio_viewer::Viewport,
    ) -> Vec<(bool, Rgba, usize)> {
        let Some(patch) = self.pending_patch.as_ref() else {
            return Vec::new();
        };
        let t = theme::tokens(self.dark);
        let scene = self.scene();
        let added_ids: Vec<String> = patch
            .added_ids
            .iter()
            .map(|id| format!("{PATCH_ADDED_PREFIX}{id}"))
            .collect();
        let modified_ids: Vec<String> = patch
            .modified_ids
            .iter()
            .map(|id| format!("{PATCH_MODIFIED_PREFIX}{id}"))
            .collect();
        patch_diff_overlays(
            gpui_kit::point(px(0.), px(0.)),
            &scene,
            self.session.view().camera(),
            viewport,
            self.session.view().display(),
            &added_ids,
            &patch.removed_ids,
            &modified_ids,
            t.ok,
            t.axis_x,
            t.warning,
        )
        .into_iter()
        .map(|overlay| {
            (
                overlay.dashed,
                overlay.stroke.or(overlay.wash).unwrap_or(t.rule),
                overlay.points.len(),
            )
        })
        .collect()
    }

    /// Tell the session what the viewport covers. The paint pass reports it,
    /// because only layout knows the pixel size.
    /// The size the viewport was last painted at, in logical pixels.
    pub fn painted_size(&self) -> (f32, f32) {
        self.painted.get()
    }

    /// Set the painted size directly, as the canvas would.
    ///
    /// A seam for tests that need two sizes in one window: in the application the canvas is the
    /// only thing that reports this, and a paint pass overwrites it.
    #[doc(hidden)]
    pub fn report_painted(&mut self, width: f32, height: f32) {
        self.painted.set((width, height));
        self.session.view_mut().set_viewport(width, height);
    }

    /// How many device pixels a logical pixel is, which the identity pass needs to know.
    pub fn gpu_scale(&self) -> f32 {
        self.scale.get()
    }

    /// Set the display scale directly, as the canvas would.
    #[doc(hidden)]
    pub fn report_scale(&mut self, scale: f32) {
        self.scale.set(scale);
        self.scale_pinned.set(true);
    }

    /// Tell the session what the viewport covers. The painted size is the canvas's to report,
    /// because only layout knows it; a test that wants the whole rectangle resizes the window.
    pub fn report_viewport(&mut self, viewport: cadio_viewer::Viewport) {
        self.session
            .view_mut()
            .set_viewport(viewport.width, viewport.height);
    }

    /// Start a gesture on the viewport surface. Left orbits (and shift-left adds to the
    /// selection rather than panning, which is what a person expects of shift), the
    /// middle button pans; both are reported as commands, so a gesture and a caller take
    /// the same path.
    fn begin_drag(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Pressing the model is pressing away from whatever menu is open.
        if self.switcher {
            self.switcher = false;
            cx.notify();
        }
        if self.tree_menu.take().is_some() {
            cx.notify();
        }
        if self.viewport_menu.take().is_some() {
            cx.notify();
        }
        if event.button == MouseButton::Left
            && self.sketch.is_none()
            && !self.box_select_mode
            && let Some(ring_handle) = self.gizmo_ring_under(event.position, cx)
        {
            self.begin_gizmo_drag(ring_handle, event.position, window, cx);
            return;
        }
        if self.gizmo_inline.take().is_some() {
            cx.notify();
            return;
        }
        if event.button == MouseButton::Left
            && self.sketch.is_some()
            && let Some((vx, vy)) = self.viewport_point(event.position, cx)
            && let Some(index) = self.sketch_vertex_under(vx, vy)
        {
            self.drag = Some(Drag {
                mode: DragMode::SketchVertex(index),
                last: event.position,
                moved: false,
            });
            cx.notify();
            return;
        }
        let mode = match event.button {
            MouseButton::Left
                if self.sketch.is_none()
                    && (self.box_select_mode || event.modifiers.shift || event.modifiers.alt) =>
            {
                if let Some((x, y)) = self.viewport_point(event.position, cx) {
                    let p = Point2::new(x, y);
                    self.marquee = Some(MarqueeDrag {
                        start: p,
                        current: p,
                        additive: event.modifiers.shift,
                    });
                }
                DragMode::Marquee
            }
            MouseButton::Left => DragMode::Orbit,
            MouseButton::Middle => DragMode::Pan,
            _ => return,
        };
        self.drag = Some(Drag {
            mode,
            last: event.position,
            moved: false,
        });
        cx.notify();
    }

    fn sketch_vertex_under(&self, x: f32, y: f32) -> Option<usize> {
        let sketch = self.sketch.as_ref()?;
        if sketch.tool != SketchTool::Line {
            return None;
        }
        let (width, height) = self.painted.get();
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let camera = *self.session.view().camera();
        let viewport = cadio_viewer::Viewport::new(width, height);
        let mut best: Option<(f32, usize)> = None;
        for (idx, &pt) in sketch.points.iter().enumerate() {
            let Some(proj) = camera.project(sketch.lift(pt), viewport) else {
                continue;
            };
            let dist = (proj.screen.x - x).hypot(proj.screen.y - y);
            if dist <= 10.0 && best.is_none_or(|(best_d, _)| dist < best_d) {
                best = Some((dist, idx));
            }
        }
        let (_, index) = best?;
        if index == 0
            && !sketch.contour_closed
            && !sketch.construction_mode
            && !sketch.arc_armed
            && sketch.points.len() >= 3
        {
            return None;
        }
        Some(index)
    }

    fn sketch_segment_under(&self, x: f32, y: f32) -> Option<usize> {
        let sketch = self.sketch.as_ref()?;
        if !sketch.contour_closed || sketch.tool != SketchTool::Line {
            return None;
        }
        let (width, height) = self.painted.get();
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let camera = *self.session.view().camera();
        let viewport = cadio_viewer::Viewport::new(width, height);
        let mut best: Option<(f32, usize)> = None;
        let count = sketch.segment_count();
        for seg_idx in 0..count {
            let Some((a_idx, b_idx)) = sketch.segment_endpoints(seg_idx) else {
                continue;
            };
            let p_a = sketch.points[a_idx];
            let p_b = sketch.points[b_idx];
            let samples = if let Some((_, through)) =
                sketch.arcs.iter().find(|(a, _)| *a == seg_idx)
                && let Ok(cadio_model::Segment::Arc { centre, radius, .. }) =
                    cadio_model::Segment::arc_through(p_a, *through, p_b)
                && let Ok(seg) = cadio_model::Segment::arc_through(p_a, *through, p_b)
            {
                let sweep = seg.sweep();
                let a0 = (p_a.y - centre.y).atan2(p_a.x - centre.x);
                (0..=16)
                    .map(|step| {
                        let angle = a0 + sweep * f64::from(step) / 16.0;
                        cadio_model::Point2::new(
                            centre.x + radius * angle.cos(),
                            centre.y + radius * angle.sin(),
                        )
                    })
                    .collect::<Vec<_>>()
            } else {
                vec![p_a, p_b]
            };
            for pair in samples.windows(2) {
                let (Some(sa), Some(sb)) = (
                    camera.project(sketch.lift(pair[0]), viewport),
                    camera.project(sketch.lift(pair[1]), viewport),
                ) else {
                    continue;
                };
                let d = point_segment_distance(
                    x,
                    y,
                    sa.screen.x,
                    sa.screen.y,
                    sb.screen.x,
                    sb.screen.y,
                );
                if d <= 8.0 && best.is_none_or(|(best_d, _)| d < best_d) {
                    best = Some((d, seg_idx));
                }
            }
        }
        best.map(|(_, idx)| idx)
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.gizmo_drag.is_some()
            || self.param_drag.is_some()
            || self.mate_dof_drag.is_some()
            || self.split.is_some()
            || self.section_drag.is_some()
            || self.explode_drag.is_some()
        {
            return;
        }
        let Some(drag) = self.drag else {
            if self.sketch.is_some() {
                self.hover_sketch(event.position, event.modifiers.shift, cx);
                return;
            }
            self.preselect_at(event.position, cx);
            return;
        };
        if let DragMode::SketchVertex(index) = drag.mode {
            let dx = f32::from(event.position.x - drag.last.x);
            let dy = f32::from(event.position.y - drag.last.y);
            let moved = drag.moved || (dx * dx + dy * dy).sqrt() > DRAG_THRESHOLD;
            self.drag = Some(Drag {
                moved,
                last: event.position,
                ..drag
            });
            if moved
                && let Some((vx, vy)) = self.viewport_point(event.position, cx)
                && let Some((snapped, snap)) = self.resolve_sketch_plane_at_ex(
                    vx,
                    vy,
                    event.modifiers.shift,
                    false,
                    Some(index),
                )
                && let Some(sketch) = self.sketch.as_mut()
                && index < sketch.points.len()
                && !sketch.projected_vertices().contains(&index)
            {
                if !drag.moved {
                    sketch.push_undo_snapshot();
                }
                sketch.points[index] = snapped;
                sketch.cursor = Some(snapped);
                sketch.snap = snap;
                sketch.re_solve(Some(index));
            }
            cx.notify();
            return;
        }
        if drag.mode == DragMode::Marquee {
            let Some(mut marquee) = self.marquee else {
                return;
            };
            if let Some((x, y)) = self.viewport_point(event.position, cx) {
                marquee.current = Point2::new(x, y);
            }
            let moved = drag.moved
                || (marquee.current.x - marquee.start.x).hypot(marquee.current.y - marquee.start.y)
                    > DRAG_THRESHOLD;
            self.marquee = Some(marquee);
            self.drag = Some(Drag {
                moved,
                last: event.position,
                ..drag
            });
            cx.notify();
            return;
        }
        let dx = f32::from(event.position.x - drag.last.x);
        let dy = f32::from(event.position.y - drag.last.y);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        self.drag = Some(Drag {
            moved: drag.moved || (dx * dx + dy * dy).sqrt() > DRAG_THRESHOLD,
            last: event.position,
            ..drag
        });
        let (id, params) = match drag.mode {
            // A generous scale: a full-width drag turns the view most of the way.
            DragMode::Orbit => (
                "view.orbit",
                json!({ "yaw": -dx * 0.01, "pitch": -dy * 0.01 }),
            ),
            DragMode::Pan => ("view.pan", json!({ "dx": dx, "dy": dy })),
            DragMode::Marquee | DragMode::SketchVertex(_) => return,
        };
        let _ = self.call(id, params, cx);
        cx.notify();
    }

    fn end_drag(&mut self, event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        let marquee = self.marquee.take();
        if let DragMode::SketchVertex(_) = drag.mode {
            if let Some(sketch) = self.sketch.as_mut() {
                sketch.snap = None;
            }
            cx.notify();
            return;
        }
        if drag.mode == DragMode::Marquee
            && drag.moved
            && event.button == MouseButton::Left
            && let Some(marquee) = marquee
        {
            let _ = self.call(
                "select.box",
                json!({
                    "x0": marquee.start.x,
                    "y0": marquee.start.y,
                    "x1": marquee.current.x,
                    "y1": marquee.current.y,
                    "additive": marquee.additive,
                }),
                cx,
            );
            cx.notify();
            return;
        }
        // A press that never travelled is a click, and a click selects — unless an
        // outline is being drawn, in which case it adds a point, or closes the loop when
        // it lands on the first one.
        if !drag.moved
            && matches!(drag.mode, DragMode::Orbit | DragMode::Marquee)
            && event.button == MouseButton::Left
            && let Some((x, y)) = self.viewport_point(event.position, cx)
        {
            let preview_active = self.has_active_task_preview();
            if self.sketch.is_some() {
                if self.click_closes_sketch(x, y, cx) {
                    let _ = self.sketch_close(cx);
                } else if self.sketch.as_ref().is_some_and(|s| {
                    s.contour_closed && s.tool == SketchTool::Line && !s.construction_mode
                }) {
                    if let Some(seg) = self.sketch_segment_under(x, y) {
                        let _ = self.call("sketch.select_segment", json!({ "segment": seg }), cx);
                    }
                } else {
                    self.sketch_add(x, y, event.modifiers.shift, cx);
                }
            } else if !preview_active
                && self.takes_faces()
                && self.edge_under(x, y).is_none()
                && let Some((entity, index)) = self.gpu_pick(x, y)
            {
                // The identity pass answers faces; an edge is thinner than the face it bounds
                // and is not in the colour pass at all, so the picker keeps that job. It says
                // "edge here" first, and then the click takes the CPU's answer.
                let _ = self.call(
                    "select.face",
                    json!({
                        "entity": entity,
                        "index": index,
                        "additive": event.modifiers.shift,
                    }),
                    cx,
                );
            } else {
                let _ = self.call(
                    "select.at",
                    json!({ "x": x, "y": y, "additive": event.modifiers.shift }),
                    cx,
                );
            }
        }
        cx.notify();
    }

    /// A pointer position in viewport pixels, which is what picking speaks.
    pub(super) fn viewport_point(
        &self,
        position: Point<Pixels>,
        cx: &gpui_kit::App,
    ) -> Option<(f32, f32)> {
        // The surface is named `sketch:add` while an outline is being drawn, and
        // `viewport` otherwise: a pointer position resolves against whichever is there.
        let origin = handles::snapshot(cx)
            .into_iter()
            .find(|handle| handle.name == "viewport" || handle.name == "sketch:add")?;
        Some((
            f32::from(position.x) - origin.x,
            f32::from(position.y) - origin.y,
        ))
    }

    /// Preselect whatever is under the pointer. An empty viewport preselects
    /// nothing, which is how hovering off a body clears the highlight.
    fn preselect_at(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.gizmo_mode == super::gizmo::GizmoMode::Rotate {
            if let Some(ring_handle) = self.gizmo_ring_under(position, cx) {
                let mut changed = false;
                if self.gizmo_hover.as_deref() != Some(ring_handle.name.as_str()) {
                    self.gizmo_hover = Some(ring_handle.name);
                    changed = true;
                }
                if self.session.view().selection().preselect().is_some() {
                    self.session.view_mut().selection_mut().hover(None);
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
                return;
            }
            if self
                .gizmo_hover
                .as_deref()
                .is_some_and(|name| name.starts_with("gizmo:rotate:"))
            {
                self.gizmo_hover = None;
                cx.notify();
            }
        }
        let Some((x, y)) = self.viewport_point(position, cx) else {
            return;
        };
        let preview_active = self.has_active_task_preview();
        // The same identity pass a click uses, so hovering and clicking agree about what is
        // under the pointer; the CPU picker answers where the GPU has nothing to say.
        let edge = self.edge_under(x, y);
        let hit = if !preview_active && edge.is_none() && self.takes_faces() {
            self.gpu_pick(x, y)
        } else {
            None
        };
        let already = self.session.view().selection().preselect().cloned();
        let resolved = match (&hit, &edge) {
            (_, Some(edge)) => Some(edge.clone()),
            (Some((entity, index)), None) => Some(cadio_viewer::Pick {
                entity: cadio_viewer::EntityId::new(entity),
                kind: PickKind::Face,
                index: *index,
                depth: 0.0,
            }),
            (None, None) => self.session.pick_at(x, y),
        };
        if already == resolved {
            return;
        }
        let _ = match hit {
            Some((entity, index)) => self.call(
                "select.hover_face",
                json!({ "entity": entity, "index": index }),
                cx,
            ),
            None => self.call("select.hover", json!({ "x": x, "y": y }), cx),
        };
        cx.notify();
    }

    fn wheel(&mut self, event: &ScrollWheelEvent, _window: &mut Window, cx: &mut Context<Self>) {
        // A wheel notch is about a tenth of the distance; pixels are finer.
        let lines = match event.delta {
            ScrollDelta::Lines(lines) => lines.y,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / 40.0,
        };
        if lines == 0.0 {
            return;
        }
        let factor = (lines * 0.12).exp();
        let params = match self.viewport_point(event.position, cx) {
            Some((x, y)) => json!({ "factor": factor, "x": x, "y": y }),
            None => json!({ "factor": factor }),
        };
        let _ = self.call("view.zoom", params, cx);
        cx.notify();
    }

    fn drawn_entity_ids(&self) -> Vec<String> {
        self.scene()
            .iter()
            .filter(|entity| crate::gpu::drawn(entity))
            .map(|entity| entity.id.to_string())
            .collect()
    }

    pub(super) fn resolve_diagnostic_entities(&self, query: &str) -> Vec<String> {
        let drawn = self.drawn_entity_ids();
        let mut resolved = Vec::new();
        let matches_token = |id: &str, tok: &str| -> bool {
            !tok.is_empty()
                && (id == tok
                    || id.starts_with(&format!("{tok}/"))
                    || id.split('/').next() == Some(tok))
        };
        let mut push_matching = |tok: &str, also_trailing: bool| {
            let leaf = tok.rsplit('/').next().unwrap_or(tok);
            for id in &drawn {
                let matched = matches_token(id, tok)
                    || (also_trailing
                        && !leaf.is_empty()
                        && (matches_token(id, leaf) || id.rsplit('/').next() == Some(leaf)));
                if matched && !resolved.contains(id) {
                    resolved.push(id.clone());
                }
            }
        };
        if let Some((left, right)) = query.split_once(" ↔ ") {
            for part in [left, right] {
                let trimmed = part.trim().split('#').next().unwrap_or("").trim();
                push_matching(trimmed, true);
            }
        } else {
            push_matching(query.trim(), false);
        }
        resolved
    }

    pub(super) fn resolve_refusal_entities(&self, message: &str) -> Vec<String> {
        let drawn = self.drawn_entity_ids();
        let scan_text = match message.split_once(": ") {
            Some((prefix, rest))
                if prefix.contains('.') && !prefix.chars().any(char::is_whitespace) =>
            {
                rest
            }
            _ => message,
        };
        let mut matches = Vec::new();
        for id in &drawn {
            if contains_entity_token(scan_text, id) && !matches.contains(id) {
                matches.push(id.clone());
            }
        }
        if !matches.is_empty() {
            return matches;
        }
        if self
            .session
            .pending()
            .is_some_and(|pending| pending.error.as_deref() == Some(message))
            && drawn.iter().any(|id| id == crate::session::PENDING_ID)
        {
            matches.push(crate::session::PENDING_ID.to_owned());
            return matches;
        }
        if let Some(task) = self.task.as_ref() {
            for candidate in extract_entity_params(&task.params) {
                if drawn.contains(&candidate) && !matches.contains(&candidate) {
                    matches.push(candidate);
                }
            }
            if !matches.is_empty() {
                return matches;
            }
        }
        if self
            .last_outcome
            .as_ref()
            .is_some_and(|outcome| matches!(outcome, Outcome::Refused(text) if text == message))
            || self
                .active_refusal_display()
                .is_some_and(|(_, active_msg)| active_msg == message)
        {
            for candidate in &self.last_refusal_targets {
                if drawn.contains(candidate) && !matches.contains(candidate) {
                    matches.push(candidate.clone());
                }
            }
            if !matches.is_empty() {
                return matches;
            }
        }
        for candidate in self.session.selected_feature_ids() {
            if drawn.contains(&candidate) && !matches.contains(&candidate) {
                matches.push(candidate);
            }
        }
        matches
    }

    fn passive_finding_entities(&self) -> Vec<String> {
        if self.findings_dismissed {
            return Vec::new();
        }
        let Some(project) = self.session.design() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for finding in &project.findings {
            if finding.outcome == "ok" {
                continue;
            }
            for id in self.resolve_diagnostic_entities(&finding.entity) {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
        }
        out
    }

    pub(super) fn active_diagnostic_entities(&self) -> Vec<String> {
        let drawn = self.drawn_entity_ids();
        let design = self.session.design();
        let mut out = Vec::new();
        let mut push_unique = |id: String| {
            if drawn.contains(&id) && !out.contains(&id) {
                out.push(id);
            }
        };
        for id in &self.diagnostic_hover {
            push_unique(id.clone());
        }
        for id in &self.diagnostic_focus {
            if let Some(project) = design {
                let matching: Vec<_> = project
                    .findings
                    .iter()
                    .filter(|finding| {
                        self.resolve_diagnostic_entities(&finding.entity)
                            .contains(id)
                    })
                    .collect();
                if !matching.is_empty() && matching.iter().all(|finding| finding.outcome == "ok") {
                    continue;
                }
            }
            push_unique(id.clone());
        }
        if let Some((card, message)) = self.active_refusal_display() {
            for id in card.targets {
                push_unique(id);
            }
            for id in self.resolve_refusal_entities(&message) {
                push_unique(id);
            }
        }
        out
    }

    /// Scene entity IDs currently receiving diagnostic warning highlighting.
    pub fn diagnostic_highlight_ids(&self) -> Vec<String> {
        let mut ids = self.active_diagnostic_entities();
        for id in self.passive_finding_entities() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    }

    /// Scene entity IDs highlighted in 3D red for interfering bodies (`doc.fit`,
    /// `observe.clash`, and active `design` `"interference"` findings).
    pub(super) fn interference_highlight_entities(&self) -> Vec<String> {
        let drawn = self.drawn_entity_ids();
        let mut out = Vec::new();
        let mut push_unique = |id: String| {
            if drawn.contains(&id) && !out.contains(&id) {
                out.push(id);
            }
        };
        for id in self.session.interfering_entities() {
            push_unique(id);
        }
        if let Some(sweep) = self.kinematic_sweep.as_ref() {
            for pair in &sweep.colliding_pairs {
                for id in self.resolve_diagnostic_entities(&pair.a) {
                    push_unique(id);
                }
                for id in self.resolve_diagnostic_entities(&pair.b) {
                    push_unique(id);
                }
            }
        }
        if !self.findings_dismissed
            && let Some(project) = self.session.design()
        {
            for finding in &project.findings {
                if finding.subject == "interference" && finding.outcome != "ok" {
                    for id in self.resolve_diagnostic_entities(&finding.entity) {
                        push_unique(id);
                    }
                }
            }
        }
        out
    }

    /// Public accessor for interfering entity IDs receiving 3D red highlighting.
    pub fn interference_highlight_ids(&self) -> Vec<String> {
        self.interference_highlight_entities()
    }

    pub(super) fn apply_patch_preview_to_scene(&self, scene: &mut Vec<SceneEntity>) {
        let Some(patch) = &self.pending_patch else {
            return;
        };
        for entity in scene.iter_mut() {
            let id = entity.id.to_string();
            if patch.hidden_sources.iter().any(|hidden| hidden == &id) {
                entity.visible = false;
            }
        }
        scene.extend(patch.added_entities.iter().cloned());
        scene.extend(patch.modified_entities.iter().cloned());
    }

    pub(super) fn build_pending_patch_review(
        &self,
        path: String,
        review: crate::session::builtin::PatchReview,
    ) -> PendingPatchReview {
        let proposed_doc = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| cadio_model::Document::parse(&text).ok());
        let replayed = proposed_doc
            .as_ref()
            .and_then(|doc| crate::session::program::replay(&self.registry, doc).ok());

        let mut record_to_entity = BTreeMap::new();
        let insert_record_mapping =
            |record: &cadio_model::Record, dest: &mut BTreeMap<String, String>| {
                if let Some(created) = record.resolved.get("created")
                    && created.len() == 1
                {
                    dest.insert(record.id.clone(), created[0].clone());
                } else if let Some(target) = record.resolved.get("target")
                    && target.len() == 1
                {
                    dest.entry(record.id.clone())
                        .or_insert_with(|| target[0].clone());
                } else {
                    let extracted = extract_entity_params(&record.params);
                    if extracted.len() == 1 {
                        dest.entry(record.id.clone())
                            .or_insert_with(|| extracted[0].clone());
                    }
                }
            };
        for record in &crate::session::program::save(&self.session).program {
            insert_record_mapping(record, &mut record_to_entity);
        }
        if let Some(doc) = proposed_doc.as_ref() {
            for record in &doc.program {
                insert_record_mapping(record, &mut record_to_entity);
            }
        }
        if let Some(replayed_session) = replayed.as_ref() {
            for record in &crate::session::program::save(replayed_session).program {
                insert_record_mapping(record, &mut record_to_entity);
            }
        }

        let mut added_entities = Vec::new();
        let mut modified_entities = Vec::new();
        let mut hidden_sources = Vec::new();
        let mut added_ids = Vec::new();
        let mut removed_ids = Vec::new();
        let mut modified_ids = Vec::new();
        let mut removed_wireframes = Vec::new();

        if let Some(replayed_session) = replayed.as_ref() {
            let base_features: BTreeMap<String, &crate::session::Feature> = self
                .session
                .features()
                .iter()
                .map(|feature| (feature.id.clone(), feature))
                .collect();
            let proposed_features: BTreeMap<String, &crate::session::Feature> = replayed_session
                .features()
                .iter()
                .map(|feature| (feature.id.clone(), feature))
                .collect();
            let base_scene = self.session.scene();
            let proposed_scene = replayed_session.scene();

            for feature in replayed_session.features() {
                if feature.suppressed || feature.hidden {
                    continue;
                }
                let proposed_ent = proposed_scene
                    .iter()
                    .find(|entity| entity.visible && entity.id.to_string() == feature.id)
                    .cloned();
                match base_features.get(&feature.id) {
                    None => {
                        added_ids.push(feature.id.clone());
                        if let Some(mut ent) = proposed_ent {
                            ent.id = cadio_viewer::EntityId::new(&format!(
                                "{PATCH_ADDED_PREFIX}{}",
                                feature.id
                            ));
                            ent.emphasis = Emphasis::Preselected;
                            added_entities.push(ent);
                        }
                    }
                    Some(old) if old.suppressed || old.hidden => {
                        added_ids.push(feature.id.clone());
                        if let Some(mut ent) = proposed_ent {
                            ent.id = cadio_viewer::EntityId::new(&format!(
                                "{PATCH_ADDED_PREFIX}{}",
                                feature.id
                            ));
                            ent.emphasis = Emphasis::Preselected;
                            added_entities.push(ent);
                        }
                    }
                    Some(old) if *old != feature => {
                        modified_ids.push(feature.id.clone());
                        hidden_sources.push(feature.id.clone());
                        if let Some(mut ent) = proposed_ent {
                            ent.id = cadio_viewer::EntityId::new(&format!(
                                "{PATCH_MODIFIED_PREFIX}{}",
                                feature.id
                            ));
                            ent.emphasis = Emphasis::Preselected;
                            modified_entities.push(ent);
                        }
                    }
                    Some(_) => {}
                }
            }

            for old in self.session.features() {
                if old.suppressed || old.hidden {
                    continue;
                }
                let removed = match proposed_features.get(&old.id) {
                    None => true,
                    Some(next) => next.suppressed || next.hidden,
                };
                if removed {
                    removed_ids.push(old.id.clone());
                    if let Some(base_ent) = base_scene
                        .iter()
                        .find(|entity| entity.visible && entity.id.to_string() == old.id)
                    {
                        removed_wireframes.extend(base_ent.edge_rings());
                    }
                }
            }
        } else {
            for change in &review.changes {
                match change.kind.as_str() {
                    "added" if !added_ids.contains(&change.entity) => {
                        added_ids.push(change.entity.clone());
                    }
                    "removed" if !removed_ids.contains(&change.entity) => {
                        removed_ids.push(change.entity.clone());
                    }
                    "changed" if !modified_ids.contains(&change.entity) => {
                        modified_ids.push(change.entity.clone());
                    }
                    _ => {}
                }
            }
        }

        PendingPatchReview {
            path,
            base_revision: review.base_revision,
            base_digest: review.base_digest.clone(),
            review,
            added_entities,
            modified_entities,
            hidden_sources,
            added_ids,
            removed_ids,
            modified_ids,
            removed_wireframes,
            record_to_entity,
        }
    }

    fn push_patch_diff_highlights(
        &self,
        out: &mut Vec<crate::gpu::Highlight>,
        entity_index: &dyn Fn(&str) -> Option<u32>,
        t: &Tokens,
    ) {
        let Some(patch) = &self.pending_patch else {
            return;
        };
        let mut push = |item: crate::gpu::Highlight| {
            if out.len() < crate::gpu::MAX_HIGHLIGHTS {
                out.push(item);
            }
        };
        for id in &patch.added_ids {
            let preview_id = format!("{PATCH_ADDED_PREFIX}{id}");
            if let Some(entity) = entity_index(&preview_id) {
                push(crate::gpu::Highlight {
                    kind: crate::gpu::HighlightKind::Entity,
                    entity,
                    index: 0,
                    rgba: crate::gpu::linear(t.ok.r, t.ok.g, t.ok.b, 0.34),
                });
            }
        }
        for id in &patch.removed_ids {
            if let Some(entity) = entity_index(id) {
                push(crate::gpu::Highlight {
                    kind: crate::gpu::HighlightKind::Entity,
                    entity,
                    index: 0,
                    rgba: crate::gpu::linear(t.axis_x.r, t.axis_x.g, t.axis_x.b, 0.28),
                });
            }
        }
        for id in &patch.modified_ids {
            let preview_id = format!("{PATCH_MODIFIED_PREFIX}{id}");
            if let Some(entity) = entity_index(&preview_id) {
                push(crate::gpu::Highlight {
                    kind: crate::gpu::HighlightKind::Entity,
                    entity,
                    index: 0,
                    rgba: crate::gpu::linear(t.warning.r, t.warning.g, t.warning.b, 0.34),
                });
            }
        }
    }

    /// Highlight descriptors ordered by priority for the GPU viewport pass.
    pub fn viewport_highlights(&self) -> Vec<crate::gpu::Highlight> {
        let tokens = theme::tokens(self.dark);
        let drawn = self.drawn_entity_ids();
        let entity_index = |id: &str| -> Option<u32> {
            drawn
                .iter()
                .position(|candidate| candidate == id)
                .map(|idx| idx as u32)
        };
        let interference_red = tokens.axis_x;
        let warning = tokens.warning;
        let accent = tokens.accent;
        let mut highlights = Vec::new();
        let push = |out: &mut Vec<crate::gpu::Highlight>, item: crate::gpu::Highlight| {
            if out.len() < crate::gpu::MAX_HIGHLIGHTS {
                out.push(item);
            }
        };

        // 0. 3D red interference highlights take top precedence over neutral/selection/passive washes.
        let interference = self.interference_highlight_entities();
        for id in &interference {
            if let Some(entity) = entity_index(id) {
                push(
                    &mut highlights,
                    crate::gpu::Highlight {
                        kind: crate::gpu::HighlightKind::Entity,
                        entity,
                        index: 0,
                        rgba: crate::gpu::linear(
                            interference_red.r,
                            interference_red.g,
                            interference_red.b,
                            0.45,
                        ),
                    },
                );
            }
        }

        // 1. Active diagnostic warnings take precedence even over selected entities.
        let source_conflicts = self.source_preview_refused_conflicts();
        for id in self.active_diagnostic_entities() {
            if interference.contains(&id) || source_conflicts.contains(&id) {
                continue;
            }
            if let Some(entity) = entity_index(&id) {
                push(
                    &mut highlights,
                    crate::gpu::Highlight {
                        kind: crate::gpu::HighlightKind::Entity,
                        entity,
                        index: 0,
                        rgba: crate::gpu::linear(warning.r, warning.g, warning.b, 0.42),
                    },
                );
            }
        }

        // 1b & 1c. Live task/source preview refusal conflicts, preview meshes, and 3D patch diff overlays.
        self.push_task_preview_highlights(&mut highlights, &entity_index, &tokens, true);
        self.push_patch_diff_highlights(&mut highlights, &entity_index, &tokens);

        // 2. Hover preselection (source-line hover bodies + pointer preselect).
        for id in &self.source_hover_entities {
            if let Some(entity) = entity_index(id) {
                push(
                    &mut highlights,
                    crate::gpu::Highlight {
                        kind: crate::gpu::HighlightKind::Entity,
                        entity,
                        index: 0,
                        rgba: crate::gpu::linear(accent.r, accent.g, accent.b, 0.26),
                    },
                );
            }
        }
        let selection = self.session.view().selection();
        let push_pick = |out: &mut Vec<crate::gpu::Highlight>,
                         pick: &cadio_viewer::Pick,
                         face_alpha: f32,
                         edge_alpha: f32| {
            let Some(entity) = entity_index(&pick.entity.to_string()) else {
                return;
            };
            let (kind, alpha) = match pick.kind {
                PickKind::Face => (crate::gpu::HighlightKind::Face, face_alpha),
                PickKind::Edge => (crate::gpu::HighlightKind::Edge, edge_alpha),
            };
            push(
                out,
                crate::gpu::Highlight {
                    kind,
                    entity,
                    index: pick.index as u32,
                    rgba: crate::gpu::linear(accent.r, accent.g, accent.b, alpha),
                },
            );
        };
        if let Some(preselect) = selection.preselect()
            && !self
                .source_hover_entities
                .iter()
                .any(|id| id == &preselect.entity.to_string())
        {
            push_pick(&mut highlights, preselect, 0.26, 0.90);
        }

        // 3. Every committed selection pick, plus semantic slot role accents.
        for pick in selection.picks() {
            push_pick(&mut highlights, pick, 0.38, 0.95);
        }
        self.push_task_preview_highlights(&mut highlights, &entity_index, &tokens, false);

        // 4. Passive failing design findings.
        for id in self.passive_finding_entities() {
            if interference.contains(&id) {
                continue;
            }
            if let Some(entity) = entity_index(&id) {
                push(
                    &mut highlights,
                    crate::gpu::Highlight {
                        kind: crate::gpu::HighlightKind::Entity,
                        entity,
                        index: 0,
                        rgba: crate::gpu::linear(warning.r, warning.g, warning.b, 0.26),
                    },
                );
            }
        }

        highlights
    }

    /// The viewport drawn on the GPU, as pixels and their size.
    ///
    /// Separate from the paint path so a test can look at the frame without a desktop:
    /// the numbers a screenshot would show are then an assertion instead of a picture.
    ///
    /// The size is the one the canvas painted, so the frame, the camera's viewport, the GPU
    /// target and the image element are one rectangle. They were two for a while, and a body
    /// landed at 20 % of the width where the picker measured its centre.
    /// The size a frame would be drawn at, without drawing it: a test asks whether the camera can
    /// produce one at all.
    #[doc(hidden)]
    pub fn clone_gpu_frame_size(&self) -> Option<(u32, u32)> {
        let (_, _, width, height) = self.gpu_size()?;
        self.gpu_matrix((width, height))?;
        Some((width, height))
    }

    pub fn gpu_frame(&mut self) -> Option<(Vec<u8>, (u32, u32))> {
        let size = self.gpu_prepare()?;
        self.sync_gpu_render_state();
        let matrix = self.gpu_matrix(size)?;
        let gpu = self.gpu.as_mut()?;
        let mesh = &gpu.uploaded.as_ref()?.1;
        Some((gpu.renderer.render(mesh, matrix), size))
    }

    /// Number of GPU identity passes executed by the current renderer.
    #[doc(hidden)]
    pub fn gpu_pick_passes(&self) -> u64 {
        self.gpu
            .as_ref()
            .map(|gpu| gpu.renderer.pick_passes())
            .unwrap_or(0)
    }

    /// Whether clicking takes faces at all: the selection filter is the person's choice, and
    /// an edge-only filter means the identity pass has nothing to say.
    pub(super) fn takes_faces(&self) -> bool {
        self.session
            .view()
            .selection()
            .filter()
            .allows(PickKind::Face)
    }

    /// An edge under the pointer, if the picker sees one there.
    pub(super) fn edge_under(&self, x: f32, y: f32) -> Option<cadio_viewer::Pick> {
        self.session
            .pick_at(x, y)
            .filter(|pick| pick.kind == PickKind::Edge)
    }

    /// How many line segments the GPU mesh carries, for a test of the edge pass.
    pub fn gpu_edge_segments(&mut self) -> u32 {
        let _ = self.gpu_prepare();
        self.gpu
            .as_ref()
            .and_then(|gpu| gpu.uploaded.as_ref().map(|(_, mesh)| mesh))
            .map(|mesh| mesh.edge_segments())
            .unwrap_or(0)
    }

    /// The body and face under a pointer position, by identity.
    ///
    /// The identity pass renders one integer per pixel and reads back the one under the
    /// pointer, so this answers for the face a person sees rather than the nearest triangle.
    /// `None` means the pointer is on the background; the caller decides what that means, and
    /// falls back to the CPU picker, which also knows about edges.
    pub fn gpu_pick(&mut self, x: f32, y: f32) -> Option<(String, usize)> {
        let section_plane = self.session.view().section().clip_plane_equation();
        let size = self.gpu_prepare()?;
        let matrix = self.gpu_matrix(size)?;
        let gpu = self.gpu.as_mut()?;
        gpu.renderer.set_section_plane(section_plane);
        let mesh = &gpu.uploaded.as_ref()?.1;
        if x < 0.0 || y < 0.0 {
            return None;
        }
        // The pointer is in logical pixels and the identity target is in device pixels.
        let scale = self.scale.get();
        let (entity, face) =
            gpu.renderer
                .pick(mesh, matrix, (x * scale) as u32, (y * scale) as u32)?;
        Some((gpu.ids.get(entity as usize)?.clone(), face as usize))
    }

    /// Bring the renderer, its size and the uploaded mesh up to date; answer the size.
    /// The target's size in device pixels, which is what the renderer works in.
    fn gpu_size(&self) -> Option<(f32, f32, u32, u32)> {
        let (width, height) = self.painted.get();
        if width < 8.0 || height < 8.0 {
            return None;
        }
        let scale = self.scale.get();
        Some((
            width,
            height,
            (width * scale).round().max(8.0) as u32,
            (height * scale).round().max(8.0) as u32,
        ))
    }

    fn gpu_scene_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.session.revision().hash(&mut hasher);
        self.session.rollback().hash(&mut hasher);
        let features = self.session.features();
        features.len().hash(&mut hasher);
        for feature in features {
            feature.id.hash(&mut hasher);
            feature.suppressed.hash(&mut hasher);
            feature.hidden.hash(&mut hasher);
            feature.geometry.hash(&mut hasher);
            feature.size.to_bits().hash(&mut hasher);
            feature.placement.x.to_bits().hash(&mut hasher);
            feature.placement.y.to_bits().hash(&mut hasher);
            feature.placement.z.to_bits().hash(&mut hasher);
            feature.placement.spin.to_bits().hash(&mut hasher);
            feature.placement.tilt.to_bits().hash(&mut hasher);
            feature.placement.roll.to_bits().hash(&mut hasher);
            feature
                .body
                .as_ref()
                .map(|body| std::sync::Arc::as_ptr(body) as usize)
                .hash(&mut hasher);
        }
        if let Some(pending) = self.session.pending() {
            true.hash(&mut hasher);
            pending.command.hash(&mut hasher);
            pending.params.to_string().hash(&mut hasher);
            pending
                .body
                .as_ref()
                .map(|body| std::sync::Arc::as_ptr(body) as usize)
                .hash(&mut hasher);
        } else {
            false.hash(&mut hasher);
        }
        self.task_preview.generation.hash(&mut hasher);
        self.mate_preview_generation.hash(&mut hasher);
        self.patch_generation.hash(&mut hasher);
        if let Some(patch) = &self.pending_patch {
            true.hash(&mut hasher);
            patch.review.digest.hash(&mut hasher);
            patch.added_ids.hash(&mut hasher);
            patch.removed_ids.hash(&mut hasher);
            patch.modified_ids.hash(&mut hasher);
        } else {
            false.hash(&mut hasher);
        }
        self.session.view().isolated().hash(&mut hasher);
        let explode = if self.session.view().explode() == 0.0 {
            0.0_f32
        } else {
            self.session.view().explode()
        };
        explode.to_bits().hash(&mut hasher);
        hasher.finish()
    }

    fn gpu_prepare(&mut self) -> Option<(u32, u32)> {
        let (_, _, width, height) = self.gpu_size()?;
        let size = (width, height);
        if self.gpu.is_none() {
            self.gpu = crate::gpu::Renderer::new(size.0, size.1).map(|renderer| GpuView {
                renderer,
                size,
                ids: Vec::new(),
                uploaded: None,
                segments: 0,
                edge_segments: 0,
                image: None,
            });
        }
        let scene_key = self.gpu_scene_key();
        let scene = self.scene();
        let gpu = self.gpu.as_mut()?;
        gpu.renderer.set_line_scale(self.scale.get());
        if gpu.size != size {
            gpu.renderer = crate::gpu::Renderer::new(size.0, size.1)?;
            gpu.renderer.set_line_scale(self.scale.get());
            gpu.size = size;
            gpu.uploaded = None;
        }
        let camera = *self.session.view().camera();
        let viewport = cadio_viewer::Viewport::new(size.0 as f32, size.1 as f32);
        let density = crate::gpu::Renderer::density(&scene, &camera, viewport);
        let edge_density = crate::gpu::Renderer::edge_density(&scene, &camera, viewport);
        let fineness = gpu.segments != density || gpu.edge_segments != edge_density;
        if gpu.uploaded.as_ref().map(|(key, _)| *key) != Some(scene_key) || fineness {
            // The same rule the mesh numbers by, not "every entity": a suppressed source sits
            // in the scene and would shift every answer after it, so a click on the result of
            // a boolean would name a body nobody can see.
            gpu.ids = scene
                .iter()
                .filter(|entity| crate::gpu::drawn(entity))
                .map(|entity| entity.id.to_string())
                .collect();
            gpu.uploaded = Some((scene_key, gpu.renderer.upload(&scene, &camera, viewport)));
            gpu.segments = density;
            gpu.edge_segments = edge_density;
        }
        // The renderer's own size: an adapter that clamps the target answers a smaller frame than it was
        // asked for, and the matrix and the image must both use the size the frame really has.
        Some(gpu.renderer.size())
    }

    pub(super) fn sync_gpu_render_state(&mut self) {
        if self.gpu.is_none() {
            return;
        }
        let tokens = theme::tokens(self.dark);
        let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
        // A wireframe has no faces to read the edges against: they are drawn over the sheet, so
        // they take the ink colour. In the shaded modes the edges sit on the body and the body's
        // own edge token is what reads against it.
        let display = self.session.view().display();
        let edge = if display.paints_faces() {
            tokens.body_edge
        } else {
            tokens.ink
        };
        let highlights = self.viewport_highlights();
        let section = self.session.view().section();
        let section_plane = section.clip_plane_equation();
        let material = match self.session.view().material() {
            crate::session::MaterialPreset::Clay => crate::gpu::MaterialPreset::Clay,
            crate::session::MaterialPreset::Aluminum => crate::gpu::MaterialPreset::Aluminum,
            crate::session::MaterialPreset::Slate => crate::gpu::MaterialPreset::Slate,
            crate::session::MaterialPreset::Acrylic => crate::gpu::MaterialPreset::Acrylic,
        };
        let eye = self.session.view().camera().eye();
        let ground_shadow = display.paints_faces() && !display.see_through() && !section.enabled;
        let (pw, ph) = self.painted.get();
        let viewport = if pw >= 8.0 && ph >= 8.0 {
            cadio_viewer::Viewport::new(pw, ph)
        } else {
            self.session.view().viewport()
        };
        let gizmos = self.gpu_gizmo_primitives(viewport, &tokens);
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.renderer
                .set_edge_colour((byte(edge.r), byte(edge.g), byte(edge.b)));
            gpu.renderer.set_ghost(display.see_through());
            gpu.renderer
                .set_parts(display.paints_faces(), display.paints_edges());
            gpu.renderer.set_material(material);
            gpu.renderer.set_camera_eye([eye.x, eye.y, eye.z]);
            gpu.renderer.set_ground_shadow(ground_shadow);
            gpu.renderer.set_highlights(&highlights);
            gpu.renderer.set_section_plane(section_plane);
            gpu.renderer.set_gizmos(&gizmos);
        }
    }

    /// The matrix both paths use: the camera's, at the size the canvas painted.
    fn gpu_matrix(&self, size: (u32, u32)) -> Option<[[f32; 4]; 4]> {
        let camera = self.session.view().camera();
        camera.view_projection(cadio_viewer::Viewport::new(size.0 as f32, size.1 as f32))
    }

    /// Draw the viewport on the GPU, when this machine has one.
    ///
    /// Unconditional now: the frame and the pointer measure the same rectangle, and a test
    /// checks it (`the_gpu_frame_and_the_cpu_frame_cover_the_same_body`). Without an adapter
    /// the canvas keeps the CPU picture, which is the fallback rather than the plan.
    pub(super) fn render_gpu(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        // The canvas reports its size *during* the paint, so the frame drawn here is rendered at
        // the size of the last one. `gpu_prepare` recreates the renderer when that size changes,
        // and one frame after a resize may be stretched — which is invisible next to what the
        // guard this replaces did: it returned *before* preparing, so `gpu.size` could never
        // catch up and the window fell back to the CPU picture for good. Every screenshot of the
        // "GPU viewport" before this commit was the CPU's.
        // Prepare first: the identity list is what turns a pick into the number the shader
        // compares against, and it only exists once the mesh is uploaded. The colours must also
        // be set *before* the frame is drawn: a hover repaints once, so a highlight set after
        // the draw would arrive a frame late and never be seen.
        // The picture is made once per frame and painted from the window's sprite atlas, which keeps
        // a texture per image id for as long as the window lives. So the picture this one replaces has
        // to be *taken back out*, not merely dropped from Rust: dropping the `Arc` frees the pixels
        // and leaves the texture in the atlas, and since every frame is a new image id that was one
        // stuck texture per repaint — measured at ten repaints, ten live textures.
        let drawn = self.gpu_frame();
        let previous = {
            let gpu = self.gpu.as_mut();
            match drawn {
                Some((pixels, size)) => gpu.and_then(|gpu| {
                    std::mem::replace(&mut gpu.image, crate::gpu::image_from(pixels, size))
                }),
                // The GPU path declined this frame, so the canvas draws the CPU picture instead and
                // the last GPU frame is no longer painted anywhere: take it back too.
                None => gpu.and_then(|gpu| gpu.image.take()),
            }
        };
        if let Some(previous) = previous {
            // Dropped *after* the swap, so the image being painted this frame is never the one
            // released, and before this frame is painted, so its own texture is created by the paint.
            let _ = window.drop_image(previous);
        }
    }

    /// The compass shows where the world axes currently point, and taking one
    /// of them is a command like any other.
    fn compass(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let camera = *self.session.view().camera();
        let (sin_yaw, cos_yaw) = camera.yaw().sin_cos();
        let (sin_pitch, cos_pitch) = camera.pitch().sin_cos();
        let to_eye = Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw);
        let forward = to_eye * -1.0;
        let right = Vec3::new(cos_yaw, 0.0, -sin_yaw);
        let up = to_eye.cross(right);

        const CARD_W: f32 = 88.0;
        const CARD_H: f32 = 76.0;
        const CENTER_X: f32 = CARD_W * 0.5;
        const CENTER_Y: f32 = CARD_H * 0.5;
        const CUBE_RADIUS: f32 = 13.5;
        const SPOKE: f32 = 24.0;
        const DOT: f32 = 14.0;

        let face_fill = Rgba { a: 0.30, ..t.chip };
        let back_edge_color = t.rule;
        let front_edge_color = t.dim;
        let axis_colors = [
            (
                Vec3::new(1.0, 0.0, 0.0),
                if Vec3::new(1.0, 0.0, 0.0).dot(forward) > 0.05 {
                    t.muted
                } else {
                    t.axis_x
                },
            ),
            (
                Vec3::new(0.0, 1.0, 0.0),
                if Vec3::new(0.0, 1.0, 0.0).dot(forward) > 0.05 {
                    t.muted
                } else {
                    t.axis_y
                },
            ),
            (
                Vec3::new(0.0, 0.0, 1.0),
                if Vec3::new(0.0, 0.0, 1.0).dot(forward) > 0.05 {
                    t.muted
                } else {
                    t.axis_z
                },
            ),
        ];

        let cube_canvas = canvas(
            move |bounds, _window, _cx| bounds,
            move |_bounds, bounds, window, _cx| {
                let cx_pt = bounds.origin.x + px(CENTER_X);
                let cy_pt = bounds.origin.y + px(CENTER_Y);
                let project_cube = |p: Vec3| {
                    gpui_kit::point(
                        cx_pt + px(p.dot(right) * CUBE_RADIUS),
                        cy_pt - px(p.dot(up) * CUBE_RADIUS),
                    )
                };

                let corners: [Vec3; 8] = std::array::from_fn(|i| {
                    Vec3::new(
                        if i & 1 != 0 { 1.0 } else { -1.0 },
                        if i & 2 != 0 { 1.0 } else { -1.0 },
                        if i & 4 != 0 { 1.0 } else { -1.0 },
                    )
                });
                let projected: Vec<Point<Pixels>> =
                    corners.iter().copied().map(project_cube).collect();

                let faces: [([usize; 4], Vec3); 6] = [
                    ([1, 3, 7, 5], Vec3::new(1.0, 0.0, 0.0)),
                    ([0, 4, 6, 2], Vec3::new(-1.0, 0.0, 0.0)),
                    ([2, 6, 7, 3], Vec3::new(0.0, 1.0, 0.0)),
                    ([0, 1, 5, 4], Vec3::new(0.0, -1.0, 0.0)),
                    ([4, 5, 7, 6], Vec3::new(0.0, 0.0, 1.0)),
                    ([0, 2, 3, 1], Vec3::new(0.0, 0.0, -1.0)),
                ];
                let face_front: [bool; 6] =
                    std::array::from_fn(|idx| faces[idx].1.dot(forward) < 0.0);

                // Back-to-front ordering by average vertex depth along `forward`.
                let mut face_order: Vec<(usize, f32)> = (0..6)
                    .map(|idx| {
                        let avg_depth = faces[idx]
                            .0
                            .iter()
                            .map(|&v| corners[v].dot(forward))
                            .sum::<f32>()
                            * 0.25;
                        (idx, avg_depth)
                    })
                    .collect();
                face_order.sort_by(|a, b| b.1.total_cmp(&a.1));

                let edges: [(usize, usize, usize, usize); 12] = [
                    (0, 1, 3, 5),
                    (2, 3, 2, 5),
                    (4, 5, 3, 4),
                    (6, 7, 2, 4),
                    (0, 2, 1, 5),
                    (1, 3, 0, 5),
                    (4, 6, 1, 4),
                    (5, 7, 0, 4),
                    (0, 4, 1, 3),
                    (1, 5, 0, 3),
                    (2, 6, 1, 2),
                    (3, 7, 0, 2),
                ];

                let mut back_edges = PathBuilder::stroke(px(1.0));
                let mut front_edges = PathBuilder::stroke(px(1.25));
                for (a, b, fa, fb) in edges {
                    let is_front = face_front[fa] || face_front[fb];
                    let path = if is_front {
                        &mut front_edges
                    } else {
                        &mut back_edges
                    };
                    path.move_to(projected[a]);
                    path.line_to(projected[b]);
                }
                if let Ok(path) = back_edges.build() {
                    window.paint_path(path, back_edge_color);
                }

                for (face_idx, _) in face_order {
                    if !face_front[face_idx] {
                        continue;
                    }
                    let quad = faces[face_idx].0;
                    let mut fill_path = PathBuilder::fill();
                    fill_path.move_to(projected[quad[0]]);
                    for &corner_idx in &quad[1..] {
                        fill_path.line_to(projected[corner_idx]);
                    }
                    fill_path.close();
                    if let Ok(path) = fill_path.build() {
                        window.paint_path(path, face_fill);
                    }
                }

                if let Ok(path) = front_edges.build() {
                    window.paint_path(path, front_edge_color);
                }

                let origin_pt = gpui_kit::point(cx_pt, cy_pt);
                for (axis, color) in axis_colors {
                    let tip = gpui_kit::point(
                        cx_pt + px(axis.dot(right) * SPOKE),
                        cy_pt - px(axis.dot(up) * SPOKE),
                    );
                    let mut spoke = PathBuilder::stroke(px(1.5));
                    spoke.move_to(origin_pt);
                    spoke.line_to(tip);
                    if let Ok(path) = spoke.build() {
                        window.paint_path(path, color);
                    }
                }
            },
        )
        .size_full();

        let dot = |name: &'static str,
                   letter: &'static str,
                   axis: Vec3,
                   colour: Rgba,
                   view: &'static str| {
            let x = axis.dot(right);
            let y = -axis.dot(up);
            // An axis pointing away from the eye reads as a hollow chip.
            let away = axis.dot(forward) > 0.05;
            let left = (CENTER_X + x * SPOKE - DOT * 0.5).clamp(3.0, CARD_W - DOT - 3.0);
            let top = (CENTER_Y + y * SPOKE - DOT * 0.5).clamp(3.0, CARD_H - DOT - 3.0);
            // A compass axis is a named control like any other: pressing it by
            // name takes the same named view a click does.
            named_command(
                name,
                "view.named",
                json!({ "name": view }),
                div()
                    .id(name)
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .size(px(DOT))
                    .rounded_full()
                    .bg(if away { t.chip } else { colour })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if away { t.chip_ink } else { t.on_accent })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call("view.named", json!({ "name": view }), cx);
                        cx.notify();
                    }))
                    .child(letter),
            )
        };

        let mut strip = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(t.radius_card))
            .bg(t.card)
            .border_1()
            .border_color(t.card_border)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());

        for (name, label, view, named_view) in [
            (
                "compass:front",
                "F",
                "front",
                cadio_viewer::NamedView::Front,
            ),
            ("compass:top", "T", "top", cadio_viewer::NamedView::Top),
            (
                "compass:right",
                "R",
                "right",
                cadio_viewer::NamedView::Right,
            ),
            ("compass:iso", "Iso", "iso", cadio_viewer::NamedView::Iso),
        ] {
            let active = self.is_active_named_view(named_view);
            strip = strip.child(
                named_command(
                    name,
                    "view.named",
                    json!({ "name": view }),
                    div()
                        .id(name)
                        .w_full()
                        .px(px(2.))
                        .h(px(t.row_height))
                        .flex()
                        .items_center()
                        .justify_center()
                        .whitespace_nowrap()
                        .rounded(px(t.radius_chip))
                        .bg(if active { t.accent_soft } else { t.chip })
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if active { t.accent_ink } else { t.ink })
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.call("view.named", json!({ "name": view }), cx);
                            cx.notify();
                        }))
                        .child(label),
                )
                .flex_1(),
            );
        }

        named(
            "viewport:compass",
            div()
                .w(px(CARD_W))
                .flex()
                .flex_col()
                .items_stretch()
                .gap_1()
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(CARD_H))
                        .rounded(px(t.radius_card))
                        .bg(t.card)
                        .border_1()
                        .border_color(t.card_border)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .child(div().absolute().inset_0().child(cube_canvas))
                        .child(dot(
                            "compass:x",
                            "X",
                            Vec3::new(1.0, 0.0, 0.0),
                            t.axis_x,
                            "right",
                        ))
                        .child(dot(
                            "compass:y",
                            "Y",
                            Vec3::new(0.0, 1.0, 0.0),
                            t.axis_y,
                            "top",
                        ))
                        .child(dot(
                            "compass:z",
                            "Z",
                            Vec3::new(0.0, 0.0, 1.0),
                            t.axis_z,
                            "front",
                        )),
                )
                .child(strip),
        )
    }

    pub(super) fn estimated_viewport_width(&self, window: &Window) -> f32 {
        let win_w = f32::from(window.viewport_size().width);
        let side_panes = if self.text_open { 400.0 } else { 0.0 }
            + if self.bom_open { 220.0 } else { 0.0 }
            + if self.agent_open { 260.0 } else { 0.0 }
            + if self.session.design().is_some() {
                260.0
            } else {
                0.0
            }
            + if self.diff_open { 240.0 } else { 0.0 };
        let computed = win_w - self.browser_width - self.properties_width - 10.0 - side_panes;
        if computed >= 8.0 {
            computed
        } else {
            let painted_w = self.painted.get().0;
            if painted_w >= 8.0 {
                painted_w
            } else {
                self.session.view().viewport().width.max(818.0)
            }
        }
    }

    pub(super) fn viewport(
        &self,
        t: &Tokens,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let viewport_w = self.estimated_viewport_width(window);
        // While an outline is being drawn the viewport's click is the sketch's own: the
        // name says what pressing it does, which is the rule every control follows.
        let surface = if self.sketch.is_some() {
            "sketch:add"
        } else {
            "viewport"
        };
        let measure_overlay = if self.measure_open && self.sketch.is_none() {
            let report = self.session.measure_selection();
            match (report.anchor_a, report.anchor_b) {
                (Some(a), Some(b)) => {
                    Some((Vec3::new(a[0], a[1], a[2]), Vec3::new(b[0], b[1], b[2])))
                }
                _ => None,
            }
        } else {
            None
        };
        let tool_wireframes = match &self.task_preview.state {
            TaskPreviewState::Ready(data) if self.task.is_some() => data.tool_wireframes.clone(),
            _ => Vec::new(),
        };
        let (patch_added_ids, patch_removed_ids, patch_modified_ids, patch_removed_wireframes) =
            if let Some(patch) = &self.pending_patch {
                (
                    patch
                        .added_ids
                        .iter()
                        .map(|id| format!("{PATCH_ADDED_PREFIX}{id}"))
                        .collect(),
                    patch.removed_ids.clone(),
                    patch
                        .modified_ids
                        .iter()
                        .map(|id| format!("{PATCH_MODIFIED_PREFIX}{id}"))
                        .collect(),
                    patch.removed_wireframes.clone(),
                )
            } else {
                (Vec::new(), Vec::new(), Vec::new(), Vec::new())
            };
        let marquee = if self
            .drag
            .is_some_and(|drag| drag.mode == DragMode::Marquee && drag.moved)
            && let Some(m) = self.marquee
        {
            Some((m.start, m.current))
        } else {
            None
        };
        let gizmos = self.active_gizmo_handles();
        let gizmo_active = self.gizmo_drag.as_ref().map(|d| d.handle.name.clone());
        let gizmo_hover = self
            .gizmo_hover
            .clone()
            .or_else(|| self.gizmo_badge_hover.clone());
        let gizmo_sweep = self.gizmo_drag.as_ref().and_then(|d| {
            if d.handle.is_rotate {
                d.start_rad.map(|sr| {
                    (
                        d.handle.name.clone(),
                        sr,
                        (d.current_value - d.start_value).to_radians(),
                    )
                })
            } else {
                None
            }
        });
        let paint_2d_gizmos = self.gpu.is_none();
        pane(
            surface,
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .size_full()
                .overflow_hidden()
                // The sheet fills the pane out of the flow, so whatever is in the
                // flow — a start card, the picker — is centred by the layout
                // instead of by an absolute box, whose height is zero here.
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .bg(t.viewport)
                .id("viewport-surface")
                .on_mouse_down(MouseButton::Left, cx.listener(Self::begin_drag))
                .on_mouse_down(MouseButton::Middle, cx.listener(Self::begin_drag))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        this.open_viewport_menu_at(event, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_move(cx.listener(Self::drag_to))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::end_drag))
                .on_mouse_up(MouseButton::Middle, cx.listener(Self::end_drag))
                .on_scroll_wheel(cx.listener(Self::wheel))
                .child(
                    div().absolute().top_0().left_0().size_full().child(sheet(
                        t,
                        self.scene(),
                        *self.session.view().camera(),
                        Reported {
                            size: self.painted.clone(),
                            scale: self.scale.clone(),
                            pinned: self.scale_pinned.clone(),
                        },
                        self.session.view().selection().clone(),
                        SheetOptions {
                            grid: self.session.view().grid(),
                            style: self.session.view().display(),
                            sketch: self
                                .sketch
                                .as_ref()
                                .map(Sketch::preview)
                                .unwrap_or_default(),
                            sketch_hud: self.sketch.as_ref().map(Sketch::hud_data),
                            measure_overlay,
                            tool_wireframes,
                            marquee,
                            gizmos,
                            gizmo_active,
                            gizmo_hover,
                            gizmo_sweep,
                            paint_2d_gizmos,
                            gpu: self.gpu.as_ref().and_then(|gpu| gpu.image.clone()),
                            active_diagnostics: self.active_diagnostic_entities(),
                            passive_diagnostics: self.passive_finding_entities(),
                            interference_diagnostics: self.interference_highlight_entities(),
                            source_hover_entities: self.source_hover_entities.clone(),
                            source_refused_conflicts: self.source_preview_refused_conflicts(),
                            patch_added_ids,
                            patch_removed_ids,
                            patch_modified_ids,
                            patch_removed_wireframes,
                        },
                    )),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(t.gap))
                        .right(px(t.gap + 6.))
                        .child(self.compass(t, cx)),
                )
                .child(
                    div()
                        .absolute()
                        .bottom(px(t.gap))
                        .left(px(0.))
                        .right(px(0.))
                        .flex()
                        .justify_center()
                        .child(self.nav_bar(t, cx)),
                )
                .children(self.viewport_hud_stack(t, cx))
                .children(self.task_banner(t, viewport_w, cx))
                .children(self.patch_bar(t, viewport_w, cx))
                .children(self.marquee_badge(t))
                .children(self.gizmo_overlays(t, cx))
                .children(self.sketch_canvas_overlays(t, cx))
                .children(self.sketch_bar(t, viewport_w, cx))
                .children(self.start_surface(t, cx))
                .children(self.recovery_bar(t, cx))
                .children(self.picker_overlay(t, cx))
                .child(
                    div()
                        .absolute()
                        .bottom(px(t.gap))
                        .left(px(t.gap))
                        .text_size(px(t.text_micro))
                        .text_color(t.muted)
                        .child(if let Some(pending) = self.session.pending() {
                            match pending.error.as_deref() {
                                Some(error) => format!("cannot build: {error}"),
                                None => {
                                    let size = pending
                                        .params
                                        .get("above")
                                        .or_else(|| pending.params.get("height"))
                                        .and_then(|value| value.as_f64())
                                        .unwrap_or(0.0);
                                    format!("preview · {size:.2} · not in the document yet")
                                }
                            }
                        } else if self.session.features().is_empty() {
                            "empty document · nothing built yet".to_owned()
                        } else {
                            let count = self.session.features().len();
                            let bodies = if count == 1 { "body" } else { "bodies" };
                            match self.session.source() {
                                Source::Empty => format!("no geometry yet · {count} {bodies}"),
                                Source::Kernel => {
                                    format!("kernel geometry · {count} {bodies}")
                                }
                                Source::Fixture => format!(
                                    "fixture geometry · {count} {bodies} · not a modelled solid"
                                ),
                                Source::Mixed => {
                                    format!("kernel + fixture · {count} {bodies}")
                                }
                            }
                        }),
                ),
        )
    }

    fn marquee_badge(&self, t: &Tokens) -> Option<AnyElement> {
        if !self
            .drag
            .is_some_and(|drag| drag.mode == DragMode::Marquee && drag.moved)
        {
            return None;
        }
        let m = self.marquee?;
        let x0 = m.start.x;
        let (x1, y1) = (m.current.x, m.current.y);
        let window_mode = x1 >= x0;
        let label = if window_mode { "Window" } else { "Crossing" };
        let accent = if window_mode { t.accent } else { t.ok };
        let (vw, vh) = self.painted.get();
        let left = (x1 + 8.0).clamp(8.0, (vw - 84.0).max(8.0));
        let top = (y1 + 8.0).clamp(8.0, (vh - 28.0).max(8.0));
        Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .child(named(
                    "viewport:marquee",
                    div()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(t.radius_chip))
                        .bg(t.card)
                        .border_1()
                        .border_color(accent)
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent)
                        .child(label),
                ))
                .into_any_element(),
        )
    }
}

/// One entity's screen-space geometry, already coloured.
struct DrawItem {
    /// One screen ring and the light it catches.
    faces: Vec<(Vec<Point<Pixels>>, f32)>,
    edges: Vec<Vec<Point<Pixels>>>,
    face: Rgba,
    edge: Rgba,
}

/// A face's colour under the light: the same hue, darker where it turns away.
fn lit(colour: Rgba, shade: f32) -> Rgba {
    let shade = shade.clamp(0.0, 1.2);
    Rgba {
        r: (colour.r * shade).min(1.0),
        g: (colour.g * shade).min(1.0),
        b: (colour.b * shade).min(1.0),
        a: colour.a,
    }
}

fn to_screen(points: &[Point2], origin: Point<Pixels>) -> Vec<Point<Pixels>> {
    points
        .iter()
        .map(|point| gpui_kit::point(origin.x + px(point.x), origin.y + px(point.y)))
        .collect()
}

/// The sheet and everything the model puts on it.
///
/// The frame is built in the prepaint pass, where the viewport's pixel size is
/// known, and painted here with the same path API the spike measured. No model
/// access happens at paint time: the payload carries screen-space geometry.
/// Geometry the pointer or the selection is on, painted over the model.
pub(super) struct Overlay {
    pub points: Vec<Point<Pixels>>,
    /// A wash fills; a stroke draws the boundary. A face is washed once and stroked once,
    /// however many pieces it took to draw it.
    pub stroke: Option<Rgba>,
    /// Faces are washed; edges only get the line.
    pub wash: Option<Rgba>,
    pub closed: bool,
    pub dashed: bool,
}

/// Live sketch overlay points in world space for the viewport canvas.
pub(super) struct SketchHudData {
    pub vertices: Vec<Vec3>,
    pub anchor_dots: Vec<Vec3>,
    pub cursor: Option<Vec3>,
    pub last: Option<Vec3>,
    pub snap: Option<SketchSnapKind>,
    pub aligned_from: Option<Vec3>,
    pub preview_loop: Vec<Vec3>,
    pub construction_segments: Vec<(Vec3, Vec3)>,
    pub projected_segments: Vec<Vec<Vec3>>,
    pub spline_curves: Vec<Vec<Vec3>>,
    pub extra_contours: Vec<Vec<Vec3>>,
    pub selected_segments: Vec<Vec<Vec3>>,
}

struct ProjectedSketchHud {
    vertices: Vec<Point<Pixels>>,
    anchor_dots: Vec<Point<Pixels>>,
    cursor: Option<Point<Pixels>>,
    last: Option<Point<Pixels>>,
    snap: Option<SketchSnapKind>,
    aligned_from: Option<Point<Pixels>>,
    preview_loop: Vec<Point<Pixels>>,
    construction_segments: Vec<(Point<Pixels>, Point<Pixels>)>,
    projected_segments: Vec<Vec<Point<Pixels>>>,
    spline_curves: Vec<Vec<Point<Pixels>>>,
    extra_contours: Vec<Vec<Point<Pixels>>>,
    selected_segments: Vec<Vec<Point<Pixels>>>,
}

/// What the viewport is showing besides the model: the grid, the shading, and the
/// outline being drawn. They travel together because they are one question.
struct SheetOptions {
    grid: bool,
    style: DisplayStyle,
    sketch: Vec<Vec3>,
    sketch_hud: Option<SketchHudData>,
    measure_overlay: Option<(Vec3, Vec3)>,
    tool_wireframes: Vec<Vec<Vec3>>,
    marquee: Option<(Point2, Point2)>,
    gizmos: Vec<GizmoHandle>,
    gizmo_active: Option<String>,
    gizmo_hover: Option<String>,
    gizmo_sweep: Option<(String, f32, f32)>,
    paint_2d_gizmos: bool,
    /// The frame the GPU drew, when there is one: it replaces the CPU's filled faces.
    gpu: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    /// Active diagnostic entity IDs (refusals, hovered/focused findings) taking precedence over selection.
    active_diagnostics: Vec<String>,
    /// Passive failing finding entity IDs shaded after selection when unselected.
    passive_diagnostics: Vec<String>,
    /// Interfering body IDs rendered with priority 3D red highlighting.
    interference_diagnostics: Vec<String>,
    /// Entities highlighted non-mutatingly from hovering a source line.
    source_hover_entities: Vec<String>,
    /// Entities conflicting with an invalid live source literal scrub.
    source_refused_conflicts: Vec<String>,
    /// Patch review added preview entity IDs (`patch_add:*`).
    patch_added_ids: Vec<String>,
    /// Patch review removed base entity IDs.
    patch_removed_ids: Vec<String>,
    /// Patch review modified preview entity IDs (`patch_mod:*`).
    patch_modified_ids: Vec<String>,
    /// Patch review removed body edge rings for dashed wireframe overlays.
    patch_removed_wireframes: Vec<Vec<Vec3>>,
}

/// What the canvas knows about itself and reports: the pane's size in logical pixels, the
/// display's scale, and whether a test pinned the scale.
#[derive(Clone)]
struct Reported {
    size: Rc<Cell<(f32, f32)>>,
    scale: Rc<Cell<f32>>,
    pinned: Rc<Cell<bool>>,
}

fn sheet(
    t: &Tokens,
    scene: Vec<SceneEntity>,
    camera: CameraState,
    reported: Reported,
    selection: Selection,
    options: SheetOptions,
) -> impl IntoElement {
    let SheetOptions {
        grid,
        style,
        sketch,
        sketch_hud,
        measure_overlay,
        tool_wireframes,
        marquee,
        gizmos,
        gizmo_active,
        gizmo_hover,
        gizmo_sweep,
        paint_2d_gizmos,
        gpu,
        active_diagnostics,
        passive_diagnostics,
        interference_diagnostics,
        source_hover_entities,
        source_refused_conflicts,
        patch_added_ids,
        patch_removed_ids,
        patch_modified_ids,
        patch_removed_wireframes,
    } = options;
    let measure_halo = Rgba {
        a: 0.55,
        ..t.viewport
    };
    let tool_wire_color = Rgba {
        a: 0.72,
        ..t.axis_x
    };
    let interference_stroke = t.axis_x;
    let dim_stroke = t.dim;
    let selected_seg_stroke = t.accent_ink;
    let window_wash = Rgba {
        a: 0.14,
        ..t.accent
    };
    let crossing_wash = Rgba { a: 0.14, ..t.ok };
    let faces_on_gpu = gpu.is_some();
    let sheet_colour = t.viewport;
    let minor = t.grid_minor;
    let major = t.grid_major;
    let normal_face = t.body_face;
    let normal_edge = t.body_edge;
    let preselected = (t.preview_face, t.accent);
    // A chosen face is the brand blue, lit like everything else: it reads as
    // the same solid, marked, not as a different object.
    let selected = (t.accent, t.accent_ink);
    let muted = (t.hover, t.muted);
    // A picked face is washed and outlined in the brand blue; a preselected one
    // only hints at it, so a click still changes something visible.
    let selected_wash = Rgba {
        a: 0.55,
        ..t.accent_soft
    };
    let preselected_wash = Rgba {
        a: 0.22,
        ..t.accent_soft
    };
    let highlight = t.accent;
    let rubber_unsnapped = t.accent_ink;
    let ok_color = t.ok;
    let warning_stroke = t.warning;

    // The grid is under the model: the GPU frame covers it, and the CPU's faces are painted
    // after it. A grid drawn over a solid reads as a wireframe lying on the surface, which is
    // how a person read it the first time they saw the window.
    let painted_frame = gpu.clone();
    let grid_layer = canvas(
        move |bounds, _window, _cx| {
            let viewport = cadio_viewer::Viewport::new(
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            );
            let lines = if grid {
                ground_grid(&camera, viewport, bounds.origin)
            } else {
                Vec::new()
            };
            (bounds, lines)
        },
        move |_bounds, (bounds, lines), window, _cx| {
            window.paint_quad(fill(bounds, sheet_colour));
            let mut minor_path = PathBuilder::stroke(px(1.));
            let mut major_path = PathBuilder::stroke(px(1.));
            for (line, major) in lines.iter() {
                let Some(first) = line.first() else { continue };
                let path = if *major {
                    &mut major_path
                } else {
                    &mut minor_path
                };
                path.move_to(*first);
                for point in &line[1..] {
                    path.line_to(*point);
                }
            }
            if let Ok(path) = minor_path.build() {
                window.paint_path(path, minor);
            }
            if let Ok(path) = major_path.build() {
                window.paint_path(path, major);
            }
            // The frame goes into *this* rectangle, the canvas's own, with the canvas's own
            // bounds as both the clip and the destination. An `img` element was given the
            // image's pixel size to lay out with, and a `RenderImage` carries device pixels: on a
            // 2x display the body was drawn twice as large as the camera framed it, through the
            // edges of the pane, in some states and not others. Painting the picture here removes
            // the question — there is no element between the canvas and the pixels.
            if let Some(image) = painted_frame.as_ref() {
                // The frame goes into this rectangle, the canvas's own. The image carries device
                // pixels and `paint_image` maps them onto the destination it is given, so the
                // destination is the pane's logical rect: passing the image's intrinsic size —
                // which is what an `img` element does when it has no size of its own — drew a 2x
                // display's body twice as large as the camera framed it.
                let _ = window.paint_image(
                    bounds,
                    bounds,
                    gpui_kit::Corners::default(),
                    image.clone(),
                    0,
                    false,
                );
            }
        },
    )
    .absolute()
    .inset_0();
    let tokens_copy = *t;
    let canvas_layer = canvas(
        move |bounds, _window, _cx| {
            let viewport = cadio_viewer::Viewport::new(
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            );
            reported.size.set((viewport.width, viewport.height));
            if !reported.pinned.get() {
                reported.scale.set(_window.scale_factor());
            }
            let frame = if style.paints_faces() {
                Frame::build(&scene, &camera, viewport)
            } else {
                Frame::wireframe(&scene, &camera, viewport)
            };
            let items: Vec<DrawItem> = frame
                .map(|frame| {
                    frame
                        .items
                        .into_iter()
                        .map(|item| {
                            let item_id = item.entity.to_string();
                            let interference_warn =
                                interference_diagnostics.iter().any(|id| id == &item_id);
                            let active_warn = active_diagnostics.iter().any(|id| id == &item_id);
                            let passive_warn = item.emphasis == Emphasis::Normal
                                && passive_diagnostics.iter().any(|id| id == &item_id);
                            let (face, edge) = if !faces_on_gpu && interference_warn {
                                (normal_face, interference_stroke)
                            } else if !faces_on_gpu && (active_warn || passive_warn) {
                                (normal_face, warning_stroke)
                            } else {
                                match item.emphasis {
                                    Emphasis::Normal => (normal_face, normal_edge),
                                    Emphasis::Preselected => preselected,
                                    Emphasis::Selected => selected,
                                    Emphasis::Muted => muted,
                                }
                            };
                            // Faces within one body are painted far to near, so
                            // an opaque fill covers the one behind it.
                            let mut faces: Vec<_> = item.faces;
                            faces.sort_by(|left, right| right.depth.total_cmp(&left.depth));
                            // The GPU drew the faces; the CPU keeps the edges and the marks.
                            if !style.paints_faces() || faces_on_gpu {
                                faces.clear();
                            }
                            DrawItem {
                                faces: faces
                                    .iter()
                                    .map(|face| {
                                        (to_screen(&face.points, bounds.origin), face.shade)
                                    })
                                    .collect(),
                                // The GPU drew the body's own edges too, in the same depth
                                // buffer, so the canvas keeps only the overlays: a selection
                                // outline is interface, not a body edge.
                                edges: if style.paints_edges() && !faces_on_gpu {
                                    item.edges
                                        .iter()
                                        .map(|edge| to_screen(&edge.points, bounds.origin))
                                        .collect()
                                } else {
                                    Vec::new()
                                },
                                face,
                                edge,
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let project = |ring: &[Vec3],
                           closed: bool,
                           wash: Option<Rgba>,
                           stroke: Option<Rgba>|
             -> Option<Overlay> {
                project_overlay(&camera, viewport, bounds.origin, ring, closed, wash, stroke)
            };
            // A face is every piece it was drawn as: a curved wall is many strips, and
            // washing one of them would say the pointer is on a strip rather than on the face.
            let fill = style.paints_faces();
            let overlay = |pick: &cadio_viewer::Pick, wash: Option<Rgba>| -> Vec<Overlay> {
                let Some(entity) = scene.iter().find(|entity| entity.id == pick.entity) else {
                    return Vec::new();
                };
                match pick.kind {
                    PickKind::Face => {
                        // The face is washed piece by piece, because a curved one is many
                        // pieces and the host can only fill polygons. The pieces carry no
                        // stroke: outlining each one draws the mesh's grid, which is not a
                        // property of the face. One boundary ring carries the outline.
                        let mut pieces: Vec<Overlay> = Vec::new();
                        let mut quads: Vec<Vec<Vec3>> = Vec::new();
                        for (piece, ring) in entity.faces.iter().enumerate() {
                            let owner = entity.face_owners.get(piece).copied().unwrap_or(piece);
                            if owner != pick.index {
                                continue;
                            }
                            pieces.extend(project(ring, true, wash, None));
                            quads.push(ring.clone());
                        }
                        // The face's own boundary, not the last piece's: a top drawn as
                        // forty-eight quads is outlined once, around its rim and its hole.
                        let mut rings: Vec<Vec<Vec3>> = cadio_viewer::boundary_rings(&quads);
                        for (band, owner) in entity.bands.iter().zip(entity.band_owners.iter()) {
                            if *owner != pick.index {
                                continue;
                            }
                            if fill {
                                for quad in band.quads(&camera, viewport) {
                                    pieces.extend(project(&quad, true, wash, None));
                                }
                            }
                            rings.push(band.outline(&camera, viewport));
                        }
                        for ring in &rings {
                            pieces.extend(project(ring, true, None, Some(highlight)));
                        }
                        pieces
                    }
                    // An edge is a curve: it is sampled for this projection, so the
                    // highlight follows the circle rather than a coarse polyline.
                    PickKind::Edge => entity
                        .edges
                        .get(pick.index)
                        .map(|curve| curve.sampled(&camera, viewport))
                        .and_then(|world| project(&world, false, None, Some(highlight)))
                        .into_iter()
                        .collect(),
                }
            };
            // A selection belongs to the picture now: the GPU draws the wash and the outline
            // through its own depth buffer. The canvas keeps what is interface — the outline
            // being drawn, and (on a machine with no adapter) the whole CPU picture.
            let mut overlays: Vec<Overlay> = if faces_on_gpu {
                Vec::new()
            } else {
                // Match GPU highlight precedence: passive findings beneath selection,
                // active diagnostics above selection, 3D red interference on top of all.
                let passive_only: Vec<String> = passive_diagnostics
                    .iter()
                    .filter(|id| {
                        !active_diagnostics.contains(id) && !interference_diagnostics.contains(id)
                    })
                    .cloned()
                    .collect();
                let active_only: Vec<String> = active_diagnostics
                    .iter()
                    .filter(|id| {
                        !interference_diagnostics.contains(id)
                            && !source_refused_conflicts.contains(id)
                    })
                    .cloned()
                    .collect();
                let mut overlays = cpu_diagnostic_overlays(
                    bounds.origin,
                    &scene,
                    &camera,
                    viewport,
                    style,
                    &passive_only,
                    warning_stroke,
                );
                overlays.extend(
                    selection
                        .picks()
                        .iter()
                        .flat_map(|pick| overlay(pick, Some(selected_wash))),
                );
                if let Some(pick) = selection.preselect()
                    && !source_hover_entities
                        .iter()
                        .any(|id| id == &pick.entity.to_string())
                {
                    overlays.extend(overlay(pick, Some(preselected_wash)));
                }
                overlays.extend(cpu_entity_overlays(
                    bounds.origin,
                    &scene,
                    &camera,
                    viewport,
                    style,
                    &source_hover_entities,
                    highlight,
                    0.22,
                ));
                overlays.extend(patch_diff_overlays(
                    bounds.origin,
                    &scene,
                    &camera,
                    viewport,
                    style,
                    &patch_added_ids,
                    &patch_removed_ids,
                    &patch_modified_ids,
                    ok_color,
                    interference_stroke,
                    warning_stroke,
                ));
                overlays.extend(cpu_diagnostic_overlays(
                    bounds.origin,
                    &scene,
                    &camera,
                    viewport,
                    style,
                    &active_only,
                    warning_stroke,
                ));
                overlays.extend(cpu_entity_overlays(
                    bounds.origin,
                    &scene,
                    &camera,
                    viewport,
                    style,
                    &source_refused_conflicts,
                    interference_stroke,
                    0.38,
                ));
                overlays.extend(cpu_entity_overlays(
                    bounds.origin,
                    &scene,
                    &camera,
                    viewport,
                    style,
                    &interference_diagnostics,
                    interference_stroke,
                    0.38,
                ));
                overlays
            };
            // The outline being drawn, as it stands: an open run of the points so far,
            // so a person sees the shape before committing it.
            if sketch.len() > 1 {
                let points: Vec<_> = sketch
                    .iter()
                    .filter_map(|point| camera.project(*point, viewport))
                    .map(|projected| {
                        gpui_kit::point(
                            bounds.origin.x + px(projected.screen.x),
                            bounds.origin.y + px(projected.screen.y),
                        )
                    })
                    .collect();
                if points.len() > 1 {
                    overlays.push(Overlay {
                        points,
                        stroke: Some(highlight),
                        wash: None,
                        closed: false,
                        dashed: false,
                    });
                }
            }

            let project_hud_pt = |pt: Vec3| -> Option<Point<Pixels>> {
                let projected = camera.project(pt, viewport)?;
                Some(gpui_kit::point(
                    bounds.origin.x + px(projected.screen.x),
                    bounds.origin.y + px(projected.screen.y),
                ))
            };
            let hud = sketch_hud.as_ref().map(|hud| ProjectedSketchHud {
                vertices: hud
                    .vertices
                    .iter()
                    .copied()
                    .filter_map(project_hud_pt)
                    .collect(),
                anchor_dots: hud
                    .anchor_dots
                    .iter()
                    .copied()
                    .filter_map(project_hud_pt)
                    .collect(),
                cursor: hud.cursor.and_then(project_hud_pt),
                last: hud.last.and_then(project_hud_pt),
                snap: hud.snap,
                aligned_from: hud.aligned_from.and_then(project_hud_pt),
                preview_loop: hud
                    .preview_loop
                    .iter()
                    .copied()
                    .filter_map(project_hud_pt)
                    .collect(),
                construction_segments: hud
                    .construction_segments
                    .iter()
                    .filter_map(|&(a, b)| Some((project_hud_pt(a)?, project_hud_pt(b)?)))
                    .collect(),
                projected_segments: hud
                    .projected_segments
                    .iter()
                    .filter_map(|poly| {
                        let pts: Vec<Point<Pixels>> =
                            poly.iter().copied().filter_map(project_hud_pt).collect();
                        (pts.len() >= 2).then_some(pts)
                    })
                    .collect(),
                spline_curves: hud
                    .spline_curves
                    .iter()
                    .filter_map(|poly| {
                        let pts: Vec<Point<Pixels>> =
                            poly.iter().copied().filter_map(project_hud_pt).collect();
                        (pts.len() >= 2).then_some(pts)
                    })
                    .collect(),
                extra_contours: hud
                    .extra_contours
                    .iter()
                    .filter_map(|poly| {
                        let pts: Vec<Point<Pixels>> =
                            poly.iter().copied().filter_map(project_hud_pt).collect();
                        (pts.len() >= 2).then_some(pts)
                    })
                    .collect(),
                selected_segments: hud
                    .selected_segments
                    .iter()
                    .filter_map(|poly| {
                        let pts: Vec<Point<Pixels>> =
                            poly.iter().copied().filter_map(project_hud_pt).collect();
                        (pts.len() >= 2).then_some(pts)
                    })
                    .collect(),
            });
            let projected_measure =
                measure_overlay.and_then(|(a, b)| Some((project_hud_pt(a)?, project_hud_pt(b)?)));
            let projected_wires: Vec<Vec<Point<Pixels>>> = tool_wireframes
                .iter()
                .filter_map(|ring| {
                    let pts: Vec<Point<Pixels>> =
                        ring.iter().copied().filter_map(project_hud_pt).collect();
                    (pts.len() >= 2).then_some(pts)
                })
                .collect();
            let projected_removed_wires: Vec<Vec<Point<Pixels>>> = patch_removed_wireframes
                .iter()
                .filter_map(|ring| {
                    let pts: Vec<Point<Pixels>> =
                        ring.iter().copied().filter_map(project_hud_pt).collect();
                    (pts.len() >= 2).then_some(pts)
                })
                .collect();
            let gizmo_items: Vec<GizmoPaintItem> = if paint_2d_gizmos {
                build_paint_items(
                    &tokens_copy,
                    GizmoPaintState {
                        handles: &gizmos,
                        active_name: gizmo_active.as_deref(),
                        hovered_name: gizmo_hover.as_deref(),
                        active_sweep: gizmo_sweep
                            .as_ref()
                            .map(|(name, sr, dr)| (name.as_str(), *sr, *dr)),
                    },
                    &camera,
                    viewport,
                    bounds.origin,
                )
            } else {
                Vec::new()
            };
            let screen_marquee = marquee.map(|(a, b)| {
                (
                    gpui_kit::point(bounds.origin.x + px(a.x), bounds.origin.y + px(a.y)),
                    gpui_kit::point(bounds.origin.x + px(b.x), bounds.origin.y + px(b.y)),
                    b.x < a.x,
                )
            });

            (
                bounds,
                items,
                overlays,
                hud,
                projected_measure,
                projected_wires,
                projected_removed_wires,
                gizmo_items,
                screen_marquee,
            )
        },
        move |_bounds,
              (
            bounds,
            items,
            overlays,
            hud,
            projected_measure,
            projected_wires,
            projected_removed_wires,
            gizmo_items,
            screen_marquee,
        ),
              window,
              _cx| {
            let _ = bounds;
            for item in items.iter() {
                for (face, shade) in item.faces.iter() {
                    let Some(first) = face.first() else { continue };
                    let mut path = PathBuilder::fill();
                    path.move_to(*first);
                    for corner in &face[1..] {
                        path.line_to(*corner);
                    }
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, lit(item.face, *shade));
                    }
                }
                let mut edges = PathBuilder::stroke(px(1.25));
                for edge in item.edges.iter() {
                    let Some(first) = edge.first() else { continue };
                    edges.move_to(*first);
                    for corner in &edge[1..] {
                        edges.line_to(*corner);
                    }
                }
                if let Ok(path) = edges.build() {
                    window.paint_path(path, item.edge);
                }
            }

            for overlay in overlays.iter() {
                let Some(first) = overlay.points.first() else {
                    continue;
                };
                if let Some(wash) = overlay.wash {
                    let mut path = PathBuilder::fill();
                    path.move_to(*first);
                    for point in &overlay.points[1..] {
                        path.line_to(*point);
                    }
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, wash);
                    }
                }
                let Some(stroke) = overlay.stroke else {
                    continue;
                };
                let mut path = PathBuilder::stroke(px(2.));
                if overlay.dashed {
                    for pair in overlay.points.windows(2) {
                        append_dashed_segment(&mut path, pair[0], pair[1], 5.0, 9.0);
                    }
                    if overlay.closed
                        && let Some(&last) = overlay.points.last()
                    {
                        append_dashed_segment(&mut path, last, *first, 5.0, 9.0);
                    }
                } else {
                    path.move_to(*first);
                    for point in &overlay.points[1..] {
                        path.line_to(*point);
                    }
                    if overlay.closed {
                        path.line_to(*first);
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, stroke);
                }
            }

            if let Some(hud) = hud.as_ref() {
                if !hud.projected_segments.is_empty() {
                    let mut proj_path = PathBuilder::stroke(px(1.25));
                    for poly in &hud.projected_segments {
                        for pair in poly.windows(2) {
                            append_dashed_segment(&mut proj_path, pair[0], pair[1], 5.0, 9.0);
                        }
                    }
                    if let Ok(path) = proj_path.build() {
                        window.paint_path(path, dim_stroke);
                    }
                }

                if !hud.construction_segments.is_empty() {
                    let mut const_path = PathBuilder::stroke(px(1.5));
                    for &(a, b) in &hud.construction_segments {
                        append_dashed_segment(&mut const_path, a, b, 6.0, 10.0);
                    }
                    if let Ok(path) = const_path.build() {
                        window.paint_path(path, warning_stroke);
                    }
                }

                if !hud.selected_segments.is_empty() {
                    let mut sel_path = PathBuilder::stroke(px(3.0));
                    for poly in &hud.selected_segments {
                        if let Some(&first) = poly.first() {
                            sel_path.move_to(first);
                            for &pt in &poly[1..] {
                                sel_path.line_to(pt);
                            }
                        }
                    }
                    if let Ok(path) = sel_path.build() {
                        window.paint_path(path, selected_seg_stroke);
                    }
                }

                for poly in hud.spline_curves.iter().chain(hud.extra_contours.iter()) {
                    if let Some(&first) = poly.first() {
                        let mut poly_path = PathBuilder::stroke(px(1.75));
                        poly_path.move_to(first);
                        for &pt in &poly[1..] {
                            poly_path.line_to(pt);
                        }
                        if let Ok(path) = poly_path.build() {
                            window.paint_path(path, highlight);
                        }
                    }
                }

                if hud.preview_loop.len() >= 3
                    && let Some(first) = hud.preview_loop.first().copied()
                {
                    let color = if hud.snap.is_some() {
                        ok_color
                    } else {
                        highlight
                    };
                    let wash = Rgba { a: 0.10, ..color };
                    let mut fill_path = PathBuilder::fill();
                    fill_path.move_to(first);
                    for point in &hud.preview_loop[1..] {
                        fill_path.line_to(*point);
                    }
                    fill_path.close();
                    if let Ok(path) = fill_path.build() {
                        window.paint_path(path, wash);
                    }
                    let mut stroke_path = PathBuilder::stroke(px(2.0));
                    stroke_path.move_to(first);
                    for point in &hud.preview_loop[1..] {
                        stroke_path.line_to(*point);
                    }
                    stroke_path.close();
                    if let Ok(path) = stroke_path.build() {
                        window.paint_path(path, color);
                    }
                }

                if let (Some(from), Some(to)) = (hud.aligned_from, hud.cursor)
                    && matches!(
                        hud.snap,
                        Some(
                            SketchSnapKind::Horizontal
                                | SketchSnapKind::Vertical
                                | SketchSnapKind::Origin
                        )
                    )
                {
                    let mut guide = PathBuilder::stroke(px(1.0));
                    guide.move_to(from);
                    guide.line_to(to);
                    if let Ok(path) = guide.build() {
                        window.paint_path(
                            path,
                            Rgba {
                                a: 0.45,
                                ..ok_color
                            },
                        );
                    }
                }

                if let (Some(last), Some(cursor)) = (hud.last, hud.cursor) {
                    let mut rubber = PathBuilder::stroke(px(1.75));
                    rubber.move_to(last);
                    rubber.line_to(cursor);
                    if let Ok(path) = rubber.build() {
                        let color = if hud.snap.is_some() {
                            ok_color
                        } else {
                            rubber_unsnapped
                        };
                        window.paint_path(path, color);
                    }
                }

                for &pt in &hud.anchor_dots {
                    window.paint_quad(fill(
                        gpui_kit::Bounds {
                            origin: gpui_kit::point(pt.x - px(2.0), pt.y - px(2.0)),
                            size: gpui_kit::size(px(4.0), px(4.0)),
                        },
                        highlight,
                    ));
                }

                for (idx, &pt) in hud.vertices.iter().enumerate() {
                    let is_close = idx == 0 && hud.snap == Some(SketchSnapKind::CloseLoop);
                    let dot_color = if is_close { ok_color } else { highlight };
                    window.paint_quad(fill(
                        gpui_kit::Bounds {
                            origin: gpui_kit::point(pt.x - px(2.0), pt.y - px(2.0)),
                            size: gpui_kit::size(px(4.0), px(4.0)),
                        },
                        dot_color,
                    ));
                    if is_close {
                        let mut ring = PathBuilder::stroke(px(1.5));
                        let r = px(5.0);
                        ring.move_to(gpui_kit::point(pt.x - r, pt.y - r));
                        ring.line_to(gpui_kit::point(pt.x + r, pt.y - r));
                        ring.line_to(gpui_kit::point(pt.x + r, pt.y + r));
                        ring.line_to(gpui_kit::point(pt.x - r, pt.y + r));
                        ring.close();
                        if let Ok(path) = ring.build() {
                            window.paint_path(path, ok_color);
                        }
                    }
                }

                if let Some(cursor) = hud.cursor {
                    let color = if hud.snap.is_some() {
                        ok_color
                    } else {
                        highlight
                    };
                    let arm = px(5.0);
                    let mut cross = PathBuilder::stroke(px(1.25));
                    cross.move_to(gpui_kit::point(cursor.x - arm, cursor.y));
                    cross.line_to(gpui_kit::point(cursor.x + arm, cursor.y));
                    cross.move_to(gpui_kit::point(cursor.x, cursor.y - arm));
                    cross.line_to(gpui_kit::point(cursor.x, cursor.y + arm));
                    if let Ok(path) = cross.build() {
                        window.paint_path(path, color);
                    }
                    if hud.snap.is_some() {
                        let r = px(3.5);
                        let mut marker = PathBuilder::stroke(px(1.25));
                        marker.move_to(gpui_kit::point(cursor.x - r, cursor.y - r));
                        marker.line_to(gpui_kit::point(cursor.x + r, cursor.y - r));
                        marker.line_to(gpui_kit::point(cursor.x + r, cursor.y + r));
                        marker.line_to(gpui_kit::point(cursor.x - r, cursor.y + r));
                        marker.close();
                        if let Ok(path) = marker.build() {
                            window.paint_path(path, ok_color);
                        }
                    }
                }
            }

            if let Some((pa, pb)) = projected_measure {
                viewport_hud::paint_measure_leader(window, pa, pb, highlight, measure_halo);
            }

            paint_tool_wireframes(window, &projected_wires, tool_wire_color);
            paint_dashed_wireframes(window, &projected_removed_wires, interference_stroke);
            if !gizmo_items.is_empty() {
                paint_gizmos(window, &gizmo_items, measure_halo);
            }
            if let Some((a, b, crossing)) = screen_marquee {
                let (wash, stroke) = if crossing {
                    (crossing_wash, ok_color)
                } else {
                    (window_wash, highlight)
                };
                paint_marquee_rect(window, a, b, crossing, wash, stroke);
            }
        },
    )
    .absolute()
    .inset_0();
    div()
        .absolute()
        .inset_0()
        .child(grid_layer)
        .child(canvas_layer)
}

fn paint_dashed_wireframes(window: &mut Window, wires: &[Vec<Point<Pixels>>], color: Rgba) {
    if wires.is_empty() {
        return;
    }
    let mut path = PathBuilder::stroke(px(1.75));
    for line in wires {
        for pair in line.windows(2) {
            append_dashed_segment(&mut path, pair[0], pair[1], 5.0, 9.0);
        }
    }
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }
}

fn paint_tool_wireframes(window: &mut Window, wires: &[Vec<Point<Pixels>>], color: Rgba) {
    if wires.is_empty() {
        return;
    }
    let mut path = PathBuilder::stroke(px(1.25));
    for line in wires {
        let Some(first) = line.first() else { continue };
        path.move_to(*first);
        for pt in &line[1..] {
            path.line_to(*pt);
        }
    }
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }
}

fn paint_marquee_rect(
    window: &mut Window,
    a: Point<Pixels>,
    b: Point<Pixels>,
    crossing: bool,
    wash: Rgba,
    stroke: Rgba,
) {
    let min_x = f32::from(a.x).min(f32::from(b.x));
    let min_y = f32::from(a.y).min(f32::from(b.y));
    let max_x = f32::from(a.x).max(f32::from(b.x));
    let max_y = f32::from(a.y).max(f32::from(b.y));
    let w = (max_x - min_x).max(1.0);
    let h = (max_y - min_y).max(1.0);
    window.paint_quad(fill(
        gpui_kit::Bounds {
            origin: gpui_kit::point(px(min_x), px(min_y)),
            size: gpui_kit::size(px(w), px(h)),
        },
        wash,
    ));
    let mut outline = PathBuilder::stroke(px(1.5));
    let tl = gpui_kit::point(px(min_x), px(min_y));
    let tr = gpui_kit::point(px(max_x), px(min_y));
    let br = gpui_kit::point(px(max_x), px(max_y));
    let bl = gpui_kit::point(px(min_x), px(max_y));
    if !crossing {
        outline.move_to(tl);
        outline.line_to(tr);
        outline.line_to(br);
        outline.line_to(bl);
        outline.close();
    } else {
        for (p0, p1) in [(tl, tr), (tr, br), (br, bl), (bl, tl)] {
            let (x0, y0) = (f32::from(p0.x), f32::from(p0.y));
            let (x1, y1) = (f32::from(p1.x), f32::from(p1.y));
            let len = (x1 - x0).hypot(y1 - y0);
            if len < 1.0 {
                continue;
            }
            let (ux, uy) = ((x1 - x0) / len, (y1 - y0) / len);
            let mut d = 0.0f32;
            while d < len {
                let end = (d + 6.0).min(len);
                outline.move_to(gpui_kit::point(px(x0 + ux * d), px(y0 + uy * d)));
                outline.line_to(gpui_kit::point(px(x0 + ux * end), px(y0 + uy * end)));
                d += 10.0;
            }
        }
    }
    if let Ok(built) = outline.build() {
        window.paint_path(built, stroke);
    }
}

fn is_entity_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '/' | '-')
}

pub(super) fn contains_entity_token(haystack: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let mut offset = 0;
    while let Some(pos) = haystack[offset..].find(token) {
        let start = offset + pos;
        let end = start + token.len();
        let before_ok = haystack[..start]
            .chars()
            .next_back()
            .is_none_or(|ch| !is_entity_ident_char(ch));
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|ch| !is_entity_ident_char(ch));
        if before_ok && after_ok {
            return true;
        }
        offset = start + token.chars().next().map_or(1, char::len_utf8);
    }
    false
}

pub(super) fn extract_entity_params(params: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |id: &str| {
        let trimmed = id.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_owned());
        }
    };
    for key in [
        "id",
        "a",
        "b",
        "target",
        "tool",
        "on",
        "entity",
        "definition",
    ] {
        if let Some(value) = params.get(key).and_then(Value::as_str) {
            push_unique(value);
        }
    }
    if let Some(ids) = params.get("ids").and_then(Value::as_array) {
        for item in ids {
            if let Some(value) = item.as_str() {
                push_unique(value);
            }
        }
    }
    out
}

fn project_overlay(
    camera: &CameraState,
    viewport: cadio_viewer::Viewport,
    origin: Point<Pixels>,
    ring: &[Vec3],
    closed: bool,
    wash: Option<Rgba>,
    stroke: Option<Rgba>,
) -> Option<Overlay> {
    let mut points = Vec::with_capacity(ring.len());
    for point in ring {
        points.push(camera.project(*point, viewport)?);
    }
    Some(Overlay {
        points: points
            .iter()
            .map(|projected| {
                gpui_kit::point(
                    origin.x + px(projected.screen.x),
                    origin.y + px(projected.screen.y),
                )
            })
            .collect(),
        stroke,
        wash: if closed { wash } else { None },
        closed,
        dashed: false,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn patch_diff_overlays(
    origin: Point<Pixels>,
    scene: &[SceneEntity],
    camera: &CameraState,
    viewport: cadio_viewer::Viewport,
    style: DisplayStyle,
    added_ids: &[String],
    removed_ids: &[String],
    modified_ids: &[String],
    ok: Rgba,
    removed_red: Rgba,
    warning: Rgba,
) -> Vec<Overlay> {
    let mut overlays =
        cpu_entity_overlays(origin, scene, camera, viewport, style, added_ids, ok, 0.30);
    overlays.extend(cpu_entity_overlays_ex(
        origin,
        scene,
        camera,
        viewport,
        style,
        removed_ids,
        removed_red,
        0.16,
        true,
    ));
    overlays.extend(cpu_entity_overlays(
        origin,
        scene,
        camera,
        viewport,
        style,
        modified_ids,
        warning,
        0.30,
    ));
    overlays
}

pub(super) fn cpu_diagnostic_overlays(
    origin: Point<Pixels>,
    scene: &[SceneEntity],
    camera: &CameraState,
    viewport: cadio_viewer::Viewport,
    style: DisplayStyle,
    diagnostic_warnings: &[String],
    warning: Rgba,
) -> Vec<Overlay> {
    cpu_entity_overlays(
        origin,
        scene,
        camera,
        viewport,
        style,
        diagnostic_warnings,
        warning,
        0.35,
    )
}

#[allow(clippy::too_many_arguments)]
fn cpu_entity_overlays(
    origin: Point<Pixels>,
    scene: &[SceneEntity],
    camera: &CameraState,
    viewport: cadio_viewer::Viewport,
    style: DisplayStyle,
    entity_ids: &[String],
    stroke: Rgba,
    wash_alpha: f32,
) -> Vec<Overlay> {
    cpu_entity_overlays_ex(
        origin, scene, camera, viewport, style, entity_ids, stroke, wash_alpha, false,
    )
}

#[allow(clippy::too_many_arguments)]
fn cpu_entity_overlays_ex(
    origin: Point<Pixels>,
    scene: &[SceneEntity],
    camera: &CameraState,
    viewport: cadio_viewer::Viewport,
    style: DisplayStyle,
    entity_ids: &[String],
    stroke: Rgba,
    wash_alpha: f32,
    dashed: bool,
) -> Vec<Overlay> {
    let mut overlays = Vec::new();
    let wash = Rgba {
        a: wash_alpha,
        ..stroke
    };
    let fill = style.paints_faces();
    for entity_id in entity_ids {
        let Some(entity) = scene
            .iter()
            .find(|entity| crate::gpu::drawn(entity) && entity.id.to_string() == *entity_id)
        else {
            continue;
        };
        if fill {
            for ring in &entity.faces {
                overlays.extend(project_overlay(
                    camera,
                    viewport,
                    origin,
                    ring,
                    true,
                    Some(wash),
                    None,
                ));
            }
            for band in &entity.bands {
                for quad in band.quads(camera, viewport) {
                    overlays.extend(project_overlay(
                        camera,
                        viewport,
                        origin,
                        &quad,
                        true,
                        Some(wash),
                        None,
                    ));
                }
            }
        }
        if !entity.edges.is_empty() {
            for curve in &entity.edges {
                let sampled = curve.sampled(camera, viewport);
                if let Some(mut overlay) = project_overlay(
                    camera,
                    viewport,
                    origin,
                    &sampled,
                    false,
                    None,
                    Some(stroke),
                ) {
                    overlay.dashed = dashed;
                    overlays.push(overlay);
                }
            }
        } else {
            for ring in cadio_viewer::boundary_rings(&entity.faces) {
                if let Some(mut overlay) =
                    project_overlay(camera, viewport, origin, &ring, true, None, Some(stroke))
                {
                    overlay.dashed = dashed;
                    overlays.push(overlay);
                }
            }
            for band in &entity.bands {
                let outline = band.outline(camera, viewport);
                if let Some(mut overlay) =
                    project_overlay(camera, viewport, origin, &outline, true, None, Some(stroke))
                {
                    overlay.dashed = dashed;
                    overlays.push(overlay);
                }
            }
        }
    }
    overlays
}

fn append_dashed_segment(
    path: &mut PathBuilder,
    p0: Point<Pixels>,
    p1: Point<Pixels>,
    dash: f32,
    stride: f32,
) {
    let (x0, y0) = (f32::from(p0.x), f32::from(p0.y));
    let (x1, y1) = (f32::from(p1.x), f32::from(p1.y));
    let len = (x1 - x0).hypot(y1 - y0);
    if len < 1.0 {
        return;
    }
    let (ux, uy) = ((x1 - x0) / len, (y1 - y0) / len);
    let mut d = 0.0f32;
    while d < len {
        let end = (d + dash).min(len);
        path.move_to(gpui_kit::point(px(x0 + ux * d), px(y0 + uy * d)));
        path.line_to(gpui_kit::point(px(x0 + ux * end), px(y0 + uy * end)));
        d += stride;
    }
}

fn point_segment_distance(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-6 {
        return (px - x0).hypot(py - y0);
    }
    let t = (((px - x0) * dx + (py - y0) * dy) / len_sq).clamp(0.0, 1.0);
    let qx = x0 + t * dx;
    let qy = y0 + t * dy;
    (px - qx).hypot(py - qy)
}
