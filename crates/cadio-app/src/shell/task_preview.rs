//! Live non-mutating pre-commit task preview, early refusal conflict surfacing,
//! automatic selection-filter management, and floating task guidance banner.

use std::collections::BTreeMap;

use cadio_viewer::{Emphasis, Pick, PickFilter, SceneEntity, Vec3};
use gpui_kit::component::Sizable as _;
use gpui_kit::{Div, FontWeight, MouseButton, Rgba, div, prelude::*, px};
use serde_json::{Value, json};

use crate::handles::{named, named_command};
use crate::session::{Placement, UiSnapshot};
use crate::theme::{self, Tokens};

use super::canvas::contains_entity_token;
use super::{CadioIcon, Shell, icon};

pub(super) const TASK_PREVIEW_PREFIX: &str = "task_preview:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreviewTone {
    Additive,
    Modify,
    Subtractive,
}

#[derive(Clone, Debug)]
pub(super) struct TaskPreviewData {
    pub hidden_sources: Vec<String>,
    pub entities: Vec<SceneEntity>,
    pub tone: PreviewTone,
    pub tool_wireframes: Vec<Vec<Vec3>>,
}

#[derive(Clone, Debug, Default)]
pub(super) enum TaskPreviewState {
    #[default]
    NotApplicable,
    Disabled,
    Ready(TaskPreviewData),
    Refused {
        reason: String,
        conflicts: Vec<String>,
    },
}

#[derive(Clone, Debug, Default)]
pub(super) struct TaskPreviewCache {
    pub key: String,
    pub generation: u64,
    pub state: TaskPreviewState,
}

pub(super) fn preview_tone(command: &str, params: &Value) -> Option<PreviewTone> {
    match command {
        cadio_model::commands::CREATE_BODY
        | cadio_model::commands::EXTRUDE_TO_LIMIT
        | "doc.create_cylinder"
        | "doc.create_slot"
        | "doc.revolve"
        | "doc.union_rod"
        | "doc.place"
        | "doc.combine_union" => Some(PreviewTone::Additive),
        cadio_model::commands::FILLET
        | cadio_model::commands::FILLET_VARIABLE
        | cadio_model::commands::FILLET_TRITANGENT
        | cadio_model::commands::PARTITION
        | cadio_model::commands::CHAMFER
        | cadio_model::commands::SHELL
        | cadio_model::commands::OFFSET_FACES
        | cadio_model::commands::MOVE_FACES
        | "doc.combine_intersection" => Some(PreviewTone::Modify),
        "doc.cut"
        | "doc.cut_hole"
        | "doc.combine_removal"
        | cadio_model::commands::DELETE_FACES => Some(PreviewTone::Subtractive),
        cadio_model::commands::BOOLEAN | "doc.combine" => {
            match params.get("operation").and_then(Value::as_str) {
                Some("difference" | "removal") => Some(PreviewTone::Subtractive),
                Some("intersection") => Some(PreviewTone::Modify),
                _ => Some(PreviewTone::Additive),
            }
        }
        _ => None,
    }
}

pub(super) fn task_recommended_filter(command: &str) -> Option<PickFilter> {
    match command {
        cadio_model::commands::FILLET
        | cadio_model::commands::FILLET_VARIABLE
        | cadio_model::commands::CHAMFER => Some(PickFilter::Edges),
        cadio_model::commands::SHELL
        | cadio_model::commands::FILLET_TRITANGENT
        | cadio_model::commands::PARTITION
        | cadio_model::commands::BOOLEAN
        | "doc.combine"
        | "doc.combine_union"
        | "doc.combine_removal"
        | "doc.combine_intersection"
        | "doc.cut"
        | cadio_model::commands::FIT
        | "doc.place"
        | "doc.cut_hole"
        | "doc.union_rod" => Some(PickFilter::Faces),
        _ => None,
    }
}

