//! Multi-document parked-tab state and tab lifecycle operations for [`Shell`].
//!
//! Only the active tab's [`Session`] and pane flags live directly on [`Shell`];
//! inactive tabs stay parked in [`DocumentTabSlot`] snapshots so switching tabs
//! swaps document state, camera, selection, undo history, and open side panes
//! atomically without losing work.

use std::path::{Path, PathBuf};

use gpui_kit::App;
use serde_json::{Value, json};

use crate::session::builtin::{
    SourceMode, TabActionInfo, TabSummaryInfo, TabsInfo, document_tab_title,
};
use crate::session::{CommandError, Session};

use super::overlays::Confirm;
use super::properties::RefusalCard;
use super::ribbon::RibbonTab;
use super::sketch::Sketch;
use super::{Outcome, Shell, drawing_view};

/// One slot in the App Bar's open document tab strip.
pub(super) struct DocumentTabSlot {
    pub id: u64,
    /// `None` while this slot is the active tab on [`Shell`]; `Some(...)` while parked.
    pub parked: Option<ParkedTab>,
}

/// Complete per-tab snapshot saved while a document tab is parked.
pub(super) struct ParkedTab {
    pub session: Session,
    pub needs_fit: bool,
    pub fitted: Option<(f32, f32)>,
    pub applied_layout: Option<(f32, f32)>,
    pub text_open: bool,
    pub source_mode: SourceMode,
    pub source_rust_copied: bool,
    pub text_buffer: String,
    pub text_synced_revision: Option<u64>,
    pub text_dirty: bool,
    pub rust_editing: bool,
    pub rust_edit_buffer: String,
    pub rust_cursor: usize,
    pub rust_anchor: Option<usize>,
    pub rust_desired_col: Option<usize>,
    pub rust_edit_error: Option<String>,
    pub rust_jump_line: Option<usize>,
    pub sketch: Option<Sketch>,
    pub explicit_face_selected: bool,
    pub tab: usize,
    pub active_tab: RibbonTab,
    pub saved_tab: usize,
    pub last_sketch_active: bool,
    pub last_drawing_open: bool,
    pub drawing_view_open: bool,
    pub drawing_view_state: drawing_view::DrawingViewState,
    pub bom_open: bool,
    pub agent_open: bool,
    pub diff_open: bool,
    pub diff: Option<Value>,
    pub explode_open: bool,
    pub measure_open: bool,
    pub last_outcome: Option<Outcome>,
    pub recognized_features: Option<(String, u64, crate::session::RecognizedFeaturesInfo)>,
    pub last_heal_report: Option<(String, u64, crate::session::HealResult)>,
    pub diagnostic_hover: Vec<String>,
    pub diagnostic_focus: Vec<String>,
    pub last_refusal_targets: Vec<String>,
    pub findings_dismissed: bool,
    pub refusal_card: Option<RefusalCard>,
}

impl ParkedTab {
    pub(super) fn fresh() -> Self {
        Self::with_session(Session::new())
    }

    pub(super) fn with_session(session: Session) -> Self {
        Self {
            session,
            needs_fit: true,
            fitted: None,
            applied_layout: None,
            text_open: false,
            source_mode: SourceMode::Program,
            source_rust_copied: false,
            text_buffer: String::new(),
            text_synced_revision: None,
            text_dirty: false,
            rust_editing: false,
            rust_edit_buffer: String::new(),
            rust_cursor: 0,
            rust_anchor: None,
            rust_desired_col: None,
            rust_edit_error: None,
            rust_jump_line: None,
            sketch: None,
            explicit_face_selected: false,
            tab: 0,
            active_tab: RibbonTab::Model,
            saved_tab: 0,
            last_sketch_active: false,
            last_drawing_open: false,
            drawing_view_open: false,
            drawing_view_state: drawing_view::DrawingViewState::new(),
            bom_open: false,
            agent_open: false,
            diff_open: false,
            diff: None,
            explode_open: false,
            measure_open: false,
            last_outcome: None,
            recognized_features: None,
            last_heal_report: None,
            diagnostic_hover: Vec::new(),
            diagnostic_focus: Vec::new(),
            last_refusal_targets: Vec::new(),
            findings_dismissed: false,
            refusal_card: None,
        }
    }
}

