//! The desktop shell: application bar, ribbon, full-bleed viewport with floating
//! cards, history strip and status bar.
//!
//! The shell owns no CAD meaning. It reads the session and dispatches commands;
//! everything a command can change is reachable through the same registry a test
//! or an agent uses.

use std::cell::Cell;
use std::rc::Rc;

use cadio_viewer::{CameraState, Pick, PickFilter, Projection};
use gpui_kit::component::{Icon, Sizable as _, Theme, ThemeMode};
use gpui_kit::*;
use serde_json::{Value, json};

use crate::handles::{self, named, named_command, named_disabled, named_div};
use crate::session::params::{self, ParamRow};
use crate::session::rebuild::{RebuildError, RebuildScheduler};
use crate::session::sketch_constraints::ConstraintStatus;
use crate::session::{
    CallOutcome, CameraView, CommandError, Feature, ParamCheck, Registry, Session, UiSnapshot,
    builtin,
};
use crate::theme::{self, Tokens};

mod brand;
mod browser;
mod canvas;
pub(super) mod drawing_view;
mod gizmo;
mod grid;
pub mod icons;
mod overlays;
mod panes;
mod properties;
mod ribbon;
mod sketch;
mod sketch_constraints;
mod status_bar;
mod tabs;
mod task_preview;
#[cfg(test)]
mod tests;
mod timeline;
mod viewport_hud;

use browser::TreeMenu;
use canvas::{Drag, DragMode, GpuView, MarqueeDrag, PendingPatchReview};
pub(in crate::shell) use canvas::{SketchHudData, extract_entity_params};
pub use gizmo::GizmoMode;
use gizmo::{GizmoDrag, GizmoInlineInput};
use icons::CadioIcon;
use overlays::{Confirm, Picker, PickerMode};
use panes::{
    LiteralDrag, LockedBadgeDrag, RustScrubState, SourceLiteralEdit, format_source_literal,
    parse_source_lines,
};
use properties::{
    ChamferTaskState, DocParamDrag, DraftTaskState, KinematicSweepState, LoftTaskState,
    MateDofDrag, MatePreviewState, MateWizardState, MirrorTaskState, ParamDrag, PatternTaskState,
    PushPullTaskState, RefusalCard,
};
use sketch::{Sketch, clean_sketch_zero, constraint_kind_name, snap_badge};
pub use sketch::{SketchSnapKind, SketchTool, resolve_sketch_snap};
use tabs::DocumentTabSlot;
use task_preview::{TaskPreviewCache, task_recommended_filter};
use viewport_hud::{ExplodeDrag, SectionDrag, ViewportMenu};

/// Active schema-driven task card for a parameterized command.
#[derive(Clone, Debug)]
struct TaskState {
    command: String,
    params: Value,
    active_slot: Option<String>,
    focused_text: Option<String>,
    saved_selection: Option<(PickFilter, Vec<Pick>)>,
}

/// Registry-driven rich tooltip metadata for a hovered App Bar or Ribbon control.
#[derive(Clone, Debug, PartialEq)]
pub struct TooltipInfo {
    pub handle_name: String,
    pub title: String,
    pub shortcut: Option<String>,
    pub summary: String,
    pub disabled_reason: Option<String>,
    pub anchor_rect: Bounds<Pixels>,
}

/// One action in a card: a row-height control with a name, an identity and the
/// command it runs.
struct PanelButton {
    name: &'static str,
    element_id: &'static str,
    label: String,
    primary: bool,
    command: &'static str,
}

impl PanelButton {
    fn primary(
        name: &'static str,
        element_id: &'static str,
        label: String,
        command: &'static str,
    ) -> Self {
        Self {
            name,
            element_id,
            label,
            primary: true,
            command,
        }
    }

    fn secondary(
        name: &'static str,
        element_id: &'static str,
        label: String,
        command: &'static str,
    ) -> Self {
        Self {
            name,
            element_id,
            label,
            primary: false,
            command,
        }
    }
}

/// Which dock a divider belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dock {
    Browser,
    Properties,
}

/// A divider being dragged: the width it started at and where the pointer was.
#[derive(Clone, Copy, Debug)]
struct Split {
    dock: Dock,
    start_x: f32,
    start_width: f32,
}

const BROWSER_WIDTH: f32 = 208.;
const PROPERTIES_WIDTH: f32 = 244.;
const UNIFIED_CODE_WIDTH: f32 = 380.;
/// A dock may not be dragged narrower or wider than this, so the canvas and the
/// panel always keep somewhere to be.
const DOCK_RANGE: std::ops::RangeInclusive<f32> = 148.0..=420.0;

/// The socket a window listens on, and the queue its thread hands requests to.
type Queued = std::sync::Arc<
    std::sync::Mutex<
        Vec<(
            crate::agent::Request,
            std::sync::mpsc::Sender<crate::agent::Response>,
        )>,
    >,
>;

struct AgentLink {
    queue: Queued,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    clients: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    socket: std::path::PathBuf,
}