fn slot_role_colors(t: &Tokens, tone: Option<PreviewTone>) -> (Rgba, Rgba) {
    let slot1 = match tone {
        Some(PreviewTone::Subtractive) => t.axis_x,
        _ => t.warning,
    };
    (t.accent, slot1)
}

fn task_guidance_text(command: &str, params: &Value) -> String {
    match command {
        cadio_model::commands::FILLET => {
            if params.get("chordal_width").is_some_and(|v| !v.is_null()) {
                "Pick edge · set Chordal width".to_owned()
            } else if params.get("overflow_mode").is_some_and(|v| !v.is_null()) {
                "Pick edge & keep edges · set Radius".to_owned()
            } else {
                match params.get("edges").and_then(Value::as_array) {
                    Some(edges) if !edges.is_empty() => {
                        format!("{} edges · drag Radius", edges.len())
                    }
                    _ => "Pick edges (box/Shift) · drag Radius".to_owned(),
                }
            }
        }
        cadio_model::commands::FILLET_VARIABLE => {
            "Pick edges · set r0/r1, Law & Continuity".to_owned()
        }
        cadio_model::commands::FILLET_TRITANGENT => {
            "Set Face A, Face B & Face C (removed)".to_owned()
        }
        cadio_model::commands::PARTITION => "Select bodies · choose keep mode".to_owned(),
        cadio_model::commands::EXTRUDE_TO_LIMIT => {
            "Pick profile · choose Limit & thin wall".to_owned()
        }
        cadio_model::commands::CHAMFER => "Pick edges · choose Sym / Asym / Dist×Angle".to_owned(),
        cadio_model::commands::SHELL => "Pick open face · drag Wall".to_owned(),
        cadio_model::commands::BOOLEAN | "doc.combine" => {
            "Pick Target & Tool · adjust operation".to_owned()
        }
        "doc.cut" | "doc.combine_removal" => "Pick Target & Tool".to_owned(),
        "doc.combine_union" | "doc.combine_intersection" => {
            "Pick two bodies in viewport".to_owned()
        }
        cadio_model::commands::FIT => "Pick two bodies · set gap".to_owned(),
        "doc.place" => "Drag Move triad or type offset".to_owned(),
        _ => "Adjust parameters or pick target".to_owned(),
    }
}

impl Shell {
    pub(super) fn has_active_task_preview(&self) -> bool {
        (self.task.is_some() || self.source_edit.is_some() || self.push_pull_task.is_some())
            && matches!(self.task_preview.state, TaskPreviewState::Ready(_))
    }

    pub(super) fn apply_task_preview_to_scene(&self, scene: &mut Vec<SceneEntity>) {
        if self.task.is_none() && self.source_edit.is_none() && self.push_pull_task.is_none() {
            return;
        }
        let TaskPreviewState::Ready(data) = &self.task_preview.state else {
            return;
        };
        for entity in scene.iter_mut() {
            let id = entity.id.to_string();
            if data.hidden_sources.iter().any(|hidden| hidden == &id) {
                entity.visible = false;
            }
        }
        scene.extend(data.entities.iter().cloned());
    }

    pub(super) fn clear_task_preview_cache(&mut self) {
        if !matches!(self.task_preview.state, TaskPreviewState::NotApplicable)
            || !self.task_preview.key.is_empty()
        {
            self.task_preview.state = TaskPreviewState::NotApplicable;
            self.task_preview.key.clear();
            self.task_preview.generation = self.task_preview.generation.wrapping_add(1);
        }
    }