fn canonical_path_key(path: &str) -> PathBuf {
    let p = Path::new(path);
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

impl Shell {
    /// Returns the [`Session`] for tab `idx` (live for active tab, parked otherwise).
    pub(super) fn tab_session(&self, idx: usize) -> Option<&Session> {
        if idx == self.active_doc_tab {
            Some(&self.session)
        } else {
            self.doc_tabs
                .get(idx)
                .and_then(|slot| slot.parked.as_ref().map(|p| &p.session))
        }
    }

    /// Returns the display title for tab `idx`.
    pub(super) fn tab_title(&self, idx: usize) -> String {
        self.tab_session(idx)
            .map(document_tab_title)
            .unwrap_or_else(|| "part".to_owned())
    }

    /// Returns whether tab `idx` has unsaved document or source-buffer edits.
    pub(super) fn tab_is_dirty(&self, idx: usize) -> bool {
        if idx == self.active_doc_tab {
            self.session.is_dirty() || self.text_dirty
        } else {
            self.doc_tabs
                .get(idx)
                .and_then(|slot| slot.parked.as_ref())
                .is_some_and(|p| p.session.is_dirty() || p.text_dirty)
        }
    }

    /// Whether the active tab is a clean, untouched empty document ready to receive an open file.
    pub(super) fn is_untouched_clean_empty_tab(&self) -> bool {
        self.session.features().is_empty()
            && !self.session.is_dirty()
            && self.session.path().is_none()
            && self.sketch.is_none()
            && self.session.pending().is_none()
    }

    /// Finds an open tab matching `path` by canonical filesystem path.
    pub(super) fn find_tab_by_path(&self, path: &str) -> Option<usize> {
        let needle = canonical_path_key(path);
        (0..self.doc_tabs.len()).find(|&idx| {
            self.tab_session(idx)
                .and_then(Session::path)
                .is_some_and(|existing| canonical_path_key(existing) == needle)
        })
    }

    /// Clears transient task overlays, drags, menus, and pending previews before swapping tabs.
    pub(super) fn clear_transient_overlays_for_tab_switch(&mut self) {
        let _ = self.rebuild_scheduler.cancel();
        self.drag = None;
        self.param_drag = None;
        self.literal_drag = None;
        self.doc_param_drag = None;
        self.explode_drag = None;
        self.section_drag = None;
        self.marquee = None;
        self.gizmo_drag = None;
        self.gizmo_hover = None;
        self.gizmo_badge_hover = None;
        self.gizmo_inline = None;
        self.cancel_mate_wizard();
        self.clear_mate_preview();
        self.cancel_task();
        self.mirror_task = None;
        self.pattern_task = None;
        self.chamfer_task = None;
        self.draft_task = None;
        self.loft_task = None;
        self.push_pull_task = None;
        self.config_draft = None;
        self.editing_doc_param = None;
        self.typed = None;
        self.focused_param = None;
        self.source_edit = None;
        self.source_edit_dragging = false;
        self.rust_scrub = None;
        self.locked_badge_drag = None;
        self.source_hover_line = None;
        self.design_hover_line = None;
        self.source_hover_entities.clear();
        self.tree_menu = None;
        self.viewport_menu = None;
        self.ribbon_menu = None;
        self.switcher = false;
        self.picker = None;
        self.confirm = None;
        self.clear_pending_patch();
        self.last_row_click = None;
        self.hovered_tip = None;
    }

    fn swap_tab_state(&mut self, incoming: ParkedTab) -> ParkedTab {
        ParkedTab {
            session: std::mem::replace(&mut self.session, incoming.session),
            needs_fit: std::mem::replace(&mut self.needs_fit, incoming.needs_fit),
            fitted: std::mem::replace(&mut self.fitted, incoming.fitted),
            applied_layout: std::mem::replace(&mut self.applied_layout, incoming.applied_layout),
            text_open: std::mem::replace(&mut self.text_open, incoming.text_open),
            source_mode: std::mem::replace(&mut self.source_mode, incoming.source_mode),
            source_rust_copied: std::mem::replace(
                &mut self.source_rust_copied,
                incoming.source_rust_copied,
            ),
            text_buffer: std::mem::replace(&mut self.text_buffer, incoming.text_buffer),
            text_synced_revision: std::mem::replace(
                &mut self.text_synced_revision,
                incoming.text_synced_revision,
            ),
            text_dirty: std::mem::replace(&mut self.text_dirty, incoming.text_dirty),
            rust_editing: std::mem::replace(&mut self.rust_editing, incoming.rust_editing),
            rust_edit_buffer: std::mem::replace(
                &mut self.rust_edit_buffer,
                incoming.rust_edit_buffer,
            ),
            rust_cursor: std::mem::replace(&mut self.rust_cursor, incoming.rust_cursor),
            rust_anchor: std::mem::replace(&mut self.rust_anchor, incoming.rust_anchor),
            rust_desired_col: std::mem::replace(
                &mut self.rust_desired_col,
                incoming.rust_desired_col,
            ),
            rust_edit_error: std::mem::replace(&mut self.rust_edit_error, incoming.rust_edit_error),
            rust_jump_line: std::mem::replace(&mut self.rust_jump_line, incoming.rust_jump_line),
            sketch: std::mem::replace(&mut self.sketch, incoming.sketch),
            explicit_face_selected: std::mem::replace(
                &mut self.explicit_face_selected,
                incoming.explicit_face_selected,
            ),
            tab: std::mem::replace(&mut self.tab, incoming.tab),
            active_tab: std::mem::replace(&mut self.active_tab, incoming.active_tab),
            saved_tab: std::mem::replace(&mut self.saved_tab, incoming.saved_tab),
            last_sketch_active: std::mem::replace(
                &mut self.last_sketch_active,
                incoming.last_sketch_active,
            ),
            last_drawing_open: std::mem::replace(
                &mut self.last_drawing_open,
                incoming.last_drawing_open,
            ),
            drawing_view_open: std::mem::replace(
                &mut self.drawing_view_open,
                incoming.drawing_view_open,
            ),
            drawing_view_state: std::mem::replace(
                &mut self.drawing_view_state,
                incoming.drawing_view_state,
            ),
            bom_open: std::mem::replace(&mut self.bom_open, incoming.bom_open),
            agent_open: std::mem::replace(&mut self.agent_open, incoming.agent_open),
            diff_open: std::mem::replace(&mut self.diff_open, incoming.diff_open),
            diff: std::mem::replace(&mut self.diff, incoming.diff),
            explode_open: std::mem::replace(&mut self.explode_open, incoming.explode_open),
            measure_open: std::mem::replace(&mut self.measure_open, incoming.measure_open),
            last_outcome: std::mem::replace(&mut self.last_outcome, incoming.last_outcome),
            recognized_features: std::mem::replace(
                &mut self.recognized_features,
                incoming.recognized_features,
            ),
            last_heal_report: std::mem::replace(
                &mut self.last_heal_report,
                incoming.last_heal_report,
            ),
            diagnostic_hover: std::mem::replace(
                &mut self.diagnostic_hover,
                incoming.diagnostic_hover,
            ),
            diagnostic_focus: std::mem::replace(
                &mut self.diagnostic_focus,
                incoming.diagnostic_focus,
            ),
            last_refusal_targets: std::mem::replace(
                &mut self.last_refusal_targets,
                incoming.last_refusal_targets,
            ),
            findings_dismissed: std::mem::replace(
                &mut self.findings_dismissed,
                incoming.findings_dismissed,
            ),
            refusal_card: std::mem::replace(&mut self.refusal_card, incoming.refusal_card),
        }
    }

    pub(super) fn fit_camera_if_painted(&mut self) {
        self.needs_fit = true;
        let (width, height) = self.painted.get();
        if width >= 8.0
            && height >= 8.0
            && let Some(bounds) = self.session.scene_bounds()
        {
            self.session
                .view_mut()
                .camera_mut()
                .fit(bounds, cadio_viewer::Viewport::new(width, height));
            self.needs_fit = false;
            self.fitted = Some((width, height));
        }
    }

    /// Parks the active document tab and opens a fresh empty tab at the end of the strip.
    pub(super) fn new_document_tab(&mut self) -> usize {
        self.clear_transient_overlays_for_tab_switch();
        let parked = self.swap_tab_state(ParkedTab::fresh());
        self.doc_tabs[self.active_doc_tab].parked = Some(parked);
        let id = self.next_doc_tab_id;
        self.next_doc_tab_id += 1;
        self.doc_tabs.push(DocumentTabSlot { id, parked: None });
        self.active_doc_tab = self.doc_tabs.len() - 1;
        self.recent_shown = Some(Self::snapshot_recent());
        self.apply_document_layout();
        self.sync_contextual_tab();
        self.active_doc_tab
    }

    /// Switches to open document tab `idx`, parking the current tab cleanly.
    pub(super) fn switch_document_tab(&mut self, idx: usize) -> Result<bool, CommandError> {
        if idx >= self.doc_tabs.len() {
            return Err(CommandError::Refused(format!(
                "no document tab at index {idx}"
            )));
        }
        self.clear_transient_overlays_for_tab_switch();
        if idx == self.active_doc_tab {
            return Ok(false);
        }
        let incoming = self.doc_tabs[idx]
            .parked
            .take()
            .ok_or_else(|| CommandError::Refused(format!("tab {idx} is not parked")))?;
        let parked = self.swap_tab_state(incoming);
        self.doc_tabs[self.active_doc_tab].parked = Some(parked);
        self.active_doc_tab = idx;
        self.apply_document_layout();
        self.sync_contextual_tab();
        Ok(true)
    }

    /// Opens `path` in a tab: focuses existing matching tab, reuses an untouched empty active
    /// tab, or parks the current tab and opens `path` in a new tab.
    pub(super) fn open_document_in_tab(
        &mut self,
        path: &str,
        cx: &mut App,
    ) -> Result<(bool, bool), CommandError> {
        if path.trim().is_empty() {
            return Err(CommandError::Refused("path must not be empty".to_owned()));
        }
        if let Some(existing_idx) = self.find_tab_by_path(path) {
            let switched = self.switch_document_tab(existing_idx)?;
            return Ok((false, switched));
        }
        if self.is_untouched_clean_empty_tab() {
            self.call("doc.open", json!({ "path": path }), cx)?;
            return Ok((false, false));
        }

        // Replay into an isolated candidate session first so an unreadable/invalid file leaves
        // all open tabs and dirty edits untouched.
        let mut candidate = Session::new();
        let ui = self.ui_snapshot(cx);
        self.registry
            .call("doc.open", json!({ "path": path }), &mut candidate, &ui)?;

        self.clear_transient_overlays_for_tab_switch();
        let parked = self.swap_tab_state(ParkedTab::with_session(candidate));
        self.doc_tabs[self.active_doc_tab].parked = Some(parked);
        let id = self.next_doc_tab_id;
        self.next_doc_tab_id += 1;
        self.doc_tabs.push(DocumentTabSlot { id, parked: None });
        self.active_doc_tab = self.doc_tabs.len() - 1;
        self.recent_shown = Some(Self::snapshot_recent());
        self.sync_text_buffer_if_clean();
        self.sync_source_scroll_to_selection();
        self.fit_camera_if_painted();
        self.apply_document_layout();
        self.sync_contextual_tab();
        Ok((true, true))
    }

    /// Closes tab `idx`; prompts `confirm_bar` when dirty unless `discard` is true.
    pub(super) fn close_document_tab(
        &mut self,
        idx: usize,
        discard: bool,
    ) -> Result<(bool, bool), CommandError> {
        if idx >= self.doc_tabs.len() {
            return Err(CommandError::Refused(format!(
                "no document tab at index {idx}"
            )));
        }
        if self.tab_is_dirty(idx) && !discard {
            let name = self.tab_title(idx);
            self.picker = None;
            self.switcher = false;
            self.ribbon_menu = None;
            self.confirm = Some(Confirm::CloseTab { index: idx, name });
            return Err(CommandError::Refused(format!(
                "tab {idx} has unsaved changes: save it, or close with discard: true"
            )));
        }

        if self.doc_tabs.len() == 1 {
            self.clear_transient_overlays_for_tab_switch();
            let _ = self.swap_tab_state(ParkedTab::fresh());
            self.active_doc_tab = 0;
            self.recent_shown = Some(Self::snapshot_recent());
            self.apply_document_layout();
            self.sync_contextual_tab();
            return Ok((true, false));
        }

        let closing_active = idx == self.active_doc_tab;
        if closing_active {
            let neighbor = if idx + 1 < self.doc_tabs.len() {
                idx + 1
            } else {
                idx - 1
            };
            self.switch_document_tab(neighbor)?;
        } else {
            self.confirm = None;
        }
        self.doc_tabs.remove(idx);
        if idx < self.active_doc_tab {
            self.active_doc_tab -= 1;
        }
        self.sync_contextual_tab();
        Ok((true, closing_active))
    }

    pub(super) fn tab_action_info(
        &self,
        switched: bool,
        created: bool,
        closed: bool,
    ) -> TabActionInfo {
        TabActionInfo {
            active: self.active_doc_tab,
            count: self.doc_tabs.len(),
            title: document_tab_title(&self.session),
            path: self.session.path().map(str::to_owned),
            dirty: self.tab_is_dirty(self.active_doc_tab),
            switched,
            created,
            closed,
        }
    }

    pub(super) fn tabs_info(&self) -> TabsInfo {
        let tabs = (0..self.doc_tabs.len())
            .filter_map(|index| {
                let session = self.tab_session(index)?;
                Some(TabSummaryInfo {
                    index,
                    id: self.doc_tabs[index].id,
                    title: document_tab_title(session),
                    name: session.name().to_owned(),
                    path: session.path().map(str::to_owned),
                    dirty: self.tab_is_dirty(index),
                    active: index == self.active_doc_tab,
                    features: session.features().len(),
                })
            })
            .collect();
        TabsInfo {
            active: self.active_doc_tab,
            count: self.doc_tabs.len(),
            tabs,
        }
    }
}
