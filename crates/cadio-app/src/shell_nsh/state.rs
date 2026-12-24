//! Window-owned presentation state. Each open tab owns the very same Session that
//! commands, the viewport and the Cadio agent operate on.
mod documents;
mod kinematics;
mod preview_inputs;
mod rebuild;
mod recovery;
mod refused;
mod restore;
mod sdk_agent;
pub(super) use sdk_agent::answer_agent_with_sdk;
pub(super) mod studio;
mod task;
mod typed;
mod workspace;
use crate::agent::{AgentState, Policy, Request, Response};
use crate::session::{
    CallOutcome, CameraView, CommandError, HandleInfo, ParamCheck, Registry, Session, UiSnapshot,
    builtin::{
        self, CloseTabParams, OpenTabParams, SwitchTabParams, TabActionInfo, TabSummaryInfo,
        TabsInfo, TaskBeginParams, TaskParamParams, document_tab_title,
    },
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Default)]
pub(super) struct Panels {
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
    pub explode: bool,
    pub motor: bool,
}

struct Tab {
    pending_inputs: std::collections::BTreeMap<String, crate::typed_tasks::FieldDraft>,
    reports: super::inspector::advanced::Reports,
    design_revision: u64,
    findings_dismissed: bool,
    refusal: Option<crate::refusal::RefusalCard>,
    gizmo: gizmo_state::GizmoState,
    source: source_state::SourceWorkbench,
    pub(super) review: crate::shell_nsh::review::ReviewPanel,
    fit_pending: bool,
    fitted_camera: Option<cadio_viewer::CameraState>,
    sketch: Option<sketch::Draft>,
    rebuild: Option<rebuild::Rebuild>,
    panels: Panels,
    drawing: super::drawing::DrawingWorkbench,
    print_preview: super::print_preview::PrintPreviewState,
    id: u64,
    document_generation: u64,
    session: Session,
}

#[derive(Clone, Copy)]
pub(super) struct SaveTarget {
    tab: u64,
    document_generation: u64,
}

#[derive(Clone)]
pub(super) struct Task {
    pub command: String,
    pub params: Value,
    pub preview: bool,
    pub active_slot: Option<String>,
    live_preview: bool,
    invalid_fields: std::collections::BTreeSet<String>,
    number_drafts: std::collections::BTreeMap<String, String>,
}

pub struct Workbench {
    measured_viewport: Option<cadio_viewer::Viewport>,
    pub(super) quit_dialog: bool,
    pub(super) ribbon: String,
    pub(super) ribbon_menu: Option<crate::ribbon::RibbonMenu>,
    pub(super) share_open: bool,
    pub(super) menu: Option<super::inspector::Menu>,
    pub(super) dock_split: bool,
    pub(super) metrics_collapsed: bool,
    pub(super) provenance_collapsed: bool,
    recovery: Option<recovery::Recovery>,
    rebuild_wake: Option<async_channel::Sender<()>>,
    pub(super) registry: Registry,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    pub(super) status: String,
    pub(super) start: bool,
    pub(super) workspace: crate::workspace::Workspace,
    pub(super) window_width: f32,
    pub(super) follow_system: bool,
    pub(super) system_dark: bool,
    pub(super) dark: bool,
    pub(super) picker: bool,
    pub(super) save_picker: Option<SaveTarget>,
    pub(super) sketch_grid_snap: bool,
    sketch_auto_constrain: bool,
    pending_close: Option<u64>,
    pub(super) switcher: bool,
    pub(super) palette: bool,
    pub(super) query: String,
    pub(super) task: Option<Task>,
    sweep: kinematics::Sweep,
    pub(super) mate_input: Option<crate::typed_tasks::FieldDraft>,
    pub(super) mate_preview: Option<(String, f64)>,
    pub(super) typed: crate::typed_tasks::TypedTasks,
    task_scene: Option<Vec<cadio_viewer::SceneEntity>>,
    pub(super) typed_preview_error: Option<String>,
    task_generation: u64,
    pub(super) agent_open: bool,
    pub(super) agent: AgentState,
    pub(super) agent_directory: Option<std::path::PathBuf>,
    sdk_bridge: Option<nsh_ui_sdk::LiveAgentBridge>,
    pub(super) alan_bar: super::alan_bar::AlanBarState,
    pub(super) agent_bar_prompt: String,
    pub(super) agent_filter: builtin::AgentFilterName,
    journal_tabs: BTreeMap<u64, (u64, u64)>,
    restores: BTreeMap<u64, restore::Restore>,
    pub(super) failed_plans: BTreeMap<u64, String>,
    pub(super) handles: BTreeMap<String, HandleInfo>,
}

fn parsed<T: DeserializeOwned>(v: Value) -> Result<T, CommandError> {
    serde_json::from_value(if v.is_null() { json!({}) } else { v })
        .map_err(|e| CommandError::InvalidParams(e.to_string()))
}
fn refusal(s: impl Into<String>) -> CommandError {
    CommandError::Refused(s.into())
}
fn done(result: Value) -> CallOutcome {
    CallOutcome {
        result,
        warnings: vec![],
    }
}

impl Default for Workbench {
    fn default() -> Self {
        Self::new()
    }
}