    pub(super) fn refresh_source_preview(&mut self, preview_text: &str) {
        let cache_key = format!(
            "source|{}|{}|{}",
            self.session.revision(),
            self.session.rollback(),
            preview_text
        );
        if cache_key == self.task_preview.key {
            return;
        }
        self.task_preview.key = cache_key;
        self.task_preview.generation = self.task_preview.generation.wrapping_add(1);

        let doc = match cadio_model::Document::parse(preview_text) {
            Ok(doc) => doc,
            Err(err) => {
                let reason = err.to_string();
                let conflicts = self.source_refusal_conflicts(&reason);
                self.task_preview.state = TaskPreviewState::Refused { reason, conflicts };
                return;
            }
        };

        let scratch = match crate::session::program::replay(&self.registry, &doc) {
            Ok(session) => session,
            Err(err) => {
                let reason = err.to_string();
                let conflicts = self.source_refusal_conflicts(&reason);
                self.task_preview.state = TaskPreviewState::Refused { reason, conflicts };
                return;
            }
        };

        let before: BTreeMap<String, &crate::session::Feature> = self
            .session
            .features()
            .iter()
            .map(|feature| (feature.id.clone(), feature))
            .collect();
        let after: BTreeMap<String, &crate::session::Feature> = scratch
            .features()
            .iter()
            .map(|feature| (feature.id.clone(), feature))
            .collect();

        let mut hidden_sources = Vec::new();
        for (id, prev) in &before {
            if prev.suppressed || prev.hidden {
                continue;
            }
            match after.get(id) {
                None => hidden_sources.push(id.clone()),
                Some(next) if next.suppressed || next.hidden || *prev != *next => {
                    hidden_sources.push(id.clone());
                }
                Some(_) => {}
            }
        }

        let mut entities = Vec::new();
        for feature in scratch.features() {
            if feature.suppressed || feature.hidden {
                continue;
            }
            let Some(body) = feature.body.as_ref() else {
                continue;
            };
            let changed = match before.get(&feature.id) {
                None => true,
                Some(prev) => prev.suppressed || prev.hidden || *prev != feature,
            };
            if changed {
                let preview_id = format!("{TASK_PREVIEW_PREFIX}{}", entities.len());
                let mut entity =
                    crate::session::display::entity(body, &preview_id, true, feature.placement);
                entity.emphasis = Emphasis::Preselected;
                entities.push(entity);
            }
        }

        self.task_preview.state = TaskPreviewState::Ready(TaskPreviewData {
            hidden_sources,
            entities,
            tone: PreviewTone::Modify,
            tool_wireframes: Vec::new(),
        });
    }

    fn source_refusal_conflicts(&self, reason: &str) -> Vec<String> {
        let drawn = self.session_drawn_entity_ids();
        let mut conflicts = Vec::new();
        let mut push_unique = |id: &str| {
            if drawn.iter().any(|candidate| candidate == id)
                && !conflicts.iter().any(|existing| existing == id)
            {
                conflicts.push(id.to_owned());
            }
        };
        if let Some(edit) = self.source_edit.as_ref() {
            for id in self.source_line_entities(&edit.original_buffer, edit.line) {
                push_unique(&id);
            }
        }
        for id in &drawn {
            if contains_entity_token(reason, id) {
                push_unique(id);
            }
        }
        conflicts
    }

    pub(super) fn source_preview_refused_conflicts(&self) -> Vec<String> {
        if self.source_edit.is_none() {
            return Vec::new();
        }
        match &self.task_preview.state {
            TaskPreviewState::Refused { conflicts, .. } => conflicts.clone(),
            _ => Vec::new(),
        }
    }