pub struct Shell {
    /// The shell owns the window's keyboard focus, so a bound shortcut reaches
    /// the command no matter which control was last touched.
    focus: FocusHandle,
    /// The text pane's own focus. Keys typed there must not also run the commands
    /// those letters are bound to, so the pane consumes them.
    session: Session,
    registry: Registry,
    /// The agent side of this window: what answers a request, and the socket it arrives on.
    agent_core: crate::agent::AgentCore,
    agent_link: Option<AgentLink>,
    /// Where the channel lives, when a caller wants it somewhere other than the runtime directory.
    /// The window itself leaves this empty and uses `channel::run_dir`.
    agent_dir: Option<std::path::PathBuf>,
    /// Whether this launch asked for the channel before its first frame.
    listen_at_startup: bool,
    /// Whether the window asks for the next frame while the channel is open. A test turns this off and
    /// drives frames itself: the harness runs a requested frame straight away, so a window that kept
    /// asking would loop inside one `render_frame` and never return.
    frame_pump: bool,
    dark: bool,
    /// The size the viewport last painted, in logical pixels. One number carries the canvas,
    /// the camera's viewport, the GPU target and the image element: gpui paints in logical
    /// pixels and the pointer speaks them, so fitting, panning, projection and picking all
    /// mean the same thing.
    painted: Rc<Cell<(f32, f32)>>,
    /// Device pixels per logical pixel, reported by the canvas with its size: the GPU target is
    /// a device-pixel target, and a line's width is a logical measurement.
    scale: Rc<Cell<f32>>,
    /// Whether the scale was set by a test that needs a known display: the canvas then leaves it
    /// alone. Nothing in the application sets it, so a real window still reports its own.
    scale_pinned: Rc<Cell<bool>>,
    /// What the pointer is doing in the viewport, if anything.
    drag: Option<Drag>,
    /// The parameter row the pointer is dragging, if any.
    param_drag: Option<ParamDrag>,
    /// The source number the pointer is dragging, if any.
    literal_drag: Option<LiteralDrag>,
    /// The quantity the pane's statement buttons will write (a wall, a radius), which a person steps
    /// before pressing one.
    adder_amount: f64,
    /// Keyboard focus on the parameter row, so a value can be set without a
    /// pointer.
    param_focus: FocusHandle,
    /// Dock widths and the divider being dragged, if any. Layout, not document.
    browser_width: f32,
    /// The layout last taken from the document, so a restore happens once rather than
    /// on every frame.
    applied_layout: Option<(f32, f32)>,
    properties_width: f32,
    unified_code_width: f32,
    unified_code_width_custom: bool,
    right_dock_split: bool,
    metrics_collapsed: bool,
    provenance_collapsed: bool,
    split: Option<Split>,
    /// Frame the model again on the next paint: the document changed, or the
    /// window has not been measured yet.
    needs_fit: bool,
    /// The pane the last automatic fit ran at, while the camera is still the one it
    /// chose: a pane that changes size afterwards is framed again, because a fit for the
    /// old rectangle is what put a body through the edges of the new one. Cleared as soon
    /// as a view command runs — from then on the camera is the person's.
    fitted: Option<(f32, f32)>,
    tab: usize,
    active_tab: ribbon::RibbonTab,
    saved_tab: usize,
    last_sketch_active: bool,
    last_drawing_open: bool,
    ribbon_menu: Option<ribbon::RibbonMenu>,
    hovered_tip: Option<TooltipInfo>,
    last_outcome: Option<Outcome>,
    /// A parameter row being typed into: which row, and what has been typed so
    /// far. Dragging is for finding a value; typing is for knowing it.
    typed: Option<(ParamRow, String)>,
    /// Which row the pointer last chose. All rows share one focus handle, so the
    /// key handler cannot tell them apart by focus alone; this is the tie-break.
    focused_param: Option<ParamRow>,
    /// Named document parameter inline edit (`(name, buffer)`).
    editing_doc_param: Option<(String, String)>,
    /// Named document parameter pointer drag / click state.
    doc_param_drag: Option<DocParamDrag>,
    /// Active single-joint mate DOF drag state.
    mate_dof_drag: Option<MateDofDrag>,
    /// Non-mutating live mate DOF preview overrides for viewport rendering.
    mate_preview: Option<MatePreviewState>,
    /// Non-mutating live `observe.kinematic_sweep` scrubber state and placement overrides.
    kinematic_sweep: Option<KinematicSweepState>,
    /// Selected target occurrence/mate ID for the Inspector kinematic sweep control.
    sweep_target_override: Option<String>,
    /// Selected axis preset index (`0` = X, `1` = Y, `2` = Z) for kinematic sweep.
    sweep_preset: usize,
    /// Last refusal/error from running kinematic sweep in the Inspector.
    sweep_error: Option<String>,
    /// Interactive 2-pick mate wizard state (`ui.mate_wizard` / `inspector:mate_wizard`).
    mate_wizard: Option<MateWizardState>,
    /// Interactive Mirror task card state (`ui.begin_mirror` / `task:mirror`).
    mirror_task: Option<MirrorTaskState>,
    /// Interactive Pattern task card state (`ui.begin_pattern` / `task:pattern`).
    pattern_task: Option<PatternTaskState>,
    /// Interactive Chamfer task card state (`ui.begin_chamfer` / `task:chamfer`).
    chamfer_task: Option<ChamferTaskState>,
    /// Interactive Draft task card state (`ui.begin_draft` / `task:draft`).
    draft_task: Option<DraftTaskState>,
    /// Interactive Loft task card state (`ui.begin_loft` / `task:loft`).
    loft_task: Option<LoftTaskState>,
    /// Interactive Push-Pull task card state (`ui.begin_push_pull` / `task:push_pull`).
    push_pull_task: Option<PushPullTaskState>,
    /// Cached `observe.recognize_features` report keyed by `(feature_id, session_revision)`.
    recognized_features: Option<(String, u64, crate::session::RecognizedFeaturesInfo)>,
    /// Cached `doc.heal` report keyed by `(feature_id, session_revision)`.
    last_heal_report: Option<(String, u64, crate::session::HealResult)>,
    /// Inline `+ Config` name draft state (`ui.config_draft` / `inspector:config:input`).
    config_draft: Option<String>,
    /// Generation counter bumped whenever `mate_preview` changes so GPU upload cache stays fresh.
    mate_preview_generation: u64,
    /// Whether the document's text is open beside the model, and what has been
    /// typed into it. The text is a source surface: running it rebuilds the
    /// document, so the two cannot drift into two documents.
    text_open: bool,
    source_mode: crate::session::builtin::SourceMode,
    source_rust_copied: bool,
    text_buffer: String,
    text_synced_revision: Option<u64>,
    text_dirty: bool,
    text_scroll: ScrollHandle,
    design_scroll: ScrollHandle,
    pending_text_scroll: Cell<Option<usize>>,
    pending_design_scroll: Cell<Option<usize>>,
    source_hover_line: Option<usize>,
    design_hover_line: Option<usize>,
    source_hover_entities: Vec<String>,
    source_edit: Option<SourceLiteralEdit>,
    source_edit_dragging: bool,
    rust_editing: bool,
    rust_edit_buffer: String,
    rust_cursor: usize,
    rust_anchor: Option<usize>,
    rust_desired_col: Option<usize>,
    rust_edit_error: Option<String>,
    rust_jump_line: Option<usize>,
    rust_scrub: Option<RustScrubState>,
    locked_badge_drag: Option<LockedBadgeDrag>,
    pending_patch: Option<PendingPatchReview>,
    patch_generation: u64,
    agent_filter: crate::session::builtin::AgentFilterName,
    refusal_card: Option<RefusalCard>,
    /// Whether the bill of materials is open beside the model. Interface state, like the
    /// text pane: it shows what the document holds and changes nothing.
    bom_open: bool,
    /// Whether the agent journal is open beside the model.
    agent_open: bool,
    /// Whether the version comparison is open, and what the last comparison found. The
    /// pane draws the command's own result, so the two cannot disagree.
    diff_open: bool,
    diff: Option<serde_json::Value>,
    /// The outline being drawn in the viewport, if one is. Interface state, like the
    /// picker: it becomes a body only when it is closed.
    sketch: Option<Sketch>,
    /// Whether 1 mm grid snap is armed for sketch drawing (persists across sketches in a session).
    sketch_grid_snap: bool,
    /// Whether active snaps automatically persist inferred 2D sketch constraints (persists across sketches).
    sketch_auto_constrain: bool,
    /// True when the current selection came from an explicit face pick (`select.face` / face click)
    /// rather than a whole-body selection (`select.entity`).
    pub(super) explicit_face_selected: bool,
    /// Most recent Browser/History row click for 400 ms double-click detection.
    last_row_click: Option<(String, std::time::Instant, usize)>,
    /// Whether the display-only Explode Factor HUD bar (`explode:bar`) is open.
    explode_open: bool,
    /// Live `explode:slider` drag state, if dragging.
    explode_drag: Option<ExplodeDrag>,
    /// The GPU viewport, when this machine has one. The CPU path stays as the fallback.
    gpu: Option<GpuView>,
    /// The size the session was last told, so the camera and the renderer see one viewport.
    reported: Option<(f32, f32)>,
    /// A transient list over the documents a person has opened, filtered by what
    /// has been typed. It is the entry point a start surface and the app bar share,
    /// and it exists only while it is open.
    picker: Option<Picker>,
    /// Whether this session has already answered the recovery offer, so the bar
    /// does not sit there after a person chose.
    recovery_answered: bool,
    /// Whether the app bar's document menu is open.
    switcher: bool,
    /// Floating feature-tree context menu, if open.
    tree_menu: Option<TreeMenu>,
    /// Floating right-click viewport context menu, if open.
    viewport_menu: Option<ViewportMenu>,
    /// Live section plane offset bar drag state, if dragging.
    section_drag: Option<SectionDrag>,
    /// Whether the floating B-Rep measure readout HUD is open.
    measure_open: bool,
    /// An open that would replace unsaved work, waiting for a person to say yes.
    confirm: Option<Confirm>,
    /// The order a surface that lists documents is showing, taken when it opened.
    /// A surface never re-sorts under the pointer.
    /// `None` means no surface has taken an order yet; an empty list is an order
    /// with nothing in it, and must not fall back to whatever is stored now.
    recent_shown: Option<Vec<super::session::program::Recent>>,
    /// Whether unsaved work existed when this window was built. The rescue offer
    /// is about a previous session, not about the edits made in this one.
    recovery_at_launch: bool,
    /// Which row of the app bar's menu the keyboard is on.
    switcher_selected: usize,
    /// Active schema-driven task card for a parameterized command, if open.
    task: Option<TaskState>,
    /// Live viewport marquee drag box, if dragging in marquee mode.
    marquee: Option<MarqueeDrag>,
    /// Sticky box-select tool mode (`select.box_mode` / `W`).
    box_select_mode: bool,
    /// Active 3D direct-manipulation gizmo mode (`Dimension`, `Move`, `Rotate`, or `Off`).
    gizmo_mode: GizmoMode,
    /// Live 3D gizmo pointer drag state.
    gizmo_drag: Option<GizmoDrag>,
    /// Name of currently hovered 3D gizmo handle (`gizmo:*`).
    gizmo_hover: Option<String>,
    /// Handle name currently keeping `gizmo:badge` hovered.
    gizmo_badge_hover: Option<String>,
    /// Active floating 3D gizmo inline numeric input state (`gizmo:inline_input`).
    gizmo_inline: Option<GizmoInlineInput>,
    /// Whether live pre-commit task preview is enabled.
    task_preview_enabled: bool,
    /// Cached non-mutating scratch evaluation for the active task card.
    task_preview: TaskPreviewCache,
    /// Whether the interactive 2D drawing sheet view occupies the center pane instead of the 3D viewport.
    drawing_view_open: bool,
    /// Interactive zoom, pan, section cut, and cached engineering drawing for `ui.drawing_view`.
    drawing_view_state: drawing_view::DrawingViewState,
    /// Scene entities highlighted because the pointer is over a diagnostic row.
    diagnostic_hover: Vec<String>,
    /// Scene entities highlighted because the operator clicked a diagnostic row.
    diagnostic_focus: Vec<String>,
    /// Entity ids extracted from the most recent refused command call parameters.
    last_refusal_targets: Vec<String>,
    /// Whether passive failing design findings were dismissed with Escape.
    findings_dismissed: bool,
    /// Off-thread document rebuild scheduler with monotonic generation stale-drop & cancel.
    rebuild_scheduler: RebuildScheduler,
    /// The title the window was last told, so the platform title bar says what the
    /// document is and only changes when it does.
    shown_title: String,
    /// Open document tabs (active slot has `parked: None`; others hold parked snapshots).
    doc_tabs: Vec<DocumentTabSlot>,
    /// Zero-based index of the active document tab in `doc_tabs`.
    active_doc_tab: usize,
    /// Monotonic identifier source for newly created document tabs.
    next_doc_tab_id: u64,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        Self::with_dark(true, window, cx)
    }

    /// Start as if unsaved work had survived a previous session, for a test that
    /// cannot control a file that already exists on the machine.
    pub fn with_dark_and_recovery(
        dark: bool,
        recovery: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        Self::build(dark, recovery, window, cx)
    }

    /// Start in a chosen presentation. Both use the same tokens; only the values
    /// differ, so a review can compare them without touching the shell.
    pub fn with_dark(dark: bool, window: &mut Window, cx: &mut App) -> Self {
        let recovery = std::path::Path::new(&super::session::program::autosave_path()).exists();
        Self::build(dark, recovery, window, cx)
    }

    fn build(dark: bool, recovery: bool, _window: &mut Window, cx: &mut App) -> Self {
        Theme::change(
            if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            None,
            cx,
        );
        let listen = std::env::var_os("CADIO_AGENT").is_some_and(|value| value != "0");
        Self {
            focus: cx.focus_handle(),
            session: Session::new(),
            registry: Registry::new(builtin()).with_mode(ParamCheck::Advisory),
            agent_core: crate::agent::AgentCore::new(),
            agent_link: None,
            agent_dir: None,
            listen_at_startup: listen,
            frame_pump: true,
            dark,
            painted: Rc::new(Cell::new((0.0, 0.0))),
            scale: Rc::new(Cell::new(1.0)),
            scale_pinned: Rc::new(Cell::new(false)),
            drag: None,
            param_drag: None,
            literal_drag: None,
            adder_amount: 1.5,
            param_focus: cx.focus_handle(),
            browser_width: BROWSER_WIDTH,
            properties_width: PROPERTIES_WIDTH,
            unified_code_width: UNIFIED_CODE_WIDTH,
            unified_code_width_custom: false,
            right_dock_split: false,
            metrics_collapsed: false,
            provenance_collapsed: true,
            applied_layout: None,
            split: None,
            needs_fit: true,
            fitted: None,
            tab: 0,
            active_tab: ribbon::RibbonTab::Model,
            saved_tab: 0,
            last_sketch_active: false,
            last_drawing_open: false,
            ribbon_menu: None,
            hovered_tip: None,
            last_outcome: None,
            typed: None,
            focused_param: None,
            editing_doc_param: None,
            doc_param_drag: None,
            mate_dof_drag: None,
            mate_preview: None,
            kinematic_sweep: None,
            sweep_target_override: None,
            sweep_preset: 0,
            sweep_error: None,
            mate_wizard: None,
            mirror_task: None,
            pattern_task: None,
            chamfer_task: None,
            draft_task: None,
            loft_task: None,
            push_pull_task: None,
            recognized_features: None,
            last_heal_report: None,
            config_draft: None,
            mate_preview_generation: 0,
            text_open: false,
            source_mode: crate::session::builtin::SourceMode::Program,
            source_rust_copied: false,
            text_buffer: String::new(),
            text_synced_revision: None,
            text_dirty: false,
            text_scroll: ScrollHandle::new(),
            design_scroll: ScrollHandle::new(),
            pending_text_scroll: Cell::new(None),
            pending_design_scroll: Cell::new(None),
            source_hover_line: None,
            design_hover_line: None,
            source_hover_entities: Vec::new(),
            source_edit: None,
            source_edit_dragging: false,
            rust_editing: false,
            rust_edit_buffer: String::new(),
            rust_cursor: 0,
            rust_anchor: None,
            rust_desired_col: None,
            rust_edit_error: None,
            rust_jump_line: None,
            rust_scrub: None,
            locked_badge_drag: None,
            pending_patch: None,
            patch_generation: 0,
            agent_filter: crate::session::builtin::AgentFilterName::All,
            refusal_card: None,
            bom_open: false,
            agent_open: false,
            diff_open: false,
            diff: None,
            sketch: None,
            sketch_grid_snap: false,
            sketch_auto_constrain: true,
            explicit_face_selected: false,
            last_row_click: None,
            explode_open: false,
            explode_drag: None,
            gpu: None,
            reported: None,
            picker: None,
            recovery_answered: false,
            switcher: false,
            tree_menu: None,
            viewport_menu: None,
            section_drag: None,
            measure_open: false,
            confirm: None,
            // Taken when the window opens, so the first card already has an order
            // that cannot move under it.
            recent_shown: Some(Self::snapshot_recent()),
            recovery_at_launch: recovery,
            switcher_selected: 0,
            task: None,
            marquee: None,
            box_select_mode: false,
            gizmo_mode: GizmoMode::default(),
            gizmo_drag: None,
            gizmo_hover: None,
            gizmo_badge_hover: None,
            gizmo_inline: None,
            task_preview_enabled: true,
            task_preview: TaskPreviewCache::default(),
            drawing_view_open: false,
            drawing_view_state: drawing_view::DrawingViewState::new(),
            diagnostic_hover: Vec::new(),
            diagnostic_focus: Vec::new(),
            last_refusal_targets: Vec::new(),
            findings_dismissed: false,
            rebuild_scheduler: RebuildScheduler::new(),
            shown_title: String::new(),
            doc_tabs: vec![DocumentTabSlot {
                id: 1,
                parked: None,
            }],
            active_doc_tab: 0,
            next_doc_tab_id: 2,
        }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Currently active rich tooltip populated from the command registry, if any.
    pub fn hovered_tooltip(&self) -> Option<&TooltipInfo> {
        self.hovered_tip.as_ref()
    }

    pub(super) fn set_tooltip_for_command(
        &mut self,
        handle_name: &str,
        command_id: &str,
        title_override: Option<&str>,
        force_enabled: bool,
        cx: &App,
    ) {
        let Some(command) = self.registry.get(command_id) else {
            return;
        };
        let title = match title_override {
            Some(override_label)
                if !override_label.is_empty()
                    && !override_label.eq_ignore_ascii_case(command.short) =>
            {
                format!("{} · {}", command.short, override_label)
            }
            _ => command.short.to_owned(),
        };
        let summary = if command.label.eq_ignore_ascii_case(&title) {
            format!("{} ({})", command.group.label(), command.id)
        } else {
            command.label.to_owned()
        };
        let disabled_reason = if force_enabled {
            None
        } else if command_id == "edit.undo" {
            if self.session.has_design_undo() || self.session.undo_depth() > 0 {
                None
            } else {
                self.registry
                    .get("doc.undo")
                    .and_then(|c| c.unavailable_reason(&self.session))
                    .map(str::to_owned)
            }
        } else {
            command.unavailable_reason(&self.session).map(str::to_owned)
        };
        self.hovered_tip = Some(TooltipInfo {
            handle_name: handle_name.to_owned(),
            title,
            shortcut: command.shortcut.map(format_shortcut),
            summary,
            disabled_reason,
            anchor_rect: resolve_anchor_rect(handle_name, cx),
        });
    }

    pub(super) fn set_tooltip_custom(
        &mut self,
        handle_name: &str,
        title: &str,
        shortcut: Option<&str>,
        summary: &str,
        disabled_reason: Option<&str>,
        cx: &App,
    ) {
        self.hovered_tip = Some(TooltipInfo {
            handle_name: handle_name.to_owned(),
            title: title.to_owned(),
            shortcut: shortcut.map(format_shortcut),
            summary: summary.to_owned(),
            disabled_reason: disabled_reason.map(str::to_owned),
            anchor_rect: resolve_anchor_rect(handle_name, cx),
        });
    }

    pub(super) fn clear_tooltip_for_handle(&mut self, handle_name: &str) {
        if self
            .hovered_tip
            .as_ref()
            .is_some_and(|tip| tip.handle_name == handle_name)
        {
            self.hovered_tip = None;
        }
    }

    fn render_tooltip_overlay(
        &self,
        t: &Tokens,
        viewport_size: Size<Pixels>,
    ) -> Option<Stateful<Div>> {
        if self.picker.is_some()
            || self.switcher
            || self.confirm.is_some()
            || self.ribbon_menu.is_some()
            || self.tree_menu.is_some()
            || self.viewport_menu.is_some()
        {
            return None;
        }
        let tip = self.hovered_tip.as_ref()?;
        let tip_w = 248.0_f32;
        let est_h = if tip.disabled_reason.is_some() {
            92.0_f32
        } else {
            68.0_f32
        };
        let win_w = f32::from(viewport_size.width).max(320.0);
        let win_h = f32::from(viewport_size.height).max(240.0);
        let ax = f32::from(tip.anchor_rect.origin.x);
        let ay = f32::from(tip.anchor_rect.origin.y);
        let ah = f32::from(tip.anchor_rect.size.height);
        let left = ax.clamp(8.0, (win_w - tip_w - 8.0).max(8.0));
        let below_y = ay + ah + 4.0;
        let top = if below_y + est_h <= win_h - 8.0 {
            below_y
        } else if ay - est_h - 4.0 >= 8.0 {
            ay - est_h - 4.0
        } else {
            below_y.clamp(8.0, (win_h - est_h - 8.0).max(8.0))
        };

        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .w(px(tip_w))
            .p(px(t.card_padding))
            .rounded(px(t.radius_card))
            .bg(t.card)
            .border_1()
            .border_color(t.card_border)
            .shadow_md()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(t.text_body))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child(tip.title.clone()),
                    )
                    .children(tip.shortcut.as_ref().map(|sc| {
                        div()
                            .flex_none()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(t.radius_chip))
                            .bg(t.chip)
                            .border_1()
                            .border_color(t.card_border)
                            .text_size(px(t.text_micro))
                            .text_color(t.chip_ink)
                            .whitespace_nowrap()
                            .child(sc.clone())
                    })),
            )
            .child(
                div()
                    .text_size(px(t.text_caption))
                    .text_color(t.dim)
                    .child(tip.summary.clone()),
            );

        if let Some(reason) = tip.disabled_reason.as_deref() {
            card = card.child(
                div()
                    .mt(px(1.))
                    .px(px(5.))
                    .py(px(2.))
                    .rounded(px(t.radius_chip))
                    .bg(t.hover)
                    .border_1()
                    .border_color(t.warning)
                    .text_size(px(t.text_micro))
                    .text_color(t.warning)
                    .child(format!("Unavailable: {reason}")),
            );
        }

        Some(named_div(
            "tooltip:card",
            div().absolute().top(px(top)).left(px(left)).child(card),
        ))
    }

    /// The scene to draw. The session keeps it; this is the one place a frame asks for it.
    fn scene(&self) -> Vec<cadio_viewer::SceneEntity> {
        let _guard = crate::trace::Guard::new(crate::trace::start(), "shell scene");
        let mut scene = if let Some(preview) = self.mate_preview.as_ref() {
            self.session
                .scene_with_placement_overrides(&preview.placements)
        } else if let Some(sweep) = self.kinematic_sweep.as_ref() {
            self.session
                .scene_with_placement_overrides(&sweep.placements)
        } else {
            self.session.scene()
        };
        self.apply_task_preview_to_scene(&mut scene);
        if let Some(drag) = self.gizmo_drag.as_ref()
            && let Some((target_id, preview_entity)) = drag.preview_entity.as_ref()
        {
            for entity in scene.iter_mut() {
                if entity.id.to_string() == *target_id {
                    entity.visible = false;
                }
            }
            scene.push(preview_entity.clone());
        }
        if let Some(patch) = self.pending_patch.as_ref() {
            let _ = patch;
            self.apply_patch_preview_to_scene(&mut scene);
        }
        scene
    }

    /// Read-only snapshot of the live viewport scene including any active non-mutating previews.
    pub fn viewport_scene(&self) -> Vec<cadio_viewer::SceneEntity> {
        self.scene()
    }

    /// Let a test own the frame clock. With the pump off, the window paints only when the test asks,
    /// which is what makes a window-hosted channel testable without the harness looping forever.
    pub fn set_frame_pump(&mut self, on: bool) {
        self.frame_pump = on;
    }

    /// Put the channel in a stated directory. A test needs its own socket; the application never
    /// calls this, because a window that could be told where to listen could be told by anyone.
    pub fn set_agent_directory(&mut self, dir: std::path::PathBuf) {
        self.agent_dir = Some(dir);
    }

    /// Where the channel would live for this window.
    fn agent_directory(&self) -> Option<std::path::PathBuf> {
        self.agent_dir
            .clone()
            .or_else(|| crate::agent::channel::run_dir().ok())
    }

    /// What the channel is doing, for the status line and `agent.status`.
    fn agent_state(&self) -> crate::agent::AgentState {
        self.agent_core
            .state()
            .lock()
            .map(|state| state.clone())
            .unwrap_or_default()
    }

    /// Act on the operator's wish about the channel, then answer whatever arrived on it.
    ///
    /// A request is answered on the window's own thread, with the window's own snapshot: a command
    /// that presses a control by name needs the controls this frame published, and a document has one
    /// history, so two calls cannot interleave.
    fn pump_agent(&mut self, cx: &mut Context<Self>) {
        if let Some(listen) = self.session.take_agent_request() {
            if listen {
                self.open_agent();
            } else {
                self.close_agent();
            }
        }
        let Some(link) = self.agent_link.as_ref() else {
            return;
        };
        self.agent_core
            .clients(link.clients.load(std::sync::atomic::Ordering::Relaxed));
        let mut queued = Vec::new();
        if let Ok(mut queue) = link.queue.lock() {
            queued.append(&mut queue);
        }
        let had_work = !queued.is_empty();
        for (request, reply) in queued {
            let before = self.session.revision();
            let started = std::time::Instant::now();
            let decision = self
                .agent_core
                .begin(&mut self.session, &self.registry, &request);
            let response = match decision {
                crate::agent::host::Decision::Refuse(response) => {
                    let reason = response
                        .error
                        .as_ref()
                        .and_then(|err| err.get("message").and_then(Value::as_str))
                        .unwrap_or("refused")
                        .to_owned();
                    self.last_refusal_targets = extract_entity_params(&request.params);
                    self.last_outcome = Some(Outcome::Refused(format!("{}: {reason}", request.id)));
                    self.refusal_card =
                        Some(self.build_refusal_card(&request.id, &request.params, &reason));
                    response
                }
                crate::agent::host::Decision::Apply => {
                    // Through the window's own dispatch, which is what a click takes: the panes, the
                    // pointer and the text buffer a window has are updated by the same path, so an
                    // agent that presses `ui.toggle_agent` sees the pane a person would.
                    match self.call(&request.id, request.params.clone(), cx) {
                        Ok(outcome) => crate::agent::Response::ok(outcome.result),
                        Err(error) => crate::agent::Response::error(error.to_json()),
                    }
                }
            };
            let response =
                self.agent_core
                    .finish(&self.session, &request, before, started, response);
            let _ = reply.send(response);
        }
        if had_work {
            cx.notify();
        }
    }

    /// Poll background document rebuild progress/completions and adopt finished results cleanly.
    pub fn pump_rebuild(&mut self, _cx: &mut App) -> bool {
        self.pump_rebuild_events()
    }

    fn pump_rebuild_events(&mut self) -> bool {
        let prev_progress = self.rebuild_scheduler.progress().cloned();
        let Some(completion) = self.rebuild_scheduler.poll() else {
            return self.rebuild_scheduler.progress() != prev_progress.as_ref();
        };
        match completion.outcome {
            Ok(evaluated) => {
                self.session.apply_evaluated(evaluated);
                self.clear_pending_patch();
                self.source_edit = None;
                self.source_edit_dragging = false;
                self.clear_task_preview_cache();
                self.cancel_task();
                self.switcher = false;
                self.tree_menu = None;
                self.viewport_menu = None;
                self.gizmo_inline = None;
                self.diagnostic_focus.clear();
                self.last_refusal_targets.clear();
                self.refusal_card = None;
                self.text_dirty = false;
                self.text_synced_revision = None;
                self.sync_text_buffer_if_clean();
                self.sync_source_scroll_to_selection();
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
                if self.session.is_dirty() {
                    let _ = crate::session::program::autosave(&self.session);
                }
                let count = self.session.features().len();
                let noun = if count == 1 { "feature" } else { "features" };
                self.last_outcome = Some(Outcome::Done(format!(
                    "rebuilt {count} {noun} ({} ms)",
                    completion.elapsed_ms
                )));
            }
            Err(RebuildError::Program(err)) => {
                let reason = err.to_string();
                self.last_outcome = Some(Outcome::Refused(format!("ui.rebuild_async: {reason}")));
                self.last_refusal_targets.clear();
                self.refusal_card =
                    Some(self.build_refusal_card("ui.rebuild_async", &json!({}), &reason));
            }
            Err(RebuildError::Cancelled { .. }) => {
                self.last_outcome = Some(Outcome::Done("rebuild cancelled".to_owned()));
            }
        }
        true
    }

    /// Open the channel: a socket in the runtime directory, answered by this window.
    fn open_agent(&mut self) {
        if self.agent_link.is_some() {
            return;
        }
        let Some(dir) = self.agent_directory() else {
            return;
        };
        let channel = match crate::agent::Channel::open_in(&dir) {
            Ok(channel) => channel,
            Err(_) => return,
        };
        let clients = channel.clients();
        let queue: Queued = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let state = self.agent_core.state();
        {
            let channel = std::sync::Arc::new(channel);
            let queue = std::sync::Arc::clone(&queue);
            let stop = std::sync::Arc::clone(&stop);
            let state = std::sync::Arc::clone(&state);
            std::thread::spawn(move || {
                if let Ok(mut state) = state.lock() {
                    state.listening = true;
                    state.socket = Some(channel.socket().display().to_string());
                    state.token_path = Some(channel.token_path().display().to_string());
                }
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let Ok(mut connection) = channel.accept() else {
                        break;
                    };
                    // One thread per client, so a client that is thinking does not stop another one
                    // from connecting. The *document* stays single-threaded: every request goes to the
                    // window's queue and the window answers it on its own thread.
                    let queue = std::sync::Arc::clone(&queue);
                    let stop = std::sync::Arc::clone(&stop);
                    std::thread::spawn(move || {
                        loop {
                            let Some(next) = connection.next_request() else {
                                break;
                            };
                            match next {
                                Err(_) => break,
                                Ok(crate::agent::Next::Closed) => break,
                                Ok(crate::agent::Next::Refused { response, close }) => {
                                    let _ = connection.answer(&response);
                                    if close {
                                        break;
                                    }
                                }
                                Ok(crate::agent::Next::Request(request)) => {
                                    let (sender, reply) = std::sync::mpsc::channel();
                                    if let Ok(mut queue) = queue.lock() {
                                        queue.push((request, sender));
                                    }
                                    match reply.recv() {
                                        Ok(response) => {
                                            let _ = connection.answer(&response);
                                        }
                                        Err(_) => break,
                                    }
                                }
                            }
                        }
                    });
                    if stop.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                }
                channel.close();
                if let Ok(mut state) = state.lock() {
                    state.listening = false;
                    state.socket = None;
                    state.token_path = None;
                }
            });
        }
        self.agent_link = Some(AgentLink {
            queue,
            stop,
            clients,
            socket: dir.join("agent.sock"),
        });
    }

    /// Close the channel: the listener is woken with a connection of its own, then removes the files.
    fn close_agent(&mut self) {
        let Some(link) = self.agent_link.take() else {
            return;
        };
        link.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        // A blocking accept only notices the flag once it returns: connect to it, then let it go.
        let _ = std::os::unix::net::UnixStream::connect(&link.socket);
        self.agent_core.listening(None, None);
    }

    /// A compact action in a card: the height of a row, not of a consumer
    /// button, because a tool's controls should stay out of the model's way.
    fn panel_button(
        &self,
        t: &Tokens,
        button: PanelButton,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (background, ink, border) = if button.primary {
            (t.accent, t.on_accent, t.accent)
        } else {
            (t.card, t.ink, t.card_border)
        };
        let PanelButton {
            name,
            element_id,
            label,
            command,
            ..
        } = button;
        named_command(
            name,
            command,
            json!({}),
            div()
                .id(element_id)
                .flex()
                .items_center()
                .justify_center()
                .h(px(t.control_height + 2.))
                .w_full()
                .px_2()
                .whitespace_nowrap()
                .rounded(px(t.radius_control))
                .border_1()
                .border_color(border)
                .bg(background)
                .text_size(px(t.text_body))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .cursor_pointer()
                .hover(|style| style.bg(t.pressed))
                .focusable()
                .on_key_down(
                    cx.listener(move |this, event: &gpui_kit::KeyDownEvent, _, cx| {
                        if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                            this.run_command(command, cx);
                        }
                    }),
                )
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation()
                })
                .on_click(cx.listener(move |this, _, _, cx| this.run_command(command, cx)))
                .child(label),
        )
    }

    /// Snapshot the recent document entries that currently exist on disk.
    fn snapshot_recent() -> Vec<super::session::program::Recent> {
        super::session::program::recent()
            .into_iter()
            .filter(|entry| std::path::Path::new(&entry.path).is_file())
            .collect()
    }

    pub(super) fn effective_properties_width(&self, window: &Window) -> f32 {
        let base = if !self.right_dock_split && self.text_open {
            if self.unified_code_width_custom {
                self.unified_code_width
            } else {
                self.properties_width.max(UNIFIED_CODE_WIDTH)
            }
        } else {
            self.properties_width
        };
        let win_w = f32::from(window.viewport_size().width);
        let max_fit = (win_w - self.browser_width - 240.0).max(*DOCK_RANGE.start());
        base.min(max_fit)
            .clamp(*DOCK_RANGE.start(), *DOCK_RANGE.end())
    }

    fn begin_split(
        &mut self,
        dock: Dock,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start_width = match dock {
            Dock::Browser => self.browser_width,
            Dock::Properties => self.effective_properties_width(window),
        };
        self.split = Some(Split {
            dock,
            start_x: f32::from(event.position.x),
            start_width,
        });
        cx.notify();
    }

    /// Move the divider the pointer is holding, clamped so neither the dock nor
    /// the canvas can be squeezed out of existence.
    fn drag_split(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(split) = self.split else {
            return;
        };
        let travelled = f32::from(event.position.x) - split.start_x;
        match split.dock {
            Dock::Browser => {
                self.browser_width =
                    (split.start_width + travelled).clamp(*DOCK_RANGE.start(), *DOCK_RANGE.end())
            }
            // The right dock grows towards the left, so the travel is inverted.
            Dock::Properties => {
                let next =
                    (split.start_width - travelled).clamp(*DOCK_RANGE.start(), *DOCK_RANGE.end());
                if !self.right_dock_split && self.text_open {
                    self.unified_code_width = next;
                    self.unified_code_width_custom = true;
                } else {
                    self.properties_width = next;
                }
            }
        }
        cx.notify();
    }

    fn end_split(&mut self, cx: &mut Context<Self>) {
        if self.split.take().is_some() {
            // The widths belong to the document, so arranging one window arranges that
            // document and nothing else.
            self.applied_layout = Some((self.browser_width, self.properties_width));
            self.session
                .set_layout(self.browser_width, self.properties_width);
            cx.notify();
        }
    }

    /// Take the dock widths from the document, when it has any and nothing is being
    /// dragged: opening or undoing a document restores the arrangement it was left in.
    fn apply_document_layout(&mut self) {
        if self.split.is_some() {
            return;
        }
        match self.session.layout() {
            Some((browser, properties)) if self.applied_layout != Some((browser, properties)) => {
                self.browser_width = browser;
                self.properties_width = properties;
                self.applied_layout = Some((browser, properties));
            }
            // A document with no arrangement starts from the default one, rather than
            // inheriting the window the previous document was left in.
            None if self.applied_layout.is_some() => {
                self.browser_width = BROWSER_WIDTH;
                self.properties_width = PROPERTIES_WIDTH;
                self.applied_layout = None;
            }
            _ => {}
        }
    }

    /// A row names a body, so hovering it preselects that body in the viewport.
    fn preselect_row(&mut self, id: &str, hovered: bool, cx: &mut Context<Self>) {
        let entity = hovered.then(|| json!(id));
        let _ = self.call("select.hover_entity", json!({ "entity": entity }), cx);
    }

    /// One window-level pointer move: whatever is being dragged gets it.
    fn pointer_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gizmo_drag.is_some() {
            self.drag_gizmo(event, cx);
            return;
        }
        if self.split.is_some() {
            self.drag_split(event, cx);
            return;
        }
        if self.section_drag.is_some() {
            self.drag_section(event, cx);
            return;
        }
        if self.explode_drag.is_some() {
            self.drag_explode(event, cx);
            return;
        }
        if self.locked_badge_drag.is_some() {
            if let Some(mut locked) = self.locked_badge_drag.clone()
                && !locked.moved
                && (f32::from(event.position.x) - locked.start_x).abs() >= 4.0
            {
                locked.moved = true;
                self.locked_badge_drag = Some(locked.clone());
                let err = CommandError::Refused(locked.message);
                self.record_refusal("ui.source_scrub", &json!({ "line": locked.line }), &err);
                cx.notify();
            }
            return;
        }
        if self.source_edit_dragging {
            if self.rust_scrub.is_some() {
                self.drag_rust_literal(event, cx);
            } else {
                self.drag_source_literal(event, cx);
            }
            return;
        }
        if self.literal_drag.is_some() {
            self.drag_literal(event, cx);
            return;
        }
        if self.doc_param_drag.is_some() {
            self.drag_doc_param(event, cx);
            return;
        }
        if self.mate_dof_drag.is_some() {
            self.drag_mate_dof(event, cx);
            return;
        }
        if self.drawing_view_open && self.drawing_view_state.drag_last.is_some() {
            self.pan_drawing_to(
                [f32::from(event.position.x), f32::from(event.position.y)],
                cx,
            );
            return;
        }
        self.drag_param(event, window, cx);
    }

    fn pointer_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.end_gizmo_drag(event.position, window, cx);
        self.end_split(cx);
        self.section_drag = None;
        self.explode_drag = None;
        self.drawing_view_state.drag_last = None;
        if let Some(locked) = self.locked_badge_drag.take() {
            if !locked.moved {
                let _ = self.call("ui.jump_source_line", json!({ "line": locked.line }), cx);
            }
            cx.notify();
        }
        self.end_source_literal_drag(cx);
        self.literal_drag = None;
        self.end_doc_param_drag(window, cx);
        self.end_mate_dof_drag(cx);
        self.end_param_drag(event, window, cx);
    }

    pub(super) fn detect_row_double_click(
        &mut self,
        feature_id: &str,
        event: &gpui_kit::ClickEvent,
    ) -> bool {
        self.take_double_click_rollback(feature_id, event).is_some()
    }

    pub(super) fn take_double_click_rollback(
        &mut self,
        feature_id: &str,
        event: &gpui_kit::ClickEvent,
    ) -> Option<usize> {
        let now = std::time::Instant::now();
        let count_hit = event.click_count() >= 2;
        let window_hit = self.last_row_click.as_ref().is_some_and(|(prev, at, _)| {
            prev == feature_id && now.duration_since(*at) <= std::time::Duration::from_millis(400)
        });
        if count_hit || window_hit {
            let prev_rb = self
                .last_row_click
                .take()
                .filter(|(prev, _, _)| prev == feature_id)
                .map_or_else(|| self.session.rollback(), |(_, _, rb)| rb);
            Some(prev_rb)
        } else {
            self.last_row_click = Some((feature_id.to_owned(), now, self.session.rollback()));
            None
        }
    }

    pub(super) fn activate_feature_edit(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_profile = self.session.features().iter().any(|feature| {
            feature.id == id
                && feature
                    .recipe
                    .as_ref()
                    .is_some_and(|r| r.command == cadio_model::commands::CREATE_PROFILE)
        });
        if is_profile {
            let _ = self.call("sketch.edit", json!({ "id": id }), cx);
            return;
        }
        let _ = self.call(
            "select.entity",
            json!({ "entity": id, "additive": false }),
            cx,
        );
        let first_editable = self.selected_feature().and_then(|feature| {
            let rows = params::feature_rows_selected(
                &self.registry,
                feature,
                self.session.selected_vertical_edges(&feature.id),
            );
            rows.iter()
                .find(|row| row.choices.is_none())
                .cloned()
                .or_else(|| rows.into_iter().next())
        });
        if let Some(row) = first_editable {
            self.focused_param = Some(row);
        }
        window.focus(&self.param_focus, cx);
    }

    /// Keyboard focus sits on the shell, not on a tile.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Keyboard focus handle for editable parameter rows in Properties.
    pub fn param_focus_handle(&self) -> FocusHandle {
        self.param_focus.clone()
    }

    /// The refusal the properties panel shows: the last one that happened, in whosever words it was
    /// written. The panel's header carries it, where it cannot move the rows a person drags.
    pub fn panel_refusal(&self) -> Option<&str> {
        match &self.last_outcome {
            Some(Outcome::Refused(why)) => Some(why),
            _ => None,
        }
    }

    /// What the status bar shows: the last command and anything it warned about.
    pub fn last_outcome(&self) -> Option<&str> {
        self.last_outcome.as_ref().map(Outcome::text)
    }

    /// The interface as a command sees it. Headless tests build one directly.
    pub fn ui_snapshot(&self, cx: &App) -> UiSnapshot {
        let handles = handles::snapshot(cx);
        let viewport = handles
            .iter()
            .find(|handle| handle.name == "viewport")
            .map(|handle| [handle.x, handle.y, handle.width, handle.height]);
        let camera = self.session.view().camera();
        UiSnapshot {
            agent: self.agent_state(),
            capture: Some(crate::gpu::capture),
            theme: theme::mode_label(self.dark),
            handles,
            viewport,
            camera: Some(CameraView {
                target: [camera.target().x, camera.target().y, camera.target().z],
                distance: camera.distance(),
                yaw: camera.yaw(),
                pitch: camera.pitch(),
            }),
            grid: self.session.view().grid(),
            display: self.session.view().display(),
            text_open: self.text_open,
            text_source: self.text_buffer.clone(),
            bom_open: self.bom_open,
            agent_open: self.agent_open,
            diff_open: self.diff_open,
            measure_open: self.measure_open,
            rebuild: self.rebuild_scheduler.progress().cloned(),
        }
    }

    /// The one dispatch path the shell uses. Tiles, keys and a caller all reach
    /// a command through this.
    pub fn call(
        &mut self,
        id: &str,
        params: Value,
        cx: &mut App,
    ) -> Result<CallOutcome, CommandError> {
        let outcome = self.call_inner(id, params, cx);
        self.sync_contextual_tab();
        outcome
    }

    fn call_inner(
        &mut self,
        id: &str,
        params: Value,
        cx: &mut App,
    ) -> Result<CallOutcome, CommandError> {
        let ui = self.ui_snapshot(cx);
        // A press is resolved here rather than in the registry, so that pressing a
        // control goes through the same bookkeeping as clicking it: a menu closes,
        // a picker closes, a question is asked. The registry keeps its own
        // `system.press` for headless callers.
        if id == "ui.palette_run" {
            let target = params
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let Some(cmd) = self.registry.get(&target) else {
                let error = CommandError::UnknownCommand(target);
                let reason = error.to_string();
                self.last_outcome = Some(Outcome::Refused(format!("ui.palette_run: {reason}")));
                self.last_refusal_targets.clear();
                if let Some(picker) = self.picker.as_mut() {
                    picker.refusal = Some(reason);
                }
                return Err(error);
            };
            if let Some(reason) = cmd.unavailable_reason(&self.session) {
                self.last_outcome = Some(Outcome::Refused(format!("{target}: {reason}")));
                self.last_refusal_targets.clear();
                if let Some(picker) = self.picker.as_mut() {
                    picker.refusal = Some(reason.to_owned());
                }
                return Err(CommandError::Refused(reason.to_owned()));
            }
            self.picker = None;
            return if command_runs_immediately(cmd) {
                self.call(&target, json!({}), cx)
            } else {
                self.call("ui.task", json!({ "command": target }), cx)
            };
        }
        if id == "ui.task" {
            let target = params
                .get("command")
                .and_then(Value::as_str)
                .ok_or_else(|| CommandError::InvalidParams("missing field `command`".to_owned()))?
                .to_owned();
            let prefill = match params.get("params") {
                None | Some(Value::Null) => None,
                Some(Value::Object(map)) => Some(map.clone()),
                Some(_) => {
                    let error =
                        CommandError::InvalidParams("`params` must be an object".to_owned());
                    self.last_outcome = Some(Outcome::Refused(format!("ui.task: {error}")));
                    self.last_refusal_targets.clear();
                    return Err(error);
                }
            };
            let Some(cmd) = self.registry.get(&target) else {
                let error = CommandError::UnknownCommand(target);
                self.last_outcome = Some(Outcome::Refused(format!("ui.task: {error}")));
                self.last_refusal_targets.clear();
                return Err(error);
            };
            if let Some(reason) = cmd.unavailable_reason(&self.session) {
                let selection_satisfied = cmd.selection_param.is_some_and(|sel_key| {
                    prefill
                        .as_ref()
                        .and_then(|map| map.get(sel_key))
                        .is_some_and(|val| !val.is_null())
                });
                let only_selection_missing = selection_satisfied
                    && matches!(
                        reason,
                        "select one body" | "select a single body" | "select at least one body"
                    );
                if !only_selection_missing {
                    self.last_outcome = Some(Outcome::Refused(format!("{target}: {reason}")));
                    self.last_refusal_targets.clear();
                    return Err(CommandError::Refused(reason.to_owned()));
                }
            }
            if self.session.pending().is_some() {
                self.session.cancel_pending();
            }
            let selected_ids = self.session.selected_feature_ids();
            let selected_edges = selected_ids.first().and_then(|first| {
                if target == cadio_model::commands::FILLET_VARIABLE {
                    let body_edges = self.session.selected_body_edges(first);
                    (!body_edges.is_empty()).then_some(body_edges)
                } else {
                    self.session.selected_vertical_edges(first)
                }
            });
            let mut seeded = params::seed_task_params(
                cmd,
                self.session.features(),
                &selected_ids,
                selected_edges.clone(),
            );
            if target == cadio_model::commands::PARTITION {
                if seeded
                    .get("bodies")
                    .and_then(Value::as_array)
                    .is_none_or(Vec::is_empty)
                    && !selected_ids.is_empty()
                {
                    seeded["bodies"] = json!(selected_ids);
                }
                if seeded.get("keep").is_none() {
                    seeded["keep"] = json!("all_volumes");
                }
                if seeded.get("split_cells").is_none() {
                    seeded["split_cells"] = json!(false);
                }
            } else if target == cadio_model::commands::FILLET_VARIABLE {
                if seeded.get("edges").is_none()
                    && seeded.get("edge").is_none()
                    && let Some(ref edges) = selected_edges
                {
                    seeded["edges"] = json!(edges);
                }
                if seeded.get("r0").and_then(Value::as_f64).unwrap_or(0.0) <= 0.0 {
                    seeded["r0"] = json!(1.0);
                }
                if seeded.get("r1").and_then(Value::as_f64).unwrap_or(0.0) <= 0.0 {
                    seeded["r1"] = json!(2.0);
                }
            }
            if let Some(overrides) = prefill {
                for (key, value) in overrides {
                    params::set_task_param(&self.registry, &target, &mut seeded, &key, value);
                }
            }
            let fields = params::task_fields(&self.registry, &target, &seeded);
            let active_slot = fields.iter().find_map(|field| match field.kind {
                params::TaskFieldKind::Entity { .. } => Some(field.key.clone()),
                _ => None,
            });
            let first_number = first_task_number_row(&fields);
            let focused_text = if first_number.is_none() {
                fields.iter().find_map(|field| match field.kind {
                    params::TaskFieldKind::Text { .. } => Some(field.key.clone()),
                    _ => None,
                })
            } else {
                None
            };
            let recommended_filter = task_recommended_filter(&target);
            let current_filter = self.session.view().selection().filter();
            let saved_selection = if let Some(rec) = recommended_filter
                && rec != current_filter
            {
                let saved_picks = self.session.view().selection().picks().to_vec();
                self.session.view_mut().selection_mut().set_filter(rec);
                Some((current_filter, saved_picks))
            } else {
                None
            };
            self.tree_menu = None;
            self.gizmo_inline = None;
            self.cancel_mate_wizard();
            self.mirror_task = None;
            self.pattern_task = None;
            self.chamfer_task = None;
            self.draft_task = None;
            self.loft_task = None;
            self.push_pull_task = None;
            self.focused_param = first_number;
            self.typed = None;
            self.last_outcome = None;
            self.last_refusal_targets.clear();
            self.refusal_card = None;
            self.task = Some(TaskState {
                command: target.clone(),
                params: seeded,
                active_slot,
                focused_text,
                saved_selection,
            });
            self.refresh_task_preview();
            return Ok(CallOutcome {
                result: json!({ "open": true, "command": target }),
                warnings: Vec::new(),
            });
        }
        if id == "observe.tabs" {
            let outcome =
                self.registry
                    .call("observe.tabs", params.clone(), &mut self.session, &ui)?;
            let info = self.tabs_info();
            self.last_outcome = Some(Outcome::Done("observe.tabs".to_owned()));
            return Ok(CallOutcome {
                result: json!(info),
                warnings: outcome.warnings,
            });
        }
        if id == "ui.new_tab" {
            let outcome =
                self.registry
                    .call("ui.new_tab", params.clone(), &mut self.session, &ui)?;
            self.new_document_tab();
            let info = self.tab_action_info(true, true, false);
            self.last_outcome = Some(Outcome::Done("ui.new_tab".to_owned()));
            return Ok(CallOutcome {
                result: json!(info),
                warnings: outcome.warnings,
            });
        }
        if id == "ui.switch_tab" {
            let parsed: crate::session::builtin::SwitchTabParams =
                serde_json::from_value(if params.is_null() {
                    json!({})
                } else {
                    params.clone()
                })
                .map_err(|error| CommandError::InvalidParams(error.to_string()))?;
            match self.switch_document_tab(parsed.index) {
                Ok(switched) => {
                    let info = self.tab_action_info(switched, false, false);
                    self.last_outcome = Some(Outcome::Done("ui.switch_tab".to_owned()));
                    return Ok(CallOutcome {
                        result: json!(info),
                        warnings: Vec::new(),
                    });
                }
                Err(error) => {
                    self.record_refusal(id, &params, &error);
                    return Err(error);
                }
            }
        }
        if id == "ui.close_tab" {
            let parsed: crate::session::builtin::CloseTabParams =
                serde_json::from_value(if params.is_null() {
                    json!({})
                } else {
                    params.clone()
                })
                .map_err(|error| CommandError::InvalidParams(error.to_string()))?;
            let target_idx = parsed.index.unwrap_or(self.active_doc_tab);
            match self.close_document_tab(target_idx, parsed.discard) {
                Ok((closed, switched)) => {
                    let info = self.tab_action_info(switched, false, closed);
                    self.last_outcome = Some(Outcome::Done("ui.close_tab".to_owned()));
                    return Ok(CallOutcome {
                        result: json!(info),
                        warnings: Vec::new(),
                    });
                }
                Err(error) => {
                    self.last_outcome = Some(Outcome::Refused(format!("{id}: {error}")));
                    return Err(error);
                }
            }
        }
        if id == "ui.open_tab" {
            let parsed: crate::session::builtin::OpenTabParams =
                serde_json::from_value(if params.is_null() {
                    json!({})
                } else {
                    params.clone()
                })
                .map_err(|error| CommandError::InvalidParams(error.to_string()))?;
            match self.open_document_in_tab(&parsed.path, cx) {
                Ok((created, switched)) => {
                    let info = self.tab_action_info(switched, created, false);
                    self.last_outcome = Some(Outcome::Done("ui.open_tab".to_owned()));
                    return Ok(CallOutcome {
                        result: json!(info),
                        warnings: Vec::new(),
                    });
                }
                Err(error) => {
                    self.record_refusal(id, &params, &error);
                    return Err(error);
                }
            }
        }
        if id == "ui.task_param" {
            let key = params
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| CommandError::InvalidParams("missing field `key`".to_owned()))?
                .to_owned();
            let value = params.get("value").cloned().unwrap_or(Value::Null);
            let fillet_target = {
                let Some(task) = self.task.as_mut() else {
                    let reason = "no task is open".to_owned();
                    self.last_outcome = Some(Outcome::Refused(format!("ui.task_param: {reason}")));
                    self.last_refusal_targets.clear();
                    return Err(CommandError::Refused(reason));
                };
                params::set_task_param(
                    &self.registry,
                    &task.command,
                    &mut task.params,
                    &key,
                    value,
                );
                let fields = params::task_fields(&self.registry, &task.command, &task.params);
                if fields.iter().any(|field| {
                    field.key == key && matches!(field.kind, params::TaskFieldKind::Entity { .. })
                }) {
                    task.active_slot = Some(key.clone());
                }
                if let Some(focused) = self.focused_param.as_ref()
                    && focused.key == key
                    && let Some(updated) = fields.iter().find_map(|field| match &field.kind {
                        params::TaskFieldKind::Number { row, .. } if row.key == key => {
                            Some(row.clone())
                        }
                        _ => None,
                    })
                {
                    self.focused_param = Some(updated);
                }
                if task.command == cadio_model::commands::FILLET_VARIABLE
                    && (key == "r0" || key == "r1")
                    && let Some(num) = task.params.get(&key).cloned()
                    && let Some(law) = task.params.get_mut("law").and_then(Value::as_object_mut)
                    && matches!(
                        law.get("kind").and_then(Value::as_str),
                        Some("linear" | "smooth")
                    )
                {
                    law.insert(key.clone(), num);
                }
                if (task.command == cadio_model::commands::FILLET
                    || task.command == cadio_model::commands::FILLET_VARIABLE)
                    && key == "id"
                {
                    task.params
                        .get("id")
                        .and_then(Value::as_str)
                        .map(|s| (task.command.clone(), task.params.clone(), s.to_owned()))
                } else {
                    None
                }
            };
            if let Some((cmd_name, cmd_params, new_id)) = fillet_target {
                let edges = self.selected_edges_for_task(&cmd_name, &cmd_params, &new_id);
                if let Some(task) = self.task.as_mut() {
                    if let Some(edges) = edges {
                        task.params["edges"] = json!(edges);
                    } else if let Some(map) = task.params.as_object_mut() {
                        map.remove("edges");
                    }
                }
            }
            self.typed = None;
            self.last_outcome = None;
            self.last_refusal_targets.clear();
            self.refusal_card = None;
            self.refresh_task_preview();
            return Ok(CallOutcome {
                result: json!({ "open": true }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.task_preview" {
            let outcome =
                self.registry
                    .call("ui.task_preview", params.clone(), &mut self.session, &ui)?;
            let next = self.handle_task_preview_command(&params);
            return Ok(CallOutcome {
                result: json!({ "open": next }),
                warnings: outcome.warnings,
            });
        }
        if id == "ui.task_slot" {
            let outcome =
                self.registry
                    .call("ui.task_slot", params.clone(), &mut self.session, &ui)?;
            let key = params
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let clear = params
                .get("clear")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let (open, cmd) = match self.handle_task_slot_command(key, clear) {
                Ok(v) => v,
                Err(reason) => {
                    self.last_outcome = Some(Outcome::Refused(format!("ui.task_slot: {reason}")));
                    return Err(CommandError::Refused(reason));
                }
            };
            return Ok(CallOutcome {
                result: json!({ "open": open, "command": cmd }),
                warnings: outcome.warnings,
            });
        }
        if id == "select.box_mode" {
            let outcome =
                self.registry
                    .call("select.box_mode", params.clone(), &mut self.session, &ui)?;
            let next = params
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(!self.box_select_mode);
            self.box_select_mode = next;
            return Ok(CallOutcome {
                result: json!({ "open": self.box_select_mode }),
                warnings: outcome.warnings,
            });
        }
        if id == "ui.gizmo_mode" {
            let outcome =
                self.registry
                    .call("ui.gizmo_mode", params.clone(), &mut self.session, &ui)?;
            let next = match params.get("mode").and_then(Value::as_str) {
                Some(word) => GizmoMode::parse(word).unwrap_or(GizmoMode::Dimension),
                None => match self.gizmo_mode {
                    GizmoMode::Dimension => GizmoMode::Move,
                    GizmoMode::Move => GizmoMode::Rotate,
                    GizmoMode::Rotate => GizmoMode::Off,
                    GizmoMode::Off => GizmoMode::Dimension,
                },
            };
            self.gizmo_mode = next;
            self.gizmo_drag = None;
            self.gizmo_hover = None;
            self.gizmo_badge_hover = None;
            self.gizmo_inline = None;
            return Ok(CallOutcome {
                result: json!({ "mode": self.gizmo_mode.as_str() }),
                warnings: outcome.warnings,
            });
        }
        if id == "ui.gizmo_drag" {
            let outcome =
                self.registry
                    .call("ui.gizmo_drag", params.clone(), &mut self.session, &ui)?;
            let result = match self.apply_gizmo_drag_command(&params, cx) {
                Ok(val) => val,
                Err(error) => {
                    self.last_outcome = Some(Outcome::Refused(format!("ui.gizmo_drag: {error}")));
                    return Err(error);
                }
            };
            return Ok(CallOutcome {
                result,
                warnings: outcome.warnings,
            });
        }
        if id == "ui.gizmo_set" {
            let outcome =
                self.registry
                    .call("ui.gizmo_set", params.clone(), &mut self.session, &ui)?;
            let result = match self.apply_gizmo_set_command(&params, cx) {
                Ok(val) => val,
                Err(error) => {
                    self.last_outcome = Some(Outcome::Refused(format!("ui.gizmo_set: {error}")));
                    return Err(error);
                }
            };
            return Ok(CallOutcome {
                result,
                warnings: outcome.warnings,
            });
        }
        if id == "ui.task_commit" {
            let Some((cmd_id, mut task_params)) = self
                .task
                .as_ref()
                .map(|task| (task.command.clone(), task.params.clone()))
            else {
                let reason = "no task is open".to_owned();
                self.last_outcome = Some(Outcome::Refused(format!("ui.task_commit: {reason}")));
                self.last_refusal_targets.clear();
                return Err(CommandError::Refused(reason));
            };
            if (cmd_id == cadio_model::commands::FILLET
                || cmd_id == cadio_model::commands::FILLET_VARIABLE)
                && task_params.get("edges").is_none()
                && task_params.get("edge").is_none()
                && task_params.get("edge_id").is_none()
                && task_params.get("edge_ids").is_none()
                && let Some(target_id) = task_params.get("id").and_then(Value::as_str)
                && let Some(edges) = self.selected_edges_for_task(&cmd_id, &task_params, target_id)
            {
                task_params["edges"] = json!(edges);
            }
            let res = self.call(&cmd_id, task_params, cx);
            if res.is_ok() {
                self.cancel_task();
                if self.session.pending().is_none() {
                    self.focused_param = self.selected_feature().and_then(|feature| {
                        params::feature_rows(&self.registry, feature)
                            .into_iter()
                            .next()
                    });
                }
            } else if let Err(ref error) = res
                && !matches!(self.last_outcome, Some(Outcome::Refused(_)))
            {
                self.last_outcome = Some(Outcome::Refused(format!("{cmd_id}: {error}")));
            }
            return res;
        }
        if id == "ui.task_cancel" {
            self.cancel_task();
            if matches!(self.last_outcome, Some(Outcome::Refused(_))) {
                self.last_outcome = None;
            }
            self.last_refusal_targets.clear();
            self.refusal_card = None;
            self.diagnostic_focus.clear();
            return Ok(CallOutcome {
                result: json!({ "open": false }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape" {
            self.marquee = None;
            if self.drag.is_some_and(|d| d.mode == DragMode::Marquee) {
                self.drag = None;
            }
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_some()
        {
            self.tree_menu = None;
            return Ok(CallOutcome {
                result: json!({ "escaped": "tree_menu" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_some()
        {
            self.viewport_menu = None;
            return Ok(CallOutcome {
                result: json!({ "escaped": "viewport_menu" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.ribbon_menu.take().is_some()
        {
            return Ok(CallOutcome {
                result: json!({ "escaped": "ribbon_menu" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.gizmo_inline.take().is_some()
        {
            return Ok(CallOutcome {
                result: json!({ "escaped": "gizmo_inline" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.editing_doc_param.take().is_some()
        {
            return Ok(CallOutcome {
                result: json!({ "escaped": "doc_param" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.config_draft.take().is_some()
        {
            return Ok(CallOutcome {
                result: json!({ "escaped": "config_draft" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.mirror_task.take().is_some()
        {
            return Ok(CallOutcome {
                result: json!({ "escaped": "mirror_task" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.pattern_task.take().is_some()
        {
            return Ok(CallOutcome {
                result: json!({ "escaped": "pattern_task" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.chamfer_task.take().is_some()
        {
            return Ok(CallOutcome {
                result: json!({ "escaped": "chamfer_task" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.draft_task.take().is_some()
        {
            return Ok(CallOutcome {
                result: json!({ "escaped": "draft_task" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.loft_task.take().is_some()
        {
            return Ok(CallOutcome {
                result: json!({ "escaped": "loft_task" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.push_pull_task.take().is_some()
        {
            self.clear_task_preview_cache();
            return Ok(CallOutcome {
                result: json!({ "escaped": "push_pull_task" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.kinematic_sweep.is_some()
        {
            self.clear_kinematic_sweep();
            return Ok(CallOutcome {
                result: json!({ "escaped": "kinematic_sweep" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.mate_wizard.is_some()
        {
            self.cancel_mate_wizard();
            return Ok(CallOutcome {
                result: json!({ "escaped": "mate_wizard" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && (self.mate_dof_drag.is_some() || self.mate_preview.is_some())
        {
            self.clear_mate_preview();
            return Ok(CallOutcome {
                result: json!({ "escaped": "mate_preview" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && (self.source_edit.is_some() || self.rust_scrub.is_some())
        {
            self.cancel_source_edit();
            return Ok(CallOutcome {
                result: json!({ "escaped": "source_edit" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.text_open
            && self.source_mode == crate::session::builtin::SourceMode::Rust
            && self.rust_editing
        {
            self.rust_editing = false;
            self.rust_edit_error = None;
            self.rust_anchor = None;
            self.rust_desired_col = None;
            return Ok(CallOutcome {
                result: json!({ "escaped": "rust_edit" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.session.pending().is_none()
            && self.task.is_some()
        {
            self.cancel_task();
            if matches!(self.last_outcome, Some(Outcome::Refused(_))) {
                self.last_outcome = None;
            }
            self.last_refusal_targets.clear();
            self.refusal_card = None;
            self.diagnostic_focus.clear();
            self.diagnostic_hover.clear();
            return Ok(CallOutcome {
                result: json!({ "escaped": "task" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.session.pending().is_none()
            && self.task.is_none()
            && self.pending_patch.is_some()
        {
            self.clear_pending_patch();
            return Ok(CallOutcome {
                result: json!({ "escaped": "patch" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.session.pending().is_none()
            && self.task.is_none()
            && self.box_select_mode
        {
            self.box_select_mode = false;
            return Ok(CallOutcome {
                result: json!({ "escaped": "box_select" }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.escape"
            && self.confirm.is_none()
            && !self.switcher
            && self.picker.is_none()
            && self.tree_menu.is_none()
            && self.viewport_menu.is_none()
            && self.gizmo_inline.is_none()
            && self.source_edit.is_none()
            && self.typed.is_none()
            && self.session.pending().is_none()
            && self.task.is_none()
            && self.pending_patch.is_none()
            && !self.box_select_mode
            && self.sketch.is_none()
            && let Some(generation) = self.rebuild_scheduler.cancel()
        {
            self.last_outcome = Some(Outcome::Done("rebuild cancelled".to_owned()));
            return Ok(CallOutcome {
                result: json!({
                    "escaped": "rebuild",
                    "cancelled": true,
                    "generation": generation,
                }),
                warnings: Vec::new(),
            });
        }
        if id == "system.press" {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let handle = ui
                .handles
                .iter()
                .find(|handle| handle.name == name)
                .ok_or_else(|| CommandError::Refused(format!("no control is named `{name}`")))?;
            if name == "appbar:export" || name == "toolbar:dropdown:boolean" {
                let menu = if name == "appbar:export" {
                    ribbon::RibbonMenu::Export
                } else {
                    ribbon::RibbonMenu::Boolean
                };
                self.toggle_ribbon_menu(menu);
                return Ok(CallOutcome {
                    result: json!({
                        "name": name,
                        "menu": menu.as_str(),
                        "open": self.ribbon_menu == Some(menu),
                    }),
                    warnings: Vec::new(),
                });
            }
            // A control that cannot run is refused by the registry's own words,
            // so a press says the same thing whichever path it took.
            if handle.command.is_none() || !handle.enabled {
                return self
                    .registry
                    .call("system.press", params.clone(), &mut self.session, &ui);
            }
            if self
                .ribbon_menu
                .is_some_and(|menu| ribbon::menu_contains_handle(menu, &name))
            {
                self.ribbon_menu = None;
            }
            let target = handle.command.clone().unwrap_or_default();
            let sent = match &handle.params {
                Some(params) if !params.is_null() => params.clone(),
                _ => json!({}),
            };
            let pressed = self.call(&target, sent, cx)?;
            if name.starts_with("tree:menu:") {
                self.tree_menu = None;
            }
            if name.starts_with("viewport:menu:") {
                self.viewport_menu = None;
            }
            return Ok(CallOutcome {
                result: json!({
                    "name": name,
                    "command": target,
                    "result": pressed.result,
                }),
                warnings: pressed.warnings,
            });
        }
        if id == "ui.tab"
            && let Some(obj) = params.as_object()
            && obj.len() == 1
            && let Some(raw_tab) = obj.get("tab").and_then(Value::as_str)
        {
            match raw_tab.trim().to_ascii_lowercase().as_str() {
                "sketch" if self.sketch.is_some() => {
                    self.active_tab = ribbon::RibbonTab::Sketch;
                    self.ribbon_menu = None;
                    return Ok(CallOutcome {
                        result: json!({ "tab": "Sketch" }),
                        warnings: Vec::new(),
                    });
                }
                "drawing" if self.drawing_view_open => {
                    self.active_tab = ribbon::RibbonTab::Drawing;
                    self.ribbon_menu = None;
                    return Ok(CallOutcome {
                        result: json!({ "tab": "Drawing" }),
                        warnings: Vec::new(),
                    });
                }
                _ => {}
            }
        }
        // A keypress and a tile mean the same thing: act on what is selected. The
        // keymap sends no parameters, so the selection is filled in here rather
        // than in each binding.
        let mut params = params;
        let incoming_text = if id == "ui.set_text" {
            params
                .get("text")
                .and_then(Value::as_str)
                .map(str::to_owned)
        } else {
            None
        };
        // Combining two bodies is the one command whose two subjects are the selection:
        // a person selects two and presses Combine, and a caller can still name them.
        if id == "doc.boolean" && params.get("a").and_then(Value::as_str).is_none() {
            let selected = self.session.selected_feature_ids();
            if selected.len() < 2 {
                return Err(CommandError::Refused(
                    "select two bodies to combine, or name them with a: and b:".to_owned(),
                ));
            }
            let mut filled = params.clone();
            filled["a"] = Value::from(selected[0].clone());
            filled["b"] = Value::from(selected[1].clone());
            return self.call(id, filled, cx);
        }
        if params.as_object().is_some_and(|object| object.is_empty())
            && let Some(command) = self.registry.get(id)
            && let Some(key) = command.selection_param
        {
            if command.selection_is_array() {
                let selected = self.session.selected_feature_ids();
                if !selected.is_empty() {
                    params = json!({ key: selected });
                }
            } else if let Some(selected) = self.session.selected_feature_id() {
                params = json!({ key: selected });
            }
        }
        if id == "view.zoom_feature" {
            let (w, h) = self.painted.get();
            if w >= 8.0 && h >= 8.0 {
                self.session.view_mut().set_viewport(w, h);
            }
        }
        let modal_was_open = self.confirm.is_some() || self.switcher || self.picker.is_some();
        let mut outcome = self
            .registry
            .call(id, params.clone(), &mut self.session, &ui);
        if id == "ui.rebuild_async"
            && let Ok(ok_outcome) = &mut outcome
        {
            let text = params.get("text").and_then(Value::as_str);
            let document = crate::session::builtin::prepare_rebuild_document(
                &self.registry,
                &self.session,
                text,
            )?;
            let delay_ms = ok_outcome
                .result
                .get("delay_ms")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let generation = self.rebuild_scheduler.submit(document, delay_ms);
            ok_outcome.result["generation"] = json!(generation);
            self.refusal_card = None;
            self.last_refusal_targets.clear();
            self.last_outcome = Some(Outcome::Done(format!("rebuild queued (gen {generation})")));
            return outcome;
        }
        if id == "ui.rebuild_cancel"
            && let Ok(ok_outcome) = &mut outcome
        {
            if let Some(generation) = self.rebuild_scheduler.cancel() {
                ok_outcome.result = json!({
                    "cancelled": true,
                    "generation": generation,
                });
                self.last_outcome = Some(Outcome::Done("rebuild cancelled".to_owned()));
            }
            return outcome;
        }
        // The panes are the shell's own state, so the shell applies the answer.
        if let Ok(outcome) = &outcome
            && matches!(
                id,
                "ui.toggle_text"
                    | "ui.toggle_bom"
                    | "ui.toggle_diff"
                    | "ui.toggle_agent"
                    | "ui.toggle_measure"
            )
            && let Some(open) = outcome.result.get("open").and_then(Value::as_bool)
        {
            match id {
                "ui.toggle_text" => {
                    self.text_open = open;
                    if open {
                        self.sync_text_buffer_if_clean();
                        self.sync_source_scroll_to_selection();
                    }
                }
                "ui.toggle_diff" => self.diff_open = open,
                "ui.toggle_agent" => self.agent_open = open,
                "ui.toggle_measure" => self.measure_open = open,
                _ => self.bom_open = open,
            }
        }
        if let Ok(outcome) = &outcome
            && id == "ui.source_mode"
            && let Some(mode_val) = outcome.result.get("mode")
            && let Ok(mode) =
                serde_json::from_value::<crate::session::builtin::SourceMode>(mode_val.clone())
        {
            self.cancel_source_edit();
            self.source_hover_line = None;
            self.source_hover_entities.clear();
            self.source_rust_copied = false;
            self.rust_editing = false;
            self.rust_edit_error = None;
            self.rust_anchor = None;
            self.rust_desired_col = None;
            self.rust_jump_line = None;
            match mode {
                crate::session::builtin::SourceMode::Inspector => {
                    self.text_open = false;
                }
                crate::session::builtin::SourceMode::Program
                | crate::session::builtin::SourceMode::Rust => {
                    self.source_mode = mode;
                    self.text_open = true;
                    self.sync_text_buffer_if_clean();
                    self.sync_source_scroll_to_selection();
                }
            }
        }
        if let Ok(outcome) = &outcome
            && id == "ui.mate_preview"
        {
            let cancel = params
                .get("cancel")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let commit = params
                .get("commit")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mate_id = params
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if commit {
                self.clear_mate_preview();
                self.sync_text_buffer_if_clean();
                if self.session.is_dirty() {
                    let _ = crate::session::program::autosave(&self.session);
                }
            } else if cancel {
                self.clear_mate_preview();
            } else if let Some(value) = params.get("value").and_then(Value::as_f64) {
                let _ = self.apply_mate_preview(&mate_id, value);
            }
            return Ok(outcome.clone());
        }
        if outcome.is_ok() && id == "ui.mate_wizard" {
            return self.apply_mate_wizard(&params, cx);
        }
        if outcome.is_ok() && id == "ui.begin_mirror" {
            return self.apply_begin_mirror(&params, cx);
        }
        if outcome.is_ok() && id == "ui.begin_pattern" {
            return self.apply_begin_pattern(&params, cx);
        }
        if outcome.is_ok() && id == "ui.begin_chamfer" {
            return self.apply_begin_chamfer(&params, cx);
        }
        if outcome.is_ok() && id == "ui.begin_draft" {
            return self.apply_begin_draft(&params, cx);
        }
        if outcome.is_ok() && id == "ui.begin_loft" {
            return self.apply_begin_loft(&params, cx);
        }
        if outcome.is_ok() && id == "ui.begin_push_pull" {
            return self.apply_begin_push_pull(&params, cx);
        }
        if outcome.is_ok() && id == "ui.config_draft" {
            return self.apply_config_draft(&params, cx);
        }
        if let Ok(outcome) = &outcome
            && id == "ui.rust_edit"
        {
            let trim_trailing_newline = |text: &str| -> String {
                text.strip_suffix("\r\n")
                    .or_else(|| text.strip_suffix('\n'))
                    .unwrap_or(text)
                    .to_owned()
            };
            let editing = outcome
                .result
                .get("editing")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let explicit_text = params.get("text").and_then(Value::as_str);
            if editing {
                let was_editing = self.rust_editing;
                self.cancel_source_edit();
                self.source_mode = crate::session::builtin::SourceMode::Rust;
                self.text_open = true;
                self.rust_editing = true;
                self.rust_edit_error = None;
                let replaced_buffer = match explicit_text {
                    Some(text) => {
                        self.rust_edit_buffer = trim_trailing_newline(text);
                        true
                    }
                    None if self.rust_edit_buffer.is_empty()
                        || self.session.authored_rust_source().is_some() =>
                    {
                        let snapshot = self.rust_source_snapshot(&self.text_buffer).0;
                        self.rust_edit_buffer = trim_trailing_newline(&snapshot);
                        true
                    }
                    None => false,
                };
                if replaced_buffer || !was_editing {
                    self.rust_cursor = self.rust_edit_buffer.len();
                    self.rust_anchor = None;
                    self.rust_desired_col = None;
                } else {
                    self.clamp_rust_cursor();
                }
            } else {
                self.rust_editing = false;
                self.rust_edit_error = None;
                self.rust_anchor = None;
                self.rust_desired_col = None;
                if let Some(text) = explicit_text {
                    self.rust_edit_buffer = trim_trailing_newline(text);
                }
                self.clamp_rust_cursor();
            }
        }
        if let Ok(outcome) = &outcome
            && id == "ui.jump_source_line"
            && let Some(line) = outcome.result.get("line").and_then(Value::as_u64)
        {
            let line = line as usize;
            self.cancel_source_edit();
            self.rust_editing = false;
            self.source_mode = crate::session::builtin::SourceMode::Rust;
            self.text_open = true;
            self.rust_jump_line = Some(line);
            self.sync_text_buffer_if_clean();
            self.pending_text_scroll.set(Some(line.saturating_sub(1)));
        }
        if id == "ui.right_dock_split"
            && let Ok(outcome) = &outcome
        {
            let next = params
                .get("split")
                .and_then(Value::as_bool)
                .unwrap_or(!self.right_dock_split);
            self.right_dock_split = next;
            return Ok(CallOutcome {
                result: json!({ "split": next }),
                warnings: outcome.warnings.clone(),
            });
        }
        if id == "ui.metrics_toggle"
            && let Ok(outcome) = &outcome
        {
            let next = params
                .get("collapsed")
                .and_then(Value::as_bool)
                .unwrap_or(!self.metrics_collapsed);
            self.metrics_collapsed = next;
            return Ok(CallOutcome {
                result: json!({ "collapsed": next }),
                warnings: outcome.warnings.clone(),
            });
        }
        if id == "ui.provenance_toggle"
            && let Ok(outcome) = &outcome
        {
            let next = params
                .get("collapsed")
                .and_then(Value::as_bool)
                .unwrap_or(!self.provenance_collapsed);
            self.provenance_collapsed = next;
            return Ok(CallOutcome {
                result: json!({ "collapsed": next }),
                warnings: outcome.warnings.clone(),
            });
        }
        // The theme, from the same path: the command states the mode, the shell applies it.
        if let Ok(outcome) = &outcome
            && id == "ui.toggle_theme"
            && let Some(theme) = outcome.result.get("theme").and_then(Value::as_str)
        {
            let dark = theme == "dark";
            if self.dark != dark {
                self.dark = dark;
                Theme::change(
                    if dark {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    },
                    None,
                    cx,
                );
            }
        }
        if let Ok(outcome) = &outcome
            && id == "ui.tab"
            && let Some(tab) = outcome.result.get("tab").and_then(Value::as_str)
            && let Some(index) = ribbon::TABS.iter().position(|label| *label == tab)
        {
            self.tab = index;
            self.saved_tab = index;
            self.active_tab = ribbon::RibbonTab::from_base_index(index);
            self.ribbon_menu = None;
        }
        // The comparison pane shows what the last comparison found, so the command's own
        // result is what the pane draws: the pane and the command cannot disagree.
        if outcome.is_ok()
            && id == "doc.compare"
            && let Ok(outcome) = &outcome
        {
            self.diff = Some(outcome.result.clone());
        }
        if outcome.is_ok()
            && id == "doc.patch"
            && let Ok(ok_outcome) = &outcome
            && let Ok(review) = serde_json::from_value::<crate::session::builtin::PatchReview>(
                ok_outcome.result.clone(),
            )
        {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            self.pending_patch = Some(self.build_pending_patch_review(path, review));
            self.patch_generation = self.patch_generation.wrapping_add(1);
            self.diff_open = true;
            let (width, height) = self.painted.get();
            if width >= 8.0 && height >= 8.0 {
                let preview_scene = self.scene();
                let mut bounds: Option<cadio_viewer::Bounds> = None;
                for entity in preview_scene.iter().filter(|e| crate::gpu::drawn(e)) {
                    if let Some(eb) = entity.bounds() {
                        bounds = Some(match bounds {
                            Some(acc) => cadio_viewer::Bounds::new(
                                cadio_viewer::Vec3::new(
                                    acc.min.x.min(eb.min.x),
                                    acc.min.y.min(eb.min.y),
                                    acc.min.z.min(eb.min.z),
                                ),
                                cadio_viewer::Vec3::new(
                                    acc.max.x.max(eb.max.x),
                                    acc.max.y.max(eb.max.y),
                                    acc.max.z.max(eb.max.z),
                                ),
                            ),
                            None => eb,
                        });
                    }
                }
                if let Some(bounds) = bounds {
                    self.session
                        .view_mut()
                        .camera_mut()
                        .fit(bounds, cadio_viewer::Viewport::new(width, height));
                    self.needs_fit = false;
                    self.fitted = Some((width, height));
                }
            }
        }
        if id == "ui.source_hover"
            && let Ok(ok_outcome) = &mut outcome
        {
            let line = params
                .get("line")
                .and_then(Value::as_u64)
                .map(|value| value as usize);
            let entities = self.apply_source_hover_line(line);
            ok_outcome.result = json!({
                "line": line,
                "entities": entities,
            });
            return outcome;
        }
        if id == "ui.source_scrub" && outcome.is_ok() {
            outcome = self.handle_source_scrub(&params, cx);
            match &outcome {
                Ok(ok) => {
                    self.last_refusal_targets.clear();
                    if ok.result.get("committed").and_then(Value::as_bool) == Some(true) {
                        self.refusal_card = None;
                        self.last_outcome = Some(Outcome::Done(id.to_string()));
                    }
                    return outcome;
                }
                Err(error) => {
                    self.record_refusal(id, &params, error);
                    return outcome;
                }
            }
        }
        if id == "ui.source_scrub_cancel" && outcome.is_ok() {
            let cancelled = self.cancel_source_edit();
            return Ok(CallOutcome {
                result: json!({ "cancelled": cancelled }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.patch_accept" && outcome.is_ok() {
            let Some(pending) = self.pending_patch.as_ref() else {
                let err = CommandError::Refused("no pending patch review".to_owned());
                self.record_refusal(id, &params, &err);
                return Err(err);
            };
            if pending.has_drift(&self.session) {
                let reasons = pending.drift_reasons(&self.session);
                let err = CommandError::Refused(format!(
                    "the patch was written against a document that has moved on, so nothing was applied: {}",
                    reasons.join("; ")
                ));
                self.record_refusal(id, &params, &err);
                return Err(err);
            }
            let path = pending.path.clone();
            let applied = self.call(
                "doc.apply_patch",
                json!({ "path": path, "discard": true }),
                cx,
            )?;
            self.refusal_card = None;
            self.last_refusal_targets.clear();
            return Ok(CallOutcome {
                result: json!({
                    "applied": true,
                    "path": path,
                    "revision": self.session.revision(),
                }),
                warnings: applied.warnings,
            });
        }
        if id == "ui.patch_reject" && outcome.is_ok() {
            let rejected = self.pending_patch.is_some();
            self.clear_pending_patch();
            return Ok(CallOutcome {
                result: json!({ "rejected": rejected }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.agent_filter"
            && let Ok(ok_outcome) = &outcome
            && let Some(filter_val) = ok_outcome.result.get("filter")
            && let Ok(parsed) = serde_json::from_value::<crate::session::builtin::AgentFilterName>(
                filter_val.clone(),
            )
        {
            self.agent_filter = parsed;
            return outcome;
        }
        if id == "ui.agent_locate" && outcome.is_ok() {
            self.fitted = None;
            self.sync_source_scroll_to_selection();
            self.refusal_card = None;
            self.last_refusal_targets.clear();
        }
        if id == "ui.agent_undo" && outcome.is_ok() {
            self.source_edit = None;
            self.source_edit_dragging = false;
            self.clear_task_preview_cache();
            self.sync_text_buffer_if_clean();
            self.sync_source_scroll_to_selection();
            self.refusal_card = None;
            self.last_refusal_targets.clear();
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
            if self.session.is_dirty() {
                let _ = crate::session::program::autosave(&self.session);
            }
        }
        if id == "ui.dismiss_refusal" && outcome.is_ok() {
            let had_card = self.refusal_card.take().is_some();
            let had_outcome = if matches!(self.last_outcome, Some(Outcome::Refused(_))) {
                self.last_outcome = None;
                true
            } else {
                false
            };
            self.last_refusal_targets.clear();
            self.diagnostic_focus.clear();
            return Ok(CallOutcome {
                result: json!({ "dismissed": had_card || had_outcome }),
                warnings: Vec::new(),
            });
        }
        if id == "ui.refusal_recover" && outcome.is_ok() {
            return self.handle_refusal_recover(&params, cx);
        }
        if let Ok(ok_outcome) = &mut outcome
            && id == "observe.sketch"
            && let Some(sketch) = self.sketch.as_ref()
        {
            let telemetry: Vec<Value> = sketch
                .constraints
                .iter()
                .map(|c| {
                    json!({
                        "kind": constraint_kind_name(c.kind),
                        "label": c.glyph_label(),
                    })
                })
                .collect();
            ok_outcome.result["constraints"] = Value::Array(telemetry);
            ok_outcome.result["construction"] = json!(sketch.construction_lines.len());
            ok_outcome.result["projected"] = json!(sketch.projected_edges.len());
            ok_outcome.result["edit_target"] =
                json!(sketch.edit_target.as_ref().map(|t| t.id.as_str()));
            ok_outcome.result["constraint_status"] = json!(sketch.constraint_status_text());
            ok_outcome.result["dof"] = json!(sketch.solve_report.dof);
            ok_outcome.result["rank"] = json!(sketch.solve_report.rank);
            ok_outcome.result["iterations"] = json!(sketch.solve_report.iterations);
            ok_outcome.result["conflicting_constraints"] =
                json!(sketch.solve_report.conflicting_constraints);
            ok_outcome.result["splines"] = json!(sketch.splines.len());
            ok_outcome.result["extra_contours"] = json!(sketch.extra_contours.len());
            ok_outcome.result["projected_links"] = json!(sketch.projected_edge_links.len());
            ok_outcome.result["auto_constrain"] = json!(sketch.auto_constrain);
        }
        if let Ok(ok_outcome) = &mut outcome
            && id == "view.explode"
        {
            let next_open = if let Some(explicit_open) = params.get("open").and_then(Value::as_bool)
            {
                explicit_open
            } else if params.get("factor").is_some_and(|v| !v.is_null()) {
                true
            } else {
                !self.explode_open
            };
            self.explode_open = next_open;
            ok_outcome.result["open"] = json!(self.explode_open);
        }
        if let Ok(ok_outcome) = &mut outcome
            && id == "ui.drawing_view"
        {
            if params.get("reset").and_then(Value::as_bool) == Some(true) {
                self.drawing_view_state.reset_view();
            }
            if let Some(zoom) = params.get("zoom").and_then(Value::as_f64) {
                self.drawing_view_state.zoom = (zoom as f32).clamp(0.25, 8.0);
            }
            if let Some(pan) = params.get("pan").and_then(Value::as_array)
                && let (Some(x), Some(y)) = (
                    pan.first().and_then(Value::as_f64),
                    pan.get(1).and_then(Value::as_f64),
                )
            {
                self.drawing_view_state.pan = [x as f32, y as f32];
            }
            if let Some(inc) = params.get("include_section").and_then(Value::as_bool)
                && inc != self.drawing_view_state.include_section
            {
                self.drawing_view_state.toggle_section();
            }
            if let Some(axis_val) = params.get("section_axis")
                && let Ok(axis) =
                    serde_json::from_value::<crate::session::SectionAxis>(axis_val.clone())
            {
                self.drawing_view_state.set_section_axis(axis);
            }
            if let Some(offset) = params.get("section_offset").and_then(Value::as_f64) {
                self.drawing_view_state.set_section_offset(Some(offset));
            }
            if let Some(sheet) = params.get("sheet").and_then(Value::as_str) {
                self.drawing_view_state
                    .set_sheet(Some(sheet.trim().to_owned()));
            }
            let explicit_open = params.get("open").and_then(Value::as_bool);
            let has_config = params.get("zoom").is_some_and(|v| !v.is_null())
                || params.get("pan").is_some_and(|v| !v.is_null())
                || params.get("reset").is_some_and(|v| !v.is_null())
                || params.get("include_section").is_some_and(|v| !v.is_null())
                || params.get("section_axis").is_some_and(|v| !v.is_null())
                || params.get("section_offset").is_some_and(|v| !v.is_null());
            self.drawing_view_open = match explicit_open {
                Some(open) => open,
                None if has_config => true,
                None => !self.drawing_view_open,
            };
            let (view_count, linear_annotations, diameter_annotations) = if self.drawing_view_open {
                let drawing = self
                    .drawing_view_state
                    .drawing_for_session(&self.session)
                    .clone();
                let mut linear = 0usize;
                let mut diameter = 0usize;
                for ann in [
                    Some(&drawing.top_annotations),
                    Some(&drawing.front_annotations),
                    Some(&drawing.right_annotations),
                    drawing.section_annotations.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    for dim in &ann.dimensions {
                        match dim {
                            cadio_kernel::hlr::DrawingDimension::Linear { .. } => linear += 1,
                            cadio_kernel::hlr::DrawingDimension::Diameter { .. } => diameter += 1,
                            cadio_kernel::hlr::DrawingDimension::Centerline { .. } => {}
                        }
                    }
                }
                let views = 4 + usize::from(drawing.section.is_some());
                (views, linear, diameter)
            } else {
                (
                    if self.drawing_view_state.include_section {
                        5
                    } else {
                        4
                    },
                    0,
                    0,
                )
            };
            ok_outcome.result["open"] = json!(self.drawing_view_open);
            ok_outcome.result["zoom"] = json!(self.drawing_view_state.zoom);
            ok_outcome.result["pan"] = json!(self.drawing_view_state.pan);
            ok_outcome.result["include_section"] = json!(self.drawing_view_state.include_section);
            ok_outcome.result["section_axis"] = json!(self.drawing_view_state.section_axis);
            ok_outcome.result["section_offset"] = json!(self.drawing_view_state.section_offset);
            ok_outcome.result["view_count"] = json!(view_count);
            ok_outcome.result["linear_annotations"] = json!(linear_annotations);
            ok_outcome.result["diameter_annotations"] = json!(diameter_annotations);
            let resolved = if self.drawing_view_open {
                self.drawing_view_state
                    .resolved_sheet(&self.session)
                    .cloned()
                    .map(Box::new)
            } else {
                None
            };
            if let Some(refusal) = self.drawing_view_state.refusal() {
                ok_outcome.result["stale"] = json!(refusal);
            }
            if let Some(sheet) = resolved {
                ok_outcome.result["sheet"] = json!(self.drawing_view_state.sheet());
                ok_outcome.result["views"] = json!(
                    sheet
                        .views
                        .iter()
                        .map(|view| view.name.clone())
                        .collect::<Vec<_>>()
                );
                ok_outcome.result["curves"] = json!(
                    sheet
                        .views
                        .iter()
                        .map(|view| view.curves.len())
                        .sum::<usize>()
                );
                ok_outcome.result["annotations"] = json!(
                    sheet
                        .views
                        .iter()
                        .map(|view| view.annotations.len())
                        .sum::<usize>()
                );
                ok_outcome.result["callouts"] = json!(
                    sheet
                        .views
                        .iter()
                        .map(|view| view.callouts.len())
                        .sum::<usize>()
                );
            }
        }
        // A sketch is interface state too: the commands say what a sketch would be, and
        // the shell owns the points and the plane being drawn on.
        if let Ok(ok_outcome) = &outcome {
            match id {
                "sketch.begin" | "sketch.rounded" => {
                    self.drawing_view_open = false;
                    self.gizmo_inline = None;
                    self.enter_sketch_from_command(&ok_outcome.result, id == "sketch.rounded");
                }
                "sketch.edit" => {
                    self.drawing_view_open = false;
                    self.gizmo_inline = None;
                    let target_id = ok_outcome
                        .result
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let snapshot = ok_outcome.result.clone();
                    if let Err(why) = self.enter_sketch_edit(&target_id, &snapshot) {
                        self.last_outcome = Some(Outcome::Refused(format!("sketch.edit: {why}")));
                        return Err(CommandError::Refused(why));
                    }
                }
                "sketch.move_vertex" => {
                    let index = ok_outcome
                        .result
                        .get("index")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize;
                    let x = ok_outcome
                        .result
                        .get("x")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    let y = ok_outcome
                        .result
                        .get("y")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    let warnings = ok_outcome.warnings.clone();
                    match self.move_sketch_vertex(index, x, y) {
                        Ok(pt) => {
                            return Ok(CallOutcome {
                                result: json!({ "index": index, "x": pt.x, "y": pt.y }),
                                warnings,
                            });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.move_vertex: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.construction" => {
                    let explicit = params.get("enabled").and_then(Value::as_bool);
                    let warnings = ok_outcome.warnings.clone();
                    match self.toggle_sketch_construction(explicit) {
                        Ok(enabled) => {
                            return Ok(CallOutcome {
                                result: json!({ "enabled": enabled }),
                                warnings,
                            });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.construction: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.offset" => {
                    let distance = ok_outcome
                        .result
                        .get("distance")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    let warnings = ok_outcome.warnings.clone();
                    match self.offset_sketch_loop(distance) {
                        Ok(()) => {
                            return Ok(CallOutcome {
                                result: json!({ "distance": distance, "applied": true }),
                                warnings,
                            });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.offset: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.project_edges" => {
                    let entity = ok_outcome
                        .result
                        .get("entity")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let warnings = ok_outcome.warnings.clone();
                    match self.project_scene_edges(entity.as_deref()) {
                        Ok(projected) => {
                            return Ok(CallOutcome {
                                result: json!({ "entity": entity, "projected": projected }),
                                warnings,
                            });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.project_edges: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.project_reference" => {
                    let entity = ok_outcome
                        .result
                        .get("entity")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let edge = ok_outcome
                        .result
                        .get("edge")
                        .and_then(Value::as_u64)
                        .map(|n| n as usize);
                    let warnings = ok_outcome.warnings.clone();
                    match self.project_reference_geometry(entity.as_deref(), edge) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.project_reference: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.trim" => {
                    let warnings = ok_outcome.warnings.clone();
                    match self.trim_sketch(&params) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.trim: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.extend" => {
                    let warnings = ok_outcome.warnings.clone();
                    match self.extend_sketch(&params) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.extend: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.fillet" => {
                    let warnings = ok_outcome.warnings.clone();
                    match self.fillet_sketch(&params) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.fillet: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.chamfer" => {
                    let warnings = ok_outcome.warnings.clone();
                    match self.chamfer_sketch(&params) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.chamfer: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.mirror" => {
                    let warnings = ok_outcome.warnings.clone();
                    match self.mirror_sketch(&params) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.mirror: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.project_picked" => {
                    let warnings = ok_outcome.warnings.clone();
                    match self.project_picked_geometry(&params) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.project_picked: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.select_segment" => {
                    let segment = ok_outcome
                        .result
                        .get("segment")
                        .and_then(Value::as_u64)
                        .map(|n| n as usize);
                    let clear = ok_outcome
                        .result
                        .get("clear")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if let Err(why) = self.select_sketch_segment(segment, clear) {
                        self.last_outcome =
                            Some(Outcome::Refused(format!("sketch.select_segment: {why}")));
                        return Err(CommandError::Refused(why));
                    }
                }
                "sketch.constrain" => {
                    let warnings = ok_outcome.warnings.clone();
                    match self.constrain_sketch(&params) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.constrain: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.solve" => {
                    let has_explicit = params.get("points").is_some_and(|v| !v.is_null())
                        || params.get("circles").is_some_and(|v| !v.is_null())
                        || params.get("lines").is_some_and(|v| !v.is_null());
                    if !has_explicit {
                        let warnings = ok_outcome.warnings.clone();
                        match self.solve_active_sketch(&params) {
                            Ok(result) => {
                                return Ok(CallOutcome { result, warnings });
                            }
                            Err(why) => {
                                self.last_outcome =
                                    Some(Outcome::Refused(format!("sketch.solve: {why}")));
                                return Err(CommandError::Refused(why));
                            }
                        }
                    }
                }
                "sketch.add_spline" => {
                    let warnings = ok_outcome.warnings.clone();
                    match self.add_sketch_spline(&params) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.add_spline: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.pattern_linear" => {
                    let warnings = ok_outcome.warnings.clone();
                    match self.pattern_sketch_linear(&params) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.pattern_linear: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.pattern_circular" => {
                    let warnings = ok_outcome.warnings.clone();
                    match self.pattern_sketch_circular(&params) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.pattern_circular: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.project_edge" => {
                    let warnings = ok_outcome.warnings.clone();
                    match self.project_sketch_edge(&params) {
                        Ok(result) => {
                            return Ok(CallOutcome { result, warnings });
                        }
                        Err(why) => {
                            self.last_outcome =
                                Some(Outcome::Refused(format!("sketch.project_edge: {why}")));
                            return Err(CommandError::Refused(why));
                        }
                    }
                }
                "sketch.cancel" => self.cancel_sketch(),
                "sketch.arc" => {
                    if let Some(sketch) = self.sketch.as_mut() {
                        sketch.tool = SketchTool::Line;
                        sketch.arc_armed = true;
                    }
                }
                "sketch.toggle_snap" => {
                    self.sketch_grid_snap = !self.sketch_grid_snap;
                    if let Some(sketch) = self.sketch.as_mut() {
                        sketch.grid_snap = self.sketch_grid_snap;
                    }
                }
                "sketch.tool" => {
                    if let Some(word) = ok_outcome.result.get("tool").and_then(Value::as_str)
                        && let Ok(tool) = SketchTool::parse(word)
                    {
                        self.set_sketch_tool(tool);
                    }
                }
                "sketch.plane" => {
                    let plane = ok_outcome
                        .result
                        .get("plane")
                        .and_then(Value::as_str)
                        .unwrap_or("xy")
                        .to_owned();
                    if let Err(why) = self.switch_sketch_plane(&plane) {
                        self.last_outcome = Some(Outcome::Refused(why.clone()));
                        return Err(CommandError::Refused(why));
                    }
                }
                "sketch.undo_point" => {
                    let undone = self.sketch_undo_point();
                    return Ok(CallOutcome {
                        result: json!({ "undone": undone }),
                        warnings: Vec::new(),
                    });
                }
                "sketch.input" => {
                    let val = ok_outcome
                        .result
                        .get("value")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let commit = ok_outcome
                        .result
                        .get("commit")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    if let Some(closed) = self.apply_sketch_input(&val, commit, cx)? {
                        return Ok(closed);
                    }
                }
                "sketch.add" => {
                    if let Some(pair) = ok_outcome.result.get("add").and_then(Value::as_array)
                        && let (Some(x), Some(y)) = (
                            pair.first().and_then(Value::as_f64),
                            pair.get(1).and_then(Value::as_f64),
                        )
                    {
                        self.sketch_add(x as f32, y as f32, false, cx);
                    }
                }
                "sketch.hover" => {
                    if let Some(pair) = ok_outcome.result.get("hover").and_then(Value::as_array)
                        && let (Some(x), Some(y)) = (
                            pair.first().and_then(Value::as_f64),
                            pair.get(1).and_then(Value::as_f64),
                        )
                    {
                        let _ = self.sketch_hover_at(x as f32, y as f32, false);
                    }
                }
                // The close turns into the profile's own call, so its outcome — a refusal,
                // in words — is the one the caller reads.
                "sketch.close" => return self.sketch_close(cx),
                "sketch.set_depth" => {
                    if let Some(depth) = ok_outcome.result.get("depth").and_then(Value::as_f64)
                        && let Some(sketch) = self.sketch.as_mut()
                    {
                        sketch.depth = depth as f32;
                    }
                }
                "observe.clash" => {
                    if params.get("highlight").and_then(Value::as_bool) != Some(false) {
                        self.findings_dismissed = false;
                    }
                }
                "ui.tree_menu" => {
                    if let Some(fid) = ok_outcome.result.get("id").and_then(Value::as_str) {
                        let anchor_y = ui
                            .handles
                            .iter()
                            .find(|h| h.name == format!("tree:feature:{fid}"))
                            .map(|h| h.y)
                            .unwrap_or_else(|| {
                                let pos = self
                                    .session
                                    .features()
                                    .iter()
                                    .position(|f| f.id == fid)
                                    .unwrap_or(0);
                                140.0 + pos as f32 * 24.0
                            });
                        self.tree_menu = Some(TreeMenu {
                            feature_id: fid.to_owned(),
                            anchor_y,
                        });
                        self.viewport_menu = None;
                        self.switcher = false;
                    }
                }
                "ui.viewport_menu" => {
                    let (vx, vy, vw, vh) = ui
                        .viewport
                        .map(|v| (v[0], v[1], v[2], v[3]))
                        .unwrap_or((220.0, 120.0, 480.0, 600.0));
                    let x = params
                        .get("x")
                        .and_then(Value::as_f64)
                        .map(|n| n as f32)
                        .unwrap_or(vx + vw * 0.5);
                    let y = params
                        .get("y")
                        .and_then(Value::as_f64)
                        .map(|n| n as f32)
                        .unwrap_or(vy + vh * 0.5);
                    self.viewport_menu = Some(ViewportMenu {
                        x,
                        y,
                        has_planar_face: self.session.selected_planar_face(None).is_some(),
                        entity: self.session.selected_feature_id().map(str::to_owned),
                    });
                    self.tree_menu = None;
                    self.switcher = false;
                }
                _ => {}
            }
        }
        if let Some(source) = incoming_text
            && outcome.is_ok()
        {
            let canonical = crate::session::program::save(&self.session).to_text();
            self.text_buffer = source;
            self.text_open = true;
            self.source_edit = None;
            self.source_edit_dragging = false;
            self.clear_task_preview_cache();
            self.text_dirty = self.text_buffer != canonical;
            self.text_synced_revision = (!self.text_dirty).then_some(self.session.revision());
            self.sync_source_scroll_to_selection();
        }
        // The picker is interface state, so the shell applies the answer the way
        // it applies the text pane's.
        // An open that would replace unsaved work turns into a question rather
        // than a dead end, whichever surface asked for it.
        if id == "doc.open"
            && let Err(CommandError::Refused(reason)) = &outcome
            && reason.contains("unsaved changes")
            && let Some(path) = params.get("path").and_then(Value::as_str)
        {
            self.confirm = Some(Confirm::Open {
                path: path.to_owned(),
            });
            self.picker = None;
        }
        if id == "ui.picker" && outcome.is_ok() {
            self.picker = Some(Picker::default());
            self.tree_menu = None;
            self.viewport_menu = None;
            self.gizmo_inline = None;
            // The order this surface shows, taken now: opening a document must not
            // move the row a person is about to press.
            self.recent_shown = Some(Self::snapshot_recent());
        }
        if id == "ui.picker_query"
            && outcome.is_ok()
            && let Some(query) = params.get("query").and_then(Value::as_str)
        {
            self.picker = Some(Picker {
                query: query.to_owned(),
                ..Picker::default()
            });
            self.tree_menu = None;
            self.viewport_menu = None;
            self.gizmo_inline = None;
            self.recent_shown = Some(Self::snapshot_recent());
        }
        if id == "ui.palette" && outcome.is_ok() {
            self.picker = Some(Picker {
                mode: PickerMode::Palette,
                ..Picker::default()
            });
            self.tree_menu = None;
            self.viewport_menu = None;
            self.gizmo_inline = None;
            self.recent_shown = Some(Self::snapshot_recent());
        }
        if id == "ui.switcher" && outcome.is_ok() {
            self.switcher = true;
            self.switcher_selected = 0;
            self.tree_menu = None;
            self.viewport_menu = None;
            self.gizmo_inline = None;
            self.recent_shown = Some(Self::snapshot_recent());
        }
        // A new document is the moment the start surface appears, so it takes the
        // order then.
        if id == "doc.new" && outcome.is_ok() {
            self.recent_shown = Some(Self::snapshot_recent());
            self.sketch = None;
            self.sketch_grid_snap = false;
            self.mate_wizard = None;
            self.last_row_click = None;
            self.explode_open = false;
            self.explode_drag = None;
        }
        // Saved work is not unsaved work: the recovery file has done its job.
        if id == "doc.save" && outcome.is_ok() {
            let _ = std::fs::remove_file(super::session::program::autosave_path());
            self.recovery_answered = true;
        }
        // Anything that changes the document closes the menu it was chosen from.
        if outcome.is_ok()
            && (id.starts_with("doc.") || id.starts_with("edit."))
            && id != "doc.patch"
        {
            self.switcher = false;
            self.tree_menu = None;
            self.viewport_menu = None;
            self.gizmo_inline = None;
            self.clear_mate_preview();
            if matches!(
                id,
                "doc.new" | "doc.open" | "doc.load_text" | "doc.apply_patch" | "doc.apply_rust_dsl"
            ) {
                let _ = self.rebuild_scheduler.cancel();
                self.clear_pending_patch();
                self.source_edit = None;
                self.source_edit_dragging = false;
                self.rust_scrub = None;
                self.rust_edit_error = None;
                if id == "doc.apply_rust_dsl" {
                    self.rust_editing = false;
                    if let Some(src) = params.get("source").and_then(Value::as_str) {
                        self.rust_edit_buffer = src.to_owned();
                    }
                    self.rust_cursor = self.rust_edit_buffer.len();
                    self.rust_anchor = None;
                    self.rust_desired_col = None;
                } else {
                    self.rust_editing = false;
                    self.rust_edit_buffer.clear();
                    self.rust_cursor = 0;
                    self.rust_anchor = None;
                    self.rust_desired_col = None;
                    self.rust_jump_line = None;
                }
                self.clear_task_preview_cache();
                self.text_dirty = false;
                self.text_synced_revision = None;
                self.sync_text_buffer_if_clean();
                self.sync_source_scroll_to_selection();
            } else {
                self.source_edit = None;
                self.source_edit_dragging = false;
                self.rust_scrub = None;
                self.sync_text_buffer_if_clean();
            }
        }
        if id == "doc.apply_rust_dsl"
            && let Err(error) = &outcome
        {
            self.rust_edit_error = Some(error.to_string());
        }
        if id == "ui.escape" {
            // Escape backs out of everything that is open, innermost first.
            self.confirm = None;
            self.switcher = false;
            self.picker = None;
            self.tree_menu = None;
            self.viewport_menu = None;
            self.diagnostic_focus.clear();
            self.diagnostic_hover.clear();
            self.last_refusal_targets.clear();
            self.refusal_card = None;
            if !modal_was_open
                && let Ok(res) = &outcome
                && res.result.get("consumed").and_then(Value::as_bool) == Some(false)
            {
                self.findings_dismissed = true;
                self.session.view_mut().set_clash_highlight(false);
            }
        }
        if id == "doc.open" && outcome.is_ok() {
            self.confirm = None;
            self.sketch = None;
            self.mate_wizard = None;
            self.mirror_task = None;
            self.pattern_task = None;
            self.chamfer_task = None;
            self.draft_task = None;
            self.loft_task = None;
            self.push_pull_task = None;
            self.config_draft = None;
            self.last_row_click = None;
            self.explode_open = false;
            self.explode_drag = None;
        }
        if id == "doc.open" && outcome.is_ok() && self.picker.is_some() {
            self.picker = None;
        }
        if outcome.is_ok()
            && matches!(
                id,
                "doc.begin_body"
                    | "doc.begin_cylinder"
                    | "doc.begin"
                    | "sketch.begin"
                    | "sketch.rounded"
                    | "doc.new"
                    | "doc.open"
            )
        {
            self.cancel_task();
            self.mirror_task = None;
            self.pattern_task = None;
            self.chamfer_task = None;
            self.draft_task = None;
            self.loft_task = None;
            self.push_pull_task = None;
            if matches!(id, "doc.new" | "doc.open") {
                self.config_draft = None;
                self.recognized_features = None;
                self.last_heal_report = None;
            }
            if matches!(id, "sketch.begin" | "sketch.rounded") {
                self.cancel_mate_wizard();
            }
        }
        if outcome.is_ok() {
            match id {
                "select.face" => self.explicit_face_selected = true,
                "select.at" | "select.marquee" => {
                    self.explicit_face_selected = self
                        .session
                        .view()
                        .selection()
                        .picks()
                        .iter()
                        .any(|p| p.kind == cadio_viewer::PickKind::Face);
                }
                "select.entity" | "select.clear" | "select.all" | "doc.new" | "doc.open" => {
                    self.explicit_face_selected = false;
                }
                _ if self.session.view().selection().picks().is_empty() => {
                    self.explicit_face_selected = false;
                }
                _ => {}
            }
        }
        if outcome.is_ok() && id.starts_with("doc.") {
            self.diagnostic_focus.clear();
            self.last_refusal_targets.clear();
            if matches!(id, "doc.new" | "doc.open") {
                self.diagnostic_hover.clear();
                self.findings_dismissed = false;
            }
        }
        if let Ok(ok_outcome) = &outcome
            && id == "design.open_source"
        {
            if let Some(part) = ok_outcome
                .result
                .get("part")
                .and_then(Value::as_str)
                .or_else(|| params.get("part").and_then(Value::as_str))
            {
                self.diagnostic_focus = self.resolve_diagnostic_entities(part);
                self.findings_dismissed = false;
            }
            self.tree_menu = None;
        } else if outcome.is_ok() && id.starts_with("design.") && id != "design.pick" {
            self.findings_dismissed = false;
            self.tree_menu = None;
        }
        // Once a person has answered the recovery offer, it is answered.
        if outcome.is_ok() && (id == "doc.recover" || id == "doc.discard_recovery") {
            self.recovery_answered = true;
        }
        if id.starts_with("view.") {
            // A camera command is the person taking over — except the two that are themselves a
            // fit: after `view.fit` or a named view the frame is still the app's, so a pane that
            // changes size re-frames instead of leaving the body through the edges.
            self.fitted = match id {
                "view.fit" | "view.named" => Some(self.painted.get()),
                _ => None,
            };
            // A drag is not news; the status bar keeps the last edit.
            return outcome;
        }
        if id.starts_with("doc.") && id != "doc.patch" {
            // A document change has geometry to frame, and the frame may never come: a paint that
            // reaches the render with no scene yet leaves `needs_fit` set, and with nothing else
            // invalidating the window there is no second paint to consume it — which is why a
            // document opened from the start card kept the default camera (distance 6) and showed
            // its body through the edges of the pane. Fit here, where the geometry is known, and
            // leave `needs_fit` for the first paint that has a pane to fit in.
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
        // Unsaved work is written to the recovery file as it is made, so a process
        // that dies does not take the document with it. Failure is ignored here:
        // a read-only home directory must not stop modelling.
        if outcome.is_ok() && self.session.is_dirty() {
            let _ = crate::session::program::autosave(&self.session);
        }
        // A transaction opens with its first row chosen, however it was started
        // (a key, a tile, a press, a script): a person who knows the number should
        // not have to click before typing it. When it closes, nothing is chosen.
        if self.task.is_none() {
            let rows = params::pending_rows(&self.registry, self.session.pending());
            self.focused_param = match rows.first() {
                Some(first) => match self.focused_param.as_ref() {
                    Some(current) if rows.iter().any(|row| row.key == current.key) => {
                        Some(current.clone())
                    }
                    _ => Some(first.clone()),
                },
                None => {
                    self.typed = None;
                    None
                }
            };
        }
        // Choosing a body chooses its first row, so the keyboard that chose it can
        // also edit it: tab, type, enter. When a task card is open, selection picks
        // populate the active Entity slot without stealing parameter focus.
        if id == "select.filter"
            && outcome.is_ok()
            && let Some(task) = self.task.as_mut()
        {
            task.saved_selection = None;
        }
        if id.starts_with("select.") && outcome.is_ok() {
            if !id.starts_with("select.hover") {
                self.gizmo_inline = None;
                self.diagnostic_focus.clear();
                self.last_refusal_targets.clear();
                self.refusal_card = None;
                self.rust_jump_line = None;
                if id == "select.face"
                    && self.mate_wizard.is_some()
                    && let Some(entity) = params.get("entity").and_then(Value::as_str)
                    && let Some(face_idx) = params.get("index").and_then(Value::as_u64)
                {
                    self.handle_mate_wizard_face_pick(entity, face_idx as usize);
                }
                if self.task.is_some()
                    || self.chamfer_task.is_some()
                    || self.draft_task.is_some()
                    || self.push_pull_task.is_some()
                {
                    self.sync_task_on_selection();
                } else if self.session.pending().is_none() {
                    self.focused_param = self.selected_feature().and_then(|feature| {
                        params::feature_rows(&self.registry, feature)
                            .into_iter()
                            .next()
                    });
                }
                self.sync_source_scroll_to_selection();
            } else {
                // Hovering preselects under the pointer without clearing active diagnostics or refusals.
                return outcome;
            }
        }
        if self.task.is_some() || self.push_pull_task.is_some() {
            self.refresh_task_preview();
        }
        if let Ok(ok_outcome) = &outcome {
            if id == "observe.recognize_features"
                && let Ok(info) = serde_json::from_value::<crate::session::RecognizedFeaturesInfo>(
                    ok_outcome.result.clone(),
                )
            {
                self.recognized_features = Some((info.id.clone(), self.session.revision(), info));
            } else if id == cadio_model::commands::HEAL
                && let Ok(report) =
                    serde_json::from_value::<crate::session::HealResult>(ok_outcome.result.clone())
            {
                self.last_heal_report = Some((report.id.clone(), self.session.revision(), report));
            } else if id == cadio_model::commands::DEFEATURE
                && let Some(target_id) = params.get("id").and_then(Value::as_str)
                && self
                    .recognized_features
                    .as_ref()
                    .is_some_and(|(cached_id, _, _)| cached_id == target_id)
            {
                if let Ok(info) =
                    self.session
                        .recognize_features_report(Some(target_id), None, None)
                {
                    self.recognized_features =
                        Some((info.id.clone(), self.session.revision(), info));
                } else {
                    self.recognized_features = None;
                }
            }
        }
        match &outcome {
            Ok(ok_outcome) => {
                if id.starts_with("doc.") || id.starts_with("edit.") || id.starts_with("sketch.") {
                    self.refusal_card = None;
                }
                if self.refusal_card.is_none() {
                    self.last_refusal_targets.clear();
                }
                self.last_outcome = Some(if ok_outcome.warnings.is_empty() {
                    Outcome::Done(id.to_string())
                } else {
                    Outcome::Warning(format!("{id} — {}", ok_outcome.warnings.join("; ")))
                });
            }
            Err(error) => {
                self.record_refusal(id, &params, error);
            }
        }
        outcome
    }

    fn record_refusal(&mut self, id: &str, params: &Value, error: &CommandError) {
        self.last_refusal_targets = extract_entity_params(params);
        self.last_outcome = Some(Outcome::Refused(format!("{id}: {error}")));
        if let CommandError::Refused(reason) = error
            && id != "ui.refusal_recover"
        {
            self.refusal_card = Some(self.build_refusal_card(id, params, reason));
        }
    }

    pub(super) fn sync_text_buffer_if_clean(&mut self) {
        if self.text_dirty || self.source_edit.is_some() {
            return;
        }
        let rev = self.session.revision();
        if self.text_synced_revision != Some(rev) || self.text_buffer.is_empty() {
            self.text_buffer = crate::session::program::save(&self.session).to_text();
            self.text_synced_revision = Some(rev);
        }
    }

    fn clear_pending_patch(&mut self) {
        if self.pending_patch.take().is_some() {
            self.patch_generation = self.patch_generation.wrapping_add(1);
        }
    }

    pub(super) fn cancel_source_edit(&mut self) -> bool {
        self.source_edit_dragging = false;
        let had_rust = self.rust_scrub.take().is_some();
        let Some(edit) = self.source_edit.take() else {
            self.clear_task_preview_cache();
            return had_rust;
        };
        self.text_buffer = edit.original_buffer;
        let canonical = crate::session::program::save(&self.session).to_text();
        self.text_dirty = self.text_buffer != canonical;
        self.text_synced_revision = (!self.text_dirty).then_some(self.session.revision());
        self.clear_task_preview_cache();
        true
    }

    pub(super) fn refresh_rust_preview(&mut self, rust_source: &str) {
        if let Ok(evaluated) = cadio_design::eval_rust_dsl(rust_source) {
            let cadio_text = evaluated.document.to_text();
            self.refresh_source_preview(&cadio_text);
        }
    }

    fn handle_rust_source_scrub(
        &mut self,
        authored: String,
        req_line: Option<usize>,
        req_nth: Option<usize>,
        req_value: Option<f64>,
        commit: bool,
        cx: &mut App,
    ) -> Result<CallOutcome, CommandError> {
        match (req_line, req_nth) {
            (Some(line), Some(nth)) => {
                let switching = self
                    .rust_scrub
                    .as_ref()
                    .is_none_or(|edit| (edit.line, edit.nth) != (line, nth));
                if switching {
                    self.rust_scrub = None;
                    let (writable, locked) = self.authored_rust_line_items(&authored, line);
                    if let Some(item) = writable.into_iter().nth(nth) {
                        let literal = authored
                            .get(item.byte_start..item.byte_end)
                            .unwrap_or("")
                            .to_owned();
                        let val = item.ownership.value();
                        self.rust_scrub = Some(RustScrubState {
                            line,
                            nth,
                            ownership: item.ownership,
                            original_rust_source: authored.clone(),
                            original_literal: literal.clone(),
                            original_value: val,
                            current_rust_source: authored,
                            current_literal: literal,
                            typing: None,
                            steps: 0,
                        });
                        self.source_edit = Some(SourceLiteralEdit {
                            line,
                            nth,
                            byte_start: 0,
                            byte_end: 0,
                            start_x: 0.0,
                            original_buffer: self.text_buffer.clone(),
                            original_literal: String::new(),
                            original_value: val,
                            current_literal: String::new(),
                            typing: None,
                            steps: 0,
                        });
                    } else if let Some(lock_item) = locked.first() {
                        return Err(CommandError::Refused(lock_item.error_message.clone()));
                    } else {
                        return Err(CommandError::Refused(format!(
                            "no editable Rust AST binding at line {line} index {nth}"
                        )));
                    }
                }
            }
            (Some(_), None) | (None, Some(_)) => {
                return Err(CommandError::Refused(
                    "specify both `line` and `nth` to select a source numeric literal".to_owned(),
                ));
            }
            (None, None) => {}
        }

        let Some(mut scrub) = self.rust_scrub.clone() else {
            return Err(CommandError::Refused(
                "no active Rust AST source scrub".to_owned(),
            ));
        };
        if let Some(value) = req_value {
            let rewritten = cadio_design::rewrite_ast_binding(
                &scrub.original_rust_source,
                &scrub.ownership,
                value,
            )
            .map_err(|err| CommandError::Refused(err.to_string()))?;
            scrub.current_literal = format_source_literal(value, &scrub.original_literal);
            scrub.current_rust_source = rewritten;
            scrub.typing = None;
            scrub.steps = 0;
            self.rust_scrub = Some(scrub.clone());
        } else if let Some(typed) = &scrub.typing {
            let value = typed.trim().parse::<f64>().map_err(|_| {
                CommandError::Refused(format!(
                    "invalid numeric literal `{}`",
                    scrub.current_literal
                ))
            })?;
            let rewritten = cadio_design::rewrite_ast_binding(
                &scrub.original_rust_source,
                &scrub.ownership,
                value,
            )
            .map_err(|err| CommandError::Refused(err.to_string()))?;
            scrub.current_rust_source = rewritten;
            self.rust_scrub = Some(scrub.clone());
        }

        let line = scrub.line;
        let nth = scrub.nth;
        let parsed_value = scrub.current_literal.trim().parse::<f64>().ok();
        let preview_rust = scrub.current_rust_source.clone();

        if !commit {
            self.refresh_rust_preview(&preview_rust);
            if self.text_open {
                self.pending_text_scroll.set(Some(line.saturating_sub(1)));
            }
            return Ok(CallOutcome {
                result: json!({
                    "active": true,
                    "line": line,
                    "nth": nth,
                    "value": parsed_value,
                    "committed": false,
                }),
                warnings: Vec::new(),
            });
        }

        if parsed_value.is_none() {
            return Err(CommandError::Refused(format!(
                "invalid numeric literal `{}`",
                scrub.current_literal
            )));
        }
        let applied = self.call("doc.apply_rust_dsl", json!({ "source": preview_rust }), cx)?;
        self.rust_scrub = None;
        self.source_edit = None;
        self.source_edit_dragging = false;
        self.clear_task_preview_cache();
        Ok(CallOutcome {
            result: json!({
                "active": false,
                "line": line,
                "nth": nth,
                "value": parsed_value,
                "committed": true,
            }),
            warnings: applied.warnings,
        })
    }

    fn handle_source_scrub(
        &mut self,
        params: &Value,
        cx: &mut App,
    ) -> Result<CallOutcome, CommandError> {
        let req_line = params
            .get("line")
            .and_then(Value::as_u64)
            .map(|value| value as usize);
        let req_nth = params
            .get("nth")
            .and_then(Value::as_u64)
            .map(|value| value as usize);
        let req_value = params.get("value").and_then(Value::as_f64);
        let commit = params
            .get("commit")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        if (self.rust_scrub.is_some()
            || self.source_mode == crate::session::builtin::SourceMode::Rust)
            && let Some(authored) = self.session.authored_rust_source().map(str::to_owned)
        {
            return self
                .handle_rust_source_scrub(authored, req_line, req_nth, req_value, commit, cx);
        }

        match (req_line, req_nth) {
            (Some(line), Some(nth)) => {
                let switching = self
                    .source_edit
                    .as_ref()
                    .is_none_or(|edit| (edit.line, edit.nth) != (line, nth));
                if switching {
                    if let Some(prev) = self.source_edit.take() {
                        self.text_buffer = prev.original_buffer;
                    }
                    self.sync_text_buffer_if_clean();
                    let metas = parse_source_lines(&self.text_buffer);
                    let tok = metas
                        .get(line.saturating_sub(1))
                        .and_then(|meta| meta.literals.iter().find(|tok| tok.nth == nth))
                        .cloned()
                        .ok_or_else(|| {
                            CommandError::Refused(format!(
                                "no numeric literal at line {line} index {nth}"
                            ))
                        })?;
                    let original_value = tok.value;
                    let original_literal = tok.literal.clone();
                    self.source_edit = Some(SourceLiteralEdit {
                        original_buffer: self.text_buffer.clone(),
                        line,
                        nth,
                        byte_start: tok.byte_start,
                        byte_end: tok.byte_end,
                        original_value,
                        original_literal: original_literal.clone(),
                        current_literal: original_literal,
                        start_x: 0.0,
                        steps: 0,
                        typing: None,
                    });
                }
            }
            (Some(_), None) | (None, Some(_)) => {
                return Err(CommandError::Refused(
                    "specify both `line` and `nth` to select a source numeric literal".to_owned(),
                ));
            }
            (None, None) => {}
        }

        let edit = self
            .source_edit
            .as_mut()
            .ok_or_else(|| CommandError::Refused("no active source literal scrub".to_owned()))?;
        if let Some(value) = req_value {
            edit.current_literal = format_source_literal(value, &edit.original_literal);
            edit.typing = None;
            edit.steps = 0;
        }
        let line = edit.line;
        let nth = edit.nth;
        let candidate_literal = edit.current_literal.clone();
        let parsed_value = candidate_literal.trim().parse::<f64>().ok();
        let preview_text = edit.preview_text();

        if !commit {
            self.text_buffer = preview_text.clone();
            self.refresh_source_preview(&preview_text);
            if self.text_open {
                self.pending_text_scroll.set(Some(line.saturating_sub(1)));
            }
            return Ok(CallOutcome {
                result: json!({
                    "active": true,
                    "line": line,
                    "nth": nth,
                    "value": parsed_value,
                    "committed": false,
                }),
                warnings: Vec::new(),
            });
        }

        if parsed_value.is_none() {
            return Err(CommandError::Refused(format!(
                "invalid numeric literal `{candidate_literal}`"
            )));
        }
        let load_ok = self.call("doc.load_text", json!({ "text": preview_text }), cx)?;
        self.source_edit = None;
        self.source_edit_dragging = false;
        self.text_dirty = false;
        self.text_synced_revision = None;
        self.sync_text_buffer_if_clean();
        self.clear_task_preview_cache();
        Ok(CallOutcome {
            result: json!({
                "active": false,
                "line": line,
                "nth": nth,
                "value": parsed_value,
                "committed": true,
            }),
            warnings: load_ok.warnings,
        })
    }

    fn handle_refusal_recover(
        &mut self,
        params: &Value,
        cx: &mut App,
    ) -> Result<CallOutcome, CommandError> {
        let action_str = params
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| CommandError::InvalidParams("missing field `action`".to_owned()))?;
        let card = self
            .refusal_card
            .clone()
            .or_else(|| match &self.last_outcome {
                Some(Outcome::Refused(err)) => Some(self.active_refusal_card(err)),
                _ => None,
            })
            .ok_or_else(|| CommandError::Refused("no active refusal card".to_owned()))?;
        match action_str {
            "locate" => {
                let target = card.locate_target(&self.session).ok_or_else(|| {
                    CommandError::Refused(
                        "no visible target entity to locate on active refusal".to_owned(),
                    )
                })?;
                let ui = self.ui_snapshot(cx);
                self.registry.call(
                    "select.entity",
                    json!({ "entity": target, "additive": false }),
                    &mut self.session,
                    &ui,
                )?;
                let ui = self.ui_snapshot(cx);
                self.registry.call(
                    "view.zoom_feature",
                    json!({ "id": target }),
                    &mut self.session,
                    &ui,
                )?;
                self.fitted = None;
                self.sync_source_scroll_to_selection();
                Ok(CallOutcome {
                    result: json!({
                        "action": "locate",
                        "applied": true,
                    }),
                    warnings: Vec::new(),
                })
            }
            "reduce_50" => {
                let Some((ref key, value, _)) = card.numeric_param else {
                    return Err(CommandError::Refused(
                        "no positive numeric parameter on active refusal".to_owned(),
                    ));
                };
                if !card.can_reduce_50() {
                    return Err(CommandError::Refused(
                        "halving the numeric parameter falls below the command minimum".to_owned(),
                    ));
                }
                let halved = value * 0.5;
                let mut next_params = if card.params.is_object() {
                    card.params.clone()
                } else {
                    json!({})
                };
                next_params[key] = json!(halved);
                match self.call(&card.command, next_params, cx) {
                    Ok(ok_outcome) => {
                        self.refusal_card = None;
                        self.last_refusal_targets.clear();
                        Ok(CallOutcome {
                            result: json!({
                                "action": "reduce_50",
                                "applied": true,
                            }),
                            warnings: ok_outcome.warnings,
                        })
                    }
                    Err(_) => Ok(CallOutcome {
                        result: json!({
                            "action": "reduce_50",
                            "applied": false,
                        }),
                        warnings: Vec::new(),
                    }),
                }
            }
            _ => Err(CommandError::InvalidParams(format!(
                "unknown refusal recovery action `{action_str}`"
            ))),
        }
    }

    fn cancel_task(&mut self) {
        let saved = self.task.take().and_then(|task| task.saved_selection);
        self.typed = None;
        self.focused_param = None;
        self.restore_task_saved_selection(saved);
        self.refresh_task_preview();
    }

    fn task_text_value(&self, key: &str) -> String {
        self.task
            .as_ref()
            .and_then(|task| task.params.get(key))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    fn append_task_text(&mut self, key: &str, text: &str, cx: &mut Context<Self>) {
        let mut value = self.task_text_value(key);
        value.push_str(text);
        let _ = self.call("ui.task_param", json!({ "key": key, "value": value }), cx);
    }

    fn handle_task_text_escape(&mut self, cx: &mut Context<Self>) {
        if self.focused_param.is_some() {
            if let Some(task) = self.task.as_mut() {
                task.focused_text = None;
            }
        } else {
            let _ = self.call("ui.escape", json!({}), cx);
        }
    }

    fn sync_task_on_selection(&mut self) {
        let picked_id = self.session.selected_feature_id().map(str::to_owned);
        let selected_ids = self.session.selected_feature_ids();
        let _edges = picked_id
            .as_deref()
            .and_then(|id| self.session.selected_vertical_edges(id));
        if let Some(chamfer) = self.chamfer_task.as_mut()
            && let Some(ref target) = picked_id
        {
            chamfer.id = Some(target.clone());
            let body_edges = self.session.selected_body_edges(target);
            if !body_edges.is_empty() {
                chamfer.seed_edge = body_edges.first().copied();
                chamfer.edges = body_edges;
            }
        }
        if let Some(draft) = self.draft_task.as_mut()
            && let Some(ref target) = picked_id
        {
            draft.id = Some(target.clone());
            let body_faces = self.session.selected_body_faces(target);
            if !body_faces.is_empty() {
                draft.faces = body_faces;
            }
        }
        if let Some(pp) = self.push_pull_task.as_mut()
            && let Some(ref target) = picked_id
        {
            pp.id = Some(target.clone());
            let body_faces: Vec<u64> = self
                .session
                .selected_body_faces(target)
                .into_iter()
                .map(|idx| idx as u64)
                .collect();
            if !body_faces.is_empty() {
                pp.faces = body_faces;
            }
        }
        let fillet_edges = picked_id.as_deref().and_then(|id| {
            self.task
                .as_ref()
                .and_then(|task| self.selected_edges_for_task(&task.command, &task.params, id))
        });
        let Some(task) = self.task.as_mut() else {
            return;
        };
        let fields = params::task_fields(&self.registry, &task.command, &task.params);
        if task.command == cadio_model::commands::PARTITION {
            task.params["bodies"] = json!(selected_ids);
        } else if fields
            .iter()
            .any(|field| matches!(field.kind, params::TaskFieldKind::EntityList))
        {
            task.params["ids"] = json!(selected_ids);
        }
        if let Some(picked_id) = picked_id
            && let Some(slot_key) = task.active_slot.clone()
        {
            task.params[&slot_key] = json!(picked_id);
            if task.command == cadio_model::commands::FILLET
                || task.command == cadio_model::commands::FILLET_VARIABLE
            {
                if let Some(edges) = fillet_edges {
                    task.params["edges"] = json!(edges);
                } else if let Some(map) = task.params.as_object_mut() {
                    map.remove("edges");
                }
            }
            let entity_keys: Vec<String> = fields
                .iter()
                .filter(|field| matches!(field.kind, params::TaskFieldKind::Entity { .. }))
                .map(|field| field.key.clone())
                .collect();
            if let Some(pos) = entity_keys.iter().position(|key| *key == slot_key)
                && entity_keys.len() > 1
            {
                let next_pos = (pos + 1) % entity_keys.len();
                task.active_slot = Some(entity_keys[next_pos].clone());
            }
        }
    }

    pub(super) fn selected_edges_for_task(
        &self,
        command: &str,
        params: &Value,
        target_id: &str,
    ) -> Option<Vec<usize>> {
        let use_body_edges = command == cadio_model::commands::FILLET_VARIABLE
            || (command == cadio_model::commands::FILLET
                && (params.get("continuity").and_then(Value::as_str) == Some("g2")
                    || params.get("chordal_width").is_some_and(|v| !v.is_null())
                    || params.get("overflow_mode").is_some_and(|v| !v.is_null())
                    || params.get("seed_edge").is_some_and(|v| !v.is_null())
                    || params
                        .get("tangent_chain")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)));
        if use_body_edges {
            let body_edges = self.session.selected_body_edges(target_id);
            (!body_edges.is_empty()).then_some(body_edges)
        } else {
            self.session.selected_vertical_edges(target_id)
        }
    }

    fn run_command(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.run_command_with(id, json!({}), cx);
    }

    /// Run a command with parameters a control decided, for the few controls whose
    /// meaning is the selection they were drawn from.
    fn run_command_with(
        &mut self,
        id: &'static str,
        params: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let _ = self.call(id, params, cx);
        cx.notify();
    }

    /// The bar is the window's handle: a press on the wordmark or on the space
    /// beside the document tab moves the window.
    fn start_window_move(
        &mut self,
        _: &MouseDownEvent,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.start_window_move();
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_dark(!self.dark, Some(window), cx);
    }

    /// Present in a stated mode. The command and the bar both end here.
    fn set_dark(&mut self, dark: bool, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if self.dark == dark {
            return;
        }
        self.dark = dark;
        Theme::change(
            if self.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            window,
            cx,
        );
        cx.notify();
    }

    // ---- application bar -------------------------------------------------

    pub(in crate::shell) fn toggle_ribbon_menu(&mut self, menu: ribbon::RibbonMenu) {
        if self.ribbon_menu == Some(menu) {
            self.ribbon_menu = None;
        } else {
            self.ribbon_menu = Some(menu);
            self.switcher = false;
            self.tree_menu = None;
            self.viewport_menu = None;
            self.gizmo_inline = None;
        }
    }

    pub(in crate::shell) fn effective_ribbon_tab(&self) -> ribbon::RibbonTab {
        match self.active_tab {
            ribbon::RibbonTab::Sketch if self.sketch.is_none() => {
                ribbon::RibbonTab::from_base_index(self.saved_tab)
            }
            ribbon::RibbonTab::Drawing if !self.drawing_view_open => {
                ribbon::RibbonTab::from_base_index(self.saved_tab)
            }
            other => other,
        }
    }

    fn sync_contextual_tab(&mut self) {
        let sketch_now = self.sketch.is_some();
        let drawing_now = self.drawing_view_open;

        if self.last_sketch_active && !sketch_now && self.active_tab == ribbon::RibbonTab::Sketch {
            let restored = ribbon::RibbonTab::from_base_index(self.saved_tab);
            self.active_tab = restored;
            self.tab = restored.base_index();
        }
        if self.last_drawing_open && !drawing_now && self.active_tab == ribbon::RibbonTab::Drawing {
            let restored = ribbon::RibbonTab::from_base_index(self.saved_tab);
            self.active_tab = restored;
            self.tab = restored.base_index();
        }

        if !self.last_sketch_active && sketch_now {
            if matches!(
                self.active_tab,
                ribbon::RibbonTab::Model | ribbon::RibbonTab::View | ribbon::RibbonTab::Inspect
            ) {
                self.saved_tab = self.active_tab.base_index();
            }
            self.active_tab = ribbon::RibbonTab::Sketch;
            self.ribbon_menu = None;
        } else if !self.last_drawing_open && drawing_now {
            if matches!(
                self.active_tab,
                ribbon::RibbonTab::Model | ribbon::RibbonTab::View | ribbon::RibbonTab::Inspect
            ) {
                self.saved_tab = self.active_tab.base_index();
            }
            self.active_tab = ribbon::RibbonTab::Drawing;
            self.ribbon_menu = None;
        }

        self.active_tab = self.effective_ribbon_tab();
        if matches!(
            self.active_tab,
            ribbon::RibbonTab::Model | ribbon::RibbonTab::View | ribbon::RibbonTab::Inspect
        ) {
            self.tab = self.active_tab.base_index();
        }
        self.last_sketch_active = sketch_now;
        self.last_drawing_open = drawing_now;
    }

    fn app_bar(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        // A bar control either runs a command or is furniture. Nothing in
        // between: a control that looks clickable but is not is a lie to whoever
        // is driving the window, person or agent.
        let command_available = |id: &str| -> bool {
            if id == "edit.undo" {
                self.session.has_design_undo() || self.session.undo_depth() > 0
            } else {
                self.registry
                    .get(id)
                    .is_some_and(|command| command.available(&self.session))
            }
        };

        let bar_control_h = t.control_height + 4.;
        let tab_inner_h = bar_control_h - 2.;

        let icon_button = |name: &'static str, glyph: CadioIcon, command: Option<&'static str>| {
            // The same rule as a tile: a control whose command cannot run now is
            // drawn as unavailable, not as a button that refuses.
            let available = command.is_some_and(command_available);
            let ink = if command.is_none() || available {
                t.app_bar_dim
            } else {
                t.app_bar_alt
            };
            let control = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(bar_control_h))
                .rounded(px(t.radius_control))
                .id(name)
                .child(icon(glyph).size(px(15.)).text_color(ink));

            match command {
                Some(id) if available => named_command(
                    name,
                    id,
                    json!({}),
                    control
                        .cursor_pointer()
                        .hover(|style| style.bg(t.app_bar_alt))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.hovered_tip = None;
                            this.run_command(id, cx);
                        })),
                )
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.set_tooltip_for_command(name, id, None, false, cx);
                    } else {
                        this.clear_tooltip_for_handle(name);
                    }
                    cx.notify();
                })),
                Some(id) => named_disabled(name, id, json!({}), control).on_hover(cx.listener(
                    move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.set_tooltip_for_command(name, id, None, false, cx);
                        } else {
                            this.clear_tooltip_for_handle(name);
                        }
                        cx.notify();
                    },
                )),
                None => named(name, control),
            }
        };

        let quick_icon_button = |name: &'static str,
                                 glyph: CadioIcon,
                                 id: &'static str,
                                 highlight_dirty: bool| {
            let available = command_available(id);
            let ink = if !available {
                t.app_bar_alt
            } else if highlight_dirty {
                t.accent_ink
            } else {
                t.app_bar_dim
            };
            let control = div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .flex_none()
                .size(px(bar_control_h))
                .rounded(px(t.radius_control))
                .id(name)
                .child(icon(glyph).size(px(15.)).text_color(ink))
                .children(highlight_dirty.then(|| {
                    div()
                        .absolute()
                        .top(px(3.))
                        .right(px(3.))
                        .size(px(4.))
                        .rounded_full()
                        .bg(t.accent)
                }));

            if available {
                named_command(
                    name,
                    id,
                    json!({}),
                    control
                        .cursor_pointer()
                        .hover(|style| style.bg(t.app_bar_alt))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ribbon_menu = None;
                            this.hovered_tip = None;
                            this.run_command(id, cx);
                        })),
                )
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.set_tooltip_for_command(name, id, None, false, cx);
                    } else {
                        this.clear_tooltip_for_handle(name);
                    }
                    cx.notify();
                }))
            } else {
                named_disabled(name, id, json!({}), control).on_hover(cx.listener(
                    move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.set_tooltip_for_command(name, id, None, false, cx);
                        } else {
                            this.clear_tooltip_for_handle(name);
                        }
                        cx.notify();
                    },
                ))
            }
        };

        let export_open = self.ribbon_menu == Some(ribbon::RibbonMenu::Export);
        let export_button = named(
            "appbar:export",
            div()
                .id("appbar-export")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .gap(px(1.))
                .h(px(bar_control_h))
                .pl(px(5.))
                .pr(px(3.))
                .rounded(px(t.radius_control))
                .bg(if export_open {
                    t.accent_soft
                } else {
                    t.app_bar
                })
                .text_color(if export_open {
                    t.accent_ink
                } else {
                    t.app_bar_dim
                })
                .cursor_pointer()
                .hover(|style| style.bg(t.app_bar_alt))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hovered_tip = None;
                    this.toggle_ribbon_menu(ribbon::RibbonMenu::Export);
                    cx.notify();
                }))
                .child(
                    icon(CadioIcon::ExportStep)
                        .size(px(15.))
                        .text_color(if export_open {
                            t.accent_ink
                        } else {
                            t.app_bar_dim
                        }),
                )
                .child(
                    icon(CadioIcon::ChevronDown)
                        .size(px(10.))
                        .text_color(if export_open {
                            t.accent_ink
                        } else {
                            t.app_bar_dim
                        }),
                ),
        )
        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
            if *hovered {
                this.set_tooltip_custom(
                    "appbar:export",
                    "Export",
                    None,
                    "Export the active model or 2D drawing (STEP, STL, 3MF, DXF, SVG, PDF)",
                    None,
                    cx,
                );
            } else {
                this.clear_tooltip_for_handle("appbar:export");
            }
            cx.notify();
        }));

        let tab_count = self.doc_tabs.len();
        let tab_max_width = if tab_count <= 3 {
            168.0
        } else if tab_count <= 5 {
            136.0
        } else {
            (720.0 / tab_count as f32).clamp(52.0, 108.0)
        };
        let tab_label_max_width = (tab_max_width - 22.0).max(30.0);
        let mut tab_pills = Vec::with_capacity(tab_count);
        for idx in 0..tab_count {
            let is_active = idx == self.active_doc_tab;
            let tab_session = self.tab_session(idx).unwrap_or(&self.session);
            let label = tab_pill_label(tab_session);
            let title_tip = window_title(tab_session);
            let is_dirty = self.tab_is_dirty(idx);
            let feature_count = tab_session.features().len();
            let path_desc = tab_session
                .path()
                .map(str::to_owned)
                .unwrap_or_else(|| "Unsaved document".to_owned());
            let tab_handle = format!("appbar:tab:{idx}");
            let tab_handle_hover = tab_handle.clone();
            let summary_tip = format!(
                "{path_desc} · {} · {feature_count} {}",
                if is_dirty { "modified" } else { "clean" },
                if feature_count == 1 {
                    "feature"
                } else {
                    "features"
                }
            );
            let close_handle = format!("appbar:tab:close:{idx}");
            let close_handle_hover = close_handle.clone();

            let tab_button = named_command(
                tab_handle,
                "ui.switch_tab",
                json!({ "index": idx }),
                div()
                    .id(("appbar-tab", idx))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .min_w_0()
                    .max_w(px(tab_label_max_width))
                    .h(px(tab_inner_h))
                    .pl(px(if is_active { 6. } else { 8. }))
                    .pr(px(4.))
                    .overflow_hidden()
                    .text_size(px(t.text_caption))
                    .text_color(if is_active {
                        t.app_bar_ink
                    } else {
                        t.app_bar_dim
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hovered_tip = None;
                        this.ribbon_menu = None;
                        let _ = this.call("ui.switch_tab", json!({ "index": idx }), cx);
                        cx.notify();
                    }))
                    .children(is_active.then(|| {
                        div()
                            .flex_none()
                            .w(px(2.))
                            .h(px(10.))
                            .rounded_full()
                            .bg(t.accent)
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .line_height(px(t.text_caption + 3.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(label),
                    ),
            )
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .max_w(px(tab_label_max_width))
            .overflow_hidden()
            .h(px(tab_inner_h))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.set_tooltip_custom(
                        &tab_handle_hover,
                        &title_tip,
                        None,
                        &summary_tip,
                        None,
                        cx,
                    );
                } else {
                    this.clear_tooltip_for_handle(&tab_handle_hover);
                }
                cx.notify();
            }));

            let close_button = named_command(
                close_handle,
                "ui.close_tab",
                json!({ "index": idx }),
                div()
                    .id(("appbar-tab-close", idx))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(16.))
                    .mr(px(3.))
                    .rounded(px(t.radius_chip))
                    .text_color(if is_active { t.app_bar_dim } else { t.muted })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover).text_color(t.app_bar_ink))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hovered_tip = None;
                        this.ribbon_menu = None;
                        let _ = this.call("ui.close_tab", json!({ "index": idx }), cx);
                        cx.notify();
                    }))
                    .child(icon(CadioIcon::Close).size(px(11.))),
            )
            .flex()
            .flex_none()
            .items_center()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.set_tooltip_custom(
                        &close_handle_hover,
                        "Close tab",
                        None,
                        "Close this document tab",
                        None,
                        cx,
                    );
                } else {
                    this.clear_tooltip_for_handle(&close_handle_hover);
                }
                cx.notify();
            }));

            let tab_pill = div()
                .flex()
                .flex_row()
                .items_center()
                .flex_initial()
                .min_w(px(52.))
                .max_w(px(tab_max_width))
                .h(px(bar_control_h))
                .rounded(px(t.radius_control))
                .border_1()
                .border_color(if is_active { t.card_border } else { t.app_bar })
                .overflow_hidden()
                .bg(if is_active { t.app_bar_alt } else { t.app_bar })
                .hover(|style| style.bg(t.app_bar_alt))
                .child(tab_button)
                .child(close_button);
            tab_pills.push(tab_pill);
        }

        let new_tab_button = named_command(
            "appbar:new_tab",
            "ui.new_tab",
            json!({}),
            div()
                .id("appbar-new-tab")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(bar_control_h))
                .rounded(px(t.radius_control))
                .cursor_pointer()
                .hover(|style| style.bg(t.app_bar_alt))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hovered_tip = None;
                    this.ribbon_menu = None;
                    let _ = this.call("ui.new_tab", json!({}), cx);
                    cx.notify();
                }))
                .child(
                    icon(CadioIcon::Plus)
                        .size(px(13.))
                        .text_color(t.app_bar_dim),
                ),
        )
        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
            if *hovered {
                this.set_tooltip_for_command("appbar:new_tab", "ui.new_tab", None, false, cx);
            } else {
                this.clear_tooltip_for_handle("appbar:new_tab");
            }
            cx.notify();
        }));

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.gap))
            .h(px(t.app_bar_height))
            .px_2()
            .bg(t.app_bar)
            .text_color(t.app_bar_ink)
            .child(
                div()
                    .id("appbar-drag")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::start_window_move))
                    .child(brand::wordmark(t)),
            )
            .child(div().flex_none().w(px(1.)).h(px(14.)).bg(t.rule))
            .child(quick_icon_button(
                "appbar:open",
                CadioIcon::FolderOpen,
                "ui.picker",
                false,
            ))
            .child(quick_icon_button(
                "appbar:save",
                CadioIcon::Save,
                "doc.save",
                self.session.is_dirty(),
            ))
            .child(export_button)
            .child(div().flex_none().w(px(1.)).h(px(14.)).bg(t.rule))
            .child(icon_button(
                "appbar:undo",
                CadioIcon::Undo,
                Some("edit.undo"),
            ))
            .child(icon_button(
                "appbar:redo",
                CadioIcon::Redo,
                Some("doc.redo"),
            ))
            .child(div().flex_none().w(px(1.)).h(px(14.)).bg(t.rule))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .children(tab_pills)
                    .child(new_tab_button)
                    .child(
                        div()
                            .id("appbar-gap")
                            .flex_1()
                            .min_w(px(8.))
                            .h_full()
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::start_window_move)),
                    ),
            )
            .child(
                named_command(
                    "appbar:theme",
                    "ui.toggle_theme",
                    serde_json::json!({}),
                    div()
                        .id("theme-toggle")
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(bar_control_h))
                        .rounded(px(t.radius_control))
                        .hover(|style| style.bg(t.app_bar_alt))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.hovered_tip = None;
                            this.toggle_theme(window, cx);
                        }))
                        .child(
                            icon(if self.dark {
                                CadioIcon::Sun
                            } else {
                                CadioIcon::Moon
                            })
                            .size(px(15.))
                            .text_color(t.app_bar_dim),
                        ),
                )
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.set_tooltip_for_command(
                            "appbar:theme",
                            "ui.toggle_theme",
                            None,
                            false,
                            cx,
                        );
                    } else {
                        this.clear_tooltip_for_handle("appbar:theme");
                    }
                    cx.notify();
                })),
            )
            .child(
                named_command(
                    "appbar:palette",
                    "ui.palette",
                    json!({}),
                    div()
                        .id("appbar-palette")
                        .flex()
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .h(px(bar_control_h))
                        .px(px(8.))
                        .rounded_full()
                        .bg(t.app_bar_alt)
                        .border_1()
                        .border_color(t.card_border)
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ribbon_menu = None;
                            this.hovered_tip = None;
                            this.run_command("ui.palette", cx);
                        }))
                        .child(icon(CadioIcon::Search).xsmall().text_color(t.app_bar_dim))
                        .child(
                            div()
                                .whitespace_nowrap()
                                .text_size(px(t.text_caption))
                                .text_color(t.app_bar_dim)
                                .child("Search commands…"),
                        )
                        .child(
                            div()
                                .px(px(5.))
                                .py(px(1.))
                                .rounded(px(t.radius_chip))
                                .bg(t.app_bar)
                                .border_1()
                                .border_color(t.card_border)
                                .text_size(px(t.text_micro))
                                .text_color(t.app_bar_dim)
                                .whitespace_nowrap()
                                .child("Ctrl+K"),
                        ),
                )
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.set_tooltip_for_command(
                            "appbar:palette",
                            "ui.palette",
                            None,
                            false,
                            cx,
                        );
                    } else {
                        this.clear_tooltip_for_handle("appbar:palette");
                    }
                    cx.notify();
                })),
            )
    }

    /// Whether the camera matches a canonical named view within tolerance.
    fn is_active_named_view(&self, named_view: cadio_viewer::NamedView) -> bool {
        let camera = self.session.view().camera();
        let mut target = CameraState::default();
        target.set_named_view(named_view);
        let diff = (camera.yaw() - target.yaw()).rem_euclid(std::f32::consts::TAU);
        let yaw_delta = diff.min(std::f32::consts::TAU - diff);
        yaw_delta < 1e-3 && (camera.pitch() - target.pitch()).abs() < 1e-3
    }

    /// Whether a tile's preset or toggle is the state the session is already in, so
    /// the ribbon can show which choice is current instead of offering equal buttons.
    fn is_current(&self, id: &str, value: &str) -> bool {
        match id {
            "view.style" => self.session.view().display().label() == value,
            "view.material" => self.session.view().material().label() == value,
            "view.toggle_grid" => self.session.view().grid(),
            "view.projection" => {
                self.session.view().camera().projection() == Projection::Orthographic
            }
            "view.section" => self.session.view().section().enabled,
            "view.explode" => self.explode_open || self.session.view().explode() > 0.0,
            "view.named" => match value {
                "front" => self.is_active_named_view(cadio_viewer::NamedView::Front),
                "top" => self.is_active_named_view(cadio_viewer::NamedView::Top),
                "right" => self.is_active_named_view(cadio_viewer::NamedView::Right),
                "iso" => self.is_active_named_view(cadio_viewer::NamedView::Iso),
                _ => false,
            },
            "select.filter" => matches!(
                (self.session.view().selection().filter(), value),
                (PickFilter::Both, "both")
                    | (PickFilter::Faces, "faces")
                    | (PickFilter::Edges, "edges")
            ),
            "sketch.begin" => self.sketch.is_some(),
            "ui.drawing_view" => self.drawing_view_open,
            "ui.toggle_measure" => self.measure_open,
            "ui.toggle_bom" => self.bom_open,
            "ui.toggle_diff" => self.diff_open,
            "ui.toggle_text" => self.text_open,
            "ui.toggle_agent" => self.agent_open,
            _ => false,
        }
    }

    // ---- ribbon ----------------------------------------------------------

    fn ribbon(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        ribbon::render(self, t, cx)
    }

    fn pan_drawing_to(&mut self, pt: [f32; 2], cx: &mut Context<Self>) {
        if let Some(prev) = self.drawing_view_state.drag_last {
            self.drawing_view_state
                .pan_by(pt[0] - prev[0], pt[1] - prev[1]);
            self.drawing_view_state.drag_last = Some(pt);
            cx.notify();
        }
    }

    /// Where this document's resolved drawing sheet writes out: beside the document, named after
    /// it. A document with no folder yet answers `None`, and the surface says so.
    fn sheet_export_path(&self) -> Option<String> {
        let path = std::path::Path::new(self.session.path()?);
        let stem = path.file_stem()?.to_string_lossy();
        let name = format!("{stem}_sheet.pdf");
        let target = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(name),
            _ => std::path::PathBuf::from(name),
        };
        Some(target.display().to_string())
    }

    fn drawing_view_element(
        &self,
        t: &Tokens,
        drawing: &cadio_kernel::hlr::EngineeringDrawing,
        resolved: Option<&cadio_kernel::hlr::ResolvedSheet>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        use std::rc::Rc;

        let actions = drawing_view::DrawingViewActions {
            on_zoom_in: Rc::new(|this, _| this.drawing_view_state.zoom_in()),
            on_zoom_out: Rc::new(|this, _| this.drawing_view_state.zoom_out()),
            on_zoom_fit: Rc::new(|this, _| this.drawing_view_state.reset_view()),
            on_toggle_section: Rc::new(|this, _| this.drawing_view_state.toggle_section()),
            on_scroll_zoom: Rc::new(|this, factor, _| this.drawing_view_state.zoom_by(factor)),
            on_pan_start: Rc::new(|this, pt, _| this.drawing_view_state.drag_last = Some(pt)),
            on_pan_move: Rc::new(|this, pt, cx| this.pan_drawing_to(pt, cx)),
            on_pan_end: Rc::new(|this, _| this.drawing_view_state.drag_last = None),
            on_close: Rc::new(|this, cx| {
                let _ = this.call("ui.drawing_view", json!({ "open": false }), cx);
            }),
        };
        let refusal = self.drawing_view_state.refusal().map(str::to_owned);
        let export_path = self.sheet_export_path();
        drawing_view::render_drawing_view(
            &self.drawing_view_state,
            drawing,
            resolved,
            refusal,
            export_path,
            t,
            actions,
            cx,
        )
    }

    /// The one body the selection addresses, if it addresses exactly one.
    pub fn selected_feature(&self) -> Option<&Feature> {
        let picks = self.session.view().selection().picks();
        let first = picks.first()?;
        if picks
            .iter()
            .any(|pick| pick.entity.to_string() != first.entity.to_string())
        {
            return None;
        }
        let id = first.entity.to_string();
        self.session
            .features()
            .iter()
            .find(|feature| feature.id == id)
    }

    /// Whether this is a document nobody has done anything to: no bodies, no
    /// program, no path, nothing unsaved. An empty *saved* document is not new.
    pub fn is_new_document(&self) -> bool {
        self.session.features().is_empty()
            && self.session.program().is_empty()
            && self.session.path().is_none()
            && !self.session.is_dirty()
            && self.session.pending().is_none()
    }

    /// How many segments of the outline being drawn bulge, for a test to read.
    pub fn sketch_arcs(&self) -> usize {
        self.sketch
            .as_ref()
            .map(|sketch| sketch.arcs.len())
            .unwrap_or(0)
    }

    /// How many points the outline being drawn has, for a test to read.
    pub fn sketch_points(&self) -> usize {
        self.sketch
            .as_ref()
            .map(|sketch| sketch.points.len())
            .unwrap_or(0)
    }

    pub fn sketch_grid_snap(&self) -> bool {
        self.sketch
            .as_ref()
            .map(|sketch| sketch.grid_snap)
            .unwrap_or(self.sketch_grid_snap)
    }

    pub fn sketch_auto_constrain(&self) -> bool {
        self.sketch
            .as_ref()
            .map(|sketch| sketch.auto_constrain)
            .unwrap_or(self.sketch_auto_constrain)
    }

    pub fn set_sketch_auto_constrain(&mut self, enabled: bool) {
        self.sketch_auto_constrain = enabled;
        if let Some(sketch) = self.sketch.as_mut() {
            sketch.auto_constrain = enabled;
        }
    }

    pub fn sketch_cursor(&self) -> Option<cadio_model::Point2> {
        self.sketch.as_ref().and_then(|sketch| sketch.cursor)
    }

    pub fn sketch_snap(&self) -> Option<SketchSnapKind> {
        self.sketch.as_ref().and_then(|sketch| sketch.snap)
    }

    /// The live inference cue under the cursor, as one stable word.
    pub fn sketch_snap_preview(&self) -> Option<&'static str> {
        self.sketch.as_ref().and_then(Sketch::snap_preview)
    }

    pub fn sketch_tool(&self) -> Option<SketchTool> {
        self.sketch.as_ref().map(|sketch| sketch.tool)
    }

    pub fn sketch_typed(&self) -> Option<&str> {
        self.sketch.as_ref().map(|sketch| sketch.typed.as_str())
    }

    pub fn sketch_plane(&self) -> Option<&str> {
        self.sketch
            .as_ref()
            .map(|sketch| sketch.plane_name.as_str())
    }

    pub fn sketch_at(&self) -> Option<f64> {
        self.sketch.as_ref().map(|sketch| sketch.plane_offset)
    }

    pub fn sketch_edit_target(&self) -> Option<&str> {
        self.sketch
            .as_ref()
            .and_then(|sketch| sketch.edit_target.as_ref().map(|t| t.id.as_str()))
    }

    pub fn sketch_constraint_status(&self) -> Option<String> {
        self.sketch.as_ref().map(Sketch::constraint_status_text)
    }

    pub fn sketch_dof(&self) -> Option<usize> {
        self.sketch.as_ref().map(|sketch| sketch.solve_report.dof)
    }

    /// The sketch's constraint state as a stable word, so a person, a test and an agent all read
    /// the same thing off the inspector.
    pub fn sketch_constraint_state(&self) -> Option<&'static str> {
        let sketch = self.sketch.as_ref()?;
        Some(match sketch.solve_report.status {
            ConstraintStatus::UnderConstrained(_) => "under_constrained",
            ConstraintStatus::FullyConstrained => "fully_constrained",
            ConstraintStatus::OverConstrained => "over_constrained",
        })
    }

    pub fn sketch_constraints_count(&self) -> usize {
        self.sketch
            .as_ref()
            .map(|sketch| sketch.constraints.len())
            .unwrap_or(0)
    }

    pub fn sketch_construction_mode(&self) -> bool {
        self.sketch
            .as_ref()
            .is_some_and(|sketch| sketch.construction_mode)
    }

    pub fn sketch_construction_count(&self) -> usize {
        self.sketch
            .as_ref()
            .map(|sketch| sketch.construction_lines.len())
            .unwrap_or(0)
    }

    pub fn sketch_projected_count(&self) -> usize {
        self.sketch
            .as_ref()
            .map(|sketch| sketch.projected_edges.len())
            .unwrap_or(0)
    }

    pub fn sketch_point_at(&self, index: usize) -> Option<cadio_model::Point2> {
        self.sketch
            .as_ref()
            .and_then(|sketch| sketch.points.get(index).copied())
    }

    pub fn sketch_hud_summary(&self) -> Option<String> {
        let sketch = self.sketch.as_ref()?;
        let plane = sketch.plane_name.to_ascii_uppercase();
        let unit = self.session.unit().as_str();
        let auto_badge = if sketch.auto_constrain {
            "[AUTO]"
        } else {
            "[AUTO:OFF]"
        };
        let Some(cursor) = sketch.cursor else {
            return Some(format!("{plane} (--, --) {unit} · {auto_badge}"));
        };
        let mut text = format!(
            "{plane} ({:.2}, {:.2}) {unit}",
            clean_sketch_zero(cursor.x),
            clean_sketch_zero(cursor.y)
        );
        if let Some(prev) = sketch.points.last().copied() {
            let dx = cursor.x - prev.x;
            let dy = cursor.y - prev.y;
            let len = dx.hypot(dy);
            let angle = clean_sketch_zero(dy.atan2(dx).to_degrees());
            text.push_str(&format!(" · L={len:.2} {unit} · θ={angle:.0}°"));
        }
        if let Some(snap) = sketch.snap {
            text.push_str(&format!(" · [{}]", snap_badge(snap)));
        }
        text.push_str(&format!(" · {auto_badge}"));
        Some(text)
    }

    /// The live constraint state and DOF, in the words the inspector uses.
    pub fn sketch_dof_summary(&self) -> Option<String> {
        let sketch = self.sketch.as_ref()?;
        let state = self.sketch_constraint_state()?;
        Some(format!("{} · DOF {}", state, sketch.solve_report.dof))
    }

    /// What the task card has to say: the reason a feature being built was
    /// refused, or the reason the last command was. The status bar carries the
    /// same words; the card carries them where the buttons are, because a refusal
    /// a person has to look elsewhere for is a refusal they will retry blindly.
    pub fn task_message(&self) -> Option<String> {
        if let Some(error) = self
            .session
            .pending()
            .and_then(|pending| pending.error.clone())
        {
            return Some(error);
        }
        match &self.last_outcome {
            Some(Outcome::Refused(text)) => Some(text.clone()),
            _ => None,
        }
    }

    /// The hairline between a dock and the canvas. Dragging it resizes the dock.
    fn splitter(&self, t: &Tokens, dock: Dock, cx: &mut Context<Self>) -> impl IntoElement {
        let name = match dock {
            Dock::Browser => "split:browser",
            Dock::Properties => "split:properties",
        };
        let active = self.split.is_some_and(|split| split.dock == dock);
        named_div(
            name,
            div()
                .flex()
                .justify_center()
                .w(px(5.))
                .h_full()
                .bg(t.card)
                .cursor_ew_resize()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event, window, cx| {
                        this.begin_split(dock, event, window, cx)
                    }),
                )
                .child(
                    div()
                        .w(px(1.))
                        .h_full()
                        .bg(if active { t.accent } else { t.card_border }),
                ),
        )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Dropped after the element tree is built, because locals drop after the tail expression:
        // this is the cost of one whole render pass, layout excluded.
        // A request that arrived on the channel is answered here, on the thread that owns the
        // document, with the controls this frame published.
        crate::trace::frame_gap();
        self.pump_agent(cx);
        self.pump_rebuild(cx);
        if self.agent_link.is_none() && self.listen_at_startup {
            // A launch that asked for the channel opens it on its first frame, before it can answer
            // anything: a client that connects early gets a socket that is already there.
            self.listen_at_startup = false;
            self.session.request_agent(true);
        }
        let sweep_playing = self
            .kinematic_sweep
            .as_ref()
            .is_some_and(|sweep| sweep.playing && !sweep.outcome.waypoints.is_empty());
        if sweep_playing
            && let Some(sweep) = self.kinematic_sweep.as_mut()
            && sweep.last_tick.elapsed() >= std::time::Duration::from_millis(250)
        {
            let next = (sweep.active_index + 1) % sweep.outcome.waypoints.len();
            sweep.last_tick = std::time::Instant::now();
            self.set_kinematic_sweep_index(next);
        }
        if self.frame_pump
            && (self.agent_link.is_some() || self.rebuild_scheduler.is_active() || sweep_playing)
        {
            // The channel's thread cannot paint, and an idle window paints only when something asks
            // it to — so while a client may be there, the next frame is asked for through the frame
            // scheduler rather than `notify` (a notify from inside a render is a loop that starves the
            // event queue; this is paced).
            window.request_animation_frame();
        }
        let _render = crate::trace::Guard::new(crate::trace::start(), "render");
        // One viewport for both paths: the session camera projects with the size the window
        // painted, so a pointer means the same pixel to the CPU picker and to the GPU pass.
        let (width, height) = self.painted.get();
        // The camera's viewport follows the painted size whenever the two differ — not only when the
        // *reported* size changes. Anything that hands the session a fresh `ViewState` (opening or
        // creating a document does) puts the viewport back to 0x0, and a guard keyed on `reported` then
        // never restores it: `view_projection` declines a viewport it cannot use, `gpu_frame` answers
        // nothing, and the window keeps the *previous* picture while the canvas paints the new body's
        // overlays at the painted size. That is a patchwork of wedges, and a resize — which is what
        // tiling the window does — was the only thing that repaired it.
        if width >= 8.0 && height >= 8.0 {
            let current = self.session.view().viewport();
            if current.width != width || current.height != height {
                self.reported = Some((width, height));
                self.session.view_mut().set_viewport(width, height);
            }
        }
        if !self.drawing_view_open {
            self.render_gpu(window, cx);
        }
        self.apply_document_layout();
        // The platform title bar, not only the tab inside the window: a person
        // reads the task switcher too.
        let title = window_title(&self.session);
        if title != self.shown_title {
            window.set_window_title(&title);
            self.shown_title = title;
        }
        self.sync_contextual_tab();
        // Last frame's bounds of the document tab and menu anchors, before this
        // frame's handles are cleared: menus hang from the controls that opened them.
        let snapshot_before_frame = handles::snapshot(cx);
        let active_tab_handle = format!("appbar:tab:{}", self.active_doc_tab);
        let document_anchor = snapshot_before_frame
            .iter()
            .find(|handle| handle.name == active_tab_handle)
            .or_else(|| {
                snapshot_before_frame
                    .iter()
                    .find(|handle| handle.name == "appbar:tab:0")
            })
            .cloned();
        let export_anchor = snapshot_before_frame
            .iter()
            .find(|handle| handle.name == "appbar:export")
            .cloned();
        let boolean_anchor = snapshot_before_frame
            .iter()
            .find(|handle| handle.name == "toolbar:dropdown:boolean")
            .cloned();
        handles::begin_frame(cx);
        let t = theme::tokens(self.dark);

        // The paint pass measured the viewport on the previous frame. Adopt it
        // before building this one, so the first frame is framed correctly.
        let (width, height) = self.painted.get();
        if width > 0.0 && height > 0.0 {
            self.session.view_mut().set_viewport(width, height);
            let size = (width, height);
            let stale = self.fitted.is_some_and(|fitted| fitted != size);
            if (self.needs_fit || stale)
                && let Some(bounds) = self.session.scene_bounds()
            {
                self.session
                    .view_mut()
                    .camera_mut()
                    .fit(bounds, cadio_viewer::Viewport::new(width, height));
                self.needs_fit = false;
                self.fitted = Some(size);
            }
        }
        let drawing_snapshot = if self.drawing_view_open {
            Some(
                self.drawing_view_state
                    .drawing_for_session(&self.session)
                    .clone(),
            )
        } else {
            None
        };
        // A production sheet is resolved for this frame only, so the shell borrows it rather than
        // holding a second copy beside the state's own cache.
        // Boxed: a resolved sheet is a large value and this frame is one deep in the paint path,
        // so the snapshot is kept behind one pointer rather than in the frame itself.
        let resolved_snapshot = if self.drawing_view_open {
            self.drawing_view_state
                .resolved_sheet(&self.session)
                .cloned()
                .map(Box::new)
        } else {
            None
        };

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(t.viewport)
            .text_color(t.ink)
            .track_focus(&self.focus)
            .child(self.app_bar(&t, cx))
            .child(self.ribbon(&t, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(self.browser(&t, cx))
                    .child(self.splitter(&t, Dock::Browser, cx))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_stretch()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .child(div().flex().flex_1().min_w_0().min_h_0().child(
                                if let Some(drawing) = drawing_snapshot.as_ref() {
                                    self.drawing_view_element(
                                        &t,
                                        drawing,
                                        resolved_snapshot.as_deref(),
                                        cx,
                                    )
                                    .into_any_element()
                                } else {
                                    self.viewport(&t, window, cx).into_any_element()
                                },
                            ))
                            .children(
                                self.right_dock_split
                                    .then(|| self.text_pane(&t, cx))
                                    .flatten(),
                            )
                            .children(self.bom_pane(&t, cx))
                            .children(self.agent_pane(&t, cx))
                            .children(self.design_pane(&t, cx))
                            .children(self.diff_pane(&t, cx)),
                    )
                    .child(self.splitter(&t, Dock::Properties, cx))
                    .child(self.properties(&t, window, cx)),
            )
            .child(self.history(&t, cx))
            .child(self.status_bar(&t, cx))
            .children(self.confirm_bar(&t, cx))
            .children(self.switcher_menu(&t, document_anchor.as_ref(), cx))
            .children(self.tree_menu_overlay(&t, f32::from(window.viewport_size().height), cx))
            .children(self.viewport_menu_overlay(&t, window.viewport_size(), cx))
            .children(self.ribbon_menu.and_then(|menu| {
                ribbon::render_menu_overlay(
                    self,
                    menu,
                    &t,
                    window.viewport_size(),
                    export_anchor.as_ref(),
                    boolean_anchor.as_ref(),
                    cx,
                )
            }))
            .children(self.render_tooltip_overlay(&t, window.viewport_size()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let cleared_tree = this.tree_menu.take().is_some();
                    let cleared_view = this.viewport_menu.take().is_some();
                    let cleared_inline = this.gizmo_inline.take().is_some();
                    let cleared_ribbon = this.ribbon_menu.take().is_some();
                    if cleared_tree || cleared_view || cleared_inline || cleared_ribbon {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    let cleared_tree = this.tree_menu.take().is_some();
                    let cleared_view = this.viewport_menu.take().is_some();
                    let cleared_inline = this.gizmo_inline.take().is_some();
                    let cleared_ribbon = this.ribbon_menu.take().is_some();
                    if cleared_tree || cleared_view || cleared_inline || cleared_ribbon {
                        cx.notify();
                    }
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                // The picker and the text pane own the keyboard while they are
                // open: otherwise typing "box" would run every command those
                // letters are bound to.
                if this.picker.is_some() {
                    this.picker_key(event, cx);
                    return;
                }
                if this.switcher {
                    this.switcher_key(event, cx);
                    return;
                }
                if this.ribbon_menu.is_some() && event.keystroke.key == "escape" {
                    this.ribbon_menu = None;
                    cx.notify();
                    return;
                }
                if this.text_open {
                    this.text_key(event, cx);
                    return;
                }
                // An active sketch handles Escape, Enter, Backspace, and numeric input.
                if this.handle_sketch_key_down(event, cx) {
                    return;
                }
                if this.gizmo_inline.is_some() {
                    this.gizmo_inline_key(event, cx);
                    cx.stop_propagation();
                    return;
                }
                if this.session.pending().is_none()
                    && let Some(text_key) = this
                        .task
                        .as_ref()
                        .and_then(|task| task.focused_text.clone())
                {
                    match event.keystroke.key.as_str() {
                        "backspace" => {
                            let mut value = this.task_text_value(&text_key);
                            value.pop();
                            let _ = this.call(
                                "ui.task_param",
                                json!({ "key": text_key, "value": value }),
                                cx,
                            );
                        }
                        "escape" => this.handle_task_text_escape(cx),
                        "enter" | "return" => {
                            let _ = this.call("ui.task_commit", json!({}), cx);
                        }
                        _ => {
                            if let Some(text) = event.keystroke.key_char.as_deref()
                                && !text.is_empty()
                                && text.chars().all(|ch| !ch.is_control())
                                && !event.keystroke.modifiers.control
                                && !event.keystroke.modifiers.platform
                                && !event.keystroke.modifiers.alt
                            {
                                this.append_task_text(&text_key, text, cx);
                            }
                        }
                    }
                    cx.notify();
                    return;
                }
                if this.config_draft.is_some() {
                    this.config_draft_key(event, cx);
                    return;
                }
                if this
                    .mirror_task
                    .as_ref()
                    .is_some_and(|m| m.typing.is_some())
                {
                    this.mirror_task_key(event, cx);
                    return;
                }
                if this
                    .pattern_task
                    .as_ref()
                    .is_some_and(|p| p.typing.is_some())
                {
                    this.pattern_task_key(event, cx);
                    return;
                }
                if this
                    .chamfer_task
                    .as_ref()
                    .is_some_and(|c| c.typing.is_some())
                {
                    this.chamfer_task_key(event, cx);
                    return;
                }
                if this.draft_task.as_ref().is_some_and(|d| d.typing.is_some()) {
                    this.draft_task_key(event, cx);
                    return;
                }
                if this
                    .push_pull_task
                    .as_ref()
                    .is_some_and(|p| p.typing.is_some())
                {
                    this.push_pull_task_key(event, cx);
                    return;
                }
                if this.editing_doc_param.is_some() {
                    this.doc_param_key(event, cx);
                    return;
                }
                if (this.mate_wizard.is_some()
                    || this.mirror_task.is_some()
                    || this.pattern_task.is_some()
                    || this.chamfer_task.is_some()
                    || this.draft_task.is_some()
                    || this.loft_task.is_some()
                    || this.push_pull_task.is_some())
                    && event.keystroke.key == "escape"
                {
                    let _ = this.call("ui.escape", json!({}), cx);
                    cx.notify();
                    return;
                }
                if (this.mate_dof_drag.is_some()
                    || this.mate_preview.is_some()
                    || this.kinematic_sweep.is_some())
                    && event.keystroke.key == "escape"
                {
                    this.clear_mate_preview();
                    this.clear_kinematic_sweep();
                    cx.notify();
                    return;
                }
                // A chosen row owns the numbers: a pending feature's rows while one
                // is being built, a selected body's rows after it has landed.
                if this.focused_param.is_some() {
                    this.param_key(event, cx);
                }
            }))
            .on_mouse_move(cx.listener(Self::pointer_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::pointer_up))
            .on_action(
                cx.listener(|this, action: &crate::actions::RunCommand, window, cx| {
                    // A picker is a text field first: a bound key is a character,
                    // and escape is the only command it answers.
                    if this.switcher {
                        // A menu swallows the keyboard: escape closes it, enter runs
                        // the marked row, and a bound key is not a shortcut here.
                        match this
                            .registry
                            .get(&action.id)
                            .and_then(|command| command.shortcut)
                        {
                            Some("escape") => this.switcher = false,
                            Some("enter") => this.switcher_activate(cx),
                            _ => {}
                        }
                        cx.notify();
                        return;
                    }
                    if this.ribbon_menu.is_some()
                        && this
                            .registry
                            .get(&action.id)
                            .and_then(|command| command.shortcut)
                            == Some("escape")
                    {
                        this.ribbon_menu = None;
                        cx.notify();
                        return;
                    }
                    // An active sketch intercepts Escape (clears typed first), Enter, and `x` when typing.
                    if this.sketch.is_some()
                        && let Some(shortcut) = this
                            .registry
                            .get(&action.id)
                            .and_then(|command| command.shortcut)
                        && this.handle_sketch_action(shortcut, cx)
                    {
                        return;
                    }
                    if this.picker.is_some() {
                        // A picker is a text field: a bound key is a character, the
                        // way it is in the text pane, and escape is the one command
                        // it answers.
                        match this
                            .registry
                            .get(&action.id)
                            .and_then(|command| command.shortcut)
                        {
                            Some("escape") => this.picker = None,
                            Some("enter") => this.picker_open_selected(cx),
                            Some(key) if key.chars().count() == 1 => this.picker_push(key),
                            _ => {}
                        }
                        cx.notify();
                        return;
                    }
                    // A row being typed into owns the keyboard: a digit or an enter
                    // is text, not a command. Otherwise typing 25 into a dimension
                    // would also fire every shortcut those keys happen to hold.
                    // While the text pane is open a bound key is text, not a
                    // command. The binding table is what turns it back into a
                    // character, which is the price of using the same keyboard for
                    // a command surface and a text field.
                    if this.config_draft.is_some() {
                        match action.id.as_str() {
                            "ui.escape" => {
                                this.config_draft = None;
                            }
                            "doc.commit_body" | "doc.load_text" => {
                                let _ = this.call("ui.config_draft", json!({ "commit": true }), cx);
                            }
                            _ => match this
                                .registry
                                .get(&action.id)
                                .and_then(|command| command.shortcut)
                            {
                                Some("enter") => {
                                    let _ =
                                        this.call("ui.config_draft", json!({ "commit": true }), cx);
                                }
                                Some(key) if key.chars().count() == 1 => {
                                    if let Some(buf) = this.config_draft.as_mut() {
                                        buf.push_str(key);
                                    }
                                }
                                _ => {}
                            },
                        }
                        cx.notify();
                        return;
                    }
                    if this
                        .mirror_task
                        .as_ref()
                        .is_some_and(|m| m.typing.is_some())
                    {
                        match action.id.as_str() {
                            "ui.escape" => {
                                if let Some(m) = this.mirror_task.as_mut() {
                                    m.typing = None;
                                }
                            }
                            "doc.commit_body" | "doc.load_text" => {
                                this.commit_mirror_typing(cx);
                            }
                            _ => match this
                                .registry
                                .get(&action.id)
                                .and_then(|command| command.shortcut)
                            {
                                Some("enter") => this.commit_mirror_typing(cx),
                                Some(key) if key.chars().count() == 1 => {
                                    if let Some(m) = this.mirror_task.as_mut()
                                        && let Some(buf) = m.typing.as_mut()
                                    {
                                        buf.push_str(key);
                                    }
                                }
                                _ => {}
                            },
                        }
                        cx.notify();
                        return;
                    }
                    if this
                        .pattern_task
                        .as_ref()
                        .is_some_and(|p| p.typing.is_some())
                    {
                        match action.id.as_str() {
                            "ui.escape" => {
                                if let Some(p) = this.pattern_task.as_mut() {
                                    p.typing = None;
                                }
                            }
                            "doc.commit_body" | "doc.load_text" => {
                                this.commit_pattern_typing(cx);
                            }
                            _ => match this
                                .registry
                                .get(&action.id)
                                .and_then(|command| command.shortcut)
                            {
                                Some("enter") => this.commit_pattern_typing(cx),
                                Some(key) if key.chars().count() == 1 => {
                                    if let Some(p) = this.pattern_task.as_mut()
                                        && let Some((_, buf)) = p.typing.as_mut()
                                    {
                                        buf.push_str(key);
                                    }
                                }
                                _ => {}
                            },
                        }
                        cx.notify();
                        return;
                    }
                    if this
                        .chamfer_task
                        .as_ref()
                        .is_some_and(|c| c.typing.is_some())
                    {
                        match action.id.as_str() {
                            "ui.escape" => {
                                if let Some(c) = this.chamfer_task.as_mut() {
                                    c.typing = None;
                                }
                            }
                            "doc.commit_body" | "doc.load_text" => {
                                this.commit_chamfer_typing(cx);
                            }
                            _ => match this
                                .registry
                                .get(&action.id)
                                .and_then(|command| command.shortcut)
                            {
                                Some("enter") => this.commit_chamfer_typing(cx),
                                Some(key) if key.chars().count() == 1 => {
                                    if let Some(c) = this.chamfer_task.as_mut()
                                        && let Some(buf) = c.typing.as_mut()
                                    {
                                        buf.push_str(key);
                                    }
                                }
                                _ => {}
                            },
                        }
                        cx.notify();
                        return;
                    }
                    if this.draft_task.as_ref().is_some_and(|d| d.typing.is_some()) {
                        match action.id.as_str() {
                            "ui.escape" => {
                                if let Some(d) = this.draft_task.as_mut() {
                                    d.typing = None;
                                }
                            }
                            "doc.commit_body" | "doc.load_text" => {
                                this.commit_draft_typing(cx);
                            }
                            _ => match this
                                .registry
                                .get(&action.id)
                                .and_then(|command| command.shortcut)
                            {
                                Some("enter") => this.commit_draft_typing(cx),
                                Some(key) if key.chars().count() == 1 => {
                                    if let Some(d) = this.draft_task.as_mut()
                                        && let Some(buf) = d.typing.as_mut()
                                    {
                                        buf.push_str(key);
                                    }
                                }
                                _ => {}
                            },
                        }
                        cx.notify();
                        return;
                    }
                    if this
                        .push_pull_task
                        .as_ref()
                        .is_some_and(|p| p.typing.is_some())
                    {
                        match action.id.as_str() {
                            "ui.escape" => {
                                if let Some(p) = this.push_pull_task.as_mut() {
                                    p.typing = None;
                                }
                            }
                            "doc.commit_body" | "doc.load_text" => {
                                this.commit_push_pull_typing(cx);
                            }
                            _ => match this
                                .registry
                                .get(&action.id)
                                .and_then(|command| command.shortcut)
                            {
                                Some("enter") => this.commit_push_pull_typing(cx),
                                Some(key) if key.chars().count() == 1 => {
                                    if let Some(p) = this.push_pull_task.as_mut()
                                        && let Some((_, buf)) = p.typing.as_mut()
                                    {
                                        buf.push_str(key);
                                    }
                                }
                                _ => {}
                            },
                        }
                        cx.notify();
                        return;
                    }
                    if this.editing_doc_param.is_some() {
                        match action.id.as_str() {
                            "ui.escape" => {
                                this.editing_doc_param = None;
                            }
                            "doc.commit_body" | "doc.load_text" => {
                                if let Some((name, expr)) = this.editing_doc_param.take() {
                                    this.commit_doc_param_edit(&name, &expr, cx);
                                }
                            }
                            _ => match this
                                .registry
                                .get(&action.id)
                                .and_then(|command| command.shortcut)
                            {
                                Some("enter") => {
                                    if let Some((name, expr)) = this.editing_doc_param.take() {
                                        this.commit_doc_param_edit(&name, &expr, cx);
                                    }
                                }
                                Some(key) if key.chars().count() == 1 => {
                                    if let Some((_, buf)) = this.editing_doc_param.as_mut() {
                                        buf.push_str(key);
                                    }
                                }
                                _ => {}
                            },
                        }
                        cx.notify();
                        return;
                    }
                    if (this.mate_wizard.is_some()
                        || this.mirror_task.is_some()
                        || this.pattern_task.is_some()
                        || this.chamfer_task.is_some()
                        || this.draft_task.is_some()
                        || this.loft_task.is_some()
                        || this.push_pull_task.is_some())
                        && action.id == "ui.escape"
                    {
                        let _ = this.call("ui.escape", json!({}), cx);
                        cx.notify();
                        return;
                    }
                    if (this.mate_dof_drag.is_some()
                        || this.mate_preview.is_some()
                        || this.kinematic_sweep.is_some())
                        && action.id == "ui.escape"
                    {
                        this.clear_mate_preview();
                        this.clear_kinematic_sweep();
                        cx.notify();
                        return;
                    }
                    if this.source_edit.is_some() || this.rust_scrub.is_some() {
                        match action.id.as_str() {
                            "doc.commit_body" | "doc.load_text" => {
                                let _ = this.call("ui.source_scrub", json!({ "commit": true }), cx);
                            }
                            "ui.escape" => {
                                let _ = this.call("ui.source_scrub_cancel", json!({}), cx);
                            }
                            "ui.toggle_text" => {
                                let _ = this.call("ui.toggle_text", json!({}), cx);
                            }
                            _ => match this
                                .registry
                                .get(&action.id)
                                .and_then(|command| command.shortcut)
                            {
                                Some("enter") => {
                                    let _ =
                                        this.call("ui.source_scrub", json!({ "commit": true }), cx);
                                }
                                Some(key) if key.chars().count() == 1 => {
                                    this.append_source_literal_char(key);
                                }
                                _ => {}
                            },
                        }
                        cx.notify();
                        return;
                    }
                    if this.text_open && action.id == "ui.escape" {
                        let _ = this.call("ui.escape", json!({}), cx);
                        cx.notify();
                        return;
                    }
                    if this.text_open && action.id == "doc.load_text" {
                        if this.source_mode == crate::session::builtin::SourceMode::Rust
                            && this.rust_editing
                        {
                            let source = this.rust_edit_buffer.clone();
                            let _ =
                                this.call("doc.apply_rust_dsl", json!({ "source": source }), cx);
                        } else {
                            let _ = this.call("doc.load_text", json!({}), cx);
                        }
                        cx.notify();
                        return;
                    }
                    if this.text_open
                        && action.id != "ui.toggle_text"
                        && action.id != "ui.source_mode"
                        && action.id != "ui.right_dock_split"
                        && action.id != "ui.metrics_toggle"
                    {
                        if this.source_mode == crate::session::builtin::SourceMode::Program {
                            match this
                                .registry
                                .get(&action.id)
                                .and_then(|command| command.shortcut)
                            {
                                Some("enter") => {
                                    this.text_buffer.push('\n');
                                    this.text_dirty = true;
                                }
                                Some(key) if key.chars().count() == 1 => {
                                    this.text_buffer.push_str(key);
                                    this.text_dirty = true;
                                }
                                _ => {}
                            }
                            cx.notify();
                        } else if this.source_mode == crate::session::builtin::SourceMode::Rust
                            && this.rust_editing
                        {
                            match this
                                .registry
                                .get(&action.id)
                                .and_then(|command| command.shortcut)
                            {
                                Some("enter") => {
                                    this.rust_insert_newline();
                                }
                                Some("tab") => {
                                    this.rust_insert_tab();
                                }
                                Some("shift-delete") => {
                                    this.rust_delete();
                                }
                                Some(key) if key.chars().count() == 1 => {
                                    this.rust_insert_str(key);
                                }
                                _ => {}
                            }
                            cx.notify();
                        }
                        return;
                    }
                    if this.gizmo_inline.is_some() {
                        match action.id.as_str() {
                            "doc.commit_body" => this.commit_gizmo_inline(cx),
                            "ui.escape" | "doc.cancel_body" => {
                                this.gizmo_inline = None;
                            }
                            _ => {}
                        }
                        cx.notify();
                        return;
                    }
                    if this.session.pending().is_none()
                        && let Some(text_key) = this
                            .task
                            .as_ref()
                            .and_then(|task| task.focused_text.clone())
                    {
                        match action.id.as_str() {
                            "doc.commit_body" => {
                                let _ = this.call("ui.task_commit", json!({}), cx);
                            }
                            "ui.escape" => this.handle_task_text_escape(cx),
                            _ => {
                                if let Some(key) = this
                                    .registry
                                    .get(&action.id)
                                    .and_then(|command| command.shortcut)
                                    && key.chars().count() == 1
                                {
                                    this.append_task_text(&text_key, key, cx);
                                }
                            }
                        }
                        cx.notify();
                        return;
                    }
                    if let Some((row, _)) = this.typed.clone() {
                        match action.id.as_str() {
                            "doc.commit_body" => this.commit_typed(&row, cx),
                            "ui.escape" | "doc.cancel_body" => this.typed = None,
                            _ => {}
                        }
                        cx.notify();
                        return;
                    }
                    if this.session.pending().is_none()
                        && this.task.is_some()
                        && action.id == "doc.commit_body"
                    {
                        let _ = this.call("ui.task_commit", json!({}), cx);
                        cx.notify();
                        return;
                    }
                    let id = action.id.clone();
                    let before = this.text_open;
                    let _ = this.call(&id, json!({}), cx);
                    // The pane is text, not an editable widget: the window keeps
                    // its one focus and the root turns keys into characters while
                    // the pane is open. Moving focus to a handle the pane does not
                    // track would swallow the keyboard instead.
                    if this.text_open != before {
                        window.focus(&this.focus, cx);
                    }
                    cx.notify();
                }),
            )
    }
}

fn first_task_number_row(fields: &[params::TaskField]) -> Option<ParamRow> {
    fields.iter().find_map(|field| match &field.kind {
        params::TaskFieldKind::Number { row, .. } => Some(row.clone()),
        _ => None,
    })
}

fn command_runs_immediately(command: &crate::session::Command) -> bool {
    if !command.requires_params() {
        return true;
    }
    let Some(sel_key) = command.selection_param else {
        return false;
    };
    let schema = command.params_schema();
    schema
        .get("required")
        .and_then(Value::as_array)
        .is_some_and(|required| {
            !required.is_empty() && required.iter().all(|item| item.as_str() == Some(sel_key))
        })
}

/// The document's name, whether it has unsaved changes, and where it lives.
///
/// Concise label shown inside a document tab pill (`name*` when modified).
fn tab_pill_label(session: &Session) -> String {
    let mut label = session.name().to_owned();
    if session.is_dirty() {
        label.push('*');
    }
    label
}

/// One string, because a person reads it in one glance: `part*` means edited and
/// not saved, and the file name says which file.
fn window_title(session: &Session) -> String {
    crate::session::builtin::document_tab_title(session)
}

/// What the last command did, so the status line can colour a refusal.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Outcome {
    /// It ran.
    Done(String),
    /// It ran, and something about the call was worth saying.
    Warning(String),
    /// It did not run, and the reason is the whole point of the message.
    Refused(String),
}

impl Outcome {
    fn text(&self) -> &str {
        match self {
            Outcome::Done(text) | Outcome::Warning(text) | Outcome::Refused(text) => text,
        }
    }
}

fn feature_glyph(feature: &Feature) -> CadioIcon {
    if feature.hidden || feature.suppressed {
        return CadioIcon::EyeOff;
    }
    match feature
        .recipe
        .as_ref()
        .map(|recipe| recipe.command.as_str())
    {
        Some("doc.create_body") => CadioIcon::ExtrudeBody,
        Some("doc.create_cylinder") => CadioIcon::Cylinder,
        Some("doc.create_slot") => CadioIcon::Slot,
        Some(cadio_model::commands::CREATE_PROFILE) => CadioIcon::SketchPen,
        Some("doc.revolve") => CadioIcon::Revolve,
        Some(cadio_model::commands::SWEEP) => CadioIcon::Sweep,
        Some(cadio_model::commands::LOFT) => CadioIcon::Loft,
        Some(cadio_model::commands::DATUM_PLANE | cadio_model::commands::DATUM_AXIS) => {
            CadioIcon::Datum
        }
        Some("doc.cut_hole") => CadioIcon::CutHole,
        Some("doc.union_rod") => CadioIcon::UnionRod,
        Some("doc.fillet" | "doc.fillet_four" | "doc.fillet_top") => CadioIcon::Fillet,
        Some(cadio_model::commands::FILLET_VARIABLE) => CadioIcon::Fillet,
        Some(cadio_model::commands::CHAMFER) => CadioIcon::Chamfer,
        Some(cadio_model::commands::DRAFT) => CadioIcon::Draft,
        Some("doc.shell") => CadioIcon::Shell,
        Some("doc.combine_union" | "doc.union") => CadioIcon::BooleanUnion,
        Some("doc.combine_removal" | "doc.subtract") => CadioIcon::BooleanSubtract,
        Some("doc.combine_intersection" | "doc.intersect") => CadioIcon::BooleanIntersect,
        Some("doc.cut") => CadioIcon::ExtrudeCut,
        Some("doc.boolean" | "doc.combine" | cadio_model::commands::PARTITION) => {
            CadioIcon::BooleanCombine
        }
        Some("doc.occurrence") => CadioIcon::ComponentInstance,
        _ => CadioIcon::ExtrudeBody,
    }
}

fn icon(glyph: CadioIcon) -> Icon {
    icons::icon(glyph)
}

fn card_header(t: &Tokens) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(t.control_height + 8.))
        .px(px(t.card_padding))
        .border_b_1()
        .border_color(t.rule)
        .text_size(px(t.text_body))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.dim)
}

fn resolve_anchor_rect(handle_name: &str, cx: &App) -> Bounds<Pixels> {
    handles::snapshot(cx)
        .into_iter()
        .find(|h| h.name == handle_name)
        .map(|h| Bounds::new(point(px(h.x), px(h.y)), size(px(h.width), px(h.height))))
        .unwrap_or_else(|| Bounds::new(point(px(8.0), px(36.0)), size(px(48.0), px(24.0))))
}

fn format_shortcut(raw: &str) -> String {
    raw.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "ctrl" => "Ctrl".to_owned(),
            "shift" => "Shift".to_owned(),
            "alt" => "Alt".to_owned(),
            "cmd" | "super" | "meta" => "Cmd".to_owned(),
            "esc" | "escape" => "Esc".to_owned(),
            "del" | "delete" => "Del".to_owned(),
            "enter" | "return" => "Enter".to_owned(),
            "space" => "Space".to_owned(),
            other => {
                let mut chars = other.chars();
                match chars.next() {
                    Some(first) => {
                        let mut out = first.to_uppercase().collect::<String>();
                        out.push_str(chars.as_str());
                        out
                    }
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// The glyph for a ribbon tile: a few commands read better with a picture of
/// what they do than with a generic square, and a preset can have its own.
fn tile_glyph(id: &str, params: &Value) -> CadioIcon {
    let value = params
        .as_object()
        .and_then(|params| params.values().next())
        .and_then(Value::as_str)
        .unwrap_or_default();
    match (id, value) {
        ("doc.create_body", _) => CadioIcon::ExtrudeBody,
        ("doc.create_cylinder", _) => CadioIcon::Cylinder,
        ("doc.create_slot", _) => CadioIcon::Slot,
        ("doc.revolve", _) => CadioIcon::Revolve,
        ("doc.sweep", _) => CadioIcon::Sweep,
        ("ui.begin_loft", _) | ("doc.loft", _) => CadioIcon::Loft,
        ("doc.create_datum_plane", _) | ("doc.create_datum_axis", _) => CadioIcon::Datum,
        ("ui.begin_chamfer", _) | ("doc.chamfer", _) => CadioIcon::Chamfer,
        ("ui.begin_draft", _) | ("doc.draft", _) => CadioIcon::Draft,
        ("ui.begin_push_pull", _)
        | ("doc.offset_faces", _)
        | ("doc.move_faces", _)
        | ("doc.replace_face", _)
        | ("doc.delete_faces", _) => CadioIcon::Direct,
        ("doc.fillet_variable", _) => CadioIcon::Fillet,
        ("sketch.begin", _) => CadioIcon::SketchPen,
        ("sketch.tool", "line") => CadioIcon::SketchPen,
        ("sketch.tool", "rect") | ("sketch.tool", "center_rect") => CadioIcon::StyleShaded,
        ("sketch.tool", "slot") => CadioIcon::Slot,
        ("sketch.tool", "circle") => CadioIcon::MaterialClay,
        ("sketch.tool", "trim") | ("sketch.trim", _) => CadioIcon::SelectClear,
        ("sketch.tool", "mirror") | ("sketch.mirror", _) => CadioIcon::DiffCompare,
        ("sketch.arc", _) => CadioIcon::Revolve,
        ("sketch.construction", _) => CadioIcon::AxisTriad,
        ("sketch.offset", _) => CadioIcon::Direct,
        (cadio_model::commands::SKETCH_EXTEND, _) => CadioIcon::Direct,
        (cadio_model::commands::SKETCH_FILLET, _) => CadioIcon::Fillet,
        (cadio_model::commands::SKETCH_CHAMFER, _) => CadioIcon::Chamfer,
        ("sketch.project_edges", _)
        | ("sketch.project_reference", _)
        | ("sketch.project_picked", _) => CadioIcon::Projection,
        ("sketch.constrain", "distance") | ("sketch.constrain", "radius") => {
            CadioIcon::DimensionLine
        }
        ("sketch.constrain", _) => CadioIcon::FitTolerance,
        ("sketch.solve", _) => CadioIcon::SystemTarget,
        ("sketch.undo_point", _) => CadioIcon::Undo,
        ("sketch.close", _) => CadioIcon::Commit,
        ("sketch.cancel", _) => CadioIcon::Cancel,
        ("doc.mate_from_picks", _) => CadioIcon::ComponentInstance,
        ("ui.mate_wizard", _) => CadioIcon::ComponentInstance,
        ("doc.begin_body", _) => CadioIcon::BeginBody,
        ("doc.begin_cylinder", _) => CadioIcon::BeginCylinder,
        ("doc.commit_body", _) => CadioIcon::Commit,
        ("doc.cancel_body", _) => CadioIcon::Cancel,
        ("ui.picker", _) => CadioIcon::FolderOpen,
        ("doc.save", _) => CadioIcon::Save,
        ("doc.undo", _) => CadioIcon::Undo,
        ("doc.redo", _) => CadioIcon::Redo,
        ("doc.export_step", _) => CadioIcon::ExportStep,
        ("doc.export_stl", _) => CadioIcon::ExportStl,
        ("doc.export_3mf", _) => CadioIcon::ExportStl,
        ("doc.export_dxf", _) => CadioIcon::Projection,
        ("doc.export_svg", _) => CadioIcon::SourceCode,
        ("doc.export_pdf", _) => CadioIcon::InspectDocument,
        ("ui.begin_mirror", _) => CadioIcon::DiffCompare,
        ("ui.begin_pattern", _) => CadioIcon::ViewGrid,
        ("observe.hlr_projection", _) => CadioIcon::Projection,
        ("doc.occurrence", _) => CadioIcon::ComponentInstance,
        ("doc.set_suppressed", _) | ("doc.set_hidden", _) => CadioIcon::EyeOff,
        ("doc.rename_feature", _) => CadioIcon::Rename,
        ("sketch.toggle_snap", _) => CadioIcon::Snap,
        ("ui.tree_menu", _) => CadioIcon::Menu,
        ("doc.delete_features", _) | ("doc.delete_feature", _) => CadioIcon::Trash,
        ("doc.fillet", _) => CadioIcon::Fillet,
        ("doc.shell", _) => CadioIcon::Shell,
        ("doc.cut_hole", _) => CadioIcon::CutHole,
        ("doc.union_rod", _) => CadioIcon::UnionRod,
        ("doc.fit", _) => CadioIcon::FitTolerance,
        ("doc.boolean", _) | (cadio_model::commands::PARTITION, _) => CadioIcon::BooleanCombine,
        ("doc.combine_union", _) => CadioIcon::BooleanUnion,
        ("doc.combine_removal", _) => CadioIcon::BooleanSubtract,
        ("doc.combine_intersection", _) => CadioIcon::BooleanIntersect,
        ("doc.cut", _) => CadioIcon::ExtrudeCut,
        ("view.fit", _) => CadioIcon::ZoomFit,
        ("view.projection", _) => CadioIcon::Projection,
        ("view.normal_to", _) => CadioIcon::NormalTo,
        ("view.section", _) => CadioIcon::SectionPlane,
        ("view.explode", _) => CadioIcon::ExplodeView,
        ("view.zoom_feature", _) => CadioIcon::ZoomIn,
        ("ui.isolate", _) => CadioIcon::Isolate,
        ("ui.unisolate", _) => CadioIcon::Unisolate,
        ("view.toggle_grid", _) => CadioIcon::ViewGrid,
        ("view.named", "front") => CadioIcon::ViewFront,
        ("view.named", "top") => CadioIcon::ViewTop,
        ("view.named", "right") => CadioIcon::ViewRight,
        ("view.named", "iso") => CadioIcon::ViewIso,
        ("view.style", "shaded") => CadioIcon::StyleShaded,
        ("view.style", "shaded_edges") => CadioIcon::StyleShadedEdges,
        ("view.style", "wireframe") => CadioIcon::StyleWireframe,
        ("view.style", "see_through") => CadioIcon::StyleSeeThrough,
        ("view.material", "clay") => CadioIcon::MaterialClay,
        ("view.material", "aluminum") => CadioIcon::MaterialAluminum,
        ("view.material", "slate") => CadioIcon::MaterialSlate,
        ("view.material", "acrylic") => CadioIcon::MaterialAcrylic,
        ("view.material", _) => CadioIcon::MaterialClay,
        ("select.filter", "both") => CadioIcon::SelectPointer,
        ("select.filter", "faces") => CadioIcon::SelectFaces,
        ("select.filter", "edges") => CadioIcon::SelectEdges,
        ("select.box_mode", _) => CadioIcon::BoxSelect,
        ("select.clear", _) => CadioIcon::SelectClear,
        ("ui.gizmo_mode", _) => CadioIcon::AxisTriad,
        ("ui.escape", _) => CadioIcon::EscapeBack,
        ("system.press", _) => CadioIcon::SystemTarget,
        ("system.commands", _) => CadioIcon::CommandTerminal,
        ("observe.document", _) => CadioIcon::InspectDocument,
        ("observe.measure", _) => CadioIcon::DimensionLine,
        ("observe.ui", _) => CadioIcon::InspectUi,
        ("observe.handles", _) => CadioIcon::InspectHandles,
        ("ui.toggle_measure", _) => CadioIcon::Measure,
        ("ui.drawing_view", _) => CadioIcon::Drawing,
        ("ui.viewport_menu", _) => CadioIcon::Menu,
        ("ui.toggle_diff", _) => CadioIcon::DiffCompare,
        ("ui.toggle_bom", _) => CadioIcon::BomTable,
        ("ui.toggle_text", _) => CadioIcon::SourceCode,
        ("ui.toggle_agent", _) => CadioIcon::AgentBot,
        ("select.hover", _) => CadioIcon::SelectPointer,
        _ => CadioIcon::ViewFront,
    }
}
