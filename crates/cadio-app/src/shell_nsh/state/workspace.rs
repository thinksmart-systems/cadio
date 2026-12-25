use super::*;
use crate::workspace::{Mode, Sheet};

#[derive(Default)]
pub(in crate::shell_nsh) struct Panels {
    pub source: bool,
    pub source_draft: Option<String>,
    pub bom: bool,
    pub measure: bool,
    pub details: bool,
    pub navigation: bool,
    pub fit_collapsed: bool,
    pub blank_collapsed: bool,
    pub dimension_focus: (u64, String),
    pub marquee: bool,
    pub pin_mode: bool,
    pub explode: bool,
    pub motor: bool,
}

impl Workbench {
    pub(in crate::shell_nsh) fn close_focus_popovers(&mut self) {
        self.ribbon_menu = None;
        self.share_open = false;
        self.palette = false;
        self.focus_create = false;
        if self.workspace.focus {
            self.switcher = false;
            self.workspace.focus_parameters = false;
            self.workspace.focus_parts = false;
            self.workspace.focus_history = false;
        }
    }

    pub(in crate::shell_nsh) fn close_explode_popover(&mut self) {
        self.tabs[self.active].panels.explode = false;
    }

    pub(in crate::shell_nsh) fn dismiss_focus_task_card(&mut self) {
        if self.tabs[self.active].panels.measure {
            self.tabs[self.active].panels.measure = false;
        }
        if self.task.is_some()
            || self.typed.active().is_some()
            || self.mate_preview.is_some()
            || self.session().pending().is_some()
        {
            self.dismiss_for_task();
        }
    }