    pub(super) fn refresh_task_preview(&mut self) {
        let (command, effective_params): (String, Value) = if let Some(task) = self.task.as_ref() {
            let mut effective_params = task.params.clone();
            if (task.command == cadio_model::commands::FILLET
                || task.command == cadio_model::commands::FILLET_VARIABLE)
                && effective_params.get("edges").is_none()
                && effective_params.get("edge").is_none()
                && effective_params.get("edge_id").is_none()
                && effective_params.get("edge_ids").is_none()
                && let Some(target_id) = effective_params.get("id").and_then(Value::as_str)
                && let Some(edges) =
                    self.selected_edges_for_task(&task.command, &effective_params, target_id)
            {
                effective_params["edges"] = json!(edges);
            }
            (task.command.clone(), effective_params)
        } else if let Some(pp) = self.push_pull_task.as_ref() {
            let Some((cmd, params)) = pp.preview_command_and_params() else {
                self.clear_task_preview_cache();
                return;
            };
            (cmd.to_owned(), params)
        } else {
            if self.source_edit.is_none() {
                self.clear_task_preview_cache();
            }
            return;
        };

        let cache_key = format!(
            "{}|{}|{}|{}|{}",
            self.session.revision(),
            self.session.rollback(),
            command,
            effective_params,
            self.task_preview_enabled
        );
        if cache_key == self.task_preview.key {
            return;
        }
        self.task_preview.key = cache_key;
        self.task_preview.generation = self.task_preview.generation.wrapping_add(1);

        let Some(tone) = preview_tone(&command, &effective_params) else {
            self.task_preview.state = TaskPreviewState::NotApplicable;
            return;
        };
        if !self.task_preview_enabled {
            self.task_preview.state = TaskPreviewState::Disabled;
            return;
        }

        let ui = UiSnapshot {
            agent: crate::agent::AgentState::default(),
            capture: None,
            theme: theme::mode_label(self.dark),
            handles: Vec::new(),
            viewport: None,
            camera: None,
            grid: self.session.view().grid(),
            display: self.session.view().display(),
            text_open: self.text_open,
            text_source: self.text_buffer.clone(),
            bom_open: self.bom_open,
            agent_open: self.agent_open,
            diff_open: self.diff_open,
            measure_open: self.measure_open,
            ..UiSnapshot::default()
        };
        let mut scratch = self.session.clone_document();
        let before: BTreeMap<String, (bool, bool, usize, Placement)> = scratch
            .features()
            .iter()
            .map(|feature| {
                let ptr = feature
                    .body
                    .as_ref()
                    .map(|b| std::sync::Arc::as_ptr(b) as usize)
                    .unwrap_or(0);
                (
                    feature.id.clone(),
                    (feature.suppressed, feature.hidden, ptr, feature.placement),
                )
            })
            .collect();

        match self
            .registry
            .call(&command, effective_params.clone(), &mut scratch, &ui)
        {
            Ok(_) => {
                let after_map: BTreeMap<String, (bool, bool, usize, Placement)> = scratch
                    .features()
                    .iter()
                    .map(|feature| {
                        let ptr = feature
                            .body
                            .as_ref()
                            .map(|b| std::sync::Arc::as_ptr(b) as usize)
                            .unwrap_or(0);
                        (
                            feature.id.clone(),
                            (feature.suppressed, feature.hidden, ptr, feature.placement),
                        )
                    })
                    .collect();

                let mut hidden_sources = Vec::new();
                for (id, prev) in &before {
                    match after_map.get(id) {
                        None => hidden_sources.push(id.clone()),
                        Some(next) if next != prev => hidden_sources.push(id.clone()),
                        Some(_) => {}
                    }
                }

                let target_placement = ["id", "a", "target", "first"]
                    .iter()
                    .find_map(|key| effective_params.get(*key).and_then(Value::as_str))
                    .filter(|id| hidden_sources.iter().any(|h| h == id))
                    .and_then(|id| self.session.features().iter().find(|f| f.id == id))
                    .map(|f| f.placement);

                let mut entities = Vec::new();
                for feature in scratch.features() {
                    if feature.suppressed || feature.hidden {
                        continue;
                    }
                    let Some(body) = feature.body.as_ref() else {
                        continue;
                    };
                    let ptr = std::sync::Arc::as_ptr(body) as usize;
                    let is_new = !before.contains_key(&feature.id);
                    let include = match before.get(&feature.id) {
                        None => true,
                        Some((sup, hid, old_ptr, old_place)) => {
                            *sup || *hid || *old_ptr != ptr || *old_place != feature.placement
                        }
                    };
                    if include {
                        let preview_id = format!("{TASK_PREVIEW_PREFIX}{}", entities.len());
                        let preview_placement = if is_new && tone != PreviewTone::Additive {
                            target_placement.unwrap_or(feature.placement)
                        } else {
                            feature.placement
                        };
                        let mut entity = crate::session::display::entity(
                            body,
                            &preview_id,
                            true,
                            preview_placement,
                        );
                        entity.emphasis = Emphasis::Preselected;
                        entities.push(entity);
                    }
                }

                let mut tool_wireframes = Vec::new();
                if tone == PreviewTone::Subtractive {
                    let tool_id = ["b", "tool", "other", "second", "cut"]
                        .iter()
                        .find_map(|key| effective_params.get(*key).and_then(Value::as_str));
                    if let Some(tid) = tool_id
                        && let Some(entity) = self
                            .session
                            .scene()
                            .into_iter()
                            .find(|e| e.visible && e.id.to_string() == tid)
                    {
                        for curve in &entity.edges {
                            let pts = curve.sampled_between();
                            if pts.len() >= 2 {
                                tool_wireframes.push(pts);
                            }
                        }
                    }
                }

                self.task_preview.state = TaskPreviewState::Ready(TaskPreviewData {
                    hidden_sources,
                    entities,
                    tone,
                    tool_wireframes,
                });
            }
            Err(err) => {
                let drawn = self.session_drawn_entity_ids();
                let conflicts: Vec<String> = super::extract_entity_params(&effective_params)
                    .into_iter()
                    .filter(|id| drawn.contains(id))
                    .collect();
                self.task_preview.state = TaskPreviewState::Refused {
                    reason: err.to_string(),
                    conflicts,
                };
            }
        }
    }