impl Workbench {
    pub fn new() -> Self {
        Self {
            measured_viewport: None,
            quit_dialog: false,
            ribbon: "Model".into(),
            ribbon_menu: None,
            share_open: false,
            menu: None,
            dock_split: false,
            metrics_collapsed: false,
            provenance_collapsed: true,
            recovery: None,
            rebuild_wake: None,
            registry: Registry::new(builtin::builtin()).with_mode(ParamCheck::Advisory),
            tabs: vec![Tab {
                refusal: None,
                pending_inputs: Default::default(),
                reports: Default::default(),
                rebuild: None,
                review: Default::default(),
                source: Default::default(),
                design_revision: 0,
                findings_dismissed: false,
                gizmo: Default::default(),
                fit_pending: false,
                fitted_camera: None,
                sketch: None,
                panels: Default::default(),
                drawing: Default::default(),
                print_preview: Default::default(),
                id: 1,
                document_generation: 0,
                session: Session::new(),
            }],
            active: 0,
            next_id: 2,
            status: String::new(),
            start: false,
            workspace: Default::default(),
            window_width: 1440.,
            follow_system: false,
            system_dark: false,
            dark: !std::env::args().any(|arg| arg == "--light"),
            picker: false,
            save_picker: None,
            sketch_grid_snap: false,
            sketch_auto_constrain: true,
            pending_close: None,
            switcher: false,
            palette: false,
            query: String::new(),
            alan_bar: super::alan_bar::AlanBarState::default(),
            agent_bar_prompt: String::new(),
            task: None,
            sweep: Default::default(),
            mate_preview: None,
            mate_input: None,
            typed: Default::default(),
            task_scene: None,
            typed_preview_error: None,
            task_generation: 0,
            handles: BTreeMap::new(),
            agent: AgentState::default(),
            agent_directory: None,
            sdk_bridge: None,
            agent_filter: Default::default(),
            journal_tabs: BTreeMap::new(),
            restores: BTreeMap::new(),
            failed_plans: BTreeMap::new(),
            agent_open: false,
        }
    }

    pub(super) fn reveal_design_line(&mut self, file: &str, line: usize) {
        let tab = &mut self.tabs[self.active];
        if tab
            .session
            .reveal_source(&format!("{file}:{line}"))
            .is_some()
        {
            tab.design_revision = tab.design_revision.wrapping_add(1);
        }
    }
    pub(super) fn findings_dismissed(&self) -> bool {
        self.tabs[self.active].findings_dismissed
    }
    pub(super) fn design_revision(&self) -> u64 {
        self.tabs[self.active].design_revision
    }
    pub(super) fn open_design_directory(
        &mut self,
        path: &Path,
        builder: &str,
    ) -> Result<(), CommandError> {
        let mut candidate = Session::new();
        candidate.inherit_trusted_design_builders(self.session());
        self.registry.call(
            "design.open",
            json!({"path":path,"trust_builder":true,"trusted_builder":builder}),
            &mut candidate,
            &self.command_snapshot(),
        )?;
        self.add_tab(candidate);
        self.fit_open_document();
        Ok(())
    }
    pub(super) fn owns_entry(&self, sequence: u64) -> bool {
        self.journal_tabs.get(&sequence)
            == Some(&(
                self.active_tab_id(),
                self.tabs[self.active].document_generation,
            ))
    }

    pub(super) fn active_tab_id(&self) -> u64 {
        self.tabs[self.active].id
    }

    pub(super) fn review(&self) -> &super::review::ReviewPanel {
        &self.tabs[self.active].review
    }
    pub(super) fn drawing(&self) -> &super::drawing::DrawingWorkbench {
        &self.tabs[self.active].drawing
    }
    pub(super) fn drawing_markup(&mut self) -> Option<std::sync::Arc<str>> {
        let tab = &mut self.tabs[self.active];
        tab.drawing.markup(&tab.session)
    }

    pub(super) fn panels(&self) -> &Panels {
        &self.tabs[self.active].panels
    }
    pub(super) fn source_text(&self) -> String {
        self.panels()
            .source_draft
            .clone()
            .unwrap_or_else(|| crate::session::program::save(self.session()).to_text())
    }
    pub(super) fn resize_viewport(&mut self, width: f32, height: f32) {
        if width <= 0. || height <= 0. {
            return;
        }
        let vp = cadio_viewer::Viewport::new(width, height);
        self.measured_viewport = Some(vp);
        let tab = &mut self.tabs[self.active];
        let resized = tab.session.view().viewport() != vp;
        let keep_fitted =
            resized && tab.fitted_camera.as_ref() == Some(tab.session.view().camera());
        tab.session.view_mut().set_viewport(width, height);
        if (std::mem::take(&mut tab.fit_pending) || keep_fitted)
            && let Some(bounds) = tab.session.scene_bounds()
        {
            Self::frame_part(tab, bounds, vp);
            tab.fitted_camera = Some(*tab.session.view().camera());
        }
    }

    fn fit_open_document(&mut self) {
        self.setup_view();
        self.tabs[self.active].fit_pending = true;
        if let Some(vp) = self.measured_viewport {
            self.resize_viewport(vp.width, vp.height);
        }
    }