    pub(super) fn escape_overlay(&mut self) -> Option<&'static str> {
        if self.share_open {
            self.share_open = false;
            Some("share")
        } else if self.ribbon_menu.take().is_some() {
            Some("ribbon_menu")
        } else if self.menu.take().is_some() {
            Some("menu")
        } else if self.pending_close.take().is_some() {
            Some("confirm")
        } else if self.switcher {
            self.switcher = false;
            Some("switcher")
        } else if self.focus_create_open() {
            self.focus_create = false;
            Some("focus_create")
        } else if self.picker {
            self.picker = false;
            Some("picker")
        } else if self.palette {
            self.palette = false;
            self.query.clear();
            Some("palette")
        } else if self.cancel_gizmo() {
            Some("gizmo")
        } else if self.workspace.focus && self.workspace.focus_parts {
            self.workspace.focus_parts = false;
            Some("focus_parts")
        } else if self.workspace.focus && self.workspace.focus_history {
            self.workspace.focus_history = false;
            Some("focus_history")
        } else if self.workspace.focus && self.workspace.focus_parameters {
            self.workspace.focus_parameters = false;
            Some("focus_parameters")
        } else if let Some(source) = self.escape_source() {
            Some(source)
        } else if self.clear_sweep() {
            Some("kinematic_sweep")
        } else if self.mate_preview.take().is_some() {
            self.clear_task_scene();
            Some("mate_preview")
        } else if let Some(typed) = self.clear_typed() {
            Some(typed)
        } else if self.task.is_some() {
            self.dismiss();
            Some("task")
        } else if self.dismiss_review() {
            self.workspace.agent_bar_refine = false;
            Some("patch")
        } else if self.tabs[self.active].pin.active_target.is_some() {
            self.clear_active_pin();
            Some("pin_target")
        } else if std::mem::take(&mut self.tabs[self.active].panels.pin_mode) {
            Some("pin_mode")
        } else if self.workspace.agent_bar_expanded {
            self.workspace.agent_bar_expanded = false;
            self.workspace.agent_bar_refine = false;
            Some("agent_bar")
        } else if std::mem::take(&mut self.tabs[self.active].panels.marquee) {
            Some("box_select")
        } else if self.dismiss_dimension() {
            Some("sketch_input")
        } else if self.clear_sketch_selection() {
            Some("sketch_selection")
        } else if self.sketch_open() {
            self.cancel_sketch();
            Some("sketch")
        } else {
            None
        }
    }

    pub(in crate::shell_nsh) fn toggle_ribbon_menu(
        &mut self,
        menu: crate::ribbon::RibbonMenu,
    ) -> CallOutcome {
        let next = (self.ribbon_menu != Some(menu)).then_some(menu);
        if next.is_some() {
            self.close_focus_popovers();
        }
        self.ribbon_menu = next;
        done(json!({"menu": menu.as_str(), "open": self.ribbon_menu.is_some()}))
    }

    pub(in crate::shell_nsh) fn toggle_share_popover(&mut self) -> CallOutcome {
        let next = !self.share_open;
        if next {
            self.close_focus_popovers();
        }
        self.share_open = next;
        done(json!({"open": self.share_open}))
    }

    pub(super) fn edit_selected_bore(&mut self) -> Result<(), CommandError> {
        let h = self
            .projected_gizmos()
            .into_iter()
            .find(|g| g.handle.is_bore() && self.bore_selected())
            .ok_or_else(|| refusal("Select an editable bore"))?;
        self.begin_gizmo(&h.handle.name, h.start)?;
        self.end_gizmo()
    }

    pub(in crate::shell_nsh) fn measurement_pair(d: &Session) -> Option<[String; 2]> {
        if d.view().isolated().is_some() {
            return None;
        }
        let mut placed = d
            .computed_features()
            .iter()
            .filter(|f| !f.hidden && !f.suppressed && f.occurrence().is_some());
        let pair = [placed.next()?.id.clone(), placed.next()?.id.clone()];
        placed.next().is_none().then_some(pair)
    }

    pub(in crate::shell_nsh) fn mode_tools(&self, mode: Mode) -> bool {
        !self.workspace.focus
            && !self.workspace.expanded
            && self.ribbon == "Model"
            && self.mode() == mode
    }

    /// Whether the window is currently in Swiss Focus mode (`Focus | Pro`).
    pub fn focus_mode(&self) -> bool {
        self.workspace.focus
    }

    /// Explicitly switch between Focus and Pro modes (used by Pro-mode integration harnesses).
    pub fn set_focus_mode(&mut self, focus: bool) {
        self.workspace.focus = focus;
    }

    /// Construct a fresh Pro-mode workbench for integration tests targeting Pro chrome.
    pub fn pro() -> Self {
        let mut wb = Self::new();
        wb.set_focus_mode(false);
        wb
    }

    /// Whether the Focus-mode `PARAMETERS` drawer is currently expanded.
    pub fn focus_parameters_open(&self) -> bool {
        self.workspace.focus && self.workspace.focus_parameters
    }

    /// Whether the Focus-mode `Parts` floating card is currently expanded.
    pub fn focus_parts_open(&self) -> bool {
        self.workspace.focus && self.workspace.focus_parts
    }

    /// Whether the Focus-mode `History` floating card is currently expanded.
    pub fn focus_history_open(&self) -> bool {
        self.workspace.focus && self.workspace.focus_history
    }

    /// Whether the Focus-mode mid-left `+` Create trigger and popover are eligible to display/open.
    pub(in crate::shell_nsh) fn can_open_focus_create(&self) -> bool {
        self.workspace.focus
            && !self.start
            && !self.sketch_open()
            && !self.drawing().is_open()
            && self.task.is_none()
            && self.typed.active().is_none()
            && self.previewed_task().is_none()
            && self.session().pending().is_none()
            && !self.panels().measure
            && !self.picker
            && !self.palette
            && !self.quit_dialog
            && self.closing_tab().is_none()
            && self.menu.is_none()
            && self.session().view().selection().picks().is_empty()
    }

    /// Whether the Focus-mode `+` Create popover is currently expanded.
    pub fn focus_create_open(&self) -> bool {
        self.focus_create && self.can_open_focus_create()
    }

    /// Open or close the Focus-mode `+` Create popover while enforcing eligibility & mutual exclusion.
    pub(in crate::shell_nsh) fn set_focus_create(&mut self, open: bool) {
        if open {
            if !self.can_open_focus_create() {
                self.focus_create = false;
                return;
            }
            self.close_focus_popovers();
            self.workspace.agent_bar_expanded = false;
            self.workspace.agent_bar_refine = false;
            self.tabs[self.active].panels.pin_mode = false;
            self.focus_create = true;
        } else {
            self.focus_create = false;
        }
    }

    /// Whether the Swiss Canvas-Native Agent Bar is explicitly expanded (`⌘I` / click).
    pub fn agent_bar_expanded(&self) -> bool {
        self.workspace.agent_bar_expanded
    }

    /// Toggle the Swiss Canvas-Native Agent Bar between resting and expanded states (`⌘I`).
    pub fn toggle_agent_bar(&mut self) {
        self.workspace.agent_bar_expanded = !self.workspace.agent_bar_expanded;
        if self.workspace.agent_bar_expanded {
            self.focus_create = false;
        } else {
            self.workspace.agent_bar_refine = false;
        }
    }

    /// Active selection context (`@entity / @face / @edge · file.rs:line`) for the Agent Bar.
    pub fn agent_bar_selection_context(
        &self,
    ) -> Option<crate::shell_nsh::agent_bar::AgentSelectionContext> {
        crate::shell_nsh::agent_bar::collect_selection_context(self.session())
    }

    /// Active `RefusalCard` produced by a refused patch proposal, acceptance, or viewport pin miss.
    pub(in crate::shell_nsh) fn patch_refusal_card(&self) -> Option<&crate::refusal::RefusalCard> {
        self.refusal_card().filter(|c| {
            matches!(
                c.command.as_str(),
                "doc.patch" | "ui.patch_accept" | "doc.apply_patch" | "ui.pin_annotation"
            )
        })
    }

    /// Submit a prompt from the Canvas-Native Agent Bar, delivering a structured
    /// [`crate::agent::PinAnnotation`] when a GPU-picked pin target is active, or attaching active
    /// selection context otherwise.
    pub fn submit_agent_bar_prompt(&mut self, raw_prompt: &str) -> bool {
        if self.active_pin_target().is_some() {
            return self.submit_pin_annotation(raw_prompt).is_ok();
        }
        let trimmed = raw_prompt.trim();
        if trimmed.is_empty() {
            return false;
        }
        let full_prompt = match self.agent_bar_selection_context() {
            Some(ctx) => format!("[{}] {trimmed}", ctx.display_badge),
            None => trimmed.to_owned(),
        };
        let rev = self.session().revision();
        let depth = self.session().undo_depth();
        let origin = self.document_origin();
        let ok = self
            .alan_bar
            .request_submit(&full_prompt, rev, depth, origin);
        if ok {
            self.agent_bar_prompt.clear();
            self.workspace.agent_bar_expanded = true;
            self.workspace.agent_bar_refine = false;
        }
        ok
    }

    /// Commit a Focus-mode parameter slider edit as one atomic undo step with `.rs` write-back.
    pub(in crate::shell_nsh) fn commit_focus_parameter(
        &mut self,
        name: &str,
        start_value: f64,
        final_value: f64,
        used_fast_path: bool,
    ) -> Result<(), CommandError> {
        self.tabs[self.active]
            .session
            .commit_focus_parameter(
                &self.registry,
                name,
                start_value,
                final_value,
                used_fast_path,
            )
            .map_err(refusal)?;
        self.finish_fast_motion_edit(true);
        Ok(())
    }

    pub(in crate::shell_nsh) fn mode(&self) -> Mode {
        if self.panels().source {
            Mode::Code
        } else if self.workspace.review {
            Mode::Review
        } else {
            Mode::Model
        }
    }

    pub(in crate::shell_nsh) fn imported_workspace(&self) -> bool {
        self.session().features().iter().any(|f| {
            f.recipe.as_ref().is_some_and(|r| {
                matches!(
                    r.command.as_str(),
                    "doc.import_step" | "doc.import_assembly"
                )
            })
        })
    }

    pub(in crate::shell_nsh) fn workspace_action(&mut self, name: &str) -> bool {
        if matches!(
            name,
            "workspace:code"
                | "workspace:model"
                | "workspace:review"
                | "workspace:side"
                | "workspace:browser"
        ) {
            self.end_task_preview();
        }
        let mode = self.mode();
        let ws = &mut self.workspace;
        match name {
            "context:navigation" => {
                let panels = &mut self.tabs[self.active].panels;
                panels.navigation = !panels.navigation;
            }
            "context:return_current" => self.end_task_preview(),
            "inspector:fit" => {
                let panels = &mut self.tabs[self.active].panels;
                panels.fit_collapsed = !panels.fit_collapsed;
            }
            "inspector:blank" => {
                let panels = &mut self.tabs[self.active].panels;
                panels.blank_collapsed = !panels.blank_collapsed;
            }
            "dimension:diameter:edit"
            | "dimension:width:edit"
            | "dimension:height:edit"
            | "dimension:thickness:edit" => {
                let focus = &mut self.tabs[self.active].panels.dimension_focus;
                *focus = (focus.0.wrapping_add(1), name.to_owned());
            }
            "inspector:details" => {
                let details = &mut self.tabs[self.active].panels.details;
                *details = !*details;
            }
            "workspace:new" if self.start => self.start = false,
            "workspace:focus" => {
                self.start = false;
                ws.focus = true;
            }
            "workspace:pro" => {
                self.start = false;
                ws.focus = false;
                self.focus_create = false;
            }
            "focus:create_trigger" => {
                self.start = false;
                let next = !(self.workspace.focus && self.focus_create);
                self.set_focus_create(next);
            }
            "workspace:parameters" | "focus:parameters:close" => {
                self.start = false;
                let will_open = if self.workspace.focus {
                    !self.workspace.focus_parameters
                } else {
                    true
                };
                if will_open {
                    self.close_focus_popovers();
                    self.dismiss_focus_task_card();
                }
                self.workspace.focus = true;
                self.workspace.focus_parameters = will_open;
            }
            "workspace:parts" | "focus:parts:close" => {
                self.start = false;
                let will_open = if self.workspace.focus {
                    !self.workspace.focus_parts
                } else {
                    true
                };
                if will_open {
                    self.close_focus_popovers();
                    self.dismiss_focus_task_card();
                }
                self.workspace.focus = true;
                self.workspace.focus_parts = will_open;
            }
            "workspace:history_panel" | "focus:history:close" => {
                self.start = false;
                let will_open = if self.workspace.focus {
                    !self.workspace.focus_history
                } else {
                    true
                };
                if will_open {
                    self.close_focus_popovers();
                    self.dismiss_focus_task_card();
                }
                self.workspace.focus = true;
                self.workspace.focus_history = will_open;
            }
            "workspace:agent_bar_toggle" => {
                self.start = false;
                ws.agent_bar_expanded = !ws.agent_bar_expanded;
                if ws.agent_bar_expanded {
                    self.focus_create = false;
                } else {
                    ws.agent_bar_refine = false;
                }
            }
            "workspace:agent_bar_open" | "agent_bar:resting" | "focus:rail:ask_agent" => {
                self.start = false;
                ws.agent_bar_expanded = true;
                self.focus_create = false;
            }
            "workspace:agent_bar_close" | "agent_bar:close" => {
                ws.agent_bar_expanded = false;
                ws.agent_bar_refine = false;
            }
            "workspace:agent_bar_refine" => {
                self.start = false;
                ws.agent_bar_expanded = true;
                ws.agent_bar_refine = true;
                self.focus_create = false;
            }
            "workspace:pin_mode" | "agent_bar:pin_mode" => {
                self.toggle_pin_mode();
            }
            "agent_bar:pin_clear" => {
                self.clear_active_pin();
            }
            "workspace:model" | "workspace:code" | "workspace:review" => {
                self.start = false;
                ws.focus = false;
                if !matches!(self.ribbon.as_str(), "Sketch" | "Drawing") {
                    self.ribbon = "Model".into();
                }
                ws.review = name == "workspace:review";
                self.agent_open = ws.review;
                if ws.review && self.agent_filter == builtin::AgentFilterName::All {
                    self.agent_filter = builtin::AgentFilterName::Mutations;
                }
                let code = name == "workspace:code";
                ws.sheet = if code { Sheet::Side } else { Sheet::Canvas };
                let tab = &mut self.tabs[self.active];
                tab.panels.source = code;
                if code && !tab.source.editing && tab.panels.source_draft.is_none() {
                    tab.source.mode = builtin::SourceMode::Rust;
                }
                self.cancel_source_scrub();
            }
            "tool:select" => {
                let panels = &mut self.tabs[self.active].panels;
                panels.measure = false;
                panels.marquee = false;
                panels.pin_mode = false;
            }
            "workspace:motor" => {
                let t = &mut self.tabs[self.active];
                t.panels.motor = !t.panels.motor;
                t.fit_pending = true;
                if let Some(vp) = self.measured_viewport {
                    self.resize_viewport(vp.width, vp.height);
                }
            }
            "workspace:ribbon" => ws.expanded = !ws.expanded,
            "workspace:history" => {
                let imported = self.imported_workspace();
                let l = self.workspace.layout_mut(mode);
                let visible = if imported {
                    &mut l.import_history
                } else {
                    &mut l.history
                };
                *visible = !*visible;
            }
            "workspace:browser" | "workspace:side" => {
                let left = name == "workspace:browser";
                if self.window_width < 970. {
                    let requested = if left { Sheet::Browser } else { Sheet::Side };
                    ws.sheet = if ws.sheet == requested
                        || (!left && ws.sheet == Sheet::Auto && self.window_width >= 760.)
                    {
                        Sheet::Canvas
                    } else {
                        requested
                    };
                } else {
                    let l = ws.layout_mut(mode);
                    let open = if left { &mut l.browser } else { &mut l.side };
                    *open = !*open;
                }
            }
            "workspace:system" => {
                self.follow_system = true;
                self.dark = self.system_dark;
            }
            _ => return false,
        }
        self.ribbon_menu = None;
        true
    }
}