    fn session_drawn_entity_ids(&self) -> Vec<String> {
        self.session
            .scene()
            .into_iter()
            .filter(crate::gpu::drawn)
            .map(|e| e.id.to_string())
            .collect()
    }

    pub(super) fn push_task_preview_highlights(
        &self,
        out: &mut Vec<crate::gpu::Highlight>,
        entity_index: &dyn Fn(&str) -> Option<u32>,
        t: &Tokens,
        early_only: bool,
    ) {
        if self.task.is_none() && self.source_edit.is_none() && self.push_pull_task.is_none() {
            return;
        }
        let push = |out: &mut Vec<crate::gpu::Highlight>, item: crate::gpu::Highlight| {
            if out.len() < crate::gpu::MAX_HIGHLIGHTS {
                out.push(item);
            }
        };
        if early_only {
            match &self.task_preview.state {
                TaskPreviewState::Refused { conflicts, .. } => {
                    let active_diag = self.active_diagnostic_entities();
                    for cid in conflicts {
                        if active_diag.contains(cid) && self.source_edit.is_none() {
                            continue;
                        }
                        if let Some(entity) = entity_index(cid) {
                            push(
                                out,
                                crate::gpu::Highlight {
                                    kind: crate::gpu::HighlightKind::Entity,
                                    entity,
                                    index: 0,
                                    rgba: crate::gpu::linear(
                                        t.axis_x.r, t.axis_x.g, t.axis_x.b, 0.42,
                                    ),
                                },
                            );
                        }
                    }
                }
                TaskPreviewState::Ready(data) => {
                    let (col, alpha) = match data.tone {
                        PreviewTone::Additive => (t.accent, 0.24),
                        PreviewTone::Modify => (t.ok, 0.24),
                        PreviewTone::Subtractive => (t.warning, 0.26),
                    };
                    for preview_entity in &data.entities {
                        if let Some(idx) = entity_index(&preview_entity.id.to_string()) {
                            push(
                                out,
                                crate::gpu::Highlight {
                                    kind: crate::gpu::HighlightKind::Entity,
                                    entity: idx,
                                    index: 0,
                                    rgba: crate::gpu::linear(col.r, col.g, col.b, alpha),
                                },
                            );
                        }
                    }
                }
                _ => {}
            }
            return;
        }

        let Some(task) = self.task.as_ref() else {
            return;
        };

        // Semantic slot role highlights when preview is off/N/A or for dual-body tasks like Fit.
        let show_slots =
            !self.has_active_task_preview() || task.command == cadio_model::commands::FIT;
        if !show_slots {
            return;
        }
        let tone = preview_tone(&task.command, &task.params);
        let (slot0_col, slot1_col) = slot_role_colors(t, tone);
        let slot0_id = ["id", "a", "target", "first"]
            .iter()
            .find_map(|key| task.params.get(*key).and_then(Value::as_str));
        let slot1_id = ["b", "tool", "second", "other", "cut"]
            .iter()
            .find_map(|key| task.params.get(*key).and_then(Value::as_str));
        if let Some(id0) = slot0_id
            && let Some(entity) = entity_index(id0)
        {
            push(
                out,
                crate::gpu::Highlight {
                    kind: crate::gpu::HighlightKind::Entity,
                    entity,
                    index: 0,
                    rgba: crate::gpu::linear(slot0_col.r, slot0_col.g, slot0_col.b, 0.30),
                },
            );
        }
        if let Some(id1) = slot1_id
            && slot0_id != Some(id1)
            && let Some(entity) = entity_index(id1)
        {
            push(
                out,
                crate::gpu::Highlight {
                    kind: crate::gpu::HighlightKind::Entity,
                    entity,
                    index: 0,
                    rgba: crate::gpu::linear(slot1_col.r, slot1_col.g, slot1_col.b, 0.34),
                },
            );
        }
    }

