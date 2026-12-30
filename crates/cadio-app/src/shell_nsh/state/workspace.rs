use super::super::focus_dock::FocusDrawer;
use super::*;
use crate::workspace::{Mode, Sheet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::shell_nsh) enum FocusPartsTab {
    #[default]
    Parts,
    Bom,
    Check,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::shell_nsh) enum FocusHistoryTab {
    #[default]
    Timeline,
    Diff,
    Agent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::shell_nsh) enum FocusParamsTab {
    #[default]
    Params,
    Mates,
    Configs,
}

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
            if self.workspace.focus_parts {
                self.workspace.focus_parts = false;
                if self.focus_parts_tab == FocusPartsTab::Bom {
                    self.tabs[self.active].panels.bom = false;
                }
            }
            if self.workspace.focus_history {
                self.workspace.focus_history = false;
                match self.focus_history_tab {
                    FocusHistoryTab::Diff => self.tabs[self.active].review.open = false,
                    FocusHistoryTab::Agent => {
                        self.agent_open = false;
                        self.workspace.review = false;
                    }
                    FocusHistoryTab::Timeline => {}
                }
            }
            self.workspace.focus_parameters = false;
        }
    }

    pub(in crate::shell_nsh) fn focus_parts_tab(&self) -> FocusPartsTab {
        self.focus_parts_tab
    }

    pub(in crate::shell_nsh) fn focus_history_tab(&self) -> FocusHistoryTab {
        self.focus_history_tab
    }

    pub(in crate::shell_nsh) fn focus_params_tab(&self) -> FocusParamsTab {
        self.focus_params_tab
    }

    pub(in crate::shell_nsh) fn drawing_mut(
        &mut self,
    ) -> &mut super::super::drawing::DrawingWorkbench {
        &mut self.tabs[self.active].drawing
    }

    /// Active on-demand right drawer in Focus Mode (`None` when idle or in Pro mode).
    pub(in crate::shell_nsh) fn active_focus_drawer(&self) -> Option<FocusDrawer> {
        if !self.workspace.focus || self.start || self.closing_tab().is_some() || self.quit_dialog {
            return None;
        }
        match self.focus_drawer? {
            FocusDrawer::Code => self.panels().source.then_some(FocusDrawer::Code),
            FocusDrawer::Design => self
                .session()
                .design()
                .is_some()
                .then_some(FocusDrawer::Design),
        }
    }

    /// Close the active Focus-mode right drawer and synchronize its backing toggle state.
    pub(in crate::shell_nsh) fn close_focus_drawer(&mut self) -> bool {
        let active = self.active_focus_drawer();
        self.focus_drawer = None;
        let Some(drawer) = active else {
            return false;
        };
        match drawer {
            FocusDrawer::Code => {
                self.tabs[self.active].panels.source = false;
                self.cancel_source_scrub();
            }
            FocusDrawer::Design => {}
        }
        true
    }

    /// Open a Focus-mode right drawer with strict mutual exclusion against cards, popovers, and tasks.
    pub(in crate::shell_nsh) fn open_focus_drawer(&mut self, drawer: FocusDrawer) {
        if !self.workspace.focus || self.closing_tab().is_some() || self.quit_dialog {
            return;
        }
        if self.focus_drawer != Some(drawer) {
            self.close_focus_drawer();
        }
        self.close_focus_popovers();
        self.dismiss_focus_task_card();
        self.workspace.agent_bar_expanded = false;
        self.workspace.agent_bar_refine = false;
        self.tabs[self.active].panels.pin_mode = false;
        self.focus_drawer = Some(drawer);
    }

    pub(super) fn on_focus_design_opened(&mut self) {
        if self.workspace.focus && self.session().design().is_some() {
            self.open_focus_drawer(FocusDrawer::Design);
        }
    }

    pub(super) fn on_focus_source_command(&mut self, id: &str, _params: &Value) {
        self.workspace.review = false;
        if self.panels().source {
            self.agent_open = false;
            self.workspace.sheet = Sheet::Side;
            self.workspace.layout_mut(Mode::Code).side = true;
            if !matches!(self.ribbon.as_str(), "Sketch" | "Drawing") {
                self.ribbon = "Model".into();
            }
            if self.workspace.focus {
                if id == "ui.toggle_text" {
                    let tab = &mut self.tabs[self.active];
                    if !tab.source.editing && tab.panels.source_draft.is_none() {
                        tab.source.mode = builtin::SourceMode::Rust;
                    }
                }
                self.open_focus_drawer(FocusDrawer::Code);
            }
        } else {
            self.cancel_source_scrub();
            if self.workspace.focus && self.focus_drawer == Some(FocusDrawer::Code) {
                self.focus_drawer = None;
            }
        }
    }

    pub(super) fn dispatch_review_command(
        &mut self,
        id: &str,
        params: &Value,
        policy: Option<&Policy>,
    ) -> Option<Result<CallOutcome, CommandError>> {
        if !matches!(
            id,
            "doc.patch" | "doc.compare" | "ui.toggle_diff" | "ui.patch_accept" | "ui.patch_reject"
        ) {
            return None;
        }
        let prev_open = self.review().open;
        let toggle_focus_diff = self.workspace.focus && id == "ui.toggle_diff";
        if toggle_focus_diff {
            let currently_showing =
                self.focus_history_open() && self.focus_history_tab == FocusHistoryTab::Diff;
            self.tabs[self.active].review.open = currently_showing;
        }
        let result = self.review_command(id, params, policy)?;
        if result.is_err() && toggle_focus_diff {
            self.tabs[self.active].review.open = prev_open;
            return Some(result);
        }
        if result.is_ok() && self.workspace.focus {
            match id {
                "ui.toggle_diff" => {
                    if self.review().open {
                        self.open_focus_history_tab(FocusHistoryTab::Diff);
                    } else if self.workspace.focus_history
                        && self.focus_history_tab == FocusHistoryTab::Diff
                    {
                        self.workspace.focus_history = false;
                    }
                }
                "doc.compare" => {
                    self.open_focus_history_tab(FocusHistoryTab::Diff);
                }
                _ => {}
            }
        }
        Some(result)
    }

    fn open_focus_parts_tab(&mut self, tab: FocusPartsTab) {
        self.start = false;
        self.close_focus_popovers();
        self.dismiss_focus_task_card();
        self.close_focus_drawer();
        self.workspace.agent_bar_expanded = false;
        self.workspace.agent_bar_refine = false;
        self.tabs[self.active].panels.pin_mode = false;
        self.workspace.focus = true;
        self.focus_parts_tab = tab;
        self.workspace.focus_parts = true;
        self.tabs[self.active].panels.bom = tab == FocusPartsTab::Bom;
    }

    pub(in crate::shell_nsh) fn open_focus_history_tab(&mut self, tab: FocusHistoryTab) {
        self.start = false;
        self.close_focus_popovers();
        self.dismiss_focus_task_card();
        self.close_focus_drawer();
        self.workspace.agent_bar_expanded = false;
        self.workspace.agent_bar_refine = false;
        self.tabs[self.active].panels.pin_mode = false;
        self.workspace.focus = true;
        self.focus_history_tab = tab;
        self.workspace.focus_history = true;
        match tab {
            FocusHistoryTab::Diff => {
                self.tabs[self.active].review.open = true;
            }
            FocusHistoryTab::Agent => {
                self.agent_open = true;
            }
            FocusHistoryTab::Timeline => {}
        }
    }

    pub(super) fn dispatch_toggle_panel(
        &mut self,
        id: &str,
        params: Value,
    ) -> Result<CallOutcome, CommandError> {
        if self.workspace.focus && (self.closing_tab().is_some() || self.quit_dialog) {
            return Ok(done(json!({"open": false})));
        }
        let mut ui = self.command_snapshot();
        if self.workspace.focus {
            match id {
                "ui.toggle_text" => {
                    ui.text_open = self.active_focus_drawer() == Some(FocusDrawer::Code);
                }
                "ui.toggle_bom" => {
                    ui.bom_open =
                        self.focus_parts_open() && self.focus_parts_tab == FocusPartsTab::Bom;
                }
                _ => {}
            }
        }
        let tab = &mut self.tabs[self.active];
        let out = self.registry.call(id, params, &mut tab.session, &ui)?;
        let open = out.result["open"].as_bool().unwrap_or(false);
        match id {
            "ui.toggle_text" => {
                tab.panels.source = open;
                self.on_focus_source_command(id, &json!({}));
            }
            "ui.toggle_bom" => {
                tab.panels.bom = open;
                if self.workspace.focus {
                    if open {
                        self.open_focus_parts_tab(FocusPartsTab::Bom);
                    } else if self.workspace.focus_parts
                        && self.focus_parts_tab == FocusPartsTab::Bom
                    {
                        self.workspace.focus_parts = false;
                    }
                }
            }
            _ => {
                tab.panels.measure = open;
                if open && self.workspace.focus {
                    self.close_focus_popovers();
                    self.close_focus_drawer();
                }
            }
        }
        Ok(out)
    }

    pub(super) fn dispatch_drawing_view(
        &mut self,
        params: Value,
    ) -> Result<CallOutcome, CommandError> {
        let was_open = self.drawing().is_open();
        let ui = self.command_snapshot();
        let tab = &mut self.tabs[self.active];
        let mut out =
            self.registry
                .call("ui.drawing_view", params.clone(), &mut tab.session, &ui)?;
        tab.drawing.command(&tab.session, &params, &mut out.result);
        let now_open = self.drawing().is_open();
        if now_open {
            self.focus_create = false;
            self.ribbon_menu = None;
            if self.workspace.focus
                && (!was_open || params.get("open").and_then(Value::as_bool) == Some(true))
            {
                self.close_focus_popovers();
                self.dismiss_focus_task_card();
                self.close_focus_drawer();
            }
        }
        Ok(out)
    }

    pub(super) fn dispatch_agent_or_theme(
        &mut self,
        id: &str,
        params: Value,
    ) -> Result<CallOutcome, CommandError> {
        if id == "ui.toggle_agent"
            && self.workspace.focus
            && (self.closing_tab().is_some() || self.quit_dialog)
        {
            return Ok(done(json!({"open": false})));
        }
        let mut ui = self.command_snapshot();
        if id == "ui.toggle_agent" && self.workspace.focus {
            ui.agent_open =
                self.focus_history_open() && self.focus_history_tab == FocusHistoryTab::Agent;
        }
        let out = self
            .registry
            .call(id, params, &mut self.tabs[self.active].session, &ui)?;
        if id == "ui.toggle_agent" {
            if self.workspace.focus {
                let open = out.result["open"].as_bool().unwrap_or(!ui.agent_open);
                self.agent_open = open;
                if open {
                    self.open_focus_history_tab(FocusHistoryTab::Agent);
                } else {
                    self.workspace.review = false;
                    if self.workspace.focus_history
                        && self.focus_history_tab == FocusHistoryTab::Agent
                    {
                        self.workspace.focus_history = false;
                    }
                }
            } else {
                self.agent_open = !self.agent_open;
                if !self.agent_open {
                    self.workspace.review = false;
                }
            }
        } else {
            self.follow_system = false;
            self.dark = !self.dark;
        }
        Ok(out)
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
            if self.focus_parts_tab == FocusPartsTab::Bom {
                self.tabs[self.active].panels.bom = false;
            }
            Some("focus_parts")
        } else if self.workspace.focus && self.workspace.focus_history {
            self.workspace.focus_history = false;
            match self.focus_history_tab {
                FocusHistoryTab::Diff => self.tabs[self.active].review.open = false,
                FocusHistoryTab::Agent => {
                    self.agent_open = false;
                    self.workspace.review = false;
                }
                FocusHistoryTab::Timeline => {}
            }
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
        } else if self.workspace.focus && self.close_focus_drawer() {
            Some("focus_dock")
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
            if self.workspace.focus {
                self.close_focus_drawer();
            }
        }
        self.ribbon_menu = next;
        done(json!({"menu": menu.as_str(), "open": self.ribbon_menu.is_some()}))
    }

    pub(in crate::shell_nsh) fn toggle_share_popover(&mut self) -> CallOutcome {
        let next = !self.share_open;
        if next {
            self.close_focus_popovers();
            if self.workspace.focus {
                self.close_focus_drawer();
            }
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

    /// Unified Swiss Focus mode is always active (Pro mode retired).
    pub fn focus_mode(&self) -> bool {
        true
    }

    /// Retained as a compatibility no-op now that Cadio runs in unified Focus mode.
    pub fn set_focus_mode(&mut self, _focus: bool) {
        self.workspace.focus = true;
    }

    /// Whether the Focus-mode `PARAMETERS` drawer is currently expanded.
    pub fn focus_parameters_open(&self) -> bool {
        self.workspace.focus_parameters
    }

    /// Whether the Focus-mode `Parts` floating card is currently expanded.
    pub fn focus_parts_open(&self) -> bool {
        self.workspace.focus_parts
    }

    /// Whether the Focus-mode `History` floating card is currently expanded.
    pub fn focus_history_open(&self) -> bool {
        self.workspace.focus_history
    }

    /// Whether the Focus-mode mid-left `+` Create trigger and popover are eligible to display/open.
    pub(in crate::shell_nsh) fn can_open_focus_create(&self) -> bool {
        !self.start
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
            self.close_focus_drawer();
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
            self.close_focus_popovers();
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
            "workspace:focus" | "workspace:pro" => {
                self.start = false;
                ws.focus = true;
                if self.ribbon == "Drawing" {
                    self.ribbon = "Model".into();
                }
                self.focus_drawer = None;
            }
            "focus:create_trigger" => {
                self.start = false;
                let next = !self.focus_create;
                self.set_focus_create(next);
            }
            "workspace:focus_design" => {
                self.start = false;
                if self.session().design().is_some() {
                    let will_open = self.active_focus_drawer() != Some(FocusDrawer::Design);
                    if will_open {
                        self.open_focus_drawer(FocusDrawer::Design);
                    } else {
                        self.close_focus_drawer();
                    }
                }
            }
            "focus:dock:close" => {
                self.close_focus_drawer();
            }
            "focus:parts:tab:parts" => {
                self.focus_parts_tab = FocusPartsTab::Parts;
                self.tabs[self.active].panels.bom = false;
            }
            "focus:parts:tab:bom" => {
                self.focus_parts_tab = FocusPartsTab::Bom;
                self.tabs[self.active].panels.bom = true;
            }
            "focus:parts:tab:check" => {
                self.focus_parts_tab = FocusPartsTab::Check;
                self.tabs[self.active].panels.bom = false;
            }
            "focus:history:tab:timeline" => {
                self.focus_history_tab = FocusHistoryTab::Timeline;
            }
            "focus:history:tab:diff" => {
                self.focus_history_tab = FocusHistoryTab::Diff;
                self.tabs[self.active].review.open = true;
            }
            "focus:history:tab:agent" => {
                self.focus_history_tab = FocusHistoryTab::Agent;
                self.agent_open = true;
            }
            "focus:params:tab:params" => {
                self.focus_params_tab = FocusParamsTab::Params;
            }
            "focus:params:tab:mates" => {
                self.focus_params_tab = FocusParamsTab::Mates;
            }
            "focus:params:tab:configs" => {
                self.focus_params_tab = FocusParamsTab::Configs;
            }
            "focus:rail:custom_params" => {
                self.open_focus_custom_feature_params();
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
                    self.close_focus_drawer();
                    self.workspace.agent_bar_expanded = false;
                    self.workspace.agent_bar_refine = false;
                    self.tabs[self.active].panels.pin_mode = false;
                    let has_doc_params =
                        !super::super::focus::collect_focus_parameters(self.session()).is_empty();
                    let has_feature_params =
                        super::super::focus_feature_params::target_feature_id(self, has_doc_params)
                            .is_some();
                    self.focus_params_tab = if !has_doc_params
                        && !has_feature_params
                        && !self.session().mates().is_empty()
                    {
                        FocusParamsTab::Mates
                    } else {
                        FocusParamsTab::Params
                    };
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
                    self.open_focus_parts_tab(FocusPartsTab::Parts);
                } else {
                    self.workspace.focus_parts = false;
                    if self.focus_parts_tab == FocusPartsTab::Bom {
                        self.tabs[self.active].panels.bom = false;
                    }
                }
            }
            "workspace:history_panel" | "focus:history:close" => {
                self.start = false;
                let will_open = if self.workspace.focus {
                    !self.workspace.focus_history
                } else {
                    true
                };
                if will_open {
                    self.open_focus_history_tab(FocusHistoryTab::Timeline);
                } else {
                    self.workspace.focus_history = false;
                    match self.focus_history_tab {
                        FocusHistoryTab::Diff => self.tabs[self.active].review.open = false,
                        FocusHistoryTab::Agent => {
                            self.agent_open = false;
                            self.workspace.review = false;
                        }
                        FocusHistoryTab::Timeline => {}
                    }
                }
            }
            "workspace:agent_bar_toggle" => {
                self.start = false;
                self.toggle_agent_bar();
            }
            "workspace:agent_bar_open" | "agent_bar:resting" | "focus:rail:ask_agent" => {
                self.start = false;
                self.workspace.agent_bar_expanded = true;
                self.close_focus_popovers();
            }
            "workspace:agent_bar_close" | "agent_bar:close" => {
                self.workspace.agent_bar_expanded = false;
                self.workspace.agent_bar_refine = false;
            }
            "workspace:agent_bar_refine" => {
                self.start = false;
                self.workspace.agent_bar_expanded = true;
                self.workspace.agent_bar_refine = true;
                self.close_focus_popovers();
            }
            "workspace:pin_mode" | "agent_bar:pin_mode" => {
                self.toggle_pin_mode();
            }
            "agent_bar:pin_clear" => {
                self.clear_active_pin();
            }
            "workspace:model" => {
                self.start = false;
                self.close_focus_drawer();
                self.workspace.focus_history = false;
                self.agent_open = false;
                self.workspace.review = false;
                self.tabs[self.active].panels.source = false;
                self.cancel_source_scrub();
            }
            "workspace:code" => {
                self.start = false;
                let tab = &mut self.tabs[self.active];
                tab.panels.source = true;
                if !tab.source.editing && tab.panels.source_draft.is_none() {
                    tab.source.mode = builtin::SourceMode::Rust;
                }
                self.open_focus_drawer(FocusDrawer::Code);
                self.cancel_source_scrub();
            }
            "workspace:review" => {
                self.start = false;
                if self.agent_filter == builtin::AgentFilterName::All {
                    self.agent_filter = builtin::AgentFilterName::Mutations;
                }
                self.open_focus_history_tab(FocusHistoryTab::Agent);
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

    pub(in crate::shell_nsh) fn open_focus_custom_feature_params(&mut self) {
        self.start = false;
        self.close_focus_popovers();
        self.dismiss_focus_task_card();
        self.close_focus_drawer();
        self.workspace.agent_bar_expanded = false;
        self.workspace.agent_bar_refine = false;
        self.tabs[self.active].panels.pin_mode = false;
        self.focus_params_tab = FocusParamsTab::Params;
        self.workspace.focus = true;
        self.workspace.focus_parameters = true;
    }
}