    pub(super) fn sketch_open(&self) -> bool {
        self.tabs[self.active].sketch.is_some()
    }
    #[cfg(feature = "nsh")]
    pub(super) fn has_sketch_drafts(&self) -> bool {
        self.tabs.iter().any(|tab| tab.sketch.is_some())
    }
    pub(super) fn sketch_draft(&self) -> Option<&sketch::Draft> {
        self.tabs[self.active].sketch.as_ref()
    }
    /// The status message most recently published to the workbench.
    pub fn status_text(&self) -> Option<&str> {
        (!self.status.is_empty()).then_some(self.status.as_str())
    }
    /// Geometry displayed by the native presenters, including uncommitted previews.
    pub fn viewport_scene(&self) -> std::borrow::Cow<'_, [cadio_viewer::SceneEntity]> {
        super::viewport::displayed_scene(self)
    }
    pub fn provenance_collapsed(&self) -> bool {
        self.provenance_collapsed
    }
    /// Current source text, including an unsaved draft or a live preview.
    pub fn displayed_source(&self) -> String {
        self.source_display()
    }
    pub(super) fn reports(&self) -> &super::inspector::advanced::Reports {
        &self.tabs[self.active].reports
    }
    pub fn session(&self) -> &Session {
        &self.tabs[self.active].session
    }
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.tabs[self.active].session
    }
    pub(super) fn take_agent_request(&mut self) -> Option<bool> {
        self.session_mut().take_agent_request()
    }

    /// Choose a private Unix socket directory for a workbench embedded by a host.
    pub fn with_agent_directory(mut self, directory: impl Into<std::path::PathBuf>) -> Self {
        self.agent_directory = Some(directory.into());
        self
    }

    /// Read the window state and visible document program, including unsaved edits.
    pub fn snapshot(&self) -> UiSnapshot {
        UiSnapshot {
            text_source: self.displayed_program(),
            ..self.command_snapshot()
        }
    }

    // Most commands do not inspect source. Serializing the document on every
    // pointer move would put headless export work on the interaction path.
    pub(in crate::shell_nsh) fn command_snapshot(&self) -> UiSnapshot {
        let session = self.session();
        let camera = session.view().camera();
        UiSnapshot {
            theme: if self.dark { "dark" } else { "light" },
            handles: self
                .handles
                .values()
                .cloned()
                .map(|mut h| {
                    h.enabled = h
                        .command
                        .as_ref()
                        .is_some_and(|id| self.control_available(id, h.params.as_ref()));
                    h
                })
                .collect(),
            viewport: self
                .handles
                .get("viewport")
                .map(|h| [h.x, h.y, h.width, h.height]),
            rebuild: self.tabs[self.active]
                .rebuild
                .as_ref()
                .and_then(|r| r.scheduler.progress())
                .cloned(),
            camera: Some(CameraView {
                target: [camera.target().x, camera.target().y, camera.target().z],
                distance: camera.distance(),
                yaw: camera.yaw(),
                pitch: camera.pitch(),
            }),
            display: session.view().display(),
            grid: session.view().grid(),
            agent: self.agent.clone(),
            capture: Some(crate::gpu::capture),
            agent_open: self.agent_open,
            diff_open: self.review().open,
            text_open: self.panels().source,
            bom_open: self.panels().bom,
            measure_open: self.panels().measure,
            ..Default::default()
        }
    }

    pub(super) fn tabs(&self) -> TabsInfo {
        TabsInfo {
            active: self.active,
            count: self.tabs.len(),
            tabs: self
                .tabs
                .iter()
                .enumerate()
                .map(|(index, tab)| {
                    let session = &tab.session;
                    TabSummaryInfo {
                        index,
                        id: tab.id,
                        title: document_tab_title(session),
                        name: session.name().into(),
                        path: session.path().map(String::from),
                        dirty: session.is_dirty()
                            || tab.panels.source_draft.is_some()
                            || tab.source.rust_dirty,
                        active: index == self.active,
                        features: session.features().len(),
                    }
                })
                .collect(),
        }
    }

    fn tab_result(&self, switched: bool, created: bool, closed: bool) -> CallOutcome {
        let s = self.session();
        done(json!(TabActionInfo {
            active: self.active,
            count: self.tabs.len(),
            title: document_tab_title(s),
            path: s.path().map(String::from),
            dirty: s.is_dirty(),
            switched,
            created,
            closed
        }))
    }

    fn add_tab(&mut self, session: Session) {
        self.dismiss();
        self.tabs.push(Tab {
            refusal: None,
            pending_inputs: Default::default(),
            reports: Default::default(),
            rebuild: None,
            review: Default::default(),
            source: Default::default(),
            design_revision: 0,
            findings_dismissed: false,
            gizmo: Default::default(),
            fit_pending: false,
            fitted_camera: None,
            sketch: None,
            panels: Default::default(),
            drawing: Default::default(),
            print_preview: Default::default(),
            id: self.next_id,
            document_generation: 0,
            session,
        });
        self.next_id += 1;
        self.active = self.tabs.len() - 1;
    }

    pub(super) fn print_preview(&self) -> &super::print_preview::PrintPreviewState {
        &self.tabs[self.active].print_preview
    }

    pub fn open_path(&mut self, path: &Path) -> Result<CallOutcome, CommandError> {
        self.call("ui.open_tab", json!({"path":path}))
    }

    fn open_tab(
        &mut self,
        path: String,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        let key = |p: &str| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
        let target = key(&path);
        if let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.session.path().is_some_and(|p| key(p) == target))
        {
            let switched = self.active != index;
            if switched {
                self.dismiss();
                self.active = index;
            }
            return Ok(self.tab_result(switched, false, false));
        }
        let candidate = self.read_document(&path, policy)?;
        let s = self.session();
        let fresh = s.path().is_none()
            && !s.is_dirty()
            && s.features().is_empty()
            && s.undo_depth() == 0
            && s.redo_depth() == 0
            && s.pending().is_none()
            && self.task.is_none()
            && !self.sketch_open()
            && self.panels().source_draft.is_none()
            && !self.source().rust_dirty;
        if fresh {
            self.dismiss();
            let tab = &mut self.tabs[self.active];
            tab.rebuild = None;
            tab.reports = Default::default();
            tab.session = candidate;
            tab.panels.motor = false;
            tab.document_generation += 1;
        } else {
            self.add_tab(candidate);
        }
        if self.session().authored_rust_source().is_some() {
            self.tabs[self.active].source.mode = builtin::SourceMode::Rust;
        }
        self.fit_open_document();
        Ok(self.tab_result(!fresh, !fresh, false))
    }

    pub(super) fn dismiss(&mut self) {
        self.ribbon_menu = None;
        self.share_open = false;
        if self.tabs.get(self.active).is_some() {
            self.cancel_gizmo();
        }
        self.clear_typed();
        self.mate_preview = None;
        self.mate_input = None;
        if self.task.take().is_some_and(|t| t.live_preview) {
            self.session_mut().cancel_pending();
        }
        self.clear_task_scene();
        self.menu = None;
        self.pending_close = None;
        self.switcher = false;
        self.picker = false;
        self.palette = false;
        self.query.clear();
    }

    fn dismiss_for_task(&mut self) {
        self.dismiss();
        self.session_mut().cancel_pending();
    }

    /// The one dispatch operation used by native controls, keyboard and agent calls.
    pub fn call(&mut self, id: &str, params: Value) -> Result<CallOutcome, CommandError> {
        self.call_with_policy(id, params, None)
    }

    fn call_with_policy(
        &mut self,
        id: &str,
        params: Value,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        let sdk_policy = sdk_agent::active_sdk_policy();
        let policy = policy.or(sdk_policy.as_deref());
        let before = (self.active_tab_id(), self.session().revision());
        if self.previewed_task().is_some()
            && !id.starts_with("observe.")
            && !id.starts_with("view.")
            && !matches!(
                id,
                "system.press" | "ui.toggle_theme" | "agent.status" | "ui.sdk_snapshot"
            )
        {
            self.end_task_preview();
        }
        let had_context = (self.sketch_open(), self.drawing().is_open());
        if self.joint_drag_active() && matches!(id, "doc.undo" | "doc.redo") {
            let _ = self.end_joint_drag();
        }
        let result = self.dispatch(id, params.clone(), policy);
        let tab = &mut self.tabs[self.active];
        tab.print_preview
            .on_command(id, result.is_ok(), &mut tab.session);
        if result.is_ok()
            && matches!(
                id,
                "ui.toggle_text" | "ui.source_mode" | "ui.rust_edit" | "ui.set_text"
            )
        {
            self.workspace.review = false;
            if self.panels().source {
                self.agent_open = false;
                self.workspace.sheet = crate::workspace::Sheet::Side;
                self.workspace.layout_mut(crate::workspace::Mode::Code).side = true;
                if !matches!(self.ribbon.as_str(), "Sketch" | "Drawing") {
                    self.ribbon = "Model".into();
                }
            } else {
                self.cancel_source_scrub();
            }
        }
        let after = (self.active_tab_id(), self.session().revision());
        if self.start && result.is_ok() && id == "doc.load_text" {
            self.tabs[self.active].panels.motor = params["text"].as_str()
                == Some(include_str!(
                    "../../../../examples/gallery/motor_plate.cadio"
                ));
            if self.tabs[self.active].panels.motor {
                self.select_bore();
            }
            self.fit_open_document();
        }
        if self.start
            && result.is_ok()
            && (before != after
                || self.task.is_some()
                || self.sketch_open()
                || self.drawing().is_open()
                || self.panels().source
                || self.agent_open
                || matches!(
                    id,
                    "ui.open_tab" | "ui.new_tab" | "doc.open" | "doc.recover" | "ui.escape"
                ))
        {
            self.start = false;
        }
        let edited_tab = before.0 == after.0 && before.1 != after.1;
        if before != after {
            self.clear_sweep();
            if self.mate_preview.take().is_some() {
                self.clear_task_scene();
            }
        }
        if edited_tab {
            self.cancel_gizmo();
            self.cancel_source_scrub();
        }

        if id == "observe.lint" {
            let tab = &mut self.tabs[self.active];
            tab.reports
                .record_lint(&tab.session, result.as_ref().ok().map(|out| &out.result));
        }
        if let Ok(out) = &result
            && matches!(
                id,
                "observe.clash" | "observe.recognize_features" | "doc.heal" | "doc.defeature"
            )
        {
            let tab = &mut self.tabs[self.active];
            tab.reports.record(&tab.session, id, &params, &out.result);
        }
        if id == "view.fit" && result.is_ok() {
            let tab = &mut self.tabs[self.active];
            tab.fitted_camera = Some(*tab.session.view().camera());
        }
        if result.is_ok() && !id.starts_with("observe.") {
            let sketch = self.sketch_open();
            let drawing = self.drawing().is_open();
            if !had_context.0 && sketch {
                self.ribbon = "Sketch".into();
            } else if !had_context.1 && drawing {
                self.ribbon = "Drawing".into();
            } else if (self.ribbon == "Sketch" && !sketch) || (self.ribbon == "Drawing" && !drawing)
            {
                self.ribbon = "Model".into();
            }
        }
        if id != "ui.refusal_recover" {
            match &result {
                Err(CommandError::Refused(reason) | CommandError::Unsupported(reason))
                    if id != "system.press" =>
                {
                    self.record_refusal(id, &params, reason);
                }
                Ok(_) if id.starts_with("doc.") || id.starts_with("edit.") || id == "ui.task" => {
                    self.tabs[self.active].refusal = None
                }
                _ => {}
            }
        }
        if !id.starts_with("observe.") && !id.starts_with("agent.status") && id != "ui.sdk_snapshot"
        {
            self.status = match &result {
                Ok(out) => {
                    if out.warnings.is_empty() {
                        id.into()
                    } else {
                        out.warnings.join(" · ")
                    }
                }
                Err(e) => e.to_string(),
            };
        }
        if result.is_ok() {
            if edited_tab || matches!(id, "ui.isolate" | "ui.unisolate" | "view.explode") {
                self.refresh_active_preview()?;
            }
            self.after_edit(id, before);
        }
        result
    }

    fn dispatch(
        &mut self,
        id: &str,
        params: Value,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        let command = self
            .registry
            .get(id)
            .ok_or_else(|| CommandError::UnknownCommand(id.into()))?;
        if let Some(policy) = policy {
            policy
                .check_command(&command.params_schema(), &params, id, self.session())
                .map_err(refusal)?;
        }
        if let Some(result) = self.source_command(id, &params, policy) {
            return result;
        }
        if let Some(result) = self.gizmo_command(id, &params, policy) {
            return result;
        }
        if let Some(result) = self.review_command(id, &params, policy) {
            return result;
        }
        self.verify_preview_input(id, &params)?;
        let pending_key = if id == "doc.set_pending_param" {
            params["key"].as_str().map(str::to_owned)
        } else {
            None
        };
        let result = match id {
            "ui.tab"
                if params
                    .get("tab")
                    .and_then(Value::as_str)
                    .is_some_and(|t| matches!(t, "Sketch" | "Drawing")) =>
            {
                let p: builtin::TabParams = parsed(params)?;
                if (p.tab == "Sketch" && !self.sketch_open())
                    || (p.tab == "Drawing" && !self.drawing().is_open())
                {
                    return Err(refusal(
                        "The contextual ribbon requires its workspace to be open",
                    ));
                }
                self.ribbon_menu = None;
                self.ribbon = p.tab;
                Ok(done(json!({"tab":self.ribbon})))
            }
            "ui.agent_filter" | "ui.agent_locate" | "ui.agent_undo" => {
                if id == "ui.agent_undo"
                    && let Some(seq) = params["sequence"].as_u64()
                    && self.journal_tabs.contains_key(&seq)
                    && !self.owns_entry(seq)
                {
                    return Err(refusal(
                        "The journal entry belongs to a different document tab",
                    ));
                }
                if id == "ui.agent_undo"
                    && let Some(seq) = params["sequence"].as_u64()
                    && self.agent.journal.iter().any(|entry| {
                        entry.sequence == seq
                            && matches!(entry.command.as_str(), "plan.run" | "ui.sdk_act")
                    })
                {
                    return Err(refusal(
                        "A multi-step plan or UI action batch may contain several edits. Undo individual steps or review task restoration instead.",
                    ));
                }
                let ui = self.command_snapshot();
                let out =
                    self.registry
                        .call(id, params, &mut self.tabs[self.active].session, &ui)?;
                if id == "ui.agent_filter" {
                    self.agent_filter = parsed(out.result["filter"].clone())?;
                }
                Ok(out)
            }
            "ui.tab"
            | "ui.isolate"
            | "ui.unisolate"
            | "ui.metrics_toggle"
            | "ui.provenance_toggle"
            | "ui.right_dock_split"
            | "ui.tree_menu"
            | "ui.viewport_menu" => {
                let ui = self.command_snapshot();
                let mut out = self.registry.call(
                    id,
                    params.clone(),
                    &mut self.tabs[self.active].session,
                    &ui,
                )?;
                match id {
                    "ui.tab" => {
                        self.ribbon_menu = None;
                        self.ribbon = out.result["tab"].as_str().unwrap_or("Model").into();
                    }
                    "ui.metrics_toggle" | "ui.provenance_toggle" | "ui.right_dock_split" => {
                        let (flag, key) = match id {
                            "ui.right_dock_split" => (&mut self.dock_split, "split"),
                            "ui.metrics_toggle" => (&mut self.metrics_collapsed, "collapsed"),
                            _ => (&mut self.provenance_collapsed, "collapsed"),
                        };
                        *flag = params[key].as_bool().unwrap_or(!*flag);
                        out.result[key] = json!(*flag);
                    }
                    "ui.tree_menu" => {
                        self.menu = Some(super::inspector::Menu::Tree(
                            out.result["id"].as_str().unwrap_or_default().into(),
                        ))
                    }
                    "ui.viewport_menu" => {
                        self.menu = Some(super::inspector::Menu::Viewport {
                            x: params["x"].as_f64().unwrap_or(0.) as f32,
                            y: params["y"].as_f64().unwrap_or(0.) as f32,
                        })
                    }
                    _ => self.menu = None,
                }
                Ok(out)
            }
            "observe.sketch" => self.observe_active_sketch(params),
            "observe.tabs" => {
                let _: builtin::NoParams = parsed(params)?;
                Ok(done(json!(self.tabs())))
            }
            "ui.switcher" => {
                let _: builtin::NoParams = parsed(params)?;
                let next = !self.switcher;
                if next {
                    self.close_focus_popovers();
                }
                self.switcher = next;
                Ok(done(json!({"open":self.switcher})))
            }
            "ui.new_tab" => {
                let _: builtin::NoParams = parsed(params)?;
                self.add_tab(Session::new());
                Ok(self.tab_result(true, true, false))
            }
            "ui.switch_tab" => {
                let SwitchTabParams { index } = parsed(params)?;
                if index >= self.tabs.len() {
                    return Err(refusal(format!("no document tab at index {index}")));
                }
                self.switcher = false;
                let switched = self.active != index;
                if switched {
                    self.dismiss();
                    self.active = index;
                }
                Ok(self.tab_result(switched, false, false))
            }
            "ui.close_tab" => {
                let CloseTabParams { index, discard } = parsed(params)?;
                let index = index.unwrap_or(self.active);
                let tab = self
                    .tabs
                    .get(index)
                    .ok_or_else(|| refusal(format!("no document tab at index {index}")))?;
                if (tab.session.is_dirty()
                    || tab.panels.source_draft.is_some()
                    || tab.source.rust_dirty)
                    && !discard
                {
                    return Err(refusal(format!(
                        "tab {index} has unsaved changes: save it, or close with discard: true"
                    )));
                }
                let switched = self.active == index && self.tabs.len() > 1;
                if index == self.active {
                    self.dismiss();
                }
                if self.pending_close == Some(self.tabs[index].id) {
                    self.pending_close = None;
                }
                self.tabs.remove(index);
                if self.tabs.is_empty() {
                    self.add_tab(Session::new());
                } else if self.active == index {
                    self.active = index.min(self.tabs.len() - 1);
                } else if self.active > index {
                    self.active -= 1;
                }
                Ok(self.tab_result(switched, false, true))
            }
            "ui.rebuild_async" | "ui.rebuild_cancel" => self.rebuild_command(id, params),
            "ui.open_tab" => {
                let OpenTabParams { path } = parsed(params)?;
                let result = self.open_tab(path, policy);
                if result.is_ok() {
                    self.switcher = false;
                }
                result
            }
            "select.box_mode" => {
                let p: builtin::BoxSelectModeParams = parsed(params)?;
                let panels = &mut self.tabs[self.active].panels;
                panels.marquee = p.enabled.unwrap_or(!panels.marquee);
                Ok(done(json!({"open":panels.marquee})))
            }
            "view.explode" => {
                let p: builtin::ExplodeParams = parsed(params.clone())?;
                let ui = self.command_snapshot();
                let tab = &mut self.tabs[self.active];
                let mut out = self.registry.call(id, params, &mut tab.session, &ui)?;
                tab.panels.explode = p.open.unwrap_or(if p.factor.is_some() {
                    true
                } else {
                    !tab.panels.explode
                });
                out.result["open"] = json!(tab.panels.explode);
                Ok(out)
            }
            "ui.escape" => {
                let _: builtin::NoParams = parsed(params.clone())?;
                let escaped = if self.share_open {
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
                } else if self.picker {
                    self.picker = false;
                    Some("picker")
                } else if self.palette {
                    self.palette = false;
                    self.query.clear();
                    Some("palette")
                } else if self.cancel_gizmo() {
                    Some("gizmo")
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
                };
                if let Some(escaped) = escaped {
                    return Ok(done(json!({"escaped":escaped})));
                }
                let ui = self.command_snapshot();
                let tab = &mut self.tabs[self.active];
                let out = self.registry.call(id, params, &mut tab.session, &ui)?;
                if out.result.get("consumed") == Some(&Value::Bool(false)) {
                    tab.findings_dismissed = true;
                    tab.session.view_mut().set_clash_highlight(false);
                }
                Ok(out)
            }
            "sketch.cancel" => {
                let _: builtin::NoParams = parsed(params)?;
                self.cancel_sketch();
                Ok(done(json!({"open":false})))
            }
            "ui.dismiss_refusal" => {
                let _: builtin::NoParams = parsed(params)?;
                Ok(done(
                    json!({"dismissed":self.tabs[self.active].refusal.take().is_some()}),
                ))
            }
            "ui.refusal_recover" => self.recover_refusal(params, policy),
            "ui.picker" => {
                let _: builtin::NoParams = parsed(params)?;
                if let Err(reason) = super::native_panel::guard_open_panel() {
                    self.status = reason.clone();
                    return Err(refusal(reason));
                }
                self.picker = true;
                Ok(done(json!({"open":true})))
            }
            "ui.palette_run" => {
                let p: builtin::RunById = parsed(params)?;
                if matches!(
                    p.command.as_str(),
                    "ui.palette_run" | "system.press" | "ui.task"
                ) {
                    return Err(refusal("Choose an executable command from the palette"));
                }
                let cmd = self
                    .registry
                    .get(&p.command)
                    .ok_or_else(|| CommandError::UnknownCommand(p.command.clone()))?;
                if let Some(reason) = cmd.unavailable_reason(self.session()) {
                    return Err(refusal(reason));
                }
                let immediate = cmd.runs_from_selection();
                let args = if let Some(key) = cmd.selection_param {
                    if cmd.selection_is_array() {
                        json!({key:self.session().selected_feature_ids()})
                    } else {
                        json!({key:self.session().selected_feature_id()})
                    }
                } else {
                    json!({})
                };
                self.palette = false;
                if immediate {
                    self.dispatch(&p.command, args, policy)
                } else {
                    self.dispatch("ui.task", json!({"command":p.command}), policy)
                }
            }
            "ui.palette" => {
                let _: builtin::NoParams = parsed(params)?;
                self.close_focus_popovers();
                self.palette = true;
                self.query.clear();
                Ok(done(json!({"open":true})))
            }
            "ui.picker_query" => {
                let p: builtin::PickerQueryParams = parsed(params)?;
                self.query = p.query;
                self.palette = true;
                Ok(done(json!({"open":true})))
            }
            "ui.config_draft" | "ui.mate_wizard" | "ui.begin_mirror" | "ui.begin_pattern"
            | "ui.begin_chamfer" | "ui.begin_draft" | "ui.begin_loft" | "ui.begin_push_pull" => {
                self.typed_command(id, params, policy)
            }
            "ui.mate_preview" => self.mate_preview_command(params),
            "ui.task" => {
                let TaskBeginParams { command, params } = parsed(params)?;
                let target = self
                    .registry
                    .get(&command)
                    .ok_or_else(|| CommandError::UnknownCommand(command.clone()))?;
                if target.id.starts_with("ui.") || target.id == "system.press" {
                    return Err(refusal("this action cannot be nested in a task"));
                }
                let overrides = params
                    .as_ref()
                    .map(|params| {
                        params.0.as_object().ok_or_else(|| {
                            CommandError::InvalidParams("params must be an object".into())
                        })
                    })
                    .transpose()?;
                if let Some(why) = target.unavailable_reason_with_params(self.session(), overrides)
                {
                    return Err(refusal(why));
                }
                let selected = self.session().selected_feature_ids();
                let selected_edges = selected.first().and_then(|id| {
                    if target.id == cadio_model::commands::FILLET_VARIABLE {
                        let edges = self.session().selected_body_edges(id);
                        (!edges.is_empty()).then_some(edges)
                    } else {
                        self.session().selected_vertical_edges(id)
                    }
                });
                let mut values = crate::session::params::seed_task_params(
                    target,
                    self.session().features(),
                    &selected,
                    selected_edges,
                );
                if let Some(obj) = overrides {
                    let edge_fields = task::fillet_edge_fields(target.id);
                    if !edge_fields.is_empty()
                        && (obj.contains_key("id") && obj.get("id") != values.get("id")
                            || edge_fields.iter().any(|key| obj.contains_key(*key)))
                        && let Some(map) = values.as_object_mut()
                    {
                        map.remove("edges");
                    }
                    for (k, v) in obj {
                        values[k] = v.clone();
                    }
                }
                self.switcher = false;
                self.close_focus_popovers();
                if self.task.is_some()
                    || self.typed.active().is_some()
                    || self.mate_preview.is_some()
                    || self.session().pending().is_some()
                {
                    self.dismiss_for_task();
                }
                // These constructors already expose a preview in Session::scene(). The
                // geometry and edited numbers come from the same kernel that commits the body.
                let live_preview =
                    matches!(command.as_str(), "doc.create_body" | "doc.create_cylinder");
                if live_preview {
                    self.session_mut()
                        .begin_command(&command, values.clone())
                        .map_err(refusal)?;
                }
                self.palette = false;
                let active_slot = Self::entity_slots(&self.registry, &command, &values)
                    .first()
                    .cloned();
                self.task = Some(Task {
                    preview: true,
                    active_slot,
                    live_preview,
                    invalid_fields: Default::default(),
                    number_drafts: Default::default(),
                    command: command.clone(),
                    params: values,
                });
                self.refresh_task_scene();
                Ok(done(json!({"open":true,"command":command})))
            }
            "ui.task_preview" | "ui.task_slot" => self.task_option(id, params),
            "doc.commit_body" if self.task_owns_pending() => {
                self.dispatch("ui.task_commit", params, policy)
            }
            "ui.task_param" => {
                let TaskParamParams { key, value } = parsed(params)?;
                let task = self
                    .task
                    .as_mut()
                    .ok_or_else(|| refusal("no task is open"))?;
                // NSH text inputs submit strings. Preserve incomplete edits, but never
                // let Session's primitive rebuild silently use the schema default.
                let is_number = crate::session::params::task_fields(
                    &self.registry,
                    &task.command,
                    &task.params,
                )
                .iter()
                .any(|f| {
                    f.key == key
                        && matches!(f.kind, crate::session::params::TaskFieldKind::Number { .. })
                });
                task.number_drafts.remove(&key);
                let mut number_draft = None;
                let raw = if is_number && let Some(text) = value.0.as_str() {
                    if let Some(n) = text.trim().parse::<f64>().ok().filter(|n| n.is_finite()) {
                        number_draft = Some((n, text.to_owned()));
                        json!(n)
                    } else {
                        task.invalid_fields.insert(key.clone());
                        task.params[&key] = value.0;
                        return Err(refusal(format!("{key} needs a finite number")));
                    }
                } else {
                    value.0
                };
                task.invalid_fields.remove(&key);
                crate::session::params::set_task_param(
                    &self.registry,
                    &task.command,
                    &mut task.params,
                    &key,
                    raw,
                );
                if let Some((number, text)) = number_draft
                    && task.params[&key].as_f64() == Some(number)
                {
                    task.number_drafts.insert(key.clone(), text);
                }
                let command = task.command.clone();
                if task.live_preview {
                    let value = task.params.get(&key).cloned().unwrap_or(Value::Null);
                    self.session_mut()
                        .set_pending_param(&key, value)
                        .map_err(refusal)?;
                }
                self.refresh_task_scene();
                Ok(done(json!({"open":true,"command":command})))
            }
            "ui.task_commit" => {
                let _: builtin::NoParams = parsed(params)?;
                let task = self
                    .task
                    .clone()
                    .ok_or_else(|| refusal("no task is open"))?;
                if let Some(key) = task.invalid_fields.first() {
                    return Err(refusal(format!("{key} needs a finite number")));
                }
                let out = if task.live_preview {
                    if let Some(err) = self.session().pending().and_then(|p| p.error.as_deref()) {
                        return Err(refusal(err));
                    }
                    let ui = self.command_snapshot();
                    self.registry.call(
                        "doc.commit_body",
                        json!({}),
                        &mut self.tabs[self.active].session,
                        &ui,
                    )?
                } else {
                    self.dispatch(&task.command, task.params, policy)?
                };
                self.clear_task_scene();
                self.task = None;
                Ok(out)
            }
            "ui.task_cancel" => {
                let _: builtin::NoParams = parsed(params)?;
                self.dismiss();
                Ok(done(json!({"open":false})))
            }
            "system.press" => {
                let p: builtin::PressParams = parsed(params)?;
                let h = self
                    .handles
                    .get(&p.name)
                    .ok_or_else(|| refusal(format!("no control is named `{}`", p.name)))?
                    .clone();
                let restore = p.name.starts_with("agent:restore:");
                if restore
                    || p.name.starts_with("agent:before:")
                    || p.name.starts_with("agent:current:")
                {
                    let meta = h.params.ok_or_else(|| refusal("Task is unavailable"))?;
                    let seq = meta["sequence"]
                        .as_u64()
                        .ok_or_else(|| refusal("Missing task"))?;
                    let revision = meta["revision"]
                        .as_u64()
                        .ok_or_else(|| refusal("Missing revision"))?;
                    if restore {
                        self.restore_task(seq, revision)?;
                    } else {
                        self.compare_task(seq, revision, p.name.starts_with("agent:before:"))?;
                    }
                    return Ok(done(json!({"name":p.name,"command":"system.press"})));
                }
                if p.name == "inspect:pair" {
                    let ids = Self::measurement_pair(self.session())
                        .ok_or_else(|| refusal("Expected two visible occurrences"))?;
                    // A body pick can share its identity with the previous face zero.
                    self.press_control("select.clear", json!({}), policy)?;
                    for (i, id) in ids.iter().enumerate() {
                        self.press_control(
                            "select.entity",
                            json!({"entity":id,"additive":i!=0}),
                            policy,
                        )?;
                    }
                    if !self.panels().measure {
                        self.press_control("ui.toggle_measure", json!({}), policy)?;
                    }
                    return Ok(done(
                        json!({"name":p.name,"command":"system.press","entities":ids}),
                    ));
                }
                if p.name == "context:edit_bore" {
                    self.edit_selected_bore()?;
                    return Ok(done(json!({"name":p.name,"command":"system.press"})));
                }
                if self.workspace_action(&p.name) {
                    return Ok(done(json!({"name":p.name,"command":"system.press"})));
                }
                if let Some(action) = self.sweep_action(&p.name) {
                    return Ok(done(
                        json!({"name":p.name,"command":"system.press","result":action?.result}),
                    ));
                }
                if p.name == "appbar:share" {
                    return Ok(self.toggle_share_popover());
                }
                if p.name == "share:route_export" {
                    self.share_open = false;
                    self.ribbon_menu = Some(crate::ribbon::RibbonMenu::Export);
                    return Ok(done(json!({"menu": "export", "open": true})));
                }
                if let Some(menu) = crate::ribbon::RibbonMenu::from_handle(&p.name) {
                    return Ok(self.toggle_ribbon_menu(menu));
                }
                if let Some(result) = self.sketch_ui_action(&p.name) {
                    let out = result?;
                    return Ok(done(
                        json!({"name":p.name,"command":"system.press","result":out.result}),
                    ));
                }
                let target = h
                    .command
                    .ok_or_else(|| refusal("this control does not run a command"))?;
                if !self.control_available(&target, h.params.as_ref()) || target == "system.press" {
                    return Err(refusal(format!("control `{}` is disabled", p.name)));
                }
                let out =
                    self.press_control(&target, h.params.unwrap_or_else(|| json!({})), policy)?;
                Ok(done(
                    json!({"name":p.name,"command":target,"result":out.result}),
                ))
            }
            "ui.toggle_text" | "ui.toggle_bom" | "ui.toggle_measure" => {
                let ui = self.command_snapshot();
                let tab = &mut self.tabs[self.active];
                let out = self.registry.call(id, params, &mut tab.session, &ui)?;
                let open = out.result["open"].as_bool().unwrap_or(false);
                match id {
                    "ui.toggle_text" => tab.panels.source = open,
                    "ui.toggle_bom" => tab.panels.bom = open,
                    _ => tab.panels.measure = open,
                }
                Ok(out)
            }
            "ui.set_text" => {
                let p: builtin::SetTextParams = parsed(params)?;
                self.cancel_source_scrub();
                let tab = &mut self.tabs[self.active];
                tab.source.edits = tab.source.edits.wrapping_add(1);
                tab.panels.source_draft = Some(p.text);
                self.tabs[self.active].panels.source = true;
                Ok(done(json!({"open":true})))
            }
            "doc.load_text" => {
                let mut ui = self.command_snapshot();
                ui.text_source = self.displayed_program();
                let tab = &mut self.tabs[self.active];
                let out = self.registry.call(id, params, &mut tab.session, &ui)?;
                tab.panels.source_draft = None;
                Ok(out)
            }
            "sketch.solve"
                if self.sketch_open()
                    && ["points", "circles", "lines"]
                        .iter()
                        .all(|k| params[k].is_null()) =>
            {
                self.solve_active_sketch(params)
            }
            "sketch.solve" => {
                let ui = self.command_snapshot();
                self.registry
                    .call(id, params, &mut self.tabs[self.active].session, &ui)
            }
            id if id.starts_with("sketch.") => self.sketch_command(id, params, policy),
            "ui.drawing_view" => {
                let ui = self.command_snapshot();
                let tab = &mut self.tabs[self.active];
                let mut out = self
                    .registry
                    .call(id, params.clone(), &mut tab.session, &ui)?;
                tab.drawing.command(&tab.session, &params, &mut out.result);
                Ok(out)
            }
            "ui.print_preview" => {
                let tab = &mut self.tabs[self.active];
                tab.print_preview.command(&mut tab.session, params)
            }
            "ui.toggle_agent" | "ui.toggle_theme" => {
                let ui = self.command_snapshot();
                let out =
                    self.registry
                        .call(id, params, &mut self.tabs[self.active].session, &ui)?;
                if id == "ui.toggle_agent" {
                    self.agent_open = !self.agent_open;
                    if !self.agent_open {
                        self.workspace.review = false;
                    }
                } else {
                    self.follow_system = false;
                    self.dark = !self.dark
                }
                Ok(out)
            }
            "ui.sdk_snapshot" | "ui.sdk_act" => self.sdk_agent_command(id, params),
            id if id.starts_with("ui.") => Err(refusal(format!(
                "{id} is not available in the native workbench yet"
            ))),
            _ => {
                let ui = self.command_snapshot();
                self.registry
                    .call(id, params, &mut self.tabs[self.active].session, &ui)
            }
        };
        if result.is_ok()
            && (id.starts_with("design.")
                || (id == "edit.undo" && self.session().design().is_some()))
        {
            let tab = &mut self.tabs[self.active];
            tab.design_revision = tab.design_revision.wrapping_add(1);
            tab.findings_dismissed = false;
            if matches!(id, "design.open" | "design.fixture_project") {
                self.fit_open_document();
            }
        }
        if result.is_ok() {
            if let Some(key) = pending_key {
                self.tabs[self.active].pending_inputs.remove(&key);
            }
            match id {
                "doc.preview_body_size" => {
                    for key in builtin::PreviewSizeParams::FIELDS {
                        self.tabs[self.active].pending_inputs.remove(key);
                    }
                }
                "doc.begin" | "doc.begin_body" | "doc.begin_cylinder" => {
                    self.tabs[self.active].pending_inputs.clear();
                    self.task = None;
                    self.dismiss();
                }
                "doc.cancel_body" if self.task_owns_pending() => {
                    self.task = None;
                    self.clear_task_scene();
                }
                _ => {}
            }
        }
        if matches!(id, "doc.apply_rust_dsl" | "doc.load_text")
            && let Err(error) = &result
        {
            self.tabs[self.active].source.refusal = Some(error.to_string());
        }
        // A replacement can have exactly the old revision and history position.
        if result.is_ok() {
            self.finish_document_replacement(id);
        }
        if result.is_ok()
            && matches!(
                id,
                "select.entity"
                    | "select.next"
                    | "select.face"
                    | "select.edge"
                    | "select.vertex"
                    | "select.at"
                    | "select.box"
            )
        {
            if matches!(id, "select.face" | "select.at") {
                self.typed_pick(policy)?;
            }
            // Clear sticky GizmoMode::Move when transitioning to Face or Edge selection
            // so direct push/pull and edge fillet/chamfer handles always appear cleanly.
            let picks = self.session().view().selection().picks();
            if !picks.is_empty()
                && picks.iter().all(|p| {
                    matches!(
                        p.kind,
                        cadio_viewer::PickKind::Face | cadio_viewer::PickKind::Edge
                    )
                })
                && self.gizmo().mode == crate::manipulator::GizmoMode::Move
            {
                self.gizmo_mut().mode = crate::manipulator::GizmoMode::Dimension;
            }
            self.sync_typed_selection(policy)?;
            self.sync_task_slot();
        }
        result
    }
}

mod sketch;
pub(super) use sketch::adaptive::{SketchContext, SketchPhase};

#[path = "review_state.rs"]
mod review_state;
#[path = "source_state.rs"]
mod source_state;

#[path = "gizmo_state.rs"]
mod gizmo_state;