    pub(super) fn restore_task_saved_selection(&mut self, saved: Option<(PickFilter, Vec<Pick>)>) {
        let Some((saved_filter, saved_picks)) = saved else {
            return;
        };
        self.session
            .view_mut()
            .selection_mut()
            .set_filter(saved_filter);
        if self.session.view().selection().picks().is_empty() && !saved_picks.is_empty() {
            let valid_ids: Vec<String> = self
                .session
                .features()
                .iter()
                .filter(|f| !f.suppressed && !f.hidden)
                .map(|f| f.id.clone())
                .collect();
            let valid_picks: Vec<Pick> = saved_picks
                .into_iter()
                .filter(|p| {
                    saved_filter.allows(p.kind)
                        && valid_ids.iter().any(|id| *id == p.entity.to_string())
                })
                .collect();
            if !valid_picks.is_empty() {
                self.session
                    .view_mut()
                    .selection_mut()
                    .apply_box(valid_picks, false);
            }
        }
    }

    pub(super) fn handle_task_preview_command(&mut self, params: &Value) -> bool {
        let next = params
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(!self.task_preview_enabled);
        self.task_preview_enabled = next;
        self.refresh_task_preview();
        next
    }

    pub(super) fn handle_task_slot_command(
        &mut self,
        key: &str,
        clear: bool,
    ) -> Result<(bool, String), String> {
        let Some(task) = self.task.as_mut() else {
            return Err("no task is open".to_owned());
        };
        let cmd = task.command.clone();
        if clear {
            if let Some(map) = task.params.as_object_mut() {
                map.remove(key);
            }
        } else if key != "edges" {
            task.active_slot = Some(key.to_owned());
        }
        self.refresh_task_preview();
        Ok((true, cmd))
    }

    pub(super) fn task_preview_status_parts(&self, t: &Tokens) -> (bool, String, Rgba) {
        match &self.task_preview.state {
            TaskPreviewState::NotApplicable => (false, String::new(), t.muted),
            TaskPreviewState::Disabled => (false, "Preview off".to_owned(), t.muted),
            TaskPreviewState::Ready(_) => (true, "Live preview".to_owned(), t.ok),
            TaskPreviewState::Refused { reason, .. } => (true, reason.clone(), t.axis_x),
        }
    }

    pub(super) fn task_banner(
        &self,
        t: &Tokens,
        viewport_w: f32,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.sketch.is_some() || self.picker.is_some() || self.confirm.is_some() || self.switcher
        {
            return None;
        }
        let task = self.task.as_ref()?;
        let cmd_short = self
            .registry
            .get(&task.command)
            .map(|c| c.short)
            .unwrap_or("Task");
        let applicable = preview_tone(&task.command, &task.params).is_some();
        let (has_status, status_text, status_col) = self.task_preview_status_parts(t);
        let subtitle = if matches!(self.task_preview.state, TaskPreviewState::Refused { .. }) {
            status_text.clone()
        } else {
            task_guidance_text(&task.command, &task.params)
        };
        let subtitle_color = if matches!(self.task_preview.state, TaskPreviewState::Refused { .. })
        {
            t.axis_x
        } else {
            t.dim
        };

        let preview_btn = applicable.then(|| {
            let active = self.task_preview_enabled;
            let glyph = if active {
                CadioIcon::Eye
            } else {
                CadioIcon::EyeOff
            };
            named_command(
                "task:banner:preview",
                "ui.task_preview",
                json!({}),
                div()
                    .id("task-banner-preview")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(t.control_height))
                    .rounded(px(t.radius_control))
                    .bg(if active { t.accent_soft } else { t.chip })
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.call("ui.task_preview", json!({}), cx);
                        cx.notify();
                    }))
                    .child(icon(glyph).xsmall().text_color(if active {
                        t.accent_ink
                    } else {
                        t.muted
                    })),
            )
        });

        let dot_color = if has_status { status_col } else { t.accent };

        let (top_offset, left_inset, right_inset, card_max_w) =
            self.floating_banner_layout(t, viewport_w, 368.0);
        let card = named(
            "task:banner",
            div()
                .id("viewport-task-banner")
                .flex()
                .items_center()
                .gap(px(6.))
                .max_w(px(card_max_w))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(t.radius_card))
                .bg(t.card)
                .border_1()
                .border_color(
                    if matches!(self.task_preview.state, TaskPreviewState::Refused { .. }) {
                        t.axis_x
                    } else {
                        t.card_border
                    },
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(div().size(px(6.)).rounded_full().flex_none().bg(dot_color))
                .child(
                    div()
                        .text_size(px(t.text_caption))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.ink)
                        .whitespace_nowrap()
                        .child(cmd_short),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(t.text_micro))
                        .text_color(subtitle_color)
                        .child(subtitle),
                )
                .children(preview_btn)
                .child(named_command(
                    "task:banner:run",
                    "ui.task_commit",
                    json!({}),
                    div()
                        .id("task-banner-run")
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(t.control_height))
                        .px(px(7.))
                        .rounded(px(t.radius_control))
                        .bg(t.accent)
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.on_accent)
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(|s| s.bg(t.pressed))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            let _ = this.call("ui.task_commit", json!({}), cx);
                            cx.notify();
                        }))
                        .child("Run"),
                ))
                .child(named_command(
                    "task:banner:cancel",
                    "ui.task_cancel",
                    json!({}),
                    div()
                        .id("task-banner-cancel")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(t.control_height))
                        .rounded(px(t.radius_control))
                        .bg(t.chip)
                        .text_size(px(t.text_caption))
                        .text_color(t.dim)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            let _ = this.call("ui.task_cancel", json!({}), cx);
                            cx.notify();
                        }))
                        .child("×"),
                )),
        );

        Some(
            div()
                .absolute()
                .top(px(top_offset))
                .left(px(left_inset))
                .right(px(right_inset))
                .flex()
                .justify_center()
                .child(card),
        )
    }
}
