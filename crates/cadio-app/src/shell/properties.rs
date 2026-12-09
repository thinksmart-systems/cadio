//! Right-hand properties inspector, parameter row editing/dragging, report summary, and task card UI.

use gpui_kit::component::Sizable as _;
use gpui_kit::{
    Div, FontWeight, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Stateful, Window, div, prelude::*, px, relative,
};
use serde_json::{Value, json};

use crate::handles::{named, named_command, named_disabled, named_div};
use crate::session::builtin::ReportInfo;
use crate::session::params::{self, ParamRow};
use crate::session::{Feature, Session, Source, UiSnapshot};
use crate::theme::{self, Tokens};

use super::canvas::{contains_entity_token, extract_entity_params};
use super::panes::{LockedBadgeDrag, SourceLiteralEdit};
use super::task_preview::{PreviewTone, preview_tone};
use super::{CadioIcon, PanelButton, Shell, card_header, icon};

const REFUSAL_NUMERIC_KEYS: &[&str] = &[
    "radius", "wall", "value", "distance", "width", "height", "length", "depth", "above", "below",
    "reach",
];

#[derive(Clone, Debug, PartialEq)]
pub(super) struct RefusalCard {
    pub command: String,
    pub params: Value,
    pub reason: String,
    pub targets: Vec<String>,
    pub numeric_param: Option<(String, f64, Option<f64>)>,
    pub exclusive_min: Option<f64>,
}

impl RefusalCard {
    pub fn can_reduce_50(&self) -> bool {
        let Some((_, value, schema_min)) = &self.numeric_param else {
            return false;
        };
        let halved = *value * 0.5;
        if !halved.is_finite() || halved <= 0.0 {
            return false;
        }
        if let Some(emin) = self.exclusive_min
            && halved <= emin
        {
            return false;
        }
        schema_min.is_none_or(|min| halved >= min)
    }

    pub fn locate_target(&self, session: &Session) -> Option<String> {
        self.targets.iter().find_map(|target| {
            session
                .features()
                .iter()
                .find(|feature| {
                    !feature.suppressed
                        && !feature.hidden
                        && feature.geometry
                        && feature.id == *target
                })
                .map(|feature| feature.id.clone())
        })
    }
}

fn schema_has_number(property: &Value) -> bool {
    match property.get("type") {
        Some(Value::String(kind)) => kind == "number",
        Some(Value::Array(items)) => items.iter().any(|item| item.as_str() == Some("number")),
        _ => false,
    }
}

type ExtractedNumericParam = (Option<(String, f64, Option<f64>)>, Option<f64>);

fn extract_numeric_param(
    registry: &crate::session::Registry,
    command: &str,
    params: &Value,
) -> ExtractedNumericParam {
    let Some(cmd) = registry.get(command) else {
        return (None, None);
    };
    let schema = cmd.params_schema();
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return (None, None);
    };
    for &key in REFUSAL_NUMERIC_KEYS {
        let Some(prop) = properties.get(key) else {
            continue;
        };
        if !schema_has_number(prop) {
            continue;
        }
        let Some(value) = params.get(key).and_then(Value::as_f64) else {
            continue;
        };
        if !value.is_finite() || value <= 0.0 {
            continue;
        }
        let min = prop.get("minimum").and_then(Value::as_f64);
        let emin = prop.get("exclusiveMinimum").and_then(Value::as_f64);
        let schema_min = emin.or(min);
        return (Some((key.to_owned(), value, schema_min)), emin);
    }
    (None, None)
}

/// A parameter being dragged, and where the drag started.
#[derive(Clone)]
pub(super) struct ParamDrag {
    pub row: ParamRow,
    pub start_x: f32,
    pub start_value: f32,
    pub rust_target: Option<(String, cadio_design::AstOwnership, f64)>,
}

/// A named document parameter being scrubbed horizontally or clicked to edit inline.
#[derive(Clone)]
pub(super) struct DocParamDrag {
    pub name: String,
    pub start_x: f32,
    pub start_value: f64,
    pub moved: bool,
    pub current_expr: String,
    pub rust_target: Option<(String, cadio_design::AstOwnership, f64)>,
}

/// Active horizontal pointer drag on a `Revolute` or `Slider` DOF control in `inspector:mates`.
#[derive(Clone, Debug)]
pub(super) struct MateDofDrag {
    pub mate_id: String,
    pub start_x: f32,
    pub start_value: f64,
    pub current_value: f64,
    pub is_revolute: bool,
    pub moved: bool,
}

/// Live non-mutating placement overrides while dragging or previewing a single-joint mate DOF.
#[derive(Clone, Debug)]
pub(super) struct MatePreviewState {
    pub mate_id: String,
    pub value: f64,
    pub placements: std::collections::BTreeMap<String, crate::session::Placement>,
}

/// Live non-mutating state for the interactive `observe.kinematic_sweep` scrubber.
#[derive(Clone, Debug)]
pub(super) struct KinematicSweepState {
    pub outcome: crate::session::mate_solver::KinematicSweepOutcome,
    pub active_index: usize,
    pub playing: bool,
    pub last_tick: std::time::Instant,
    pub placements: std::collections::BTreeMap<String, crate::session::Placement>,
    pub colliding_pairs: Vec<crate::session::mate_solver::KinematicClashPair>,
}

/// Interactive 2-pick mate wizard state mounted in `inspector:mate_wizard`.
#[derive(Clone, Debug)]
pub(super) struct MateWizardState {
    pub id: String,
    pub parent: Option<(String, usize, cadio_model::mate::TopologyAnchor)>,
    pub child: Option<(String, usize, cadio_model::mate::TopologyAnchor)>,
    pub kind: cadio_model::mate::MateKind,
    pub saved_selection: (cadio_viewer::PickFilter, Vec<cadio_viewer::Pick>),
}

impl MateWizardState {
    pub fn step(&self) -> u8 {
        if self.parent.is_none() {
            1
        } else if self.child.is_none() {
            2
        } else {
            3
        }
    }

    pub fn info(&self) -> crate::session::builtin::MateWizardInfo {
        crate::session::builtin::MateWizardInfo {
            active: true,
            step: self.step(),
            id: Some(self.id.clone()),
            parent_entity: self.parent.as_ref().map(|(e, _, _)| e.clone()),
            parent_face: self.parent.as_ref().map(|(_, f, _)| *f),
            child_entity: self.child.as_ref().map(|(e, _, _)| e.clone()),
            child_face: self.child.as_ref().map(|(_, f, _)| *f),
            kind: Some(self.kind.clone()),
            committed: false,
        }
    }
}

/// Interactive Mirror task card state mounted in `task:mirror`.
#[derive(Clone, Debug)]
pub(super) struct MirrorTaskState {
    pub id: Option<String>,
    pub plane: crate::session::builtin::MirrorPlaneName,
    pub offset: f64,
    pub name: Option<String>,
    pub typing: Option<String>,
}

impl MirrorTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginMirrorInfo {
        crate::session::builtin::BeginMirrorInfo {
            active: true,
            id: self.id.clone(),
            plane: self.plane,
            offset: self.offset,
            committed: false,
        }
    }
}

/// Which numeric field in `task:pattern` is actively being typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PatternTaskField {
    Count,
    Spacing,
    Angle,
}

/// Interactive Pattern task card state mounted in `task:pattern`.
#[derive(Clone, Debug)]
pub(super) struct PatternTaskState {
    pub mode: crate::session::builtin::PatternMode,
    pub definition: Option<String>,
    pub axis: crate::session::builtin::PatternAxis,
    pub count: i64,
    pub spacing: f64,
    pub angle_degrees: f64,
    pub typing: Option<(PatternTaskField, String)>,
}

impl PatternTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginPatternInfo {
        crate::session::builtin::BeginPatternInfo {
            active: true,
            mode: self.mode,
            definition: self.definition.clone(),
            axis: self.axis,
            count: self.count,
            spacing: self.spacing,
            angle_degrees: self.angle_degrees,
            committed: false,
        }
    }
}

/// Interactive Chamfer task card state mounted in `task:chamfer`.
#[derive(Clone, Debug)]
pub(super) struct ChamferTaskState {
    pub id: Option<String>,
    pub mode: crate::session::builtin::ChamferMode,
    pub edges: Vec<usize>,
    pub seed_edge: Option<usize>,
    pub tangent_chain: bool,
    pub distance: f64,
    pub distance_a: f64,
    pub distance_b: f64,
    pub angle: f64,
    pub face_a: Option<u64>,
    pub typing: Option<String>,
}

impl ChamferTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginChamferInfo {
        crate::session::builtin::BeginChamferInfo {
            active: true,
            id: self.id.clone(),
            mode: self.mode,
            edges: self.edges.clone(),
            seed_edge: self.seed_edge,
            tangent_chain: self.tangent_chain,
            distance: self.distance,
            distance_a: (self.mode == crate::session::builtin::ChamferMode::Asymmetric)
                .then_some(self.distance_a),
            distance_b: (self.mode == crate::session::builtin::ChamferMode::Asymmetric)
                .then_some(self.distance_b),
            angle: (self.mode == crate::session::builtin::ChamferMode::DistanceAngle)
                .then_some(self.angle),
            face_a: self.face_a,
            committed: false,
        }
    }
}

/// Interactive Draft task card state mounted in `task:draft`.
#[derive(Clone, Debug)]
pub(super) struct DraftTaskState {
    pub id: Option<String>,
    pub faces: Vec<usize>,
    pub neutral_plane: String,
    pub pull_direction: String,
    pub angle_degrees: f64,
    pub typing: Option<String>,
}

impl DraftTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginDraftInfo {
        crate::session::builtin::BeginDraftInfo {
            active: true,
            id: self.id.clone(),
            faces: self.faces.clone(),
            neutral_plane: self.neutral_plane.clone(),
            pull_direction: self.pull_direction.clone(),
            angle_degrees: self.angle_degrees,
            committed: false,
        }
    }
}

/// Interactive Loft task card state mounted in `task:loft`.
#[derive(Clone, Debug)]
pub(super) struct LoftTaskState {
    pub sections: Vec<String>,
    pub start_tangent: Option<cadio_model::commands::DirectionRef>,
    pub end_tangent: Option<cadio_model::commands::DirectionRef>,
    pub start_magnitude: f64,
    pub end_magnitude: f64,
    pub name: Option<String>,
}

/// Which numeric field in `task:push_pull` is actively being typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PushPullTaskField {
    Distance,
    Dx,
    Dy,
    Dz,
}

/// Interactive Push-Pull task card state mounted in `task:push_pull`.
#[derive(Clone, Debug)]
pub(super) struct PushPullTaskState {
    pub id: Option<String>,
    pub mode: crate::session::builtin::PushPullMode,
    pub faces: Vec<u64>,
    pub distance: f64,
    pub translation: [f64; 3],
    pub typing: Option<(PushPullTaskField, String)>,
}

impl PushPullTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginPushPullInfo {
        crate::session::builtin::BeginPushPullInfo {
            active: true,
            id: self.id.clone(),
            mode: self.mode,
            faces: self.faces.clone(),
            distance: self.distance,
            translation: self.translation,
            committed: false,
        }
    }

    pub fn preview_command_and_params(&self) -> Option<(&'static str, Value)> {
        let id = self.id.as_deref()?;
        if self.faces.is_empty() {
            return None;
        }
        match self.mode {
            crate::session::builtin::PushPullMode::Offset => Some((
                cadio_model::commands::OFFSET_FACES,
                json!({
                    "id": id,
                    "faces": self.faces,
                    "distance": self.distance,
                }),
            )),
            crate::session::builtin::PushPullMode::Move => Some((
                cadio_model::commands::MOVE_FACES,
                json!({
                    "id": id,
                    "faces": self.faces,
                    "translation": self.translation,
                }),
            )),
            crate::session::builtin::PushPullMode::Delete => Some((
                cadio_model::commands::DELETE_FACES,
                json!({
                    "id": id,
                    "faces": self.faces,
                }),
            )),
        }
    }
}

impl LoftTaskState {
    pub fn info(&self) -> crate::session::builtin::BeginLoftInfo {
        crate::session::builtin::BeginLoftInfo {
            active: true,
            sections: self.sections.clone(),
            start_tangent: self.start_tangent.clone(),
            end_tangent: self.end_tangent.clone(),
            start_magnitude: Some(self.start_magnitude),
            end_magnitude: Some(self.end_magnitude),
            name: self.name.clone(),
            committed: false,
        }
    }
}

enum TypingKeyOutcome {
    Submit,
    Cancel,
    Updated,
    Ignored,
}

fn apply_typing_key(buf: &mut String, event: &KeyDownEvent) -> TypingKeyOutcome {
    match event.keystroke.key.as_str() {
        "enter" | "return" => TypingKeyOutcome::Submit,
        "escape" => TypingKeyOutcome::Cancel,
        "backspace" => {
            buf.pop();
            TypingKeyOutcome::Updated
        }
        _ => {
            if let Some(text) = event.keystroke.key_char.as_deref()
                && !text.is_empty()
                && text.chars().all(|ch| !ch.is_control())
                && !event.keystroke.modifiers.control
                && !event.keystroke.modifiers.platform
                && !event.keystroke.modifiers.alt
            {
                buf.push_str(text);
                TypingKeyOutcome::Updated
            } else {
                TypingKeyOutcome::Ignored
            }
        }
    }
}

fn lock_error_details(ownership: &cadio_design::AstOwnership) -> Option<(String, usize)> {
    match ownership {
        cadio_design::AstOwnership::FormulaLocked { expr, line, .. } => Some((
            cadio_design::EditError::FormulaLocked {
                expr: expr.clone(),
                line: *line,
            }
            .to_string(),
            *line,
        )),
        cadio_design::AstOwnership::LoopLocked {
            loop_line, expr, ..
        } => Some((
            cadio_design::EditError::LoopLocked {
                expr: expr.clone(),
                loop_line: *loop_line,
            }
            .to_string(),
            *loop_line,
        )),
        _ => None,
    }
}

fn find_let_line(source: &str, name: &str) -> usize {
    let needle = format!("let {name}");
    let needle_mut = format!("let mut {name}");
    for (idx, line) in source.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with(&needle) || trimmed.starts_with(&needle_mut) {
            return idx + 1;
        }
    }
    1
}

impl Shell {
    /// Whether the Inspector `PROVENANCE` diagnostics section is currently collapsed.
    pub fn provenance_collapsed(&self) -> bool {
        self.provenance_collapsed
    }

    /// Header label for `report:selected` (`"SELECTED BODY"` when explicitly selected,
    /// `"LATEST BODY"` when falling back to the last feature, or `None` when empty).
    pub fn selected_body_header(&self) -> Option<&'static str> {
        if self
            .session
            .selected_feature_id()
            .and_then(|id| {
                self.session
                    .features()
                    .iter()
                    .find(|feature| feature.id == id)
            })
            .is_some()
        {
            Some("SELECTED BODY")
        } else if self.session.features().last().is_some() {
            Some("LATEST BODY")
        } else {
            None
        }
    }

    pub(super) fn rust_single_var_for_param(
        &self,
        param_name: &str,
    ) -> Option<(String, cadio_design::AstOwnership, usize)> {
        let authored = self.session.authored_rust_source()?;
        let bindings = self.session.ast_bindings()?;
        for (_, own) in bindings.iter() {
            if let cadio_design::AstOwnership::SingleVar { name, def_line, .. } = own
                && name == param_name
            {
                return Some((authored.to_owned(), own.clone(), *def_line));
            }
        }
        None
    }

    pub(super) fn commit_doc_param_edit(&mut self, name: &str, expr: &str, cx: &mut Context<Self>) {
        if let Some((authored, own, _)) = self.rust_single_var_for_param(name) {
            let Ok(value) = expr.trim().parse::<f64>() else {
                let err = crate::session::CommandError::Refused(format!(
                    "expected finite numeric literal for Rust `let {name}` binding, got `{expr}`"
                ));
                self.record_refusal("doc.apply_rust_dsl", &json!({ "name": name }), &err);
                return;
            };
            match cadio_design::rewrite_ast_binding(&authored, &own, value) {
                Ok(rewritten) => {
                    let _ = self.call("doc.apply_rust_dsl", json!({ "source": rewritten }), cx);
                }
                Err(error) => {
                    let err = crate::session::CommandError::Refused(error.to_string());
                    self.record_refusal("doc.apply_rust_dsl", &json!({ "name": name }), &err);
                }
            }
            return;
        }
        if let Some(authored) = self.session.authored_rust_source() {
            let line = find_let_line(authored, name);
            let err = crate::session::CommandError::Refused(
                cadio_design::EditError::FormulaLocked {
                    expr: expr.to_owned(),
                    line,
                }
                .to_string(),
            );
            self.record_refusal("doc.apply_rust_dsl", &json!({ "name": name }), &err);
            return;
        }
        let _ = self.call(
            "doc.set_parameter",
            json!({ "name": name, "expr": expr }),
            cx,
        );
    }

    pub(super) fn doc_param_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some((name, mut buffer)) = self.editing_doc_param.clone() else {
            return;
        };
        match event.keystroke.key.as_str() {
            "enter" | "return" => {
                self.editing_doc_param = None;
                self.commit_doc_param_edit(&name, &buffer, cx);
                cx.notify();
                return;
            }
            "escape" => {
                self.editing_doc_param = None;
                cx.notify();
                return;
            }
            "backspace" => {
                buffer.pop();
                self.editing_doc_param = Some((name, buffer));
                cx.notify();
                return;
            }
            _ => {}
        }
        if let Some(text) = event.keystroke.key_char.as_deref()
            && !text.is_empty()
            && text.chars().all(|ch| !ch.is_control())
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.platform
            && !event.keystroke.modifiers.alt
        {
            buffer.push_str(text);
            self.editing_doc_param = Some((name, buffer));
            cx.notify();
        }
    }

    pub(super) fn drag_doc_param(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(mut drag) = self.doc_param_drag.clone() else {
            return;
        };
        let dx = f32::from(event.position.x) - drag.start_x;
        if !drag.moved && dx.abs() < 4.0 {
            return;
        }
        if !drag.moved {
            drag.moved = true;
            self.editing_doc_param = None;
            if drag.rust_target.is_some() {
                self.source_edit = Some(SourceLiteralEdit {
                    line: 1,
                    nth: 0,
                    byte_start: 0,
                    byte_end: 0,
                    start_x: drag.start_x,
                    original_buffer: self.text_buffer.clone(),
                    original_literal: String::new(),
                    original_value: drag.start_value,
                    current_literal: String::new(),
                    typing: None,
                    steps: 0,
                });
            } else {
                self.session.begin_edit();
            }
        }
        let scale = (drag.start_value.abs().max(1.0)) * 0.01;
        let next = drag.start_value + f64::from(dx) * scale;
        let expr = format!("{next:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned();
        let expr = if expr.is_empty() || expr == "-" {
            "0".to_owned()
        } else {
            expr
        };
        drag.current_expr = expr.clone();
        if let Some((authored, own, latest_val)) = drag.rust_target.as_mut() {
            *latest_val = next;
            if let Ok(rewritten) = cadio_design::rewrite_ast_binding(authored, own, next) {
                self.refresh_rust_preview(&rewritten);
            }
            self.doc_param_drag = Some(drag);
        } else {
            self.doc_param_drag = Some(drag.clone());
            let _ = self.call(
                "doc.set_parameter",
                json!({ "name": drag.name, "expr": expr }),
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn end_doc_param_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.doc_param_drag.take() else {
            return;
        };
        if let Some((authored, own, latest_val)) = drag.rust_target {
            self.source_edit = None;
            self.clear_task_preview_cache();
            if drag.moved {
                match cadio_design::rewrite_ast_binding(&authored, &own, latest_val) {
                    Ok(rewritten) => {
                        let _ = self.call("doc.apply_rust_dsl", json!({ "source": rewritten }), cx);
                    }
                    Err(error) => {
                        let err = crate::session::CommandError::Refused(error.to_string());
                        self.record_refusal(
                            "doc.apply_rust_dsl",
                            &json!({ "name": drag.name }),
                            &err,
                        );
                    }
                }
            } else {
                self.editing_doc_param = Some((drag.name, drag.current_expr));
                window.focus(&self.focus, cx);
            }
        } else if drag.moved {
            self.session.end_edit();
        } else {
            self.editing_doc_param = Some((drag.name, drag.current_expr));
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn param_rust_ownership(&self, row: &ParamRow) -> Option<(String, cadio_design::AstOwnership)> {
        if row.command == "doc.set_pending_param" {
            return None;
        }
        let authored = self.session.authored_rust_source()?;
        let feature = self.selected_feature()?;
        let (_, ownership) = self
            .session
            .ast_ownership_for_feature_param(&feature.id, &row.key)?;
        Some((authored.to_owned(), ownership.clone()))
    }

    /// Start dragging a parameter row. A whole row's width of travel covers its
    /// range, so the row is its own scale.
    fn begin_param_drag(
        &mut self,
        row: ParamRow,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focused_param = Some(row.clone());
        self.typed = None;
        if let Some(task) = self.task.as_mut() {
            task.focused_text = None;
        }
        if let Some((authored, own)) = self.param_rust_ownership(&row) {
            if let Some((message, line)) = lock_error_details(&own) {
                self.locked_badge_drag = Some(LockedBadgeDrag {
                    start_x: f32::from(event.position.x),
                    message,
                    line,
                    moved: false,
                });
                cx.notify();
                return;
            }
            let init_val = own.value();
            self.param_drag = Some(ParamDrag {
                start_x: f32::from(event.position.x),
                start_value: row.value,
                row,
                rust_target: Some((authored, own, init_val)),
            });
            self.source_edit = Some(SourceLiteralEdit {
                line: 1,
                nth: 0,
                byte_start: 0,
                byte_end: 0,
                start_x: f32::from(event.position.x),
                original_buffer: self.text_buffer.clone(),
                original_literal: String::new(),
                original_value: init_val,
                current_literal: String::new(),
                typing: None,
                steps: 0,
            });
            cx.notify();
            return;
        }
        self.param_drag = Some(ParamDrag {
            start_x: f32::from(event.position.x),
            start_value: row.value,
            row,
            rust_target: None,
        });
        // Whatever the drag does to the document is one undo step.
        self.session.begin_edit();
        cx.notify();
    }

    /// Handle a key meant for the parameter row that has the panel's attention.
    ///
    /// Every row shares one focus handle, and the window may deliver the event to
    /// any of them or to the root, so the handler lives here and reads the chosen
    /// row from state instead of from the element that happened to receive it.
    pub(super) fn param_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(row) = self.focused_param.clone() else {
            return;
        };
        let key = event.keystroke.key.as_str();
        match key {
            "enter" => {
                self.commit_typed(&row, cx);
                cx.notify();
                return;
            }
            "escape" => {
                if self.typed.take().is_some() {
                    cx.notify();
                }
                return;
            }
            "backspace" => {
                self.edit_typed(&row, |text| {
                    text.pop();
                });
                cx.notify();
                return;
            }
            "right" | "left" => {
                let step = if key == "right" { 0.025 } else { -0.025 };
                self.step_param(&row, step, cx);
                cx.notify();
                return;
            }
            _ => {}
        }
        // A digit starts typing, so a person can type the number they know.
        let character = event.keystroke.key_char.as_deref().unwrap_or_default();
        if !character.is_empty()
            && character
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == '-')
        {
            self.edit_typed(&row, |text| text.push_str(character));
            cx.notify();
        }
    }

    /// Move a parameter by a slice of its range, for a keypress rather than a
    /// drag. Focus reaches this row, so the value can be set without a pointer.
    fn step_param(&mut self, row: &ParamRow, step: f32, cx: &mut Context<Self>) {
        let target = row.fraction() + step;
        let value = row.value_at(target);
        if (value - row.value).abs() <= f32::EPSILON {
            return;
        }
        if let Some((authored, own)) = self.param_rust_ownership(row) {
            if let Some((message, line)) = lock_error_details(&own) {
                let err = crate::session::CommandError::Refused(message);
                self.record_refusal("ui.source_scrub", &json!({ "line": line }), &err);
                return;
            }
            match cadio_design::rewrite_ast_binding(&authored, &own, f64::from(value)) {
                Ok(rewritten) => {
                    let _ = self.call("doc.apply_rust_dsl", json!({ "source": rewritten }), cx);
                }
                Err(error) => {
                    let err = crate::session::CommandError::Refused(error.to_string());
                    self.record_refusal("doc.apply_rust_dsl", &json!({ "key": row.key }), &err);
                }
            }
            return;
        }
        let _ = self.call(row.command, row.parameters(value), cx);
    }

    /// Append to, or edit, the buffer being typed into a row.
    fn edit_typed(&mut self, row: &ParamRow, edit: impl FnOnce(&mut String)) {
        let mut text = match self.typed.take() {
            Some((typed, text)) if typed.key == row.key => text,
            _ => String::new(),
        };
        edit(&mut text);
        self.typed = Some((row.clone(), text));
    }

    /// Apply what was typed, clamped to what the command declares.
    ///
    /// A number the row cannot hold is refused by the command, and the message is
    /// what the status line shows; the row itself goes back to showing the value
    /// it actually has.
    pub(super) fn commit_typed(&mut self, row: &ParamRow, cx: &mut Context<Self>) {
        let Some((typed, text)) = self.typed.take() else {
            return;
        };
        let _ = row;
        let Ok(value) = text.trim().parse::<f32>() else {
            return;
        };
        if let Some((authored, own)) = self.param_rust_ownership(&typed) {
            if let Some((message, line)) = lock_error_details(&own) {
                let err = crate::session::CommandError::Refused(message);
                self.record_refusal("ui.source_scrub", &json!({ "line": line }), &err);
                return;
            }
            match cadio_design::rewrite_ast_binding(&authored, &own, f64::from(value)) {
                Ok(rewritten) => {
                    let _ = self.call("doc.apply_rust_dsl", json!({ "source": rewritten }), cx);
                }
                Err(error) => {
                    let err = crate::session::CommandError::Refused(error.to_string());
                    self.record_refusal("doc.apply_rust_dsl", &json!({ "key": typed.key }), &err);
                }
            }
            return;
        }
        // Not clamped: a person who types 500 wants to be told the range, not
        // quietly given 200 and left to wonder.
        let _ = (typed.min, typed.max, text);
        let _ = self.call(typed.command, typed.parameters(value), cx);
    }

    pub(super) fn drag_param(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut drag) = self.param_drag.clone() else {
            return;
        };
        let travelled = f32::from(event.position.x) - drag.start_x;
        // 160 px of travel spans the row's range, in whichever scale the row
        // uses, so the ends are always reachable and the middle stays fine.
        let start = ParamRow {
            value: drag.start_value,
            ..drag.row.clone()
        };
        let next = drag.row.value_at(start.fraction() + travelled / 160.0);
        if let Some((authored, own, latest_val)) = drag.rust_target.as_mut() {
            let next_f64 = f64::from(next);
            *latest_val = next_f64;
            if let Ok(rewritten) = cadio_design::rewrite_ast_binding(authored, own, next_f64) {
                self.refresh_rust_preview(&rewritten);
            }
            self.param_drag = Some(drag);
            cx.notify();
            return;
        }
        if self
            .call(drag.row.command, drag.row.parameters(next), cx)
            .is_ok()
        {
            cx.notify();
        }
    }

    pub(super) fn end_param_drag(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.param_drag.take() else {
            return;
        };
        if let Some((authored, own, latest_val)) = drag.rust_target {
            self.source_edit = None;
            self.clear_task_preview_cache();
            if (latest_val - own.value()).abs() > 1e-9 {
                match cadio_design::rewrite_ast_binding(&authored, &own, latest_val) {
                    Ok(rewritten) => {
                        let _ = self.call("doc.apply_rust_dsl", json!({ "source": rewritten }), cx);
                    }
                    Err(error) => {
                        let err = crate::session::CommandError::Refused(error.to_string());
                        self.record_refusal(
                            "doc.apply_rust_dsl",
                            &json!({ "key": drag.row.key }),
                            &err,
                        );
                    }
                }
            }
            cx.notify();
            return;
        }
        self.session.end_edit();
        cx.notify();
    }

    fn next_mate_wizard_id(&self) -> String {
        let mut idx = self.session.mates().len() + 1;
        loop {
            let candidate = format!("mate_{idx}");
            if !self.session.mates().iter().any(|m| m.id == candidate) {
                return candidate;
            }
            idx += 1;
        }
    }

    fn face_is_cylindrical(&self, entity: &str, face_index: usize) -> bool {
        self.session
            .features()
            .iter()
            .find(|f| f.id == entity)
            .and_then(|f| f.body.as_ref())
            .and_then(|b| {
                let face = b
                    .shells
                    .iter()
                    .flat_map(|s| s.faces.iter())
                    .nth(face_index)?;
                Some(matches!(
                    b.surface(face.surface),
                    Some(cadio_model::SurfaceDef::Cylinder { .. })
                ))
            })
            .unwrap_or(false)
    }

    pub(super) fn cancel_mate_wizard(&mut self) -> bool {
        let Some(wizard) = self.mate_wizard.take() else {
            return false;
        };
        let sel = self.session.view_mut().selection_mut();
        sel.hover(None);
        sel.click(false);
        self.restore_task_saved_selection(Some(wizard.saved_selection));
        true
    }

    pub(super) fn handle_mate_wizard_face_pick(&mut self, entity: &str, face_index: usize) {
        if self.mate_wizard.is_none() {
            return;
        }
        let anchor = match crate::session::derive_topology_anchor(&self.session, entity, face_index)
        {
            Ok(anchor) => anchor,
            Err(why) => {
                self.last_outcome = Some(super::Outcome::Refused(why));
                return;
            }
        };
        let both_cylinders = self
            .mate_wizard
            .as_ref()
            .and_then(|w| w.parent.as_ref())
            .is_some_and(|(pe, pf, _)| {
                self.face_is_cylindrical(pe, *pf) && self.face_is_cylindrical(entity, face_index)
            });
        let Some(wizard) = self.mate_wizard.as_mut() else {
            return;
        };
        if wizard.parent.is_none() {
            wizard.parent = Some((entity.to_owned(), face_index, anchor));
        } else if wizard
            .parent
            .as_ref()
            .is_some_and(|(pe, _, _)| pe == entity)
        {
            self.last_outcome = Some(super::Outcome::Refused(format!(
                "cannot mate `{entity}` to itself: pick a face on a different occurrence"
            )));
        } else {
            let was_empty = wizard.child.is_none();
            wizard.child = Some((entity.to_owned(), face_index, anchor));
            if was_empty
                && both_cylinders
                && matches!(wizard.kind, cadio_model::mate::MateKind::Coincident)
            {
                wizard.kind = cadio_model::mate::MateKind::Concentric;
            }
        }
    }

    pub(super) fn apply_mate_wizard(
        &mut self,
        params: &Value,
        cx: &mut gpui_kit::App,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::MateWizardParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!("invalid wizard params: {err}"))
            })?;
        if parsed.cancel {
            self.cancel_mate_wizard();
            let info = crate::session::builtin::MateWizardInfo {
                active: false,
                step: 0,
                id: None,
                parent_entity: None,
                parent_face: None,
                child_entity: None,
                child_face: None,
                kind: None,
                committed: false,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }

        if self.mate_wizard.is_none() {
            self.clear_interactive_tasks();
            let sel = self.session.view().selection();
            let saved = (sel.filter(), sel.picks().to_vec());
            let sel_mut = self.session.view_mut().selection_mut();
            sel_mut.set_filter(cadio_viewer::PickFilter::Faces);
            sel_mut.hover(None);
            sel_mut.click(false);
            self.mate_wizard = Some(MateWizardState {
                id: self.next_mate_wizard_id(),
                parent: None,
                child: None,
                kind: cadio_model::mate::MateKind::Coincident,
                saved_selection: saved,
            });
        }

        let parent_pick = if let (Some(pe), Some(pf)) = (&parsed.parent_entity, parsed.parent_face)
        {
            let anchor = crate::session::derive_topology_anchor(&self.session, pe, pf)
                .map_err(crate::session::CommandError::Refused)?;
            Some((pe.clone(), pf, anchor))
        } else {
            None
        };
        let child_pick = if let (Some(ce), Some(cf)) = (&parsed.child_entity, parsed.child_face) {
            let anchor = crate::session::derive_topology_anchor(&self.session, ce, cf)
                .map_err(crate::session::CommandError::Refused)?;
            Some((ce.clone(), cf, anchor))
        } else {
            None
        };

        let check_distinct_pe = parent_pick
            .as_ref()
            .map(|(e, _, _)| e.as_str())
            .or_else(|| {
                self.mate_wizard
                    .as_ref()
                    .and_then(|w| w.parent.as_ref().map(|(e, _, _)| e.as_str()))
            });
        if let (Some(pe), Some((ce, _, _))) = (check_distinct_pe, &child_pick)
            && pe == ce
        {
            return Err(crate::session::CommandError::Refused(format!(
                "cannot mate `{pe}` to itself: pick two distinct occurrences"
            )));
        }

        let explicit_kind = parsed.kind.is_some();
        if let Some(wizard) = self.mate_wizard.as_mut() {
            if let Some(id) = parsed.id.filter(|s| !s.trim().is_empty()) {
                wizard.id = id;
            }
            if let Some(p) = parent_pick {
                wizard.parent = Some(p);
            }
            if let Some(c) = child_pick {
                wizard.child = Some(c);
            }
            if let Some(kind) = parsed.kind {
                wizard.kind = kind;
            }
        }
        if !explicit_kind
            && let Some(wizard) = self.mate_wizard.as_ref()
            && let (Some((pe, pf, _)), Some((ce, cf, _))) = (&wizard.parent, &wizard.child)
            && self.face_is_cylindrical(pe, *pf)
            && self.face_is_cylindrical(ce, *cf)
            && matches!(wizard.kind, cadio_model::mate::MateKind::Coincident)
            && let Some(w_mut) = self.mate_wizard.as_mut()
        {
            w_mut.kind = cadio_model::mate::MateKind::Concentric;
        }

        if parsed.commit {
            let snapshot = self.mate_wizard.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active mate wizard".to_owned())
            })?;
            let Some((pe, pf, _)) = snapshot.parent else {
                return Err(crate::session::CommandError::Refused(
                    "pick a parent face before committing mate".to_owned(),
                ));
            };
            let Some((ce, cf, _)) = snapshot.child else {
                return Err(crate::session::CommandError::Refused(
                    "pick a child face before committing mate".to_owned(),
                ));
            };
            let mate_id = snapshot.id;
            let kind = snapshot.kind;
            self.call(
                "doc.mate_from_picks",
                json!({
                    "id": mate_id,
                    "parent_entity": pe,
                    "parent_face": pf,
                    "child_entity": ce,
                    "child_face": cf,
                    "kind": kind,
                }),
                cx,
            )?;
            let saved_filter = snapshot.saved_selection.0;
            self.mate_wizard = None;
            self.session
                .view_mut()
                .selection_mut()
                .set_filter(saved_filter);
            let info = crate::session::builtin::MateWizardInfo {
                active: false,
                step: 0,
                id: Some(mate_id),
                parent_entity: Some(pe),
                parent_face: Some(pf),
                child_entity: Some(ce),
                child_face: Some(cf),
                kind: Some(kind),
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }

        let info = self
            .mate_wizard
            .as_ref()
            .expect("mate_wizard initialized")
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }

    pub(super) fn apply_mate_preview(&mut self, mate_id: &str, value: f64) -> Result<(), String> {
        let solved = self.session.preview_mate_value(mate_id, value)?;
        let placements = solved
            .placements
            .into_iter()
            .map(|(id, placed)| {
                (
                    id,
                    crate::session::Placement::from_degrees(
                        placed.x,
                        placed.y,
                        placed.z,
                        placed.spin,
                        placed.tilt,
                        placed.roll,
                    ),
                )
            })
            .collect();
        self.mate_preview = Some(MatePreviewState {
            mate_id: mate_id.to_owned(),
            value,
            placements,
        });
        self.mate_preview_generation = self.mate_preview_generation.wrapping_add(1);
        Ok(())
    }

    pub(super) fn clear_mate_preview(&mut self) -> bool {
        let had_drag = self.mate_dof_drag.take().is_some();
        let had_preview = self.mate_preview.take().is_some();
        if had_preview {
            self.mate_preview_generation = self.mate_preview_generation.wrapping_add(1);
        }
        had_drag || had_preview
    }

    fn sweep_targets(&self) -> Vec<String> {
        let mut targets: Vec<String> = self
            .session
            .features()
            .iter()
            .filter(|f| {
                !f.suppressed
                    && f.recipe
                        .as_ref()
                        .is_some_and(|r| r.command == cadio_model::commands::OCCURRENCE)
            })
            .map(|f| f.id.clone())
            .collect();
        for mate in self.session.mates() {
            if !targets.contains(&mate.id) {
                targets.push(mate.id.clone());
            }
        }
        targets
    }

    fn active_sweep_target(&self) -> Option<String> {
        let targets = self.sweep_targets();
        if targets.is_empty() {
            return None;
        }
        if let Some(ref ov) = self.sweep_target_override
            && targets.contains(ov)
        {
            return Some(ov.clone());
        }
        targets.into_iter().next()
    }

    fn default_sweep_waypoints(&self, target: &str, preset: usize) -> Vec<[f64; 3]> {
        let resolved_occ = self
            .session
            .mates()
            .iter()
            .find(|m| m.id == target)
            .map(|m| m.child.entity.as_str())
            .unwrap_or(target);
        let base = self
            .session
            .features()
            .iter()
            .find(|f| f.id == resolved_occ)
            .map(|f| f.placement)
            .unwrap_or_default();
        let (x, y, z) = (base.x, base.y, base.z);
        let offsets = [-10.0, -5.0, 0.0, 5.0, 10.0];
        offsets
            .into_iter()
            .map(|d| match preset % 3 {
                1 => [x, y + d, z],
                2 => [x, y, z + d],
                _ => [x + d, y, z],
            })
            .collect()
    }

    fn placements_from_sweep_waypoint(
        wp: &crate::session::mate_solver::KinematicWaypointOutcome,
    ) -> std::collections::BTreeMap<String, crate::session::Placement> {
        wp.placements
            .iter()
            .map(|(id, placed)| {
                (
                    id.clone(),
                    crate::session::Placement::from_degrees(
                        placed.x,
                        placed.y,
                        placed.z,
                        placed.spin,
                        placed.tilt,
                        placed.roll,
                    ),
                )
            })
            .collect()
    }

    /// Execute a read-only `observe.kinematic_sweep` and open/update the interactive scrubber.
    pub fn run_kinematic_sweep(
        &mut self,
        target: &str,
        waypoints: Vec<[f64; 3]>,
    ) -> Result<(), String> {
        let params = crate::session::mate_solver::ObserveKinematicSweepParams {
            target: target.to_owned(),
            waypoints,
            check_interference: true,
            tolerance: None,
        };
        let outcome =
            match crate::session::mate_solver::sweep_assembly_kinematics(&self.session, &params) {
                Ok(outcome) => outcome,
                Err(err) => {
                    self.sweep_error = Some(err.clone());
                    return Err(err);
                }
            };
        self.sweep_error = None;
        let first = outcome.waypoints.first();
        let placements = first
            .map(Self::placements_from_sweep_waypoint)
            .unwrap_or_default();
        let colliding_pairs = first
            .map(|wp| wp.colliding_pairs.clone())
            .unwrap_or_default();
        self.kinematic_sweep = Some(KinematicSweepState {
            outcome,
            active_index: 0,
            playing: false,
            last_tick: std::time::Instant::now(),
            placements,
            colliding_pairs,
        });
        self.mate_preview_generation = self.mate_preview_generation.wrapping_add(1);
        Ok(())
    }

    /// Scrub the active kinematic sweep to waypoint `index` without mutating the document.
    pub fn set_kinematic_sweep_index(&mut self, index: usize) {
        let Some(sweep) = self.kinematic_sweep.as_mut() else {
            return;
        };
        if sweep.outcome.waypoints.is_empty() {
            return;
        }
        let clamped = index.min(sweep.outcome.waypoints.len() - 1);
        sweep.active_index = clamped;
        let wp = &sweep.outcome.waypoints[clamped];
        sweep.placements = Self::placements_from_sweep_waypoint(wp);
        sweep.colliding_pairs = wp.colliding_pairs.clone();
        self.mate_preview_generation = self.mate_preview_generation.wrapping_add(1);
    }

    /// Clear the active kinematic sweep scrubber, placement overrides, and clash highlights.
    pub fn clear_kinematic_sweep(&mut self) -> bool {
        let had = self.kinematic_sweep.take().is_some();
        self.sweep_error = None;
        if had {
            self.mate_preview_generation = self.mate_preview_generation.wrapping_add(1);
        }
        had
    }

    pub(super) fn drag_mate_dof(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(mut drag) = self.mate_dof_drag.clone() else {
            return;
        };
        let dx = f32::from(event.position.x) - drag.start_x;
        if !drag.moved && dx.abs() < 2.0 {
            return;
        }
        drag.moved = true;
        let next = if drag.is_revolute {
            drag.start_value + f64::from(dx) * 1.0
        } else {
            drag.start_value + f64::from(dx) * 0.25
        };
        drag.current_value = next;
        let _ = self.apply_mate_preview(&drag.mate_id, next);
        self.mate_dof_drag = Some(drag);
        cx.notify();
    }

    pub(super) fn end_mate_dof_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.mate_dof_drag.take() else {
            return;
        };
        let had_preview = self.mate_preview.take().is_some();
        if had_preview {
            self.mate_preview_generation = self.mate_preview_generation.wrapping_add(1);
        }
        if drag.moved && (drag.current_value - drag.start_value).abs() > 1e-9 {
            let _ = self.call(
                cadio_model::commands::SET_MATE_VALUE,
                json!({ "id": drag.mate_id, "value": drag.current_value }),
                cx,
            );
        }
        cx.notify();
    }

    /// The keys the empty panel offers, named from the bindings rather than typed: a rebound shortcut
    /// cannot leave a hint lying, which is how "shift-b · build" outlived the key it named.
    pub fn begin_hint(&self) -> String {
        let key = |id: &str| {
            self.registry
                .commands()
                .iter()
                .find(|command| command.id == id)
                .and_then(|command| command.shortcut)
                .unwrap_or("no key")
        };
        format!(
            "{} · add   {} · build",
            key(cadio_model::commands::CREATE_BODY),
            key("doc.begin_body")
        )
    }

    /// What the document evaluates to, asked the same way a caller asks.
    ///
    /// The panel and `observe.report` must agree, so the panel calls the command
    /// rather than recomputing anything of its own.
    fn inspector_mates_section(
        &self,
        t: &Tokens,
        unit: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mates = self.session.mates();
        let pick_mate_btn = self.mate_wizard.is_none().then(|| {
            named_command(
                "inspector:mate_wizard:start",
                "ui.mate_wizard",
                json!({}),
                div()
                    .id("inspector-mate-wizard-start")
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_micro))
                    .text_color(t.accent_ink)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.call("ui.mate_wizard", json!({}), cx);
                        cx.notify();
                    }))
                    .child("Pick"),
            )
        });
        let mut mates_box = div().flex().flex_col().gap(px(3.)).py(px(2.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(t.row_height))
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.muted)
                        .child("MATES"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .children(pick_mate_btn)
                        .child(div().text_size(px(t.text_micro)).text_color(t.dim).child(
                            if mates.is_empty() {
                                "none".to_owned()
                            } else {
                                format!("{}", mates.len())
                            },
                        )),
                ),
        );

        let anchor_summary = |anchor: &cadio_model::mate::TopologyAnchor| -> String {
            if anchor.label.trim().is_empty() {
                anchor.entity.clone()
            } else {
                format!("{} ({})", anchor.entity, anchor.label)
            }
        };

        for mate in mates {
            let mate_id = mate.id.clone();
            let remove_id = mate.id.clone();
            let kind_name = mate.kind.name();
            let pair_label = format!(
                "{} → {}",
                anchor_summary(&mate.parent),
                anchor_summary(&mate.child)
            );

            let remove_btn = named_command(
                format!("inspector:mate:remove:{mate_id}"),
                cadio_model::commands::REMOVE_MATE,
                json!({ "id": remove_id }),
                div()
                    .id(format!("inspector-mate-remove-{mate_id}"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(18.))
                    .rounded(px(t.radius_chip))
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let _ = this.call(
                            cadio_model::commands::REMOVE_MATE,
                            json!({ "id": remove_id.clone() }),
                            cx,
                        );
                        cx.notify();
                    }))
                    .child(icon(CadioIcon::Trash).xsmall().text_color(t.dim)),
            );

            let mut card = div()
                .id(format!("inspector-mate-{mate_id}"))
                .flex()
                .flex_col()
                .gap(px(3.))
                .p(px(6.))
                .rounded(px(t.radius_control))
                .bg(t.status)
                .border_1()
                .border_color(t.rule)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(t.text_micro))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.ink)
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(mate_id.clone()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .px(px(4.))
                                        .rounded(px(t.radius_chip))
                                        .bg(t.chip)
                                        .text_size(px(t.text_micro))
                                        .text_color(t.accent_ink)
                                        .child(kind_name),
                                ),
                        )
                        .child(remove_btn),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(t.text_micro))
                        .text_color(t.dim)
                        .child(pair_label),
                );

            let dof_control = match mate.kind {
                cadio_model::mate::MateKind::Revolute { angle } => {
                    Some((true, angle, -180.0_f64, 180.0_f64))
                }
                cadio_model::mate::MateKind::Slider { offset } => {
                    Some((false, offset, -50.0_f64, 50.0_f64))
                }
                _ => None,
            };
            if let Some((is_revolute, base_val, min_val, max_val)) = dof_control {
                let active_val = self
                    .mate_preview
                    .as_ref()
                    .filter(|preview| preview.mate_id == mate.id)
                    .map(|preview| preview.value)
                    .unwrap_or(base_val);
                let frac = ((active_val - min_val) / (max_val - min_val)).clamp(0.0, 1.0) as f32;
                let drag_mate_id = mate.id.clone();
                let label = if is_revolute { "Angle" } else { "Offset" };
                let value_text = if is_revolute {
                    format!("{active_val:.1}°")
                } else {
                    format!("{active_val:.2} {unit}")
                };
                let dof_slider = named(
                    format!("inspector:mate:dof:{}", mate.id),
                    div()
                        .id(format!("inspector-mate-dof-{}", mate.id))
                        .relative()
                        .h(px(t.control_height))
                        .w_full()
                        .rounded(px(t.radius_control))
                        .bg(t.card)
                        .border_1()
                        .border_color(t.rule)
                        .overflow_hidden()
                        .cursor_ew_resize()
                        .hover(|style| style.border_color(t.dim))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.mate_dof_drag = Some(MateDofDrag {
                                    mate_id: drag_mate_id.clone(),
                                    start_x: f32::from(event.position.x),
                                    start_value: active_val,
                                    current_value: active_val,
                                    is_revolute,
                                    moved: false,
                                });
                                window.focus(&this.focus, cx);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .w(relative(frac))
                                .bg(t.accent_soft),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px(px(6.))
                                .text_size(px(t.text_micro))
                                .child(div().text_color(t.dim).child(label))
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.ink)
                                        .child(value_text),
                                ),
                        ),
                );
                card = card.child(dof_slider);
            } else if let Some(scalar) = mate.kind.scalar_value() {
                let text = match mate.kind {
                    cadio_model::mate::MateKind::Distance { .. } => {
                        format!("Distance · {scalar:.2} {unit}")
                    }
                    cadio_model::mate::MateKind::Angle { .. } => format!("Angle · {scalar:.1}°"),
                    _ => format!("{scalar:.2}"),
                };
                card = card.child(
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(t.muted)
                        .child(text),
                );
            }

            mates_box = mates_box.child(named(format!("inspector:mate:{}", mate.id), card));
        }

        if let Some(sweep_target) = self.active_sweep_target() {
            mates_box =
                mates_box.child(self.inspector_kinematic_sweep_card(t, unit, &sweep_target, cx));
        }

        named_div("inspector:mates", mates_box)
    }

    fn inspector_kinematic_sweep_card(
        &self,
        t: &Tokens,
        unit: &str,
        sweep_target: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let preset_label = match self.sweep_preset % 3 {
            1 => "Y ±10",
            2 => "Z ±10",
            _ => "X ±10",
        };
        let target_label = sweep_target.to_owned();
        let mut sweep_card = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(t.radius_control))
            .bg(t.status)
            .border_1()
            .border_color(t.rule)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.muted)
                            .child("KINEMATIC SWEEP"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(named(
                                "inspector:sweep:target",
                                div()
                                    .id("inspector-sweep-target")
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(t.radius_chip))
                                    .bg(t.chip)
                                    .border_1()
                                    .border_color(t.rule)
                                    .text_size(px(t.text_micro))
                                    .text_color(t.ink)
                                    .cursor_pointer()
                                    .hover(|style| style.bg(t.hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let targets = this.sweep_targets();
                                        if !targets.is_empty() {
                                            let cur = this.active_sweep_target();
                                            let next_idx = cur
                                                .and_then(|c| targets.iter().position(|t| t == &c))
                                                .map(|i| (i + 1) % targets.len())
                                                .unwrap_or(0);
                                            this.sweep_target_override =
                                                Some(targets[next_idx].clone());
                                        }
                                        cx.notify();
                                    }))
                                    .child(target_label),
                            ))
                            .child(named(
                                "inspector:sweep:preset",
                                div()
                                    .id("inspector-sweep-preset")
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(t.radius_chip))
                                    .bg(t.chip)
                                    .border_1()
                                    .border_color(t.rule)
                                    .text_size(px(t.text_micro))
                                    .text_color(t.dim)
                                    .cursor_pointer()
                                    .hover(|style| style.bg(t.hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sweep_preset = (this.sweep_preset + 1) % 3;
                                        cx.notify();
                                    }))
                                    .child(preset_label),
                            ))
                            .child(named(
                                "inspector:sweep:run",
                                div()
                                    .id("inspector-sweep-run")
                                    .px(px(6.))
                                    .py(px(1.))
                                    .rounded(px(t.radius_chip))
                                    .bg(t.accent_soft)
                                    .border_1()
                                    .border_color(t.accent)
                                    .text_size(px(t.text_micro))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.accent_ink)
                                    .cursor_pointer()
                                    .hover(|style| style.bg(t.hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(target) = this.active_sweep_target() {
                                            let wps = this.default_sweep_waypoints(
                                                &target,
                                                this.sweep_preset,
                                            );
                                            let _ = this.run_kinematic_sweep(&target, wps);
                                        }
                                        cx.notify();
                                    }))
                                    .child("Sweep"),
                            )),
                    ),
            );

        if let Some(ref err) = self.sweep_error {
            sweep_card = sweep_card.child(
                div()
                    .text_size(px(t.text_micro))
                    .text_color(t.axis_x)
                    .child(err.clone()),
            );
        }

        if let Some(sweep) = self.kinematic_sweep.as_ref() {
            let total = sweep.outcome.waypoints.len().max(1);
            let idx = sweep.active_index.min(total - 1);
            let wp = &sweep.outcome.waypoints[idx];
            let frac = if total > 1 {
                idx as f32 / (total - 1) as f32
            } else {
                0.0
            };
            let wp_clash = !wp.colliding_pairs.is_empty();
            let clearance_val = wp.min_clearance.or(sweep.outcome.min_clearance);
            let clearance_text = match clearance_val {
                Some(c) => format!("Clearance {c:.2} {unit}"),
                None => "Clearance n/a".to_owned(),
            };
            let clearance_color = match clearance_val {
                Some(c) if c > 0.0 => t.ok,
                Some(_) => t.warning,
                None => t.muted,
            };
            let clash_badge_text = if wp_clash {
                format!("CLASH ({})", wp.colliding_pairs.len())
            } else if sweep.outcome.has_clash {
                "SWEEP CLASH".to_owned()
            } else {
                "CLEAR".to_owned()
            };
            let clash_color = if wp_clash || sweep.outcome.has_clash {
                t.axis_x
            } else {
                t.ok
            };

            let scrubber = named(
                "inspector:sweep:scrubber",
                div()
                    .id("inspector-sweep-scrubber")
                    .relative()
                    .h(px(18.))
                    .w_full()
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .border_1()
                    .border_color(if wp_clash { t.axis_x } else { t.rule })
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if let Some(handle) = crate::handles::snapshot(cx)
                                .into_iter()
                                .find(|h| h.name == "inspector:sweep:scrubber")
                                && handle.width > 1.0
                                && let Some(sweep) = this.kinematic_sweep.as_ref()
                                && sweep.outcome.waypoints.len() > 1
                            {
                                let rel = ((f32::from(event.position.x) - handle.x) / handle.width)
                                    .clamp(0.0, 1.0);
                                let next_idx = (rel * (sweep.outcome.waypoints.len() - 1) as f32)
                                    .round()
                                    as usize;
                                this.set_kinematic_sweep_index(next_idx);
                                cx.notify();
                            }
                        }),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(relative(frac))
                            .bg(if wp_clash { t.axis_x } else { t.accent_soft }),
                    )
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(6.))
                            .text_size(px(t.text_micro))
                            .child(div().text_color(t.dim).child(format!(
                                "Step {}/{}",
                                idx + 1,
                                total
                            )))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child(format!("res {:.3}", wp.residual)),
                            ),
                    ),
            );

            let controls = div()
                .flex()
                .items_center()
                .gap_1()
                .w_full()
                .child(named(
                    "inspector:sweep:prev",
                    div()
                        .id("inspector-sweep-prev")
                        .flex_1()
                        .h(px(t.control_height))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(t.radius_control))
                        .bg(t.chip)
                        .border_1()
                        .border_color(t.rule)
                        .text_size(px(t.text_micro))
                        .text_color(t.ink)
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(sweep) = this.kinematic_sweep.as_ref() {
                                let prev = sweep.active_index.saturating_sub(1);
                                this.set_kinematic_sweep_index(prev);
                            }
                            cx.notify();
                        }))
                        .child("Step -"),
                ))
                .child(named(
                    "inspector:sweep:play",
                    div()
                        .id("inspector-sweep-play")
                        .flex_1()
                        .h(px(t.control_height))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(t.radius_control))
                        .bg(if sweep.playing { t.accent_soft } else { t.chip })
                        .border_1()
                        .border_color(if sweep.playing { t.accent } else { t.rule })
                        .text_size(px(t.text_micro))
                        .text_color(if sweep.playing { t.accent_ink } else { t.ink })
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next_idx = if let Some(sweep) = this.kinematic_sweep.as_mut() {
                                sweep.playing = !sweep.playing;
                                sweep.last_tick = std::time::Instant::now();
                                if sweep.playing && !sweep.outcome.waypoints.is_empty() {
                                    Some((sweep.active_index + 1) % sweep.outcome.waypoints.len())
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            if let Some(next) = next_idx {
                                this.set_kinematic_sweep_index(next);
                            }
                            cx.notify();
                        }))
                        .child(if sweep.playing { "Pause" } else { "Play" }),
                ))
                .child(named(
                    "inspector:sweep:next",
                    div()
                        .id("inspector-sweep-next")
                        .flex_1()
                        .h(px(t.control_height))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(t.radius_control))
                        .bg(t.chip)
                        .border_1()
                        .border_color(t.rule)
                        .text_size(px(t.text_micro))
                        .text_color(t.ink)
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(sweep) = this.kinematic_sweep.as_ref() {
                                let next = sweep.active_index + 1;
                                this.set_kinematic_sweep_index(next);
                            }
                            cx.notify();
                        }))
                        .child("Step +"),
                ))
                .child(named(
                    "inspector:sweep:close",
                    div()
                        .id("inspector-sweep-close")
                        .px(px(6.))
                        .h(px(t.control_height))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(t.radius_control))
                        .bg(t.chip)
                        .border_1()
                        .border_color(t.rule)
                        .text_size(px(t.text_micro))
                        .text_color(t.dim)
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_kinematic_sweep();
                            cx.notify();
                        }))
                        .child("Close"),
                ));

            let readouts = div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(named(
                    "inspector:sweep:clearance",
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(clearance_color)
                        .child(clearance_text),
                ))
                .child(named(
                    "inspector:sweep:clash_badge",
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(t.radius_chip))
                        .bg(t.chip)
                        .border_1()
                        .border_color(clash_color)
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(clash_color)
                        .child(clash_badge_text),
                ));

            sweep_card = sweep_card.child(scrubber).child(controls).child(readouts);

            if wp_clash {
                let pairs_text = wp
                    .colliding_pairs
                    .iter()
                    .map(|p| format!("{} ↔ {}", p.a, p.b))
                    .collect::<Vec<_>>()
                    .join(", ");
                sweep_card = sweep_card.child(
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(t.axis_x)
                        .child(pairs_text),
                );
            }
        }

        named_div("inspector:sweep", sweep_card)
    }

    fn inspector_mate_wizard_card(
        &self,
        t: &Tokens,
        unit: &str,
        wizard: &MateWizardState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let step = wizard.step();
        let step_text = match step {
            1 => "Step 1/3 · Pick parent face",
            2 => "Step 2/3 · Pick child face",
            _ => "Step 3/3 · Choose mate kind",
        };
        let slot_row = |label: &'static str,
                        slot: &Option<(String, usize, cadio_model::mate::TopologyAnchor)>,
                        active_pick: bool| {
            let value = match slot {
                Some((entity, face, _)) => format!("{entity} (face#{face})"),
                None if active_pick => "Pick face in 3D...".to_owned(),
                None => "Pending...".to_owned(),
            };
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .h(px(t.control_height))
                .px(px(6.))
                .rounded(px(t.radius_control))
                .bg(t.card)
                .border_1()
                .border_color(if active_pick { t.accent } else { t.rule })
                .text_size(px(t.text_micro))
                .child(div().text_color(t.muted).child(label))
                .child(
                    div()
                        .min_w_0()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(if slot.is_some() {
                            t.ink
                        } else if active_pick {
                            t.accent_ink
                        } else {
                            t.dim
                        })
                        .child(value),
                )
        };

        let mut card = div()
            .id("inspector-mate-wizard")
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(t.radius_control))
            .bg(t.status)
            .border_1()
            .border_color(t.accent)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child("Mate Wizard"),
                    )
                    .child(
                        div()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.accent_soft)
                            .text_size(px(t.text_micro))
                            .text_color(t.accent_ink)
                            .child(step_text),
                    ),
            )
            .child(slot_row("Parent", &wizard.parent, step == 1))
            .child(slot_row("Child", &wizard.child, step == 2));

        let kind_choices: &[(&str, cadio_model::mate::MateKind)] = &[
            ("Coincident", cadio_model::mate::MateKind::Coincident),
            ("Concentric", cadio_model::mate::MateKind::Concentric),
            ("Parallel", cadio_model::mate::MateKind::Parallel),
            ("Perp", cadio_model::mate::MateKind::Perpendicular),
            (
                "Distance",
                cadio_model::mate::MateKind::Distance { value: 10.0 },
            ),
            (
                "Angle",
                cadio_model::mate::MateKind::Angle { degrees: 45.0 },
            ),
            (
                "Fastened",
                cadio_model::mate::MateKind::Fastened {
                    offset: [0.0, 0.0, 0.0],
                    angles: [0.0, 0.0, 0.0],
                },
            ),
            (
                "Revolute",
                cadio_model::mate::MateKind::Revolute { angle: 0.0 },
            ),
            (
                "Slider",
                cadio_model::mate::MateKind::Slider { offset: 0.0 },
            ),
        ];

        let mut kind_grid = div().flex().flex_wrap().gap(px(3.)).w_full();
        for (label, candidate) in kind_choices {
            let active = wizard.kind.name() == candidate.name();
            let kind_json = json!({ "kind": candidate });
            let click_params = kind_json.clone();
            let handle_name = format!("inspector:mate_wizard:kind:{}", candidate.name());
            kind_grid = kind_grid.child(named_command(
                handle_name.clone(),
                "ui.mate_wizard",
                kind_json,
                div()
                    .id(format!("inspector-mate-wizard-kind-{}", candidate.name()))
                    .px(px(5.))
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .rounded(px(t.radius_control))
                    .bg(if active { t.accent_soft } else { t.chip })
                    .border_1()
                    .border_color(if active { t.accent } else { t.rule })
                    .text_size(px(t.text_micro))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { t.accent_ink } else { t.ink })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call("ui.mate_wizard", click_params.clone(), cx);
                        cx.notify();
                    }))
                    .child(*label),
            ));
        }
        card = card.child(kind_grid);

        if let Some(scalar) = wizard.kind.scalar_value() {
            let step_delta = match wizard.kind {
                cadio_model::mate::MateKind::Angle { .. }
                | cadio_model::mate::MateKind::Revolute { .. } => 15.0,
                _ => 2.5,
            };
            let dec_kind = wizard.kind.with_scalar_value(scalar - step_delta).ok();
            let inc_kind = wizard.kind.with_scalar_value(scalar + step_delta).ok();
            let val_text = match wizard.kind {
                cadio_model::mate::MateKind::Angle { .. }
                | cadio_model::mate::MateKind::Revolute { .. } => format!("{scalar:.1}°"),
                _ => format!("{scalar:.2} {unit}"),
            };
            let step_btn =
                |handle_name: &'static str,
                 elem_id: &'static str,
                 text: &'static str,
                 next_kind: Option<cadio_model::mate::MateKind>| {
                    let kind_val = next_kind.unwrap_or_else(|| wizard.kind.clone());
                    let params = json!({ "kind": kind_val });
                    let click_params = params.clone();
                    named_command(
                        handle_name,
                        "ui.mate_wizard",
                        params,
                        div()
                            .id(elem_id)
                            .px(px(6.))
                            .h(px(t.control_height))
                            .flex()
                            .items_center()
                            .rounded(px(t.radius_control))
                            .bg(t.chip)
                            .border_1()
                            .border_color(t.rule)
                            .text_size(px(t.text_micro))
                            .text_color(t.ink)
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = this.call("ui.mate_wizard", click_params.clone(), cx);
                                cx.notify();
                            }))
                            .child(text),
                    )
                };
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(step_btn(
                        "inspector:mate_wizard:value_dec",
                        "inspector-mate-wizard-dec",
                        "−",
                        dec_kind,
                    ))
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink)
                            .child(val_text),
                    )
                    .child(step_btn(
                        "inspector:mate_wizard:value_inc",
                        "inspector-mate-wizard-inc",
                        "+",
                        inc_kind,
                    )),
            );
        }

        let can_commit = step == 3;
        let confirm_btn = {
            let box_el = div()
                .id("inspector-mate-wizard-confirm")
                .flex()
                .items_center()
                .justify_center()
                .h(px(t.control_height + 2.))
                .w_full()
                .rounded(px(t.radius_control))
                .bg(if can_commit { t.accent } else { t.chip })
                .text_size(px(t.text_body))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if can_commit { t.on_accent } else { t.dim })
                .child("Confirm");
            if can_commit {
                named_command(
                    "inspector:mate_wizard:confirm",
                    "ui.mate_wizard",
                    json!({ "commit": true }),
                    box_el
                        .cursor_pointer()
                        .hover(|style| style.bg(t.accent_soft).text_color(t.accent_ink))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let _ = this.call("ui.mate_wizard", json!({ "commit": true }), cx);
                            cx.notify();
                        })),
                )
            } else {
                named_disabled(
                    "inspector:mate_wizard:confirm",
                    "ui.mate_wizard",
                    json!({ "commit": true }),
                    box_el,
                )
            }
        };
        let cancel_btn = named_command(
            "inspector:mate_wizard:cancel",
            "ui.mate_wizard",
            json!({ "cancel": true }),
            div()
                .id("inspector-mate-wizard-cancel")
                .flex()
                .items_center()
                .justify_center()
                .h(px(t.control_height + 2.))
                .w_full()
                .rounded(px(t.radius_control))
                .border_1()
                .border_color(t.card_border)
                .bg(t.card)
                .text_size(px(t.text_body))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink)
                .cursor_pointer()
                .hover(|style| style.bg(t.pressed))
                .on_click(cx.listener(|this, _, _, cx| {
                    let _ = this.call("ui.mate_wizard", json!({ "cancel": true }), cx);
                    cx.notify();
                }))
                .child("Cancel"),
        );

        card = card.child(side_by_side_buttons(t, confirm_btn, cancel_btn));
        named("inspector:mate_wizard", card)
    }

    pub(super) fn clear_interactive_tasks(&mut self) {
        if self.session.pending().is_some() {
            self.session.cancel_pending();
        }
        self.cancel_task();
        self.cancel_mate_wizard();
        self.mirror_task = None;
        self.pattern_task = None;
        self.chamfer_task = None;
        self.draft_task = None;
        self.loft_task = None;
        self.push_pull_task = None;
        self.clear_task_preview_cache();
    }

    fn default_task_body_id(&self) -> Option<String> {
        self.session
            .selected_feature_id()
            .and_then(|id| {
                self.session
                    .computed_features()
                    .iter()
                    .find(|f| f.id == id && f.body.is_some() && !f.suppressed)
                    .map(|f| f.id.clone())
            })
            .or_else(|| {
                self.session
                    .computed_features()
                    .iter()
                    .rev()
                    .find(|f| f.body.is_some() && !f.suppressed)
                    .map(|f| f.id.clone())
            })
    }

    pub(super) fn apply_begin_mirror(
        &mut self,
        params: &Value,
        cx: &mut gpui_kit::App,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginMirrorParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid mirror task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.mirror_task = None;
            let info = crate::session::builtin::BeginMirrorInfo {
                active: false,
                id: None,
                plane: parsed.plane.unwrap_or_default(),
                offset: 0.0,
                committed: false,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(offset) = parsed.offset
            && !offset.is_finite()
        {
            return Err(crate::session::CommandError::Refused(
                "mirror offset must be finite".to_owned(),
            ));
        }

        if self.mirror_task.is_none() {
            self.clear_interactive_tasks();
            self.mirror_task = Some(MirrorTaskState {
                id: self.default_task_body_id(),
                plane: crate::session::builtin::MirrorPlaneName::Yz,
                offset: 0.0,
                name: None,
                typing: None,
            });
        }
        if let Some(state) = self.mirror_task.as_mut() {
            if let Some(id) = parsed.id.filter(|s| !s.trim().is_empty()) {
                state.id = Some(id);
            }
            if let Some(plane) = parsed.plane {
                state.plane = plane;
            }
            if let Some(offset) = parsed.offset {
                state.offset = if offset == 0.0 { 0.0 } else { offset };
                state.typing = None;
            }
            if let Some(name) = parsed.name.filter(|s| !s.trim().is_empty()) {
                state.name = Some(name);
            }
        }

        if parsed.commit {
            let state = self.mirror_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active mirror task".to_owned())
            })?;
            let source_id = state
                .id
                .or_else(|| self.default_task_body_id())
                .ok_or_else(|| {
                    crate::session::CommandError::Refused(
                        "create or select a solid body before mirroring".to_owned(),
                    )
                })?;
            let normal = state.plane.normal();
            let origin = [
                normal[0] * state.offset,
                normal[1] * state.offset,
                normal[2] * state.offset,
            ];
            let mut mirror_params = json!({
                "id": source_id,
                "plane": state.plane.as_str(),
                "origin": origin,
                "normal": normal,
            });
            if let Some(name) = &state.name {
                mirror_params["name"] = json!(name);
            }
            self.call(cadio_model::commands::MIRROR, mirror_params, cx)?;
            self.mirror_task = None;
            let info = crate::session::builtin::BeginMirrorInfo {
                active: false,
                id: Some(source_id),
                plane: state.plane,
                offset: state.offset,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }

        let info = self
            .mirror_task
            .as_ref()
            .expect("mirror_task initialized")
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }

    pub(super) fn apply_begin_pattern(
        &mut self,
        params: &Value,
        cx: &mut gpui_kit::App,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginPatternParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid pattern task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.pattern_task = None;
            let info = crate::session::builtin::BeginPatternInfo {
                active: false,
                mode: parsed.mode.unwrap_or_default(),
                definition: None,
                axis: parsed.axis.unwrap_or_default(),
                count: parsed.count.unwrap_or(3),
                spacing: parsed.spacing.unwrap_or(25.0),
                angle_degrees: parsed.angle_degrees.unwrap_or(360.0),
                committed: false,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(count) = parsed.count
            && count < 2
        {
            return Err(crate::session::CommandError::Refused(
                "pattern count must be at least 2".to_owned(),
            ));
        }
        if let Some(spacing) = parsed.spacing
            && (!spacing.is_finite() || spacing <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "pattern spacing must be positive and finite".to_owned(),
            ));
        }
        if let Some(angle) = parsed.angle_degrees
            && (!angle.is_finite() || angle.abs() <= 1e-9)
        {
            return Err(crate::session::CommandError::Refused(
                "pattern angle_degrees must be non-zero and finite".to_owned(),
            ));
        }

        if self.pattern_task.is_none() {
            self.clear_interactive_tasks();
            let mode = parsed.mode.unwrap_or_default();
            let default_axis = match mode {
                crate::session::builtin::PatternMode::Linear => {
                    crate::session::builtin::PatternAxis::X
                }
                crate::session::builtin::PatternMode::Circular => {
                    crate::session::builtin::PatternAxis::Z
                }
            };
            self.pattern_task = Some(PatternTaskState {
                mode,
                definition: self.default_task_body_id(),
                axis: parsed.axis.unwrap_or(default_axis),
                count: parsed.count.unwrap_or(3),
                spacing: parsed.spacing.unwrap_or(25.0),
                angle_degrees: parsed.angle_degrees.unwrap_or(360.0),
                typing: None,
            });
        } else if let Some(state) = self.pattern_task.as_mut() {
            if let Some(mode) = parsed.mode {
                state.mode = mode;
                state.typing = None;
            } else if parsed.toggle_mode {
                state.mode = match state.mode {
                    crate::session::builtin::PatternMode::Linear => {
                        if state.axis == crate::session::builtin::PatternAxis::X {
                            state.axis = crate::session::builtin::PatternAxis::Z;
                        }
                        crate::session::builtin::PatternMode::Circular
                    }
                    crate::session::builtin::PatternMode::Circular => {
                        if state.axis == crate::session::builtin::PatternAxis::Z {
                            state.axis = crate::session::builtin::PatternAxis::X;
                        }
                        crate::session::builtin::PatternMode::Linear
                    }
                };
                state.typing = None;
            }
            if let Some(def) = parsed.definition.filter(|s| !s.trim().is_empty()) {
                state.definition = Some(def);
            }
            if let Some(axis) = parsed.axis {
                state.axis = axis;
            }
            if let Some(count) = parsed.count {
                state.count = count;
                state.typing = None;
            }
            if let Some(spacing) = parsed.spacing {
                state.spacing = spacing;
                state.typing = None;
            }
            if let Some(angle) = parsed.angle_degrees {
                state.angle_degrees = angle;
                state.typing = None;
            }
        }

        if parsed.commit {
            let state = self.pattern_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active pattern task".to_owned())
            })?;
            let definition = state
                .definition
                .or_else(|| self.default_task_body_id())
                .ok_or_else(|| {
                    crate::session::CommandError::Refused(
                        "create or select a solid body before patterning".to_owned(),
                    )
                })?;
            match state.mode {
                crate::session::builtin::PatternMode::Linear => {
                    self.call(
                        cadio_model::commands::PATTERN_LINEAR,
                        json!({
                            "definition": definition,
                            "direction": state.axis.vector(),
                            "count": state.count,
                            "spacing": state.spacing,
                        }),
                        cx,
                    )?;
                }
                crate::session::builtin::PatternMode::Circular => {
                    self.call(
                        cadio_model::commands::PATTERN_CIRCULAR,
                        json!({
                            "definition": definition,
                            "origin": [0.0, 0.0, 0.0],
                            "axis": state.axis.vector(),
                            "count": state.count,
                            "angle_degrees": state.angle_degrees,
                        }),
                        cx,
                    )?;
                }
            }
            self.pattern_task = None;
            let info = crate::session::builtin::BeginPatternInfo {
                active: false,
                mode: state.mode,
                definition: Some(definition),
                axis: state.axis,
                count: state.count,
                spacing: state.spacing,
                angle_degrees: state.angle_degrees,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }

        let info = self
            .pattern_task
            .as_ref()
            .expect("pattern_task initialized")
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }

    pub(super) fn apply_begin_chamfer(
        &mut self,
        params: &Value,
        cx: &mut gpui_kit::App,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginChamferParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid chamfer task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.chamfer_task = None;
            let info = crate::session::builtin::BeginChamferInfo {
                active: false,
                mode: parsed.mode.unwrap_or_default(),
                distance: parsed.distance.unwrap_or(1.5),
                ..Default::default()
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(distance) = parsed.distance
            && (!distance.is_finite() || distance <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "chamfer distance must be positive and finite".to_owned(),
            ));
        }
        if let Some(d_a) = parsed.distance_a
            && (!d_a.is_finite() || d_a <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "chamfer distance_a must be positive and finite".to_owned(),
            ));
        }
        if let Some(d_b) = parsed.distance_b
            && (!d_b.is_finite() || d_b <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "chamfer distance_b must be positive and finite".to_owned(),
            ));
        }
        if let Some(angle) = parsed.angle
            && (!angle.is_finite() || angle <= 0.0 || angle >= 180.0)
        {
            return Err(crate::session::CommandError::Refused(
                "chamfer angle must be in (0, 180) degrees".to_owned(),
            ));
        }
        if self.chamfer_task.is_none() {
            self.clear_interactive_tasks();
            let id = self.default_task_body_id();
            let picked = id
                .as_deref()
                .map(|target| self.session.selected_body_edges(target))
                .unwrap_or_default();
            self.chamfer_task = Some(ChamferTaskState {
                id,
                mode: parsed.mode.unwrap_or_default(),
                edges: picked,
                seed_edge: None,
                tangent_chain: false,
                distance: parsed.distance.unwrap_or(1.5),
                distance_a: parsed.distance_a.unwrap_or(1.5),
                distance_b: parsed.distance_b.unwrap_or(2.5),
                angle: parsed.angle.unwrap_or(45.0),
                face_a: parsed.face_a,
                typing: None,
            });
        }
        if let Some(state) = self.chamfer_task.as_mut() {
            if let Some(id) = parsed.id.filter(|s| !s.trim().is_empty()) {
                if state.id.as_deref() != Some(id.as_str()) {
                    state.edges = self.session.selected_body_edges(&id);
                    state.seed_edge = None;
                }
                state.id = Some(id);
            }
            if let Some(mode) = parsed.mode {
                state.mode = mode;
            }
            if let Some(edges) = parsed.edges {
                state.edges = edges;
            }
            if let Some(seed_edge) = parsed.seed_edge {
                state.seed_edge = Some(seed_edge);
                if state.edges.is_empty() {
                    state.edges = vec![seed_edge];
                }
            }
            if let Some(tc) = parsed.tangent_chain {
                state.tangent_chain = tc;
                if tc
                    && state.seed_edge.is_none()
                    && let Some(&first) = state.edges.first()
                {
                    state.seed_edge = Some(first);
                }
            }
            if let Some(distance) = parsed.distance {
                state.distance = distance;
                state.typing = None;
            }
            if let Some(d_a) = parsed.distance_a {
                state.distance_a = d_a;
            }
            if let Some(d_b) = parsed.distance_b {
                state.distance_b = d_b;
            }
            if let Some(angle) = parsed.angle {
                state.angle = angle;
            }
            if let Some(face_a) = parsed.face_a {
                state.face_a = Some(face_a);
            }
        }
        if parsed.commit {
            let state = self.chamfer_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active chamfer task".to_owned())
            })?;
            let id = state
                .id
                .or_else(|| self.default_task_body_id())
                .ok_or_else(|| {
                    crate::session::CommandError::Refused(
                        "create or select a solid body before chamfering".to_owned(),
                    )
                })?;
            let mut chamfer_params = match state.mode {
                crate::session::builtin::ChamferMode::Symmetric => json!({
                    "id": id,
                    "distance": state.distance,
                    "tangent_chain": state.tangent_chain,
                }),
                crate::session::builtin::ChamferMode::Asymmetric => json!({
                    "id": id,
                    "distance_a": state.distance_a,
                    "distance_b": state.distance_b,
                    "tangent_chain": state.tangent_chain,
                }),
                crate::session::builtin::ChamferMode::DistanceAngle => json!({
                    "id": id,
                    "distance": state.distance,
                    "angle": state.angle,
                    "tangent_chain": state.tangent_chain,
                }),
            };
            if !state.edges.is_empty() {
                chamfer_params["edges"] = json!(state.edges);
            }
            if let Some(seed_edge) = state.seed_edge {
                chamfer_params["seed_edge"] = json!(seed_edge);
            }
            if let Some(face_a) = state.face_a
                && state.mode != crate::session::builtin::ChamferMode::Symmetric
            {
                chamfer_params["face_a"] = json!(face_a);
            }
            self.call(cadio_model::commands::CHAMFER, chamfer_params, cx)?;
            self.chamfer_task = None;
            let info = crate::session::builtin::BeginChamferInfo {
                active: false,
                id: Some(id),
                mode: state.mode,
                edges: state.edges,
                seed_edge: state.seed_edge,
                tangent_chain: state.tangent_chain,
                distance: state.distance,
                distance_a: (state.mode == crate::session::builtin::ChamferMode::Asymmetric)
                    .then_some(state.distance_a),
                distance_b: (state.mode == crate::session::builtin::ChamferMode::Asymmetric)
                    .then_some(state.distance_b),
                angle: (state.mode == crate::session::builtin::ChamferMode::DistanceAngle)
                    .then_some(state.angle),
                face_a: state.face_a,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }
        let info = self
            .chamfer_task
            .as_ref()
            .expect("chamfer_task initialized")
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }

    pub(super) fn apply_begin_draft(
        &mut self,
        params: &Value,
        cx: &mut gpui_kit::App,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginDraftParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid draft task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.draft_task = None;
            let info = crate::session::builtin::BeginDraftInfo {
                active: false,
                id: None,
                faces: Vec::new(),
                neutral_plane: parsed.neutral_plane.unwrap_or_else(|| "xy".to_owned()),
                pull_direction: parsed.pull_direction.unwrap_or_else(|| "z".to_owned()),
                angle_degrees: parsed.angle_degrees.unwrap_or(5.0),
                committed: false,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(angle) = parsed.angle_degrees
            && (!angle.is_finite() || angle <= 0.0 || angle >= 45.0)
        {
            return Err(crate::session::CommandError::Refused(
                "draft angle_degrees must be in (0, 45) degrees".to_owned(),
            ));
        }
        if self.draft_task.is_none() {
            self.clear_interactive_tasks();
            let id = self.default_task_body_id();
            let picked = id
                .as_deref()
                .map(|target| self.session.selected_body_faces(target))
                .unwrap_or_default();
            self.draft_task = Some(DraftTaskState {
                id,
                faces: picked,
                neutral_plane: "xy".to_owned(),
                pull_direction: "z".to_owned(),
                angle_degrees: parsed.angle_degrees.unwrap_or(5.0),
                typing: None,
            });
        }
        if let Some(state) = self.draft_task.as_mut() {
            if let Some(id) = parsed.id.filter(|s| !s.trim().is_empty()) {
                if state.id.as_deref() != Some(id.as_str()) {
                    state.faces = self.session.selected_body_faces(&id);
                }
                state.id = Some(id);
            }
            if let Some(faces) = parsed.faces {
                state.faces = faces;
            }
            if let Some(plane) = parsed.neutral_plane.filter(|s| !s.trim().is_empty()) {
                state.neutral_plane = plane;
            }
            if let Some(dir) = parsed.pull_direction.filter(|s| !s.trim().is_empty()) {
                state.pull_direction = dir;
            }
            if let Some(angle) = parsed.angle_degrees {
                state.angle_degrees = angle;
                state.typing = None;
            }
        }
        if parsed.commit {
            let state = self.draft_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active draft task".to_owned())
            })?;
            let id = state
                .id
                .or_else(|| self.default_task_body_id())
                .ok_or_else(|| {
                    crate::session::CommandError::Refused(
                        "create or select a solid body before drafting".to_owned(),
                    )
                })?;
            let draft_params = json!({
                "id": id,
                "faces": state.faces,
                "neutral_plane": state.neutral_plane,
                "pull_direction": state.pull_direction,
                "angle_degrees": state.angle_degrees,
            });
            self.call(cadio_model::commands::DRAFT, draft_params, cx)?;
            self.draft_task = None;
            let info = crate::session::builtin::BeginDraftInfo {
                active: false,
                id: Some(id),
                faces: state.faces,
                neutral_plane: state.neutral_plane,
                pull_direction: state.pull_direction,
                angle_degrees: state.angle_degrees,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }
        let info = self
            .draft_task
            .as_ref()
            .expect("draft_task initialized")
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }

    pub(super) fn apply_begin_loft(
        &mut self,
        params: &Value,
        cx: &mut gpui_kit::App,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginLoftParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid loft task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.loft_task = None;
            let info = crate::session::builtin::BeginLoftInfo {
                active: false,
                ..Default::default()
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(m) = parsed.start_magnitude
            && (!m.is_finite() || m <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "loft start_magnitude must be positive and finite".to_owned(),
            ));
        }
        if let Some(m) = parsed.end_magnitude
            && (!m.is_finite() || m <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "loft end_magnitude must be positive and finite".to_owned(),
            ));
        }
        if self.loft_task.is_none() {
            self.clear_interactive_tasks();
            let initial_sections = self
                .session
                .selected_feature_ids()
                .into_iter()
                .filter(|sid| self.is_loft_section_feature(sid))
                .collect::<Vec<_>>();
            self.loft_task = Some(LoftTaskState {
                sections: initial_sections,
                start_tangent: parsed.start_tangent.clone(),
                end_tangent: parsed.end_tangent.clone(),
                start_magnitude: parsed.start_magnitude.unwrap_or(1.0),
                end_magnitude: parsed.end_magnitude.unwrap_or(1.0),
                name: parsed.name.clone(),
            });
        }
        if let Some(state) = self.loft_task.as_mut() {
            if let Some(sections) = parsed.sections {
                state.sections = sections;
            }
            if let Some(dir) = parsed.start_tangent {
                state.start_tangent = match &dir {
                    cadio_model::commands::DirectionRef::Named(s) if s.trim().is_empty() => None,
                    _ => Some(dir),
                };
            }
            if let Some(dir) = parsed.end_tangent {
                state.end_tangent = match &dir {
                    cadio_model::commands::DirectionRef::Named(s) if s.trim().is_empty() => None,
                    _ => Some(dir),
                };
            }
            if let Some(m) = parsed.start_magnitude {
                state.start_magnitude = m;
            }
            if let Some(m) = parsed.end_magnitude {
                state.end_magnitude = m;
            }
            if let Some(name) = parsed.name {
                state.name = if name.trim().is_empty() {
                    None
                } else {
                    Some(name)
                };
            }
        }
        if parsed.commit {
            let state = self.loft_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active loft task".to_owned())
            })?;
            let section_specs: Vec<Value> = state
                .sections
                .iter()
                .map(|feature| json!({ "feature": feature }))
                .collect();
            let mut loft_params = json!({
                "sections": section_specs,
            });
            if let Some(dir) = &state.start_tangent {
                loft_params["start_tangent"] = json!(dir);
            }
            if let Some(dir) = &state.end_tangent {
                loft_params["end_tangent"] = json!(dir);
            }
            if (state.start_magnitude - 1.0).abs() > f64::EPSILON {
                loft_params["start_magnitude"] = json!(state.start_magnitude);
            }
            if (state.end_magnitude - 1.0).abs() > f64::EPSILON {
                loft_params["end_magnitude"] = json!(state.end_magnitude);
            }
            if let Some(name) = &state.name {
                loft_params["name"] = json!(name);
            }
            self.call(cadio_model::commands::LOFT, loft_params, cx)?;
            self.loft_task = None;
            let info = crate::session::builtin::BeginLoftInfo {
                active: false,
                sections: state.sections,
                start_tangent: state.start_tangent,
                end_tangent: state.end_tangent,
                start_magnitude: Some(state.start_magnitude),
                end_magnitude: Some(state.end_magnitude),
                name: state.name,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }
        let info = self
            .loft_task
            .as_ref()
            .expect("loft_task initialized")
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }

    pub(super) fn apply_begin_push_pull(
        &mut self,
        params: &Value,
        cx: &mut gpui_kit::App,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginPushPullParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid push_pull task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.push_pull_task = None;
            self.clear_task_preview_cache();
            let info = crate::session::builtin::BeginPushPullInfo {
                active: false,
                id: None,
                mode: parsed.mode.unwrap_or_default(),
                faces: Vec::new(),
                distance: parsed.distance.unwrap_or(1.0),
                translation: parsed.translation.unwrap_or([0.0, 0.0, 1.0]),
                committed: false,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(distance) = parsed.distance
            && !distance.is_finite()
        {
            return Err(crate::session::CommandError::Refused(
                "offset distance must be finite".to_owned(),
            ));
        }
        if let Some(translation) = parsed.translation
            && translation.iter().any(|v| !v.is_finite())
        {
            return Err(crate::session::CommandError::Refused(
                "translation coordinates must be finite".to_owned(),
            ));
        }
        for val in [parsed.dx, parsed.dy, parsed.dz].into_iter().flatten() {
            if !val.is_finite() {
                return Err(crate::session::CommandError::Refused(
                    "translation coordinates must be finite".to_owned(),
                ));
            }
        }
        if self.push_pull_task.is_none() {
            self.clear_interactive_tasks();
            let id = self.default_task_body_id();
            let picked = id
                .as_deref()
                .map(|target| {
                    self.session
                        .selected_body_faces(target)
                        .into_iter()
                        .map(|idx| idx as u64)
                        .collect()
                })
                .unwrap_or_default();
            self.push_pull_task = Some(PushPullTaskState {
                id,
                mode: parsed.mode.unwrap_or_default(),
                faces: picked,
                distance: parsed.distance.unwrap_or(1.0),
                translation: parsed.translation.unwrap_or([0.0, 0.0, 1.0]),
                typing: None,
            });
        }
        if let Some(state) = self.push_pull_task.as_mut() {
            if let Some(id) = parsed.id.filter(|s| !s.trim().is_empty()) {
                if state.id.as_deref() != Some(id.as_str()) {
                    state.faces = self
                        .session
                        .selected_body_faces(&id)
                        .into_iter()
                        .map(|idx| idx as u64)
                        .collect();
                }
                state.id = Some(id);
            }
            if let Some(mode) = parsed.mode {
                state.mode = mode;
                state.typing = None;
            }
            if let Some(faces) = parsed.faces {
                state.faces = faces;
            }
            if let Some(distance) = parsed.distance {
                state.distance = distance;
                state.typing = None;
            }
            if let Some(translation) = parsed.translation {
                state.translation = translation;
                state.typing = None;
            }
            if let Some(dx) = parsed.dx {
                state.translation[0] = dx;
                state.typing = None;
            }
            if let Some(dy) = parsed.dy {
                state.translation[1] = dy;
                state.typing = None;
            }
            if let Some(dz) = parsed.dz {
                state.translation[2] = dz;
                state.typing = None;
            }
        }
        if parsed.commit {
            let state = self.push_pull_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active push_pull task".to_owned())
            })?;
            let id = state
                .id
                .or_else(|| self.default_task_body_id())
                .ok_or_else(|| {
                    crate::session::CommandError::Refused(
                        "create or select a solid body before direct editing".to_owned(),
                    )
                })?;
            match state.mode {
                crate::session::builtin::PushPullMode::Offset => {
                    self.call(
                        cadio_model::commands::OFFSET_FACES,
                        json!({
                            "id": id,
                            "faces": state.faces,
                            "distance": state.distance,
                        }),
                        cx,
                    )?;
                }
                crate::session::builtin::PushPullMode::Move => {
                    self.call(
                        cadio_model::commands::MOVE_FACES,
                        json!({
                            "id": id,
                            "faces": state.faces,
                            "translation": state.translation,
                        }),
                        cx,
                    )?;
                }
                crate::session::builtin::PushPullMode::Delete => {
                    self.call(
                        cadio_model::commands::DELETE_FACES,
                        json!({
                            "id": id,
                            "faces": state.faces,
                        }),
                        cx,
                    )?;
                }
            }
            self.push_pull_task = None;
            self.clear_task_preview_cache();
            let info = crate::session::builtin::BeginPushPullInfo {
                active: false,
                id: Some(id),
                mode: state.mode,
                faces: state.faces,
                distance: state.distance,
                translation: state.translation,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }
        self.refresh_task_preview();
        let info = self
            .push_pull_task
            .as_ref()
            .expect("push_pull_task initialized")
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }

    fn is_loft_section_feature(&self, id: &str) -> bool {
        self.session.features().iter().any(|f| {
            f.id == id
                && f.recipe.as_ref().is_some_and(|r| {
                    matches!(
                        r.command.as_str(),
                        cadio_model::commands::CREATE_PROFILE
                            | "doc.create_body"
                            | "doc.create_cylinder"
                            | "doc.create_slot"
                    )
                })
        })
    }

    fn loft_section_pool(&self) -> Vec<String> {
        self.session
            .features()
            .iter()
            .filter(|f| !f.suppressed && self.is_loft_section_feature(&f.id))
            .map(|f| f.id.clone())
            .collect()
    }

    pub(super) fn apply_config_draft(
        &mut self,
        params: &Value,
        cx: &mut gpui_kit::App,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::ConfigDraftParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid config draft params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.config_draft = None;
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(crate::session::builtin::ConfigDraftInfo {
                    active: false,
                    name: String::new(),
                    committed: false,
                })
                .unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if self.config_draft.is_none() && parsed.open != Some(false) {
            self.editing_doc_param = None;
            self.config_draft = Some(parsed.name.clone().unwrap_or_default());
        } else if let Some(name) = parsed.name {
            self.config_draft = Some(name);
        }
        if parsed.commit {
            let name = self.config_draft.clone().unwrap_or_default();
            let snapshot = self.session.evaluated_parameters().clone();
            self.call(
                cadio_model::commands::SET_CONFIGURATION,
                json!({
                    "name": name,
                    "parameters": snapshot,
                }),
                cx,
            )?;
            self.config_draft = None;
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(crate::session::builtin::ConfigDraftInfo {
                    active: false,
                    name,
                    committed: true,
                })
                .unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }
        let active = self.config_draft.is_some();
        let name = self.config_draft.clone().unwrap_or_default();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(crate::session::builtin::ConfigDraftInfo {
                active,
                name,
                committed: false,
            })
            .unwrap_or_else(|_| json!({ "active": active })),
            warnings: Vec::new(),
        })
    }

    pub(super) fn config_draft_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(mut buf) = self.config_draft.clone() else {
            return;
        };
        match event.keystroke.key.as_str() {
            "enter" | "return" => {
                let _ = self.call("ui.config_draft", json!({ "commit": true }), cx);
                cx.notify();
                return;
            }
            "escape" => {
                self.config_draft = None;
                cx.notify();
                return;
            }
            "backspace" => {
                buf.pop();
                self.config_draft = Some(buf);
                cx.notify();
                return;
            }
            _ => {}
        }
        if let Some(text) = event.keystroke.key_char.as_deref()
            && !text.is_empty()
            && text.chars().all(|ch| !ch.is_control())
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.platform
            && !event.keystroke.modifiers.alt
        {
            buf.push_str(text);
            self.config_draft = Some(buf);
            cx.notify();
        }
    }

    pub(super) fn commit_mirror_typing(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.mirror_task.as_mut().and_then(|m| m.typing.take()) else {
            return;
        };
        if let Ok(val) = text.trim().parse::<f64>()
            && val.is_finite()
        {
            let _ = self.call("ui.begin_mirror", json!({ "offset": val }), cx);
        }
    }

    pub(super) fn mirror_task_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(mut buf) = self.mirror_task.as_ref().and_then(|m| m.typing.clone()) else {
            return;
        };
        match event.keystroke.key.as_str() {
            "enter" | "return" => {
                self.commit_mirror_typing(cx);
                cx.notify();
                return;
            }
            "escape" => {
                if let Some(m) = self.mirror_task.as_mut() {
                    m.typing = None;
                }
                cx.notify();
                return;
            }
            "backspace" => {
                buf.pop();
                if let Some(m) = self.mirror_task.as_mut() {
                    m.typing = Some(buf);
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        if let Some(text) = event.keystroke.key_char.as_deref()
            && !text.is_empty()
            && text.chars().all(|ch| !ch.is_control())
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.platform
            && !event.keystroke.modifiers.alt
        {
            buf.push_str(text);
            if let Some(m) = self.mirror_task.as_mut() {
                m.typing = Some(buf);
            }
            cx.notify();
        }
    }

    pub(super) fn commit_pattern_typing(&mut self, cx: &mut Context<Self>) {
        let Some((field, text)) = self.pattern_task.as_mut().and_then(|p| p.typing.take()) else {
            return;
        };
        match field {
            PatternTaskField::Count => {
                if let Ok(val) = text.trim().parse::<i64>()
                    && val >= 2
                {
                    let _ = self.call("ui.begin_pattern", json!({ "count": val }), cx);
                }
            }
            PatternTaskField::Spacing => {
                if let Ok(val) = text.trim().parse::<f64>()
                    && val.is_finite()
                    && val > 0.0
                {
                    let _ = self.call("ui.begin_pattern", json!({ "spacing": val }), cx);
                }
            }
            PatternTaskField::Angle => {
                if let Ok(val) = text.trim().parse::<f64>()
                    && val.is_finite()
                    && val.abs() > 1e-9
                {
                    let _ = self.call("ui.begin_pattern", json!({ "angle_degrees": val }), cx);
                }
            }
        }
    }

    pub(super) fn pattern_task_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some((field, mut buf)) = self.pattern_task.as_ref().and_then(|p| p.typing.clone())
        else {
            return;
        };
        match event.keystroke.key.as_str() {
            "enter" | "return" => {
                self.commit_pattern_typing(cx);
                cx.notify();
                return;
            }
            "escape" => {
                if let Some(p) = self.pattern_task.as_mut() {
                    p.typing = None;
                }
                cx.notify();
                return;
            }
            "backspace" => {
                buf.pop();
                if let Some(p) = self.pattern_task.as_mut() {
                    p.typing = Some((field, buf));
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        if let Some(text) = event.keystroke.key_char.as_deref()
            && !text.is_empty()
            && text.chars().all(|ch| !ch.is_control())
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.platform
            && !event.keystroke.modifiers.alt
        {
            buf.push_str(text);
            if let Some(p) = self.pattern_task.as_mut() {
                p.typing = Some((field, buf));
            }
            cx.notify();
        }
    }

    pub(super) fn commit_chamfer_typing(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.chamfer_task.as_mut().and_then(|c| c.typing.take()) else {
            return;
        };
        if let Ok(val) = text.trim().parse::<f64>()
            && val.is_finite()
            && val > 0.0
        {
            let _ = self.call("ui.begin_chamfer", json!({ "distance": val }), cx);
        }
    }

    pub(super) fn chamfer_task_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(mut buf) = self.chamfer_task.as_ref().and_then(|c| c.typing.clone()) else {
            return;
        };
        match apply_typing_key(&mut buf, event) {
            TypingKeyOutcome::Submit => {
                self.commit_chamfer_typing(cx);
                cx.notify();
            }
            TypingKeyOutcome::Cancel => {
                if let Some(c) = self.chamfer_task.as_mut() {
                    c.typing = None;
                }
                cx.notify();
            }
            TypingKeyOutcome::Updated => {
                if let Some(c) = self.chamfer_task.as_mut() {
                    c.typing = Some(buf);
                }
                cx.notify();
            }
            TypingKeyOutcome::Ignored => {}
        }
    }

    pub(super) fn commit_draft_typing(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.draft_task.as_mut().and_then(|d| d.typing.take()) else {
            return;
        };
        if let Ok(val) = text.trim().parse::<f64>()
            && val.is_finite()
            && val > 0.0
            && val < 45.0
        {
            let _ = self.call("ui.begin_draft", json!({ "angle_degrees": val }), cx);
        }
    }

    pub(super) fn draft_task_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(mut buf) = self.draft_task.as_ref().and_then(|d| d.typing.clone()) else {
            return;
        };
        match apply_typing_key(&mut buf, event) {
            TypingKeyOutcome::Submit => {
                self.commit_draft_typing(cx);
                cx.notify();
            }
            TypingKeyOutcome::Cancel => {
                if let Some(d) = self.draft_task.as_mut() {
                    d.typing = None;
                }
                cx.notify();
            }
            TypingKeyOutcome::Updated => {
                if let Some(d) = self.draft_task.as_mut() {
                    d.typing = Some(buf);
                }
                cx.notify();
            }
            TypingKeyOutcome::Ignored => {}
        }
    }

    pub(super) fn commit_push_pull_typing(&mut self, cx: &mut Context<Self>) {
        let Some((field, text)) = self.push_pull_task.as_mut().and_then(|p| p.typing.take()) else {
            return;
        };
        if let Ok(val) = text.trim().parse::<f64>()
            && val.is_finite()
        {
            let params = match field {
                PushPullTaskField::Distance => json!({ "distance": val }),
                PushPullTaskField::Dx => json!({ "dx": val }),
                PushPullTaskField::Dy => json!({ "dy": val }),
                PushPullTaskField::Dz => json!({ "dz": val }),
            };
            let _ = self.call("ui.begin_push_pull", params, cx);
        }
    }

    pub(super) fn push_pull_task_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some((field, mut buf)) = self.push_pull_task.as_ref().and_then(|p| p.typing.clone())
        else {
            return;
        };
        match apply_typing_key(&mut buf, event) {
            TypingKeyOutcome::Submit => {
                self.commit_push_pull_typing(cx);
                cx.notify();
            }
            TypingKeyOutcome::Cancel => {
                if let Some(p) = self.push_pull_task.as_mut() {
                    p.typing = None;
                }
                cx.notify();
            }
            TypingKeyOutcome::Updated => {
                if let Some(p) = self.push_pull_task.as_mut() {
                    p.typing = Some((field, buf));
                }
                cx.notify();
            }
            TypingKeyOutcome::Ignored => {}
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn task_target_cycle_row(
        &self,
        t: &Tokens,
        label: &'static str,
        handle_name: &'static str,
        elem_id: &'static str,
        cmd_id: &'static str,
        param_key: &'static str,
        current_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let pool = self.task_entity_pool();
        let next_id = if pool.is_empty() {
            current_id.unwrap_or_default().to_owned()
        } else {
            let pos = current_id.and_then(|id| pool.iter().position(|f| f.id == id));
            let next_idx = pos.map(|i| (i + 1) % pool.len()).unwrap_or(0);
            pool[next_idx].id.clone()
        };
        let display = current_id
            .map(|id| {
                self.session
                    .features()
                    .iter()
                    .find(|f| f.id == id)
                    .map(|f| format!("{} ({id})", f.name))
                    .unwrap_or_else(|| id.to_owned())
            })
            .unwrap_or_else(|| "none".to_owned());
        let params = json!({ param_key: next_id });
        let row = div()
            .id(elem_id)
            .h(px(t.control_height))
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2()
            .rounded(px(t.radius_control))
            .bg(t.chip)
            .border_1()
            .border_color(t.rule)
            .text_size(px(t.text_micro))
            .child(div().text_color(t.muted).child(label))
            .child(
                div()
                    .min_w_0()
                    .text_ellipsis()
                    .text_color(t.ink)
                    .child(display),
            );
        if pool.is_empty() {
            named_disabled(handle_name, cmd_id, params, row).into_any_element()
        } else {
            let click_params = params.clone();
            named_command(
                handle_name,
                cmd_id,
                params,
                row.cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(cmd_id, click_params.clone(), cx);
                        cx.notify();
                    })),
            )
            .into_any_element()
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn task_stepper_row(
        &self,
        t: &Tokens,
        dec_handle: &'static str,
        val_handle: &'static str,
        inc_handle: &'static str,
        dec_id: &'static str,
        val_id: &'static str,
        inc_id: &'static str,
        cmd_id: &'static str,
        dec_params: Value,
        inc_params: Value,
        val_text: String,
        is_typing: bool,
        on_val_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dec_click = dec_params.clone();
        let inc_click = inc_params.clone();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .child(named_command(
                dec_handle,
                cmd_id,
                dec_params,
                div()
                    .id(dec_id)
                    .px(px(6.))
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .rounded(px(t.radius_control))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_micro))
                    .text_color(t.ink)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(cmd_id, dec_click.clone(), cx);
                        cx.notify();
                    }))
                    .child("−"),
            ))
            .child(named(
                val_handle,
                div()
                    .id(val_id)
                    .flex_1()
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_1()
                    .rounded(px(t.radius_control))
                    .bg(t.chip)
                    .border_1()
                    .border_color(if is_typing { t.accent } else { t.rule })
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if is_typing { t.accent_ink } else { t.ink })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        on_val_click(this, window, cx);
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }))
                    .child(val_text),
            ))
            .child(named_command(
                inc_handle,
                cmd_id,
                inc_params,
                div()
                    .id(inc_id)
                    .px(px(6.))
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .rounded(px(t.radius_control))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_micro))
                    .text_color(t.ink)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(cmd_id, inc_click.clone(), cx);
                        cx.notify();
                    }))
                    .child("+"),
            ))
            .into_any_element()
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn task_confirm_cancel_row(
        &self,
        t: &Tokens,
        confirm_handle: &'static str,
        cancel_handle: &'static str,
        confirm_id: &'static str,
        cancel_id: &'static str,
        confirm_label: &'static str,
        cmd_id: &'static str,
        can_commit: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let confirm_box = div()
            .id(confirm_id)
            .flex()
            .items_center()
            .justify_center()
            .h(px(t.control_height + 2.))
            .w_full()
            .rounded(px(t.radius_control))
            .bg(if can_commit { t.accent } else { t.chip })
            .text_size(px(t.text_body))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if can_commit { t.on_accent } else { t.dim })
            .child(confirm_label);
        let confirm_btn = if can_commit {
            named_command(
                confirm_handle,
                cmd_id,
                json!({ "commit": true }),
                confirm_box
                    .cursor_pointer()
                    .hover(|style| style.bg(t.accent_soft).text_color(t.accent_ink))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(cmd_id, json!({ "commit": true }), cx);
                        cx.notify();
                    })),
            )
        } else {
            named_disabled(
                confirm_handle,
                cmd_id,
                json!({ "commit": true }),
                confirm_box,
            )
        };
        let cancel_btn = named_command(
            cancel_handle,
            cmd_id,
            json!({ "cancel": true }),
            div()
                .id(cancel_id)
                .flex()
                .items_center()
                .justify_center()
                .h(px(t.control_height + 2.))
                .w_full()
                .rounded(px(t.radius_control))
                .border_1()
                .border_color(t.card_border)
                .bg(t.card)
                .text_size(px(t.text_body))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink)
                .cursor_pointer()
                .hover(|style| style.bg(t.pressed))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let _ = this.call(cmd_id, json!({ "cancel": true }), cx);
                    cx.notify();
                }))
                .child("Cancel"),
        );
        side_by_side_buttons(t, confirm_btn, cancel_btn).into_any_element()
    }

    #[inline(never)]
    fn task_choice_chip(
        t: &Tokens,
        handle_name: String,
        cmd_id: &'static str,
        params: Value,
        label: String,
        active: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let elem_id = handle_name.replace(':', "-");
        let click_params = params.clone();
        named_command(
            handle_name,
            cmd_id,
            params,
            div()
                .id(elem_id)
                .flex_1()
                .h(px(t.control_height))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(t.radius_control))
                .bg(if active { t.accent_soft } else { t.chip })
                .border_1()
                .border_color(if active { t.accent } else { t.rule })
                .text_size(px(t.text_micro))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active { t.accent_ink } else { t.ink })
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let _ = this.call(cmd_id, click_params.clone(), cx);
                    cx.notify();
                }))
                .child(label),
        )
    }

    #[inline(never)]
    fn inspector_mirror_task_card(
        &self,
        t: &Tokens,
        unit: &str,
        state: &MirrorTaskState,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut plane_row = div().flex().items_center().gap_1().w_full();
        for plane in [
            crate::session::builtin::MirrorPlaneName::Xy,
            crate::session::builtin::MirrorPlaneName::Xz,
            crate::session::builtin::MirrorPlaneName::Yz,
        ] {
            plane_row = plane_row.child(Self::task_choice_chip(
                t,
                format!("task:mirror:plane:{}", plane.as_str()),
                "ui.begin_mirror",
                json!({ "plane": plane.as_str() }),
                plane.label().to_owned(),
                state.plane == plane,
                cx,
            ));
        }
        let offset_text = match &state.typing {
            Some(buf) => format!("{buf}|"),
            None => format!("{:.2} {unit}", state.offset),
        };
        let current_offset = state.offset;
        let card = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(t.radius_control))
            .bg(t.status)
            .border_1()
            .border_color(t.accent)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child("MIRROR BODY"),
                    )
                    .child(
                        div()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.accent_soft)
                            .text_size(px(t.text_micro))
                            .text_color(t.accent_ink)
                            .child(state.plane.label()),
                    ),
            )
            .child(self.task_target_cycle_row(
                t,
                "Body",
                "task:mirror:target",
                "task-mirror-target",
                "ui.begin_mirror",
                "id",
                state.id.as_deref(),
                cx,
            ))
            .child(plane_row)
            .child(self.task_stepper_row(
                t,
                "task:mirror:offset_dec",
                "task:mirror:offset",
                "task:mirror:offset_inc",
                "task-mirror-offset-dec",
                "task-mirror-offset",
                "task-mirror-offset-inc",
                "ui.begin_mirror",
                json!({ "offset": state.offset - 5.0 }),
                json!({ "offset": state.offset + 5.0 }),
                offset_text,
                state.typing.is_some(),
                move |this, _, _| {
                    if let Some(m) = this.mirror_task.as_mut() {
                        m.typing = Some(format!("{current_offset:.2}"));
                    }
                },
                cx,
            ))
            .child(self.task_confirm_cancel_row(
                t,
                "task:mirror:confirm",
                "task:mirror:cancel",
                "task-mirror-confirm",
                "task-mirror-cancel",
                "Mirror",
                "ui.begin_mirror",
                state.id.is_some(),
                cx,
            ));
        named("task:mirror", card)
    }

    #[inline(never)]
    fn inspector_pattern_task_card(
        &self,
        t: &Tokens,
        unit: &str,
        state: &PatternTaskState,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut axis_row = div().flex().items_center().gap_1().w_full();
        for axis in [
            crate::session::builtin::PatternAxis::X,
            crate::session::builtin::PatternAxis::Y,
            crate::session::builtin::PatternAxis::Z,
        ] {
            axis_row = axis_row.child(Self::task_choice_chip(
                t,
                format!("task:pattern:axis:{}", axis.as_str()),
                "ui.begin_pattern",
                json!({ "axis": axis.as_str() }),
                format!("Axis {}", axis.label()),
                state.axis == axis,
                cx,
            ));
        }

        let typing_count = state
            .typing
            .as_ref()
            .filter(|(f, _)| *f == PatternTaskField::Count)
            .map(|(_, s)| format!("{s}|"));
        let count_text = typing_count
            .clone()
            .unwrap_or_else(|| format!("Count: {}", state.count));
        let cur_count = state.count;

        let metric_row = match state.mode {
            crate::session::builtin::PatternMode::Linear => {
                let typing_sp = state
                    .typing
                    .as_ref()
                    .filter(|(f, _)| *f == PatternTaskField::Spacing)
                    .map(|(_, s)| format!("{s}|"));
                let sp_text = typing_sp
                    .clone()
                    .unwrap_or_else(|| format!("Spacing: {:.1} {unit}", state.spacing));
                let cur_sp = state.spacing;
                self.task_stepper_row(
                    t,
                    "task:pattern:spacing_dec",
                    "task:pattern:spacing",
                    "task:pattern:spacing_inc",
                    "task-pattern-spacing-dec",
                    "task-pattern-spacing",
                    "task-pattern-spacing-inc",
                    "ui.begin_pattern",
                    json!({ "spacing": (state.spacing - 5.0).max(1.0) }),
                    json!({ "spacing": state.spacing + 5.0 }),
                    sp_text,
                    typing_sp.is_some(),
                    move |this, _, _| {
                        if let Some(p) = this.pattern_task.as_mut() {
                            p.typing = Some((PatternTaskField::Spacing, format!("{cur_sp:.1}")));
                        }
                    },
                    cx,
                )
            }
            crate::session::builtin::PatternMode::Circular => {
                let typing_ang = state
                    .typing
                    .as_ref()
                    .filter(|(f, _)| *f == PatternTaskField::Angle)
                    .map(|(_, s)| format!("{s}|"));
                let ang_text = typing_ang
                    .clone()
                    .unwrap_or_else(|| format!("Sweep: {:.0}°", state.angle_degrees));
                let cur_ang = state.angle_degrees;
                self.task_stepper_row(
                    t,
                    "task:pattern:angle_dec",
                    "task:pattern:angle",
                    "task:pattern:angle_inc",
                    "task-pattern-angle-dec",
                    "task-pattern-angle",
                    "task-pattern-angle-inc",
                    "ui.begin_pattern",
                    json!({ "angle_degrees": (state.angle_degrees - 45.0).max(15.0) }),
                    json!({ "angle_degrees": (state.angle_degrees + 45.0).min(360.0) }),
                    ang_text,
                    typing_ang.is_some(),
                    move |this, _, _| {
                        if let Some(p) = this.pattern_task.as_mut() {
                            p.typing = Some((PatternTaskField::Angle, format!("{cur_ang:.0}")));
                        }
                    },
                    cx,
                )
            }
        };

        let card = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(t.radius_control))
            .bg(t.status)
            .border_1()
            .border_color(t.accent)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child("PATTERN"),
                    )
                    .child(named_command(
                        "task:pattern:mode",
                        "ui.begin_pattern",
                        json!({ "toggle_mode": true }),
                        div()
                            .id("task-pattern-mode")
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(t.radius_chip))
                            .bg(t.accent_soft)
                            .border_1()
                            .border_color(t.accent)
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.accent_ink)
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.call(
                                    "ui.begin_pattern",
                                    json!({ "toggle_mode": true }),
                                    cx,
                                );
                                cx.notify();
                            }))
                            .child(state.mode.label()),
                    )),
            )
            .child(self.task_target_cycle_row(
                t,
                "Source",
                "task:pattern:target",
                "task-pattern-target",
                "ui.begin_pattern",
                "definition",
                state.definition.as_deref(),
                cx,
            ))
            .child(axis_row)
            .child(self.task_stepper_row(
                t,
                "task:pattern:count_dec",
                "task:pattern:count",
                "task:pattern:count_inc",
                "task-pattern-count-dec",
                "task-pattern-count",
                "task-pattern-count-inc",
                "ui.begin_pattern",
                json!({ "count": (state.count - 1).max(2) }),
                json!({ "count": state.count + 1 }),
                count_text,
                typing_count.is_some(),
                move |this, _, _| {
                    if let Some(p) = this.pattern_task.as_mut() {
                        p.typing = Some((PatternTaskField::Count, cur_count.to_string()));
                    }
                },
                cx,
            ))
            .child(metric_row)
            .child(self.task_confirm_cancel_row(
                t,
                "task:pattern:confirm",
                "task:pattern:cancel",
                "task-pattern-confirm",
                "task-pattern-cancel",
                "Pattern",
                "ui.begin_pattern",
                state.definition.is_some(),
                cx,
            ));
        named("task:pattern", card)
    }

    #[inline(never)]
    fn inspector_chamfer_task_card(
        &self,
        t: &Tokens,
        unit: &str,
        state: &ChamferTaskState,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let edge_count = state
            .id
            .as_deref()
            .and_then(|id| self.session.features().iter().find(|f| f.id == id))
            .and_then(|f| f.edge_count())
            .unwrap_or(0);
        let cur_seed = state
            .seed_edge
            .or_else(|| state.edges.first().copied())
            .unwrap_or(0);
        let prev_edge = cur_seed.saturating_sub(1);
        let next_edge = if edge_count > 0 {
            (cur_seed + 1) % edge_count
        } else {
            cur_seed + 1
        };
        let edge_label = if state.edges.is_empty() {
            "Edges: none picked".to_owned()
        } else if state.edges.len() == 1 {
            format!("Edge: #{}", state.edges[0])
        } else {
            format!("Edges: {} ({:?})", state.edges.len(), state.edges)
        };
        let dist_text = match &state.typing {
            Some(buf) => format!("{buf}|"),
            None => format!("Dist: {:.2} {unit}", state.distance),
        };
        let cur_dist = state.distance;
        let face_count = state
            .id
            .as_deref()
            .and_then(|id| self.session.features().iter().find(|f| f.id == id))
            .and_then(|f| f.face_count())
            .unwrap_or(0);
        let cur_face = state.face_a.unwrap_or(0) as usize;
        let prev_face = cur_face.saturating_sub(1);
        let next_face = if face_count > 0 {
            (cur_face + 1) % face_count
        } else {
            cur_face + 1
        };
        let mut mode_row = div().flex().items_center().gap_1().w_full();
        for mode in [
            crate::session::builtin::ChamferMode::Symmetric,
            crate::session::builtin::ChamferMode::Asymmetric,
            crate::session::builtin::ChamferMode::DistanceAngle,
        ] {
            let mode_key = match mode {
                crate::session::builtin::ChamferMode::Symmetric => "symmetric",
                crate::session::builtin::ChamferMode::Asymmetric => "asymmetric",
                crate::session::builtin::ChamferMode::DistanceAngle => "distance_angle",
            };
            mode_row = mode_row.child(Self::task_choice_chip(
                t,
                format!("task:chamfer:mode:{mode_key}"),
                "ui.begin_chamfer",
                json!({ "mode": mode_key }),
                mode.label().to_owned(),
                state.mode == mode,
                cx,
            ));
        }
        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(t.radius_control))
            .bg(t.status)
            .border_1()
            .border_color(t.accent)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child("CHAMFER EDGES"),
                    )
                    .child(Self::task_choice_chip(
                        t,
                        "task:chamfer:tangent_chain".to_owned(),
                        "ui.begin_chamfer",
                        json!({ "tangent_chain": !state.tangent_chain }),
                        if state.tangent_chain {
                            "Tangent Chain: ON".to_owned()
                        } else {
                            "Tangent Chain".to_owned()
                        },
                        state.tangent_chain,
                        cx,
                    )),
            )
            .child(mode_row)
            .child(self.task_target_cycle_row(
                t,
                "Body",
                "task:chamfer:target",
                "task-chamfer-target",
                "ui.begin_chamfer",
                "id",
                state.id.as_deref(),
                cx,
            ))
            .child(self.task_stepper_row(
                t,
                "task:chamfer:edge_dec",
                "task:chamfer:edge",
                "task:chamfer:edge_inc",
                "task-chamfer-edge-dec",
                "task-chamfer-edge",
                "task-chamfer-edge-inc",
                "ui.begin_chamfer",
                json!({ "edges": [prev_edge], "seed_edge": prev_edge }),
                json!({ "edges": [next_edge], "seed_edge": next_edge }),
                edge_label,
                false,
                move |this, _, cx| {
                    let _ = this.call(
                        "ui.begin_chamfer",
                        json!({ "edges": [next_edge], "seed_edge": next_edge }),
                        cx,
                    );
                },
                cx,
            ));
        match state.mode {
            crate::session::builtin::ChamferMode::Symmetric => {
                card = card.child(self.task_stepper_row(
                    t,
                    "task:chamfer:distance_dec",
                    "task:chamfer:distance",
                    "task:chamfer:distance_inc",
                    "task-chamfer-distance-dec",
                    "task-chamfer-distance",
                    "task-chamfer-distance-inc",
                    "ui.begin_chamfer",
                    json!({ "distance": (state.distance - 0.5).max(0.25) }),
                    json!({ "distance": state.distance + 0.5 }),
                    dist_text,
                    state.typing.is_some(),
                    move |this, _, _| {
                        if let Some(c) = this.chamfer_task.as_mut() {
                            c.typing = Some(format!("{cur_dist:.2}"));
                        }
                    },
                    cx,
                ));
            }
            crate::session::builtin::ChamferMode::Asymmetric => {
                card = card
                    .child(self.task_stepper_row(
                        t,
                        "task:chamfer:distance_a_dec",
                        "task:chamfer:distance_a",
                        "task:chamfer:distance_a_inc",
                        "task-chamfer-distance-a-dec",
                        "task-chamfer-distance-a",
                        "task-chamfer-distance-a-inc",
                        "ui.begin_chamfer",
                        json!({ "distance_a": (state.distance_a - 0.5).max(0.25) }),
                        json!({ "distance_a": state.distance_a + 0.5 }),
                        format!("D1: {:.2} {unit}", state.distance_a),
                        false,
                        move |_, _, _| {},
                        cx,
                    ))
                    .child(self.task_stepper_row(
                        t,
                        "task:chamfer:distance_b_dec",
                        "task:chamfer:distance_b",
                        "task:chamfer:distance_b_inc",
                        "task-chamfer-distance-b-dec",
                        "task-chamfer-distance-b",
                        "task-chamfer-distance-b-inc",
                        "ui.begin_chamfer",
                        json!({ "distance_b": (state.distance_b - 0.5).max(0.25) }),
                        json!({ "distance_b": state.distance_b + 0.5 }),
                        format!("D2: {:.2} {unit}", state.distance_b),
                        false,
                        move |_, _, _| {},
                        cx,
                    ))
                    .child(self.task_stepper_row(
                        t,
                        "task:chamfer:face_a_dec",
                        "task:chamfer:face_a",
                        "task:chamfer:face_a_inc",
                        "task-chamfer-face-a-dec",
                        "task-chamfer-face-a",
                        "task-chamfer-face-a-inc",
                        "ui.begin_chamfer",
                        json!({ "face_a": prev_face }),
                        json!({ "face_a": next_face }),
                        match state.face_a {
                            Some(f) => format!("Face A: #{f}"),
                            None => "Face A: auto".to_owned(),
                        },
                        false,
                        move |this, _, cx| {
                            let _ =
                                this.call("ui.begin_chamfer", json!({ "face_a": next_face }), cx);
                        },
                        cx,
                    ));
            }
            crate::session::builtin::ChamferMode::DistanceAngle => {
                card = card
                    .child(self.task_stepper_row(
                        t,
                        "task:chamfer:distance_dec",
                        "task:chamfer:distance",
                        "task:chamfer:distance_inc",
                        "task-chamfer-distance-dec",
                        "task-chamfer-distance",
                        "task-chamfer-distance-inc",
                        "ui.begin_chamfer",
                        json!({ "distance": (state.distance - 0.5).max(0.25) }),
                        json!({ "distance": state.distance + 0.5 }),
                        dist_text,
                        state.typing.is_some(),
                        move |this, _, _| {
                            if let Some(c) = this.chamfer_task.as_mut() {
                                c.typing = Some(format!("{cur_dist:.2}"));
                            }
                        },
                        cx,
                    ))
                    .child(self.task_stepper_row(
                        t,
                        "task:chamfer:angle_dec",
                        "task:chamfer:angle",
                        "task:chamfer:angle_inc",
                        "task-chamfer-angle-dec",
                        "task-chamfer-angle",
                        "task-chamfer-angle-inc",
                        "ui.begin_chamfer",
                        json!({ "angle": (state.angle - 5.0).max(5.0) }),
                        json!({ "angle": (state.angle + 5.0).min(85.0) }),
                        format!("Angle: {:.1} deg", state.angle),
                        false,
                        move |_, _, _| {},
                        cx,
                    ))
                    .child(self.task_stepper_row(
                        t,
                        "task:chamfer:face_a_dec",
                        "task:chamfer:face_a",
                        "task:chamfer:face_a_inc",
                        "task-chamfer-face-a-dec",
                        "task-chamfer-face-a",
                        "task-chamfer-face-a-inc",
                        "ui.begin_chamfer",
                        json!({ "face_a": prev_face }),
                        json!({ "face_a": next_face }),
                        match state.face_a {
                            Some(f) => format!("Face A: #{f}"),
                            None => "Face A: auto".to_owned(),
                        },
                        false,
                        move |this, _, cx| {
                            let _ =
                                this.call("ui.begin_chamfer", json!({ "face_a": next_face }), cx);
                        },
                        cx,
                    ));
            }
        }
        card = card.child(self.task_confirm_cancel_row(
            t,
            "task:chamfer:confirm",
            "task:chamfer:cancel",
            "task-chamfer-confirm",
            "task-chamfer-cancel",
            "Chamfer",
            "ui.begin_chamfer",
            state.id.is_some(),
            cx,
        ));
        named("task:chamfer", card)
    }

    #[inline(never)]
    fn inspector_draft_task_card(
        &self,
        t: &Tokens,
        state: &DraftTaskState,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let face_count = state
            .id
            .as_deref()
            .and_then(|id| self.session.features().iter().find(|f| f.id == id))
            .and_then(|f| f.face_count())
            .unwrap_or(0);
        let cur_face = state.faces.first().copied().unwrap_or(0);
        let prev_face = cur_face.saturating_sub(1);
        let next_face = if face_count > 0 {
            (cur_face + 1) % face_count
        } else {
            cur_face + 1
        };
        let face_label = if state.faces.is_empty() {
            "Faces: none picked".to_owned()
        } else {
            format!("Faces: {:?}", state.faces)
        };

        let mut plane_row = div().flex().items_center().gap_1().w_full();
        for plane in ["xy", "xz", "yz"] {
            plane_row = plane_row.child(Self::task_choice_chip(
                t,
                format!("task:draft:plane:{plane}"),
                "ui.begin_draft",
                json!({ "neutral_plane": plane }),
                plane.to_ascii_uppercase(),
                state.neutral_plane.eq_ignore_ascii_case(plane),
                cx,
            ));
        }
        let datum_planes = self.session.active_datum_plane_names();
        if !datum_planes.is_empty() {
            let next_plane = datum_planes
                .iter()
                .position(|n| n == &state.neutral_plane)
                .map(|i| datum_planes[(i + 1) % datum_planes.len()].clone())
                .unwrap_or_else(|| datum_planes[0].clone());
            let is_datum = datum_planes.contains(&state.neutral_plane);
            plane_row = plane_row.child(Self::task_choice_chip(
                t,
                "task:draft:plane:datum".to_owned(),
                "ui.begin_draft",
                json!({ "neutral_plane": next_plane }),
                if is_datum {
                    state.neutral_plane.clone()
                } else {
                    "Datum".to_owned()
                },
                is_datum,
                cx,
            ));
        }

        let mut dir_row = div().flex().items_center().gap_1().w_full();
        for dir in ["x", "y", "z"] {
            dir_row = dir_row.child(Self::task_choice_chip(
                t,
                format!("task:draft:dir:{dir}"),
                "ui.begin_draft",
                json!({ "pull_direction": dir }),
                format!("Pull {}", dir.to_ascii_uppercase()),
                state.pull_direction.eq_ignore_ascii_case(dir),
                cx,
            ));
        }
        let datum_dirs = self.session.active_datum_direction_names();
        if !datum_dirs.is_empty() {
            let next_dir = datum_dirs
                .iter()
                .position(|n| n == &state.pull_direction)
                .map(|i| datum_dirs[(i + 1) % datum_dirs.len()].clone())
                .unwrap_or_else(|| datum_dirs[0].clone());
            let is_datum = datum_dirs.contains(&state.pull_direction);
            dir_row = dir_row.child(Self::task_choice_chip(
                t,
                "task:draft:dir:datum".to_owned(),
                "ui.begin_draft",
                json!({ "pull_direction": next_dir }),
                if is_datum {
                    state.pull_direction.clone()
                } else {
                    "Axis".to_owned()
                },
                is_datum,
                cx,
            ));
        }

        let angle_text = match &state.typing {
            Some(buf) => format!("{buf}|"),
            None => format!("Angle: {:.1}°", state.angle_degrees),
        };
        let cur_angle = state.angle_degrees;

        let card = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(t.radius_control))
            .bg(t.status)
            .border_1()
            .border_color(t.accent)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child("DRAFT FACES"),
                    )
                    .child(
                        div()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.accent_soft)
                            .text_size(px(t.text_micro))
                            .text_color(t.accent_ink)
                            .child(format!(
                                "{} / {}",
                                state.neutral_plane, state.pull_direction
                            )),
                    ),
            )
            .child(self.task_target_cycle_row(
                t,
                "Body",
                "task:draft:target",
                "task-draft-target",
                "ui.begin_draft",
                "id",
                state.id.as_deref(),
                cx,
            ))
            .child(self.task_stepper_row(
                t,
                "task:draft:face_dec",
                "task:draft:face",
                "task:draft:face_inc",
                "task-draft-face-dec",
                "task-draft-face",
                "task-draft-face-inc",
                "ui.begin_draft",
                json!({ "faces": [prev_face] }),
                json!({ "faces": [next_face] }),
                face_label,
                false,
                move |this, _, cx| {
                    let _ = this.call("ui.begin_draft", json!({ "faces": [next_face] }), cx);
                },
                cx,
            ))
            .child(plane_row)
            .child(dir_row)
            .child(self.task_stepper_row(
                t,
                "task:draft:angle_dec",
                "task:draft:angle",
                "task:draft:angle_inc",
                "task-draft-angle-dec",
                "task-draft-angle",
                "task-draft-angle-inc",
                "ui.begin_draft",
                json!({ "angle_degrees": (state.angle_degrees - 1.0).max(0.5) }),
                json!({ "angle_degrees": (state.angle_degrees + 1.0).min(44.0) }),
                angle_text,
                state.typing.is_some(),
                move |this, _, _| {
                    if let Some(d) = this.draft_task.as_mut() {
                        d.typing = Some(format!("{cur_angle:.1}"));
                    }
                },
                cx,
            ))
            .child(self.task_confirm_cancel_row(
                t,
                "task:draft:confirm",
                "task:draft:cancel",
                "task-draft-confirm",
                "task-draft-cancel",
                "Draft",
                "ui.begin_draft",
                state.id.is_some(),
                cx,
            ));
        named("task:draft", card)
    }

    #[inline(never)]
    fn inspector_loft_task_card(
        &self,
        t: &Tokens,
        state: &LoftTaskState,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pool = self.loft_section_pool();
        let next_section = pool.iter().find(|id| !state.sections.contains(id)).cloned();
        let mut with_next = state.sections.clone();
        if let Some(next_id) = &next_section {
            with_next.push(next_id.clone());
        }
        let sections_label = if state.sections.is_empty() {
            "Sections: pick 2+ profiles".to_owned()
        } else {
            format!("Sections: {}", state.sections.join(" -> "))
        };
        let add_btn = Self::task_choice_chip(
            t,
            "task:loft:add_section".to_owned(),
            "ui.begin_loft",
            json!({ "sections": with_next }),
            next_section
                .as_deref()
                .map(|id| format!("+ {id}"))
                .unwrap_or_else(|| "All added".to_owned()),
            false,
            cx,
        );
        let clear_btn = Self::task_choice_chip(
            t,
            "task:loft:clear_sections".to_owned(),
            "ui.begin_loft",
            json!({ "sections": Vec::<String>::new() }),
            "Clear".to_owned(),
            false,
            cx,
        );
        let tangent_active = state.start_tangent.is_some() || state.end_tangent.is_some();
        let tangent_row = div()
            .flex()
            .items_center()
            .gap_1()
            .w_full()
            .child(Self::task_choice_chip(
                t,
                "task:loft:tangent:g0".to_owned(),
                "ui.begin_loft",
                json!({ "start_tangent": "", "end_tangent": "" }),
                "G0 Linear".to_owned(),
                !tangent_active,
                cx,
            ))
            .child(Self::task_choice_chip(
                t,
                "task:loft:tangent:g1".to_owned(),
                "ui.begin_loft",
                json!({ "start_tangent": "z", "end_tangent": "z" }),
                "G1 Tangent Z".to_owned(),
                tangent_active,
                cx,
            ));
        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(t.radius_control))
            .bg(t.status)
            .border_1()
            .border_color(t.accent)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child("LOFT SECTIONS"),
                    )
                    .child(
                        div()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.accent_soft)
                            .text_size(px(t.text_micro))
                            .text_color(t.accent_ink)
                            .child(format!("{} sections", state.sections.len())),
                    ),
            )
            .child(
                div()
                    .px(px(6.))
                    .py(px(3.))
                    .rounded(px(t.radius_control))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_micro))
                    .text_color(t.ink)
                    .child(sections_label),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .w_full()
                    .child(add_btn)
                    .child(clear_btn),
            )
            .child(tangent_row);
        if tangent_active {
            card = card.child(self.task_stepper_row(
                t,
                "task:loft:mag_dec",
                "task:loft:mag",
                "task:loft:mag_inc",
                "task-loft-mag-dec",
                "task-loft-mag",
                "task-loft-mag-inc",
                "ui.begin_loft",
                json!({
                    "start_magnitude": (state.start_magnitude - 0.25).max(0.25),
                    "end_magnitude": (state.end_magnitude - 0.25).max(0.25),
                }),
                json!({
                    "start_magnitude": state.start_magnitude + 0.25,
                    "end_magnitude": state.end_magnitude + 0.25,
                }),
                format!("Mag: {:.2}", state.start_magnitude),
                false,
                move |_, _, _| {},
                cx,
            ));
        }
        card = card.child(self.task_confirm_cancel_row(
            t,
            "task:loft:confirm",
            "task:loft:cancel",
            "task-loft-confirm",
            "task-loft-cancel",
            "Loft",
            "ui.begin_loft",
            state.sections.len() >= 2,
            cx,
        ));
        named("task:loft", card)
    }

    #[inline(never)]
    fn inspector_push_pull_task_card(
        &self,
        t: &Tokens,
        unit: &str,
        state: &PushPullTaskState,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let face_count = state
            .id
            .as_deref()
            .and_then(|id| self.session.features().iter().find(|f| f.id == id))
            .and_then(|f| f.face_count())
            .unwrap_or(0);
        let cur_face = state.faces.first().copied().unwrap_or(0) as usize;
        let prev_face = cur_face.saturating_sub(1);
        let next_face = if face_count > 0 {
            (cur_face + 1) % face_count
        } else {
            cur_face + 1
        };
        let face_label = if state.faces.is_empty() {
            "Faces: none picked".to_owned()
        } else if state.faces.len() == 1 {
            format!("1 face ({})", state.faces[0])
        } else {
            format!("{} faces ({:?})", state.faces.len(), state.faces)
        };

        let mut mode_row = div().flex().items_center().gap_1().w_full();
        for (mode, key) in [
            (crate::session::builtin::PushPullMode::Offset, "offset"),
            (crate::session::builtin::PushPullMode::Move, "move"),
            (crate::session::builtin::PushPullMode::Delete, "delete"),
        ] {
            mode_row = mode_row.child(Self::task_choice_chip(
                t,
                format!("task:push_pull:mode:{key}"),
                "ui.begin_push_pull",
                json!({ "mode": key }),
                mode.label().to_owned(),
                state.mode == mode,
                cx,
            ));
        }

        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(6.))
            .rounded(px(t.radius_control))
            .bg(t.status)
            .border_1()
            .border_color(t.accent)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child("DIRECT PUSH / PULL"),
                    )
                    .child(
                        div()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.accent_soft)
                            .text_size(px(t.text_micro))
                            .text_color(t.accent_ink)
                            .child(state.mode.label()),
                    ),
            )
            .child(mode_row)
            .child(self.task_target_cycle_row(
                t,
                "Body",
                "task:push_pull:target",
                "task-push-pull-target",
                "ui.begin_push_pull",
                "id",
                state.id.as_deref(),
                cx,
            ))
            .child(self.task_stepper_row(
                t,
                "task:push_pull:face_dec",
                "task:push_pull:face",
                "task:push_pull:face_inc",
                "task-push-pull-face-dec",
                "task-push-pull-face",
                "task-push-pull-face-inc",
                "ui.begin_push_pull",
                json!({ "faces": [prev_face] }),
                json!({ "faces": [next_face] }),
                face_label,
                false,
                move |this, _, cx| {
                    let _ = this.call("ui.begin_push_pull", json!({ "faces": [next_face] }), cx);
                },
                cx,
            ));

        match state.mode {
            crate::session::builtin::PushPullMode::Offset => {
                let typing_dist = state
                    .typing
                    .as_ref()
                    .filter(|(f, _)| *f == PushPullTaskField::Distance)
                    .map(|(_, s)| format!("{s}|"));
                let dist_text = typing_dist
                    .clone()
                    .unwrap_or_else(|| format!("Distance: {:.2} {unit}", state.distance));
                let cur_dist = state.distance;
                card = card.child(self.task_stepper_row(
                    t,
                    "task:push_pull:distance_dec",
                    "task:push_pull:distance",
                    "task:push_pull:distance_inc",
                    "task-push-pull-distance-dec",
                    "task-push-pull-distance",
                    "task-push-pull-distance-inc",
                    "ui.begin_push_pull",
                    json!({ "distance": state.distance - 0.5 }),
                    json!({ "distance": state.distance + 0.5 }),
                    dist_text,
                    typing_dist.is_some(),
                    move |this, _, _| {
                        if let Some(p) = this.push_pull_task.as_mut() {
                            p.typing =
                                Some((PushPullTaskField::Distance, format!("{cur_dist:.2}")));
                        }
                    },
                    cx,
                ));
            }
            crate::session::builtin::PushPullMode::Move => {
                for (axis_idx, field, label, key, dec_h, mid_h, inc_h, dec_id, mid_id, inc_id) in [
                    (
                        0usize,
                        PushPullTaskField::Dx,
                        "dX",
                        "dx",
                        "task:push_pull:dx_dec",
                        "task:push_pull:dx",
                        "task:push_pull:dx_inc",
                        "task-push-pull-dx-dec",
                        "task-push-pull-dx",
                        "task-push-pull-dx-inc",
                    ),
                    (
                        1usize,
                        PushPullTaskField::Dy,
                        "dY",
                        "dy",
                        "task:push_pull:dy_dec",
                        "task:push_pull:dy",
                        "task:push_pull:dy_inc",
                        "task-push-pull-dy-dec",
                        "task-push-pull-dy",
                        "task-push-pull-dy-inc",
                    ),
                    (
                        2usize,
                        PushPullTaskField::Dz,
                        "dZ",
                        "dz",
                        "task:push_pull:dz_dec",
                        "task:push_pull:dz",
                        "task:push_pull:dz_inc",
                        "task-push-pull-dz-dec",
                        "task-push-pull-dz",
                        "task-push-pull-dz-inc",
                    ),
                ] {
                    let cur = state.translation[axis_idx];
                    let typing_axis = state
                        .typing
                        .as_ref()
                        .filter(|(f, _)| *f == field)
                        .map(|(_, s)| format!("{s}|"));
                    let text = typing_axis
                        .clone()
                        .unwrap_or_else(|| format!("{label}: {cur:.2} {unit}"));
                    card = card.child(self.task_stepper_row(
                        t,
                        dec_h,
                        mid_h,
                        inc_h,
                        dec_id,
                        mid_id,
                        inc_id,
                        "ui.begin_push_pull",
                        json!({ key: cur - 0.5 }),
                        json!({ key: cur + 0.5 }),
                        text,
                        typing_axis.is_some(),
                        move |this, _, _| {
                            if let Some(p) = this.push_pull_task.as_mut() {
                                p.typing = Some((field, format!("{cur:.2}")));
                            }
                        },
                        cx,
                    ));
                }
            }
            crate::session::builtin::PushPullMode::Delete => {
                card = card.child(
                    div()
                        .px(px(6.))
                        .py(px(3.))
                        .rounded(px(t.radius_control))
                        .bg(t.chip)
                        .border_1()
                        .border_color(t.rule)
                        .text_size(px(t.text_micro))
                        .text_color(t.dim)
                        .child("Deletes selected faces and closes analytic boundary gaps"),
                );
            }
        }

        let preview_banner = match &self.task_preview.state {
            super::task_preview::TaskPreviewState::Refused { reason, .. } => named(
                "task:push_pull:refusal",
                div()
                    .id("task-push-pull-refusal")
                    .px(px(6.))
                    .py(px(3.))
                    .rounded(px(t.radius_control))
                    .bg(t.card)
                    .border_1()
                    .border_color(t.warning)
                    .text_size(px(t.text_micro))
                    .line_height(px(t.text_micro + 3.))
                    .text_color(t.warning)
                    .child(reason.clone()),
            ),
            super::task_preview::TaskPreviewState::Ready(_) => named(
                "task:push_pull:preview",
                div()
                    .id("task-push-pull-preview")
                    .px(px(6.))
                    .py(px(3.))
                    .rounded(px(t.radius_control))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.ok)
                    .text_size(px(t.text_micro))
                    .text_color(t.ok)
                    .child(format!(
                        "Live preview ready ({} face{})",
                        state.faces.len(),
                        if state.faces.len() == 1 { "" } else { "s" }
                    )),
            ),
            _ => named(
                "task:push_pull:preview",
                div()
                    .id("task-push-pull-preview")
                    .px(px(6.))
                    .py(px(3.))
                    .rounded(px(t.radius_control))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_micro))
                    .text_color(t.muted)
                    .child(if state.faces.is_empty() {
                        "Pick face(s) in viewport or step Face #".to_owned()
                    } else {
                        "Preview paused".to_owned()
                    }),
            ),
        };
        card = card
            .child(preview_banner)
            .child(self.task_confirm_cancel_row(
                t,
                "task:push_pull:confirm",
                "task:push_pull:cancel",
                "task-push-pull-confirm",
                "task-push-pull-cancel",
                state.mode.label(),
                "ui.begin_push_pull",
                state.id.is_some(),
                cx,
            ));
        named("task:push_pull", card)
    }

    #[inline(never)]
    fn inspector_heal_section(
        &self,
        t: &Tokens,
        feature: &Feature,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let body = feature.body.as_deref()?;
        let open_edges = crate::session::body_open_edges(body);
        let heal_report = self
            .last_heal_report
            .as_ref()
            .filter(|(id, rev, _)| id == &feature.id && *rev == self.session.revision())
            .map(|(_, _, report)| report);
        if open_edges == 0 && heal_report.is_none() {
            return None;
        }
        let target_id = feature.id.clone();
        let mut box_el = div()
            .mt_1()
            .p_2()
            .rounded(px(t.radius_control))
            .bg(t.status)
            .border_1()
            .border_color(if open_edges > 0 { t.warning } else { t.ok })
            .flex()
            .flex_col()
            .gap(px(4.));

        if open_edges > 0 {
            let heal_params = json!({ "id": target_id });
            let click_params = heal_params.clone();
            box_el = box_el
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.warning)
                                .child("OPEN BOUNDARY"),
                        )
                        .child(
                            div()
                                .px(px(4.))
                                .rounded(px(t.radius_chip))
                                .bg(t.chip)
                                .text_size(px(t.text_micro))
                                .text_color(t.warning)
                                .child(format!("{open_edges} open edges")),
                        ),
                )
                .child(named_command(
                    "inspector:heal",
                    cadio_model::commands::HEAL,
                    heal_params,
                    div()
                        .id("inspector-heal")
                        .h(px(t.control_height + 2.))
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(t.radius_control))
                        .bg(t.accent_soft)
                        .border_1()
                        .border_color(t.accent)
                        .text_size(px(t.text_caption))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.accent_ink)
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ =
                                this.call(cadio_model::commands::HEAL, click_params.clone(), cx);
                            cx.notify();
                        }))
                        .child("Heal"),
                ));
        }

        if let Some(report) = heal_report {
            let mut report_box = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.muted)
                                .child("HEAL REPORT"),
                        )
                        .child(
                            div()
                                .px(px(4.))
                                .rounded(px(t.radius_chip))
                                .bg(t.chip)
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if report.closed_after { t.ok } else { t.warning })
                                .child(if report.closed_after {
                                    "Closed"
                                } else {
                                    "Open"
                                }),
                        ),
                )
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(t.dim)
                        .child(format!(
                            "Sewn: {} · Micro: {} · PCurves: {} · Flipped: {}",
                            report.sewn_edges,
                            report.collapsed_micro_edges,
                            report.resynced_pcurves,
                            report.flipped_faces
                        )),
                )
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(t.dim)
                        .child(format!(
                            "Tol inflation: {:.3e}",
                            report.max_tolerance_inflation
                        )),
                )
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(t.dim)
                        .child(rule_stats_text(&report.rule_stats)),
                );
            for note in &report.notes {
                report_box = report_box.child(
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(t.muted)
                        .child(note.clone()),
                );
            }
            box_el = box_el.child(named_div("inspector:heal:report", report_box));
        }

        Some(box_el.into_any_element())
    }

    #[inline(never)]
    fn inspector_recognized_features_section(
        &self,
        t: &Tokens,
        feature: &Feature,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let target_id = feature.id.clone();
        let detect_params = json!({ "id": target_id });
        let click_detect = detect_params.clone();
        let detect_btn = named_command(
            "inspector:recognized_features:detect",
            "observe.recognize_features",
            detect_params,
            div()
                .id("inspector-recognized-features-detect")
                .flex_none()
                .px(px(5.))
                .py(px(1.))
                .rounded(px(t.radius_chip))
                .bg(t.accent_soft)
                .border_1()
                .border_color(t.accent)
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.accent_ink)
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let _ = this.call("observe.recognize_features", click_detect.clone(), cx);
                    cx.notify();
                }))
                .child("Detect"),
        );

        let cached = self
            .recognized_features
            .as_ref()
            .filter(|(id, rev, _)| id == &feature.id && *rev == self.session.revision())
            .map(|(_, _, info)| info);

        let mut section = div().mt_1().flex().flex_col().gap(px(3.)).py(px(2.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(t.row_height))
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.muted)
                        .child("RECOGNIZED FEATURES"),
                )
                .child(detect_btn),
        );

        if let Some(info) = cached {
            if info.features.is_empty() {
                section = section.child(
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(t.dim)
                        .child("No features recognized"),
                );
            } else {
                for (i, entry) in info.features.iter().enumerate() {
                    let defeature_params = json!({
                        "id": target_id,
                        "mode": "faces",
                        "faces": entry.faces,
                    });
                    let click_defeature = defeature_params.clone();
                    let remove_btn = named_command(
                        format!("inspector:recognized_features:remove:{i}"),
                        cadio_model::commands::DEFEATURE,
                        defeature_params,
                        div()
                            .id(("inspector-recognized-remove", i))
                            .flex_none()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(t.radius_chip))
                            .bg(t.card)
                            .border_1()
                            .border_color(t.card_border)
                            .text_size(px(t.text_micro))
                            .text_color(t.ink)
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = this.call(
                                    cadio_model::commands::DEFEATURE,
                                    click_defeature.clone(),
                                    cx,
                                );
                                cx.notify();
                            }))
                            .child("Remove"),
                    );
                    let row = named(
                        format!("inspector:recognized_features:item:{i}"),
                        div()
                            .id(("inspector-recognized-item", i))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .px(px(6.))
                            .py(px(3.))
                            .rounded(px(t.radius_control))
                            .bg(t.status)
                            .border_1()
                            .border_color(t.rule)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .flex_1()
                                    .child(
                                        div()
                                            .text_size(px(t.text_micro))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.ink)
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(format!(
                                                "{} ({}f)",
                                                entry.label,
                                                entry.faces.len()
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(t.text_micro))
                                            .text_color(t.dim)
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(entry.summary.clone()),
                                    ),
                            )
                            .child(remove_btn),
                    );
                    section = section.child(row);
                }
            }
        } else {
            section = section.child(
                div()
                    .text_size(px(t.text_micro))
                    .text_color(t.dim)
                    .child("Click Detect to inspect boundary features"),
            );
        }

        named_div("inspector:recognized_features", section).into_any_element()
    }

    #[inline(never)]
    /// Drawing sheets and the views on them, with the placement, scale and association each
    /// view states. A sheet is a document statement, so this panel shows what it says rather than
    /// offering an edit it cannot make: the sheet's own numbers come from the command that
    /// created it, and pressing a row opens it in the 2D view.
    fn inspector_drawings_section(
        &self,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if !self.session.has_drawing_sheets() {
            return None;
        }
        let mut card = div().flex().flex_col().gap(px(2.)).py(px(2.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(t.row_height))
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.muted)
                        .child("PRODUCTION DRAWINGS"),
                )
                .child(
                    div()
                        .px_1()
                        .rounded(px(t.radius_chip))
                        .bg(t.chip)
                        .text_size(px(t.text_micro))
                        .text_color(t.chip_ink)
                        .child(self.session.drawing_sheets().len().to_string()),
                ),
        );
        for (name, sheet) in self.session.drawing_sheets() {
            let open_name = name.clone();
            let drawings_here = sheet.views.len();
            card = card.child(named_command(
                format!("inspector:sheet:{}", name),
                "ui.drawing_view",
                json!({ "open": true, "sheet": name.clone() }),
                div()
                    .id(format!("inspector-sheet:{}", name))
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(t.row_height))
                    .px_1()
                    .rounded(px(t.radius_control))
                    .bg(if self.drawing_view_state.sheet() == Some(name.as_str()) {
                        t.accent_soft
                    } else {
                        t.status
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(
                            "ui.drawing_view",
                            json!({ "open": true, "sheet": open_name.clone() }),
                            cx,
                        );
                        cx.notify();
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(t.text_body))
                            .text_color(t.ink)
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px_1()
                            .rounded(px(t.radius_chip))
                            .bg(t.chip)
                            .text_size(px(t.text_micro))
                            .text_color(t.dim)
                            .child(format!(
                                "{:.0}x{:.0} · {drawings_here} {}",
                                sheet.size_mm()[0],
                                sheet.size_mm()[1],
                                if drawings_here == 1 { "view" } else { "views" }
                            )),
                    ),
            ));
            for (view, spec) in &sheet.views {
                let placement = spec.placement();
                let annotations = sheet.annotations_of(view).len();
                let mut summary = format!(
                    "{} · {} · {:.2}:1 · ({:.0}, {:.0})",
                    spec.label(),
                    view_kind_name(spec),
                    placement.scale,
                    placement.origin_mm[0],
                    placement.origin_mm[1]
                );
                if let Some(parent) = spec.detail_parent() {
                    summary.push_str(&format!(" · of {parent}"));
                }
                if annotations > 0 {
                    summary.push_str(&format!(" · {annotations} dim"));
                }
                card = card.child(named(
                    format!("inspector:sheet:{}:view:{}", name, view),
                    div().ml_2().pl_2().border_l_1().border_color(t.rule).child(
                        div()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .h(px(t.row_height - 2.))
                            .text_size(px(t.text_micro))
                            .text_color(t.muted)
                            .child(summary),
                    ),
                ));
            }
            // What the sheet's own resolution says right now: a view whose body vanished, or an
            // annotation whose edge is stale, has to be visible here rather than only on the sheet.
            match self.session.resolve_drawing_sheet(name, false) {
                Ok(resolved) => {
                    card = card.child(
                        div().ml_2().pl_2().child(
                            div()
                                .min_w_0()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .h(px(t.row_height - 2.))
                                .text_size(px(t.text_micro))
                                .text_color(t.dim)
                                .child(format!(
                                    "resolves: {} curves · {} dims · {} callouts",
                                    resolved.curves, resolved.annotations, resolved.callouts
                                )),
                        ),
                    );
                }
                Err(error) => {
                    card = card.child(
                        div().ml_2().pl_2().child(
                            div()
                                .min_w_0()
                                .h(px(t.row_height - 2.))
                                .text_size(px(t.text_micro))
                                .text_color(t.warning)
                                .child(format!("stale: {error}")),
                        ),
                    );
                }
            }
        }
        Some(
            named_div("inspector:drawings", card)
                .flex_none()
                .into_any_element(),
        )
    }

    /// The external parts this document links, and one press that refreshes the ones that changed.
    fn inspector_links_section(
        &self,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let links = self.session.linked_components();
        if links.is_empty() {
            return None;
        }
        let changed = links.iter().filter(|link| link.changed).count();
        let mut card = div().flex().flex_col().gap(px(2.)).py(px(2.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(t.row_height))
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.muted)
                        .child("LINKED PARTS"),
                )
                .child(named_command(
                    "inspector:links:reload",
                    "doc.reload_links",
                    json!({}),
                    div()
                        .id("inspector-links-reload")
                        .flex_none()
                        .px(px(5.))
                        .rounded(px(t.radius_chip))
                        .bg(if changed > 0 { t.accent_soft } else { t.chip })
                        .border_1()
                        .border_color(if changed > 0 { t.accent } else { t.rule })
                        .text_size(px(t.text_micro))
                        .text_color(if changed > 0 { t.accent_ink } else { t.dim })
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .child(if changed > 0 {
                            format!("Reload {changed}")
                        } else {
                            "Reload".to_owned()
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            let _ = this.call("doc.reload_links", json!({}), cx);
                            cx.notify();
                        })),
                )),
        );
        for link in &links {
            let definition = link.definition.clone();
            let status = if !link.readable {
                ("missing", t.warning)
            } else if link.changed {
                ("changed", t.warning)
            } else {
                ("current", t.muted)
            };
            card = card.child(named_command(
                format!("inspector:link:{}", link.definition),
                "doc.reload_links",
                json!({ "definition": link.definition }),
                div()
                    .id(format!("inspector-link:{}", link.definition))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .px_1()
                    .py_1()
                    .rounded(px(t.radius_control))
                    .bg(t.status)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(
                            "doc.reload_links",
                            json!({ "definition": definition.clone() }),
                            cx,
                        );
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .min_w_0()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(t.text_body))
                                    .text_color(t.ink)
                                    .child(link.definition.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .px_1()
                                    .rounded(px(t.radius_chip))
                                    .bg(t.chip)
                                    .text_size(px(t.text_micro))
                                    .text_color(status.1)
                                    .child(status.0),
                            ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(t.text_micro))
                            .text_color(t.muted)
                            .child(format!(
                                "{} · {} {} · {} part{}",
                                link.path,
                                link.quantity,
                                if link.quantity == 1 {
                                    "place"
                                } else {
                                    "places"
                                },
                                link.parts.len(),
                                if link.parts.len() == 1 { "" } else { "s" }
                            )),
                    ),
            ));
        }
        Some(
            named_div("inspector:links", card)
                .flex_none()
                .into_any_element(),
        )
    }

    fn inspector_configurations_section(
        &self,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let configs = self.session.configurations();
        let active_config = self.session.active_configuration();
        let add_btn = named_command(
            "inspector:config:add",
            "ui.config_draft",
            json!({ "open": true }),
            div()
                .id("inspector-config-add")
                .flex_none()
                .px(px(5.))
                .py(px(1.))
                .rounded(px(t.radius_chip))
                .bg(if self.config_draft.is_some() {
                    t.accent_soft
                } else {
                    t.chip
                })
                .border_1()
                .border_color(if self.config_draft.is_some() {
                    t.accent
                } else {
                    t.rule
                })
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.accent_ink)
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_click(cx.listener(|this, _, window, cx| {
                    let _ = this.call("ui.config_draft", json!({ "open": true }), cx);
                    window.focus(&this.focus, cx);
                    cx.notify();
                }))
                .child("+ Config"),
        );
        let mut config_box = div().flex().flex_col().gap(px(3.)).py(px(2.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .h(px(t.row_height))
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.muted)
                        .child("CONFIGURATIONS"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(t.text_micro))
                                .text_color(t.dim)
                                .whitespace_nowrap()
                                .child(active_config.unwrap_or("base").to_owned()),
                        )
                        .child(add_btn),
                ),
        );
        if let Some(draft_name) = &self.config_draft {
            let display_name = format!("{draft_name}|");
            config_box = config_box.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(named(
                        "inspector:config:input",
                        div()
                            .id("inspector-config-input")
                            .flex_1()
                            .min_w_0()
                            .h(px(t.control_height))
                            .flex()
                            .items_center()
                            .px(px(6.))
                            .rounded(px(t.radius_control))
                            .bg(t.status)
                            .border_1()
                            .border_color(t.accent)
                            .text_size(px(t.text_micro))
                            .text_color(t.ink)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                window.focus(&this.focus, cx);
                                cx.notify();
                            }))
                            .child(display_name),
                    ))
                    .child(named_command(
                        "inspector:config:confirm",
                        "ui.config_draft",
                        json!({ "commit": true }),
                        div()
                            .id("inspector-config-confirm")
                            .px(px(6.))
                            .h(px(t.control_height))
                            .flex()
                            .items_center()
                            .rounded(px(t.radius_control))
                            .bg(t.accent)
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.on_accent)
                            .cursor_pointer()
                            .hover(|style| style.bg(t.accent_soft).text_color(t.accent_ink))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.call("ui.config_draft", json!({ "commit": true }), cx);
                                cx.notify();
                            }))
                            .child("Save"),
                    ))
                    .child(named_command(
                        "inspector:config:cancel",
                        "ui.config_draft",
                        json!({ "cancel": true }),
                        div()
                            .id("inspector-config-cancel")
                            .px(px(5.))
                            .h(px(t.control_height))
                            .flex()
                            .items_center()
                            .rounded(px(t.radius_control))
                            .bg(t.chip)
                            .border_1()
                            .border_color(t.rule)
                            .text_size(px(t.text_micro))
                            .text_color(t.dim)
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.call("ui.config_draft", json!({ "cancel": true }), cx);
                                cx.notify();
                            }))
                            .child("×"),
                    )),
            );
        }
        if !configs.is_empty() {
            let mut pills = div().flex().flex_wrap().gap_1();
            for cfg_name in configs.keys() {
                let is_active = active_config == Some(cfg_name.as_str());
                let click_name = cfg_name.clone();
                let remove_name = cfg_name.clone();
                let pill = named_command(
                    format!("inspector:config:{cfg_name}"),
                    "doc.activate_configuration",
                    json!({ "name": cfg_name }),
                    div()
                        .id(format!("inspector-config-{cfg_name}"))
                        .flex_none()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(t.radius_chip))
                        .bg(if is_active { t.accent_soft } else { t.chip })
                        .border_1()
                        .border_color(if is_active { t.accent } else { t.rule })
                        .text_size(px(t.text_micro))
                        .font_weight(if is_active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if is_active { t.accent_ink } else { t.ink })
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.call(
                                "doc.activate_configuration",
                                json!({ "name": click_name.clone() }),
                                cx,
                            );
                            cx.notify();
                        }))
                        .child(cfg_name.clone()),
                );
                let remove_btn = named_command(
                    format!("inspector:config:remove:{cfg_name}"),
                    "doc.remove_configuration",
                    json!({ "name": cfg_name }),
                    div()
                        .id(format!("inspector-config-remove-{cfg_name}"))
                        .flex_none()
                        .px(px(4.))
                        .py(px(1.))
                        .rounded(px(t.radius_chip))
                        .bg(t.chip)
                        .border_1()
                        .border_color(t.rule)
                        .text_size(px(t.text_micro))
                        .text_color(t.dim)
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover).text_color(t.ink))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.call(
                                "doc.remove_configuration",
                                json!({ "name": remove_name.clone() }),
                                cx,
                            );
                            cx.notify();
                        }))
                        .child("×"),
                );
                pills = pills.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child(pill)
                        .child(remove_btn),
                );
            }
            config_box = config_box.child(pills);
            named_div("inspector:configurations", config_box).into_any_element()
        } else {
            named_div("inspector:configurations:header", config_box).into_any_element()
        }
    }

    fn report(&self) -> ReportInfo {
        let _guard = crate::trace::Guard::new(crate::trace::start(), "report");
        let ui = UiSnapshot {
            agent: crate::agent::AgentState::default(),
            capture: Some(crate::gpu::capture),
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
        let mut scratch = Session::new();
        scratch.replace_with(self.session.clone_document());
        self.registry
            .call("observe.report", json!({}), &mut scratch, &ui)
            .ok()
            .and_then(|outcome| serde_json::from_value(outcome.result).ok())
            .unwrap_or(ReportInfo {
                source: "unknown".to_owned(),
                bodies: 0,
                faces: 0,
                edges: 0,
                vertices: 0,
                volume: 0.0,
                area: 0.0,
                evidence: String::new(),
                claims: Vec::new(),
                refusals: Vec::new(),
            })
    }

    /// The sketch's own state, where a person is already looking when they wonder why a shape will
    /// not move: how free it still is, and which way that reads. It lives in its own frame so the
    /// inspector's own frame stays small.
    fn sketch_state_card(&self, t: &Tokens) -> Option<gpui_kit::AnyElement> {
        let state = self.sketch_constraint_state()?;
        let dof = self.sketch_dof().unwrap_or(0);
        let (status_text, status_color) = match state {
            "over_constrained" => ("Over-constrained".to_owned(), t.axis_x),
            "fully_constrained" => ("Fully constrained".to_owned(), t.ok),
            _ => (format!("Under-constrained ({dof} DOF)"), t.warning),
        };
        let constraints = self.sketch_constraints_count();
        let plane = self.sketch_plane().unwrap_or("xy").to_ascii_uppercase();
        Some(
            named_div(
                "inspector:sketch",
                div()
                    .mt_1()
                    .p_2()
                    .rounded(px(t.radius_control))
                    .bg(t.status)
                    .border_1()
                    .border_color(t.rule)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.muted)
                            .child(format!(
                                "Sketch · {plane} · {constraints} constraint{}",
                                if constraints == 1 { "" } else { "s" }
                            )),
                    )
                    .child(named(
                        "inspector:sketch:status",
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(t.text_body))
                                    .text_color(status_color)
                                    .child(status_text),
                            )
                            .child(named_div(
                                "inspector:sketch:dof",
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded(px(t.radius_chip))
                                    .bg(t.chip)
                                    .border_1()
                                    .border_color(t.rule)
                                    .text_size(px(t.text_caption))
                                    .text_color(t.ink)
                                    .child(format!("DOF {dof}")),
                            )),
                    ))
                    .child(named_div(
                        "inspector:sketch:state",
                        div()
                            .text_size(px(t.text_micro))
                            .text_color(t.dim)
                            .child(state.to_owned()),
                    )),
            )
            .flex_none()
            .into_any_element(),
        )
    }

    pub(super) fn properties(
        &self,
        t: &Tokens,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let meta_row = |label: &'static str, value: String, pill: bool| {
            let value_view = if pill {
                div()
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_caption))
                    .text_color(t.ink)
                    .child(value)
                    .into_any_element()
            } else {
                div()
                    .min_w_0()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(t.text_body))
                    .text_color(t.ink)
                    .child(value)
                    .into_any_element()
            };
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .h(px(t.row_height + 2.))
                .child(
                    div()
                        .text_size(px(t.text_body))
                        .text_color(t.muted)
                        .child(label),
                )
                .child(value_view)
        };

        let unit = self.session.unit().as_str();
        let source_label = self.session.source().label();
        let dock_width = self.effective_properties_width(window);
        let is_unified = !self.right_dock_split;
        let is_code_tab = is_unified && self.text_open;
        let report = self.report();

        let metrics_toggle = named_command(
            "inspector:metrics_toggle",
            "ui.metrics_toggle",
            json!({ "collapsed": !self.metrics_collapsed }),
            div()
                .id("inspector-metrics-toggle")
                .flex_none()
                .px(px(5.))
                .py(px(1.))
                .rounded(px(t.radius_chip))
                .bg(t.chip)
                .border_1()
                .border_color(t.rule)
                .text_size(px(t.text_micro))
                .text_color(t.dim)
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .child(if self.metrics_collapsed {
                    "Show"
                } else {
                    "Hide"
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    let _ = this.call("ui.metrics_toggle", json!({}), cx);
                    cx.notify();
                })),
        )
        .flex_none();

        let mut metrics_card = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(3.))
            .px(px(t.card_padding))
            .py(px(4.))
            .border_b_1()
            .border_color(t.rule)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.muted)
                            .child(if self.metrics_collapsed {
                                format!(
                                    "METRICS · {}B {}F {}E · {} {unit}³",
                                    report.bodies,
                                    report.faces,
                                    report.edges,
                                    measurement(report.volume)
                                )
                            } else {
                                "METRICS".to_owned()
                            }),
                    )
                    .child(metrics_toggle),
            );
        if !self.metrics_collapsed {
            let summary = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(metric_strip(
                    t,
                    &[
                        ("Bodies", report.bodies.to_string()),
                        ("Faces", report.faces.to_string()),
                        ("Edges", report.edges.to_string()),
                    ],
                ))
                .child(kv_row(
                    t,
                    "Volume",
                    format!("{} {unit}³", measurement(report.volume)),
                ))
                .child(kv_row(
                    t,
                    "Area",
                    format!("{} {unit}²", measurement(report.area)),
                ));
            metrics_card = metrics_card.child(named_div("report:summary", summary));
        }
        let metrics_section = named_div("inspector:metrics", metrics_card).flex_none();

        let built_text = if is_code_tab {
            self.build_text_pane(t, false, cx)
        } else {
            None
        };
        let (code_pane, status_chip, copy_btn) = match built_text {
            Some(built) => (Some(built.pane), built.status_chip, built.copy_btn),
            None => (None, None, None),
        };
        let active_refusal = self.active_refusal_display();

        let body_section = if let Some(pane) = code_pane {
            pane.into_any_element()
        } else {
            // Scrolls rather than clips: the refusals and the capability list are longer than a pane
            // at this width, and a sentence cut at the pane's edge says less than no sentence.
            let mut body = div()
                .id("properties-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.))
                .px(px(t.card_padding))
                .py_1()
                .child(meta_row("Document", self.session.name().to_owned(), false))
                .child(meta_row("Source", source_label.to_owned(), true))
                .child(meta_row(
                    "Features",
                    self.session.features().len().to_string(),
                    false,
                ));

            // The sketch's own state, where a person is already looking when they wonder why a
            // shape will not move: how free it still is, and which way that reads.
            if let Some(card) = self.sketch_state_card(t) {
                body = body.child(card);
            }

            // A selection of several bodies is one intent, so the panel says how many and
            // offers the edit that makes sense for all of them, with the ids it is acting on.
            let selected = self.session.selected_feature_ids();
            if selected.len() > 1 {
                let ids = serde_json::Value::from(selected.clone());
                let ids_for_click = ids.clone();
                body = body.child(
                    div()
                        .mt_1()
                        .p_2()
                        .rounded(px(t.radius_control))
                        .bg(t.status)
                        .border_1()
                        .border_color(t.rule)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.muted)
                                .child(format!("{} bodies selected", selected.len())),
                        )
                        .child(named_command(
                            "panel:delete-selection",
                            "doc.delete_features",
                            json!({ "ids": ids }),
                            div()
                                .id("delete-selection")
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap_1()
                                .h(px(t.control_height + 2.))
                                .w_full()
                                .rounded(px(t.radius_control))
                                .border_1()
                                .border_color(t.card_border)
                                .bg(t.card)
                                .text_size(px(t.text_body))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.ink)
                                .cursor_pointer()
                                .hover(|style| style.bg(t.pressed))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.run_command_with(
                                        "doc.delete_features",
                                        json!({ "ids": ids_for_click.clone() }),
                                        cx,
                                    )
                                }))
                                .child(icon(CadioIcon::Trash).xsmall().text_color(t.dim))
                                .child(format!("Delete {}", selected.len())),
                        )),
                );
            }
            if let Some(pending) = self.session.pending() {
                let size = pending
                    .params
                    .get("above")
                    .or_else(|| pending.params.get("height"))
                    .and_then(|value| value.as_f64())
                    .unwrap_or(0.0);
                body = body.child(meta_row("Building", format!("size {size:.2}"), true));
            }
            body = body
                .child(self.inspector_configurations_section(t, cx))
                .child(div().h(px(1.)).bg(t.rule).my_1());
            // Chained rather than bound to locals: the panel is one deep frame in every frame the
            // shell paints, so a section that is absent costs nothing on this frame.
            body = body
                .children(self.inspector_drawings_section(t, cx))
                .children(self.inspector_links_section(t, cx));
            let doc_params = self.session.parameters();
            let eval_params = self.session.evaluated_parameters();
            let mut params_box = div().flex().flex_col().gap(px(2.)).py(px(2.)).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(t.row_height))
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.muted)
                            .child("PARAMETERS"),
                    )
                    .child(div().text_size(px(t.text_micro)).text_color(t.dim).child(
                        if doc_params.is_empty() {
                            "none".to_owned()
                        } else {
                            format!("{}", doc_params.len())
                        },
                    )),
            );
            for (param_name, param_expr) in doc_params {
                let eval_val = eval_params.get(param_name).copied().unwrap_or(0.0);
                if let Some(authored) = self.session.authored_rust_source() {
                    if let Some((authored_src, single_own, def_line)) =
                        self.rust_single_var_for_param(param_name)
                    {
                        let is_editing = self
                            .editing_doc_param
                            .as_ref()
                            .is_some_and(|(editing_name, _)| editing_name == param_name);
                        let expr_shown = match self.editing_doc_param.as_ref() {
                            Some((editing_name, buf)) if editing_name == param_name => {
                                format!("{buf}|")
                            }
                            _ => param_expr.clone(),
                        };
                        let click_name = param_name.clone();
                        let click_expr = param_expr.clone();
                        let jump_badge = named_command(
                            format!("inspector:var:param:{param_name}"),
                            "ui.jump_source_line",
                            json!({ "line": def_line }),
                            div()
                                .id(format!("inspector-var-param-{param_name}"))
                                .flex_none()
                                .px(px(4.))
                                .rounded(px(t.radius_chip))
                                .bg(t.accent_soft)
                                .text_size(px(t.text_micro))
                                .text_color(t.accent_ink)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let _ = this.call(
                                        "ui.jump_source_line",
                                        json!({ "line": def_line }),
                                        cx,
                                    );
                                    cx.notify();
                                }))
                                .child(format!("L{def_line}")),
                        );
                        let row_el = named(
                            format!("inspector:param:{param_name}"),
                            div()
                                .id(format!("inspector-param-{param_name}"))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .h(px(t.control_height))
                                .px(px(6.))
                                .rounded(px(t.radius_control))
                                .bg(t.status)
                                .border_1()
                                .border_color(if is_editing { t.accent } else { t.rule })
                                .text_size(px(t.text_micro))
                                .cursor_ew_resize()
                                .hover(|style| style.bg(t.hover))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                        this.doc_param_drag = Some(DocParamDrag {
                                            name: click_name.clone(),
                                            start_x: f32::from(event.position.x),
                                            start_value: eval_val,
                                            moved: false,
                                            current_expr: click_expr.clone(),
                                            rust_target: Some((
                                                authored_src.clone(),
                                                single_own.clone(),
                                                eval_val,
                                            )),
                                        });
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.ink)
                                                .whitespace_nowrap()
                                                .child(param_name.clone()),
                                        )
                                        .child(jump_badge),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .text_ellipsis()
                                                .whitespace_nowrap()
                                                .text_color(if is_editing {
                                                    t.accent_ink
                                                } else {
                                                    t.dim
                                                })
                                                .child(format!("= {expr_shown}")),
                                        )
                                        .child(
                                            div()
                                                .flex_none()
                                                .px(px(4.))
                                                .rounded(px(t.radius_chip))
                                                .bg(t.chip)
                                                .text_color(t.accent_ink)
                                                .whitespace_nowrap()
                                                .child(measurement(eval_val)),
                                        ),
                                ),
                        );
                        params_box = params_box.child(row_el);
                        continue;
                    } else if param_expr.trim().parse::<f64>().is_err() {
                        let def_line = find_let_line(authored, param_name);
                        let err_msg = cadio_design::EditError::FormulaLocked {
                            expr: param_expr.clone(),
                            line: def_line,
                        }
                        .to_string();
                        let lock_badge = named_command(
                            format!("inspector:lock:param:{param_name}"),
                            "ui.jump_source_line",
                            json!({ "line": def_line }),
                            div()
                                .id(format!("inspector-lock-param-{param_name}"))
                                .flex_none()
                                .px(px(4.))
                                .rounded(px(t.radius_chip))
                                .bg(t.status)
                                .border_1()
                                .border_color(t.warning)
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.warning)
                                .whitespace_nowrap()
                                .cursor_pointer()
                                .hover(|style| style.bg(t.hover))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                        this.locked_badge_drag = Some(LockedBadgeDrag {
                                            start_x: f32::from(event.position.x),
                                            message: err_msg.clone(),
                                            line: def_line,
                                            moved: false,
                                        });
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                )
                                .child(format!("= {param_expr}")),
                        );
                        let row_el = named(
                            format!("inspector:param:{param_name}"),
                            div()
                                .id(format!("inspector-param-{param_name}"))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .h(px(t.control_height))
                                .px(px(6.))
                                .rounded(px(t.radius_control))
                                .bg(t.status)
                                .border_1()
                                .border_color(t.rule)
                                .text_size(px(t.text_micro))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.ink)
                                        .whitespace_nowrap()
                                        .child(param_name.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .min_w_0()
                                        .child(lock_badge)
                                        .child(
                                            div()
                                                .flex_none()
                                                .px(px(4.))
                                                .rounded(px(t.radius_chip))
                                                .bg(t.chip)
                                                .text_color(t.dim)
                                                .whitespace_nowrap()
                                                .child(measurement(eval_val)),
                                        ),
                                ),
                        );
                        params_box = params_box.child(row_el);
                        continue;
                    }
                }
                let is_editing = self
                    .editing_doc_param
                    .as_ref()
                    .is_some_and(|(editing_name, _)| editing_name == param_name);
                let expr_shown = match self.editing_doc_param.as_ref() {
                    Some((editing_name, buf)) if editing_name == param_name => format!("{buf}|"),
                    _ => param_expr.clone(),
                };
                let click_name = param_name.clone();
                let click_expr = param_expr.clone();
                let row_el = named(
                    format!("inspector:param:{param_name}"),
                    div()
                        .id(format!("inspector-param-{param_name}"))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .h(px(t.control_height))
                        .px(px(6.))
                        .rounded(px(t.radius_control))
                        .bg(t.status)
                        .border_1()
                        .border_color(if is_editing { t.accent } else { t.rule })
                        .text_size(px(t.text_micro))
                        .cursor_ew_resize()
                        .hover(|style| style.bg(t.hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                this.doc_param_drag = Some(DocParamDrag {
                                    name: click_name.clone(),
                                    start_x: f32::from(event.position.x),
                                    start_value: eval_val,
                                    moved: false,
                                    current_expr: click_expr.clone(),
                                    rust_target: None,
                                });
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.ink)
                                .whitespace_nowrap()
                                .child(param_name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .text_color(if is_editing { t.accent_ink } else { t.dim })
                                        .child(format!("= {expr_shown}")),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .px(px(4.))
                                        .rounded(px(t.radius_chip))
                                        .bg(t.chip)
                                        .text_color(t.accent_ink)
                                        .whitespace_nowrap()
                                        .child(measurement(eval_val)),
                                ),
                        ),
                );
                params_box = params_box.child(row_el);
            }
            body = body
                .child(named_div("inspector:parameters", params_box))
                .child(div().h(px(1.)).bg(t.rule).my_1())
                .child(self.inspector_mates_section(t, unit, cx))
                .child(div().h(px(1.)).bg(t.rule).my_1());

            // A chosen body makes the panel about that body: nothing is being
            // built, so its numbers are the document's and a change is one undo
            // step.
            if self.session.pending().is_none()
                && let Some(feature) = self.selected_feature()
            {
                let feature = feature.clone();
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .h(px(t.row_height + 2.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(t.text_micro))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.muted)
                                        .child("PARAMETERS"),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.text_micro))
                                        .text_color(t.dim)
                                        .child("Drag · ↑↓"),
                                ),
                        )
                        .child(
                            div()
                                .px(px(5.))
                                .py(px(1.))
                                .rounded(px(t.radius_chip))
                                .bg(t.accent_soft)
                                .text_size(px(t.text_caption))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.accent_ink)
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(feature.name.clone()),
                        ),
                );
                let mut param_list = div().flex().flex_col().gap(px(3.));
                let mut transform_header_shown = false;
                for parameter in params::feature_rows_selected(
                    &self.registry,
                    &feature,
                    self.session.selected_vertical_edges(&feature.id),
                ) {
                    if !transform_header_shown
                        && matches!(
                            parameter.key.as_str(),
                            "x" | "y" | "z" | "spin" | "tilt" | "roll"
                        )
                    {
                        transform_header_shown = true;
                        param_list = param_list.child(
                            div()
                                .pt_1()
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.muted)
                                .child("TRANSFORM"),
                        );
                    }
                    param_list = param_list.child(self.param_row(t, window, parameter, cx));
                }
                body = body
                    .child(param_list)
                    .child(div().h(px(1.)).bg(t.rule).my_1());
            }

            // A kernel body reports what it actually measures; a fixture body says so
            // rather than borrowing the same row labels.
            let measured = self
                .session
                .selected_feature_id()
                .and_then(|id| {
                    self.session
                        .features()
                        .iter()
                        .find(|feature| feature.id == id)
                })
                .or_else(|| self.session.features().last());
            if let Some(selected_header_label) = self.selected_body_header() {
                body = body.child(named_div(
                    "report:selected",
                    div()
                        .pt_1()
                        .pb(px(2.))
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.muted)
                        .child(selected_header_label),
                ));
            }
            if let Some(feature) = measured {
                let mut counts = Vec::new();
                if let Some(faces) = feature.face_count() {
                    counts.push(("Faces", faces.to_string()));
                }
                if let Some(edges) = feature.edge_count() {
                    counts.push(("Edges", edges.to_string()));
                }
                if let Some(vertices) = feature.vertex_count() {
                    counts.push(("Vertices", vertices.to_string()));
                }
                if !counts.is_empty() {
                    body = body.child(metric_strip(t, &counts));
                }
                for (label, value) in [
                    (
                        "Volume",
                        feature
                            .volume()
                            .map(|volume| format!("{volume:.3} {unit}³")),
                    ),
                    (
                        "Area",
                        feature
                            .area()
                            .map(|area| format!("{} {unit}²", measurement(area))),
                    ),
                    (
                        "Centre",
                        feature
                            .moments()
                            .map(|(centre, _)| centre.map(measurement).join(", ")),
                    ),
                    (
                        "Inertia",
                        feature.moments().map(|(_, tensor)| {
                            format!(
                                "{} · {} · {}",
                                measurement(tensor[0][0]),
                                measurement(tensor[1][1]),
                                measurement(tensor[2][2])
                            )
                        }),
                    ),
                ] {
                    let Some(value) = value else {
                        continue;
                    };
                    body = body.child(kv_row(t, label, value));
                }
                if let Some(heal_section) = self.inspector_heal_section(t, feature, cx) {
                    body = body.child(heal_section);
                }
            }

            let provenance_expanded = !self.provenance_collapsed || active_refusal.is_some();

            // Keep capability refusals and supported claims together below the selected
            // body's controls and measurements inside a quiet collapsible diagnostics container.
            let provenance_toggle = named_command(
                "inspector:provenance_toggle",
                "ui.provenance_toggle",
                json!({ "collapsed": !self.provenance_collapsed }),
                div()
                    .id("inspector-provenance-toggle")
                    .flex_none()
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_micro))
                    .text_color(t.dim)
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .child(if provenance_expanded { "Hide" } else { "Show" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.call("ui.provenance_toggle", json!({}), cx);
                        cx.notify();
                    })),
            )
            .flex_none();

            let mut diagnostics = div()
                .mt_2()
                .p_2()
                .rounded(px(t.radius_control))
                .bg(t.status)
                .border_1()
                .border_color(t.rule)
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.muted)
                                .child(if provenance_expanded {
                                    "PROVENANCE".to_owned()
                                } else {
                                    format!("PROVENANCE · {source_label}")
                                }),
                        )
                        .child(provenance_toggle),
                );

            if provenance_expanded {
                diagnostics = diagnostics.child(
                    div()
                        .text_size(px(t.text_micro))
                        .line_height(px(t.text_micro + 4.))
                        .text_color(t.muted)
                        // The evidence words come from the document's own report, so the
                        // panel cannot claim a level the capability matrix does not.
                        .child(match self.session.source() {
                            Source::Empty => "no geometry yet".to_owned(),
                            Source::Kernel => format!("kernel geometry · {}", report.evidence),
                            Source::Fixture => {
                                "fixture geometry: cubes, not a modelled solid".to_owned()
                            }
                            Source::Mixed => {
                                "kernel and fixture both present; each row says which".to_owned()
                            }
                        }),
                );

                if !report.refusals.is_empty() {
                    let mut refusals = div().flex().flex_col().pt_1().child(
                        div()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(t.text_micro + 4.))
                            .text_color(t.muted)
                            .child(format!("{} CAPABILITIES REFUSED", report.refusals.len())),
                    );
                    for (index, refusal) in report.refusals.iter().enumerate() {
                        let hover_refusal = refusal.clone();
                        let click_refusal = refusal.clone();
                        refusals = refusals.child(named(
                            format!("report:refusal:{index}"),
                            div()
                                .id(("report-refusal", index))
                                .py(px(1.))
                                .text_size(px(t.text_micro))
                                .line_height(px(t.text_micro + 3.))
                                .text_color(t.dim)
                                .cursor_pointer()
                                .hover(|style| style.bg(t.hover))
                                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                    this.diagnostic_hover = if *hovered {
                                        this.resolve_refusal_entities(&hover_refusal)
                                    } else {
                                        Vec::new()
                                    };
                                    cx.notify();
                                }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.diagnostic_focus =
                                        this.resolve_refusal_entities(&click_refusal);
                                    cx.notify();
                                }))
                                .child(refusal.clone()),
                        ));
                    }
                    diagnostics = diagnostics.child(named_div("report:refusals", refusals));
                }

                // One line per claim, in the same style as the refusals: a supported
                // capability is a promise, and the promise includes its reach. Named, so a
                // test can prove the panel shows it rather than only the report carrying it.
                let mut claims = div().flex().flex_col().pt_1();
                for claim in report.claims.iter().take(3) {
                    claims = claims.child(
                        div()
                            .py(px(1.))
                            .text_size(px(t.text_micro))
                            .line_height(px(t.text_micro + 4.))
                            .text_color(t.dim)
                            .child(claim.clone()),
                    );
                }
                diagnostics = diagnostics.child(named_div("report:claims", claims));
                if let Some(rebinds_el) = self.render_provenance_rebinds(t, cx) {
                    diagnostics = diagnostics.child(rebinds_el);
                }
            } else {
                let rebinds_len = self.session.brep_scope().rebinds().len();
                if rebinds_len > 0 {
                    diagnostics = diagnostics.child(named(
                        "inspector:rebinds",
                        div()
                            .id("inspector-rebinds-chip")
                            .text_size(px(t.text_micro))
                            .line_height(px(t.text_micro + 4.))
                            .text_color(t.dim)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.call(
                                    "ui.provenance_toggle",
                                    json!({ "collapsed": false }),
                                    cx,
                                );
                                cx.notify();
                            }))
                            .child(format!("{rebinds_len} TNP rebinds")),
                    ));
                }
                if !report.refusals.is_empty() {
                    diagnostics = diagnostics.child(named(
                        "report:refusals",
                        div()
                            .id("report-refusals-chip")
                            .text_size(px(t.text_micro))
                            .line_height(px(t.text_micro + 4.))
                            .text_color(t.dim)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.call(
                                    "ui.provenance_toggle",
                                    json!({ "collapsed": false }),
                                    cx,
                                );
                                cx.notify();
                            }))
                            .child(format!("{} capabilities refused", report.refusals.len())),
                    ));
                }
                diagnostics = diagnostics.child(named_div(
                    "report:claims",
                    div()
                        .text_size(px(t.text_micro))
                        .line_height(px(t.text_micro + 4.))
                        .text_color(t.dim)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(format!("{} supported claims", report.claims.len())),
                ));
            }
            body = body.child(diagnostics);
            if let Some(feature) = measured
                && feature.body.is_some()
            {
                body = body
                    .child(div().h(px(1.)).bg(t.rule).my_1())
                    .child(self.inspector_recognized_features_section(t, feature, cx));
            }
            body.into_any_element()
        };

        let has_active_footer = active_refusal.is_some()
            || self.session.pending().is_some()
            || self.task.is_some()
            || self.mate_wizard.is_some()
            || self.mirror_task.is_some()
            || self.pattern_task.is_some()
            || self.chamfer_task.is_some()
            || self.draft_task.is_some()
            || self.loft_task.is_some()
            || self.push_pull_task.is_some();

        let footer_section = if is_code_tab && !has_active_footer {
            None
        } else {
            let mut footer = div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_1()
                .px(px(t.card_padding))
                .pb(px(t.card_padding))
                .child(div().h(px(1.)).bg(t.rule));

            if let Some((card, error)) = active_refusal {
                footer = footer.child(self.refusal_card_view(t, &card, &error, cx));
            }

            if let Some(pending) = self.session.pending() {
                // A feature is being built: the panel is the transaction, and its
                // rows come from the commands that accept the numbers.
                for row in params::pending_rows(&self.registry, Some(pending)) {
                    footer = footer.child(self.param_row(t, window, row, cx));
                }
                footer = footer.child(side_by_side_buttons(
                    t,
                    self.panel_button(
                        t,
                        PanelButton::primary(
                            "panel:commit",
                            "panel-commit-body",
                            format!(
                                "Commit · {:.1}",
                                pending
                                    .params
                                    .get("above")
                                    .or_else(|| pending.params.get("height"))
                                    .and_then(|value| value.as_f64())
                                    .unwrap_or(0.0)
                            ),
                            "doc.commit_body",
                        ),
                        cx,
                    ),
                    self.panel_button(
                        t,
                        PanelButton::secondary(
                            "panel:cancel",
                            "panel-cancel-body",
                            "Cancel".to_owned(),
                            "doc.cancel_body",
                        ),
                        cx,
                    ),
                ));
            } else if let Some(task) = &self.task {
                let cmd_short = self
                    .registry
                    .get(&task.command)
                    .map(|command| command.short)
                    .unwrap_or("Task");
                let tone = preview_tone(&task.command, &task.params);
                if tone.is_some() {
                    let active = self.task_preview_enabled;
                    let (has_status, status_text, status_col) = self.task_preview_status_parts(t);
                    let toggle =
                        named_command(
                            "task:preview_toggle",
                            "ui.task_preview",
                            json!({}),
                            div()
                                .id("task-preview-toggle")
                                .flex()
                                .items_center()
                                .gap_1()
                                .h(px(t.control_height))
                                .px(px(6.))
                                .rounded(px(t.radius_control))
                                .bg(if active { t.accent_soft } else { t.chip })
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if active { t.accent_ink } else { t.dim })
                                .cursor_pointer()
                                .hover(|style| style.bg(t.hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let _ = this.call("ui.task_preview", json!({}), cx);
                                    cx.notify();
                                }))
                                .child(
                                    icon(if active {
                                        CadioIcon::Eye
                                    } else {
                                        CadioIcon::EyeOff
                                    })
                                    .xsmall()
                                    .text_color(if active { t.accent_ink } else { t.muted }),
                                )
                                .child("Preview"),
                        );
                    let status = named(
                        "task:preview_status",
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .justify_end()
                            .gap_1()
                            .children(has_status.then(|| {
                                div().size(px(5.)).rounded_full().flex_none().bg(status_col)
                            }))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .text_size(px(t.text_micro))
                                    .text_color(status_col)
                                    .child(status_text),
                            ),
                    );
                    footer = footer.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .w_full()
                            .child(toggle)
                            .child(status),
                    );
                }
                let pool = self.task_entity_pool();
                for field in params::task_fields(&self.registry, &task.command, &task.params) {
                    match field.kind {
                        params::TaskFieldKind::Entity { slot, .. } => {
                            let current_id = task
                                .params
                                .get(&field.key)
                                .and_then(Value::as_str)
                                .map(str::to_owned);
                            let current_display = current_id
                                .as_deref()
                                .map(|id| {
                                    self.session
                                        .features()
                                        .iter()
                                        .find(|feature| feature.id == id)
                                        .map(|feature| format!("{} ({id})", feature.name))
                                        .unwrap_or_else(|| id.to_owned())
                                })
                                .unwrap_or_else(|| "none".to_owned());
                            let next_id = if pool.is_empty() {
                                current_id.clone().unwrap_or_default()
                            } else {
                                let pos = current_id.as_deref().and_then(|id| {
                                    pool.iter().position(|feature| feature.id == id)
                                });
                                let next_index =
                                    pos.map(|index| (index + 1) % pool.len()).unwrap_or(0);
                                pool[next_index].id.clone()
                            };
                            let active = task.active_slot.as_deref() == Some(field.key.as_str());
                            let dot_color = if slot == 0 {
                                t.accent
                            } else if tone == Some(PreviewTone::Subtractive) {
                                t.axis_x
                            } else {
                                t.warning
                            };
                            let name = format!("task:target:{}", field.key);
                            let row = div()
                                .id(format!("task-target-{}", field.key))
                                .h(px(t.control_height + 2.))
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .px_2()
                                .rounded(px(t.radius_control))
                                .bg(t.chip)
                                .border_1()
                                .border_color(if active { t.accent } else { t.rule })
                                .text_size(px(t.text_body))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.))
                                        .text_color(t.muted)
                                        .child(
                                            div()
                                                .size(px(6.))
                                                .rounded_full()
                                                .flex_none()
                                                .bg(dot_color),
                                        )
                                        .child(field.label.clone()),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_ellipsis()
                                        .text_color(if active { t.accent_ink } else { t.ink })
                                        .child(current_display),
                                );
                            let sent = json!({ "key": field.key.clone(), "value": next_id });
                            let control = if pool.is_empty() {
                                named_disabled(name, "ui.task_param", sent, row)
                            } else {
                                let click_params = sent.clone();
                                named_command(
                                    name,
                                    "ui.task_param",
                                    sent,
                                    row.cursor_pointer()
                                        .hover(|style| style.bg(t.hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let _ = this.call(
                                                "ui.task_param",
                                                click_params.clone(),
                                                cx,
                                            );
                                            cx.notify();
                                        })),
                                )
                            };
                            let clear_btn = current_id.is_some().then(|| {
                                let clear_key = field.key.clone();
                                let clear_params =
                                    json!({ "key": clear_key.clone(), "clear": true });
                                named_command(
                                    format!("task:slot_clear:{}", field.key),
                                    "ui.task_slot",
                                    clear_params.clone(),
                                    div()
                                        .id(format!("task-slot-clear-{}", field.key))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(t.control_height + 2.))
                                        .rounded(px(t.radius_control))
                                        .bg(t.chip)
                                        .border_1()
                                        .border_color(t.rule)
                                        .text_size(px(t.text_caption))
                                        .text_color(t.dim)
                                        .cursor_pointer()
                                        .hover(|style| style.bg(t.hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let _ = this.call(
                                                "ui.task_slot",
                                                json!({ "key": clear_key.clone(), "clear": true }),
                                                cx,
                                            );
                                            cx.notify();
                                        }))
                                        .child("×"),
                                )
                            });
                            footer = footer.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .w_full()
                                    .child(div().flex_1().min_w_0().child(control))
                                    .children(clear_btn),
                            );
                        }
                        params::TaskFieldKind::EntityList => {
                            let count = task
                                .params
                                .get(&field.key)
                                .and_then(Value::as_array)
                                .map(Vec::len)
                                .unwrap_or_else(|| self.session.selected_feature_ids().len());
                            footer = footer.child(
                                div()
                                    .h(px(t.control_height + 2.))
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px_2()
                                    .rounded(px(t.radius_control))
                                    .bg(t.chip)
                                    .text_size(px(t.text_body))
                                    .child(div().text_color(t.muted).child(field.label))
                                    .child(
                                        div().text_color(t.ink).child(format!("{count} selected")),
                                    ),
                            );
                        }
                        params::TaskFieldKind::Number { row, .. }
                        | params::TaskFieldKind::Choice { row, .. } => {
                            footer = footer.child(self.param_row(t, window, row, cx));
                        }
                        params::TaskFieldKind::Text {
                            value,
                            is_path,
                            optional,
                        } => {
                            let is_focused =
                                task.focused_text.as_deref() == Some(field.key.as_str());
                            let has_value = !value.is_empty() || is_focused;
                            let display = if is_focused {
                                format!("{value}|")
                            } else if value.is_empty() {
                                if optional {
                                    "(optional)".to_owned()
                                } else if is_path {
                                    "type path...".to_owned()
                                } else {
                                    "type text...".to_owned()
                                }
                            } else {
                                value
                            };
                            let key_for_click = field.key.clone();
                            footer = footer.child(named(
                                format!("task:input:{}", field.key),
                                div()
                                    .id(format!("task-input-{}", field.key))
                                    .h(px(t.control_height + 2.))
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .px_2()
                                    .rounded(px(t.radius_control))
                                    .bg(t.chip)
                                    .border_1()
                                    .border_color(if is_focused { t.accent } else { t.rule })
                                    .text_size(px(t.text_body))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(t.hover))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(task) = this.task.as_mut() {
                                            task.focused_text = Some(key_for_click.clone());
                                        }
                                        this.typed = None;
                                        window.focus(&this.focus, cx);
                                        cx.notify();
                                    }))
                                    .child(div().text_color(t.muted).child(field.label))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_ellipsis()
                                            .text_color(if has_value { t.ink } else { t.muted })
                                            .child(display),
                                    ),
                            ));
                        }
                    }
                }
                if task.command == cadio_model::commands::FILLET {
                    footer = self.append_fillet_task_controls(footer, &task.params, t, unit, cx);
                }
                if task.command == cadio_model::commands::FILLET_VARIABLE {
                    footer = self.append_fillet_variable_task_controls(
                        footer,
                        &task.params,
                        t,
                        unit,
                        cx,
                    );
                }
                if task.command == cadio_model::commands::PARTITION {
                    footer = self.append_partition_task_controls(footer, &task.params, t, cx);
                }
                if task.command == cadio_model::commands::EXTRUDE_TO_LIMIT {
                    let cur_limit = task
                        .params
                        .get("limit")
                        .and_then(Value::as_str)
                        .unwrap_or("offset")
                        .to_owned();
                    let mut limit_row = div().flex().items_center().gap_1().w_full();
                    for (limit_key, label) in [
                        ("offset", "Offset"),
                        ("next", "Next"),
                        ("through_all", "Through"),
                        ("last", "Last"),
                        ("until_geometry", "Until"),
                    ] {
                        let active = cur_limit == limit_key;
                        let key_str = limit_key.to_owned();
                        limit_row = limit_row.child(named(
                            format!("task:extrude_limit:{limit_key}"),
                            div()
                                .id(format!("task-extrude-limit-{limit_key}"))
                                .flex_1()
                                .h(px(t.control_height))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(t.radius_control))
                                .bg(if active { t.accent_soft } else { t.chip })
                                .border_1()
                                .border_color(if active { t.accent } else { t.rule })
                                .text_size(px(t.text_micro))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if active { t.accent_ink } else { t.ink })
                                .cursor_pointer()
                                .hover(|style| style.bg(t.hover))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let _ = this.call(
                                        "ui.task_param",
                                        json!({ "key": "limit", "value": key_str }),
                                        cx,
                                    );
                                    cx.notify();
                                }))
                                .child(label),
                        ));
                    }
                    footer = footer.child(limit_row);
                }
                footer = footer.child(side_by_side_buttons(
                    t,
                    self.panel_button(
                        t,
                        PanelButton::primary(
                            "task:commit",
                            "panel-commit-task",
                            format!("Run {cmd_short}"),
                            "ui.task_commit",
                        ),
                        cx,
                    ),
                    self.panel_button(
                        t,
                        PanelButton::secondary(
                            "task:cancel",
                            "panel-cancel-task",
                            "Cancel".to_owned(),
                            "ui.task_cancel",
                        ),
                        cx,
                    ),
                ));
            } else if let Some(wizard) = &self.mate_wizard {
                footer = footer.child(self.inspector_mate_wizard_card(t, unit, wizard, cx));
            } else if let Some(mirror_state) = &self.mirror_task {
                footer = footer.child(self.inspector_mirror_task_card(t, unit, mirror_state, cx));
            } else if let Some(pattern_state) = &self.pattern_task {
                footer = footer.child(self.inspector_pattern_task_card(t, unit, pattern_state, cx));
            } else if let Some(chamfer_state) = &self.chamfer_task {
                footer = footer.child(self.inspector_chamfer_task_card(t, unit, chamfer_state, cx));
            } else if let Some(draft_state) = &self.draft_task {
                footer = footer.child(self.inspector_draft_task_card(t, draft_state, cx));
            } else if let Some(loft_state) = &self.loft_task {
                footer = footer.child(self.inspector_loft_task_card(t, loft_state, cx));
            } else if let Some(pp_state) = &self.push_pull_task {
                footer = footer.child(self.inspector_push_pull_task_card(t, unit, pp_state, cx));
            } else {
                footer = footer
                    .child(side_by_side_buttons(
                        t,
                        self.panel_button(
                            t,
                            PanelButton::primary(
                                "panel:add_body",
                                "panel-add-body",
                                "Add body".to_owned(),
                                cadio_model::commands::CREATE_BODY,
                            ),
                            cx,
                        ),
                        self.panel_button(
                            t,
                            PanelButton::secondary(
                                "panel:begin_body",
                                "panel-begin-body",
                                "Preview".to_owned(),
                                "doc.begin_body",
                            ),
                            cx,
                        ),
                    ))
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(t.text_micro))
                            .text_color(t.muted)
                            .child(self.begin_hint()),
                    );
            }
            Some(footer)
        };

        let split_active = self.right_dock_split;
        let split_btn = named_command(
            "inspector:split",
            "ui.right_dock_split",
            json!({ "split": !split_active }),
            div()
                .id("inspector-split")
                .flex_none()
                .px(px(5.))
                .py(px(2.))
                .rounded(px(t.radius_chip))
                .bg(if split_active { t.accent_soft } else { t.chip })
                .border_1()
                .border_color(if split_active { t.accent } else { t.rule })
                .text_size(px(t.text_micro))
                .font_weight(if split_active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if split_active { t.accent_ink } else { t.muted })
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .child("Split")
                .on_click(cx.listener(|this, _, _, cx| {
                    let _ = this.call("ui.right_dock_split", json!({}), cx);
                    cx.notify();
                })),
        )
        .flex_none();

        let header = if is_unified {
            let is_rust = self.source_mode == crate::session::builtin::SourceMode::Rust;
            let tab_pill = |id: &'static str,
                            elem_id: &'static str,
                            label: &'static str,
                            mode: &'static str,
                            active: bool| {
                named_command(
                    id,
                    "ui.source_mode",
                    json!({ "mode": mode }),
                    div()
                        .id(elem_id)
                        .flex_none()
                        .px(px(5.))
                        .py(px(2.))
                        .rounded(px(t.radius_chip))
                        .bg(if active { t.accent_soft } else { t.chip })
                        .border_1()
                        .border_color(if active { t.accent } else { t.rule })
                        .text_size(px(t.text_micro))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active { t.accent_ink } else { t.muted })
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.call("ui.source_mode", json!({ "mode": mode }), cx);
                            cx.notify();
                        })),
                )
                .flex_none()
            };

            card_header(t)
                .justify_between()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(3.))
                        .child(tab_pill(
                            "inspector:tab:inspector",
                            "inspector-tab-inspector",
                            "Inspector",
                            "inspector",
                            !self.text_open,
                        ))
                        .child(tab_pill(
                            "source:mode:rust",
                            "source-mode-rust",
                            "Rust DSL",
                            "rust",
                            self.text_open && is_rust,
                        ))
                        .child(tab_pill(
                            "source:mode:program",
                            "source-mode-program",
                            "Program",
                            "program",
                            self.text_open && !is_rust,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(3.))
                        .children(status_chip)
                        .children(copy_btn)
                        .child(split_btn),
                )
                .into_any_element()
        } else if let Some(pending) = self.session.pending() {
            let pending_icon = if pending.command == "doc.begin_cylinder" {
                CadioIcon::DraftCylinderStart
            } else {
                CadioIcon::DraftStart
            };
            card_header(t)
                .child(icon(pending_icon).xsmall().text_color(t.accent))
                .child("Build body")
                .child(div().flex_1())
                .child(
                    div()
                        .px_1()
                        .rounded(px(t.radius_chip))
                        .bg(t.accent_soft)
                        .text_size(px(t.text_caption))
                        .text_color(t.accent_ink)
                        .child("not committed"),
                )
                .child(split_btn)
                .into_any_element()
        } else if let Some(task) = &self.task {
            let cmd_short = self
                .registry
                .get(&task.command)
                .map(|command| command.short)
                .unwrap_or("Task");
            card_header(t)
                .child(icon(CadioIcon::DraftStart).xsmall().text_color(t.accent))
                .child(cmd_short)
                .child(div().flex_1())
                .child(
                    div()
                        .px_1()
                        .rounded(px(t.radius_chip))
                        .bg(t.accent_soft)
                        .text_size(px(t.text_caption))
                        .text_color(t.accent_ink)
                        .child("not committed"),
                )
                .child(split_btn)
                .into_any_element()
        } else {
            card_header(t)
                .child(icon(CadioIcon::PropertiesSliders).xsmall())
                .child("Properties")
                .child(div().flex_1())
                .children(self.panel_refusal().map(|refusal| {
                    // The reason the last thing did not happen, beside the panel's own title:
                    // a fixed row, so it cannot push the controls a person reaches for.
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(t.text_micro))
                        .text_color(t.muted)
                        .child(refusal.to_owned())
                }))
                .child(split_btn)
                .into_any_element()
        };

        named_div(
            "panel:properties",
            div()
                .flex()
                .flex_col()
                .w(px(dock_width))
                .h_full()
                .min_h_0()
                .bg(t.card)
                .overflow_hidden()
                .child(header)
                .child(metrics_section)
                .child(body_section)
                .children(footer_section),
        )
    }

    /// Candidate features for task Entity target cycling: active geometry bodies
    /// first, falling back to unsuppressed or all features when none carry geometry.
    fn task_entity_pool(&self) -> Vec<&Feature> {
        let primary: Vec<&Feature> = self
            .session
            .features()
            .iter()
            .filter(|feature| !feature.suppressed && !feature.hidden && feature.geometry)
            .collect();
        if !primary.is_empty() {
            return primary;
        }
        let unsuppressed: Vec<&Feature> = self
            .session
            .features()
            .iter()
            .filter(|feature| !feature.suppressed)
            .collect();
        if !unsuppressed.is_empty() {
            return unsuppressed;
        }
        self.session.features().iter().collect()
    }

    /// One editable number: a bar you drag, labelled by the command's schema.
    fn param_row(
        &self,
        t: &Tokens,
        window: &Window,
        row: ParamRow,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // A row is named by the parameter it edits, so a caller and a test can
        // address `param:width` instead of guessing an index.
        let name = format!("param:{}", row.key);

        // A parameter that is a choice is a chip you press, not a bar you drag: pressing
        // it takes the next word and runs the command that records it.
        if let Some(words) = row.choices {
            let current = row
                .word
                .clone()
                .unwrap_or_else(|| words.first().copied().unwrap_or_default().to_owned());
            let next = words
                .iter()
                .position(|word| *word == current)
                .map(|index| words[(index + 1) % words.len()])
                .unwrap_or(words[0]);
            let shown = current.clone();
            let label = row.label.clone();
            let cycling = row.clone();
            let next_params = cycling.parameters_for_word(next);
            return named_command(
                name.clone(),
                cycling.command,
                next_params.clone(),
                div()
                    .id(name)
                    .h(px(t.control_height + 2.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .rounded(px(t.radius_control))
                    .bg(t.chip)
                    .text_size(px(t.text_body))
                    .text_color(t.ink)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.run_command_with(cycling.command, next_params.clone(), cx);
                    }))
                    .child(label)
                    .child(shown),
            );
        }

        let filled = row.fraction();
        let label = row.label.clone();
        let rust_ownership = self
            .selected_feature()
            .filter(|_| row.command != "doc.set_pending_param")
            .and_then(|feature| {
                self.session
                    .ast_ownership_for_feature_param(&feature.id, &row.key)
            });
        let is_locked = rust_ownership.is_some_and(|(_, own)| !own.is_writable());
        let ownership_badge = match rust_ownership {
            Some((_, cadio_design::AstOwnership::FormulaLocked { expr, line, .. })) => {
                let err_msg = cadio_design::EditError::FormulaLocked {
                    expr: expr.clone(),
                    line: *line,
                }
                .to_string();
                let jump_line = *line;
                Some(
                    named_command(
                        format!("inspector:lock:{}", row.key),
                        "ui.jump_source_line",
                        json!({ "line": jump_line }),
                        div()
                            .id(format!("inspector-lock-{}", row.key))
                            .flex_none()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.status)
                            .border_1()
                            .border_color(t.warning)
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.warning)
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    this.locked_badge_drag = Some(LockedBadgeDrag {
                                        start_x: f32::from(event.position.x),
                                        message: err_msg.clone(),
                                        line: jump_line,
                                        moved: false,
                                    });
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            .child(format!("= {expr}")),
                    )
                    .into_any_element(),
                )
            }
            Some((
                _,
                cadio_design::AstOwnership::LoopLocked {
                    loop_line, expr, ..
                },
            )) => {
                let err_msg = cadio_design::EditError::LoopLocked {
                    expr: expr.clone(),
                    loop_line: *loop_line,
                }
                .to_string();
                let jump_line = *loop_line;
                Some(
                    named_command(
                        format!("inspector:lock:{}", row.key),
                        "ui.jump_source_line",
                        json!({ "line": jump_line }),
                        div()
                            .id(format!("inspector-lock-{}", row.key))
                            .flex_none()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.status)
                            .border_1()
                            .border_color(t.warning)
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.warning)
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    this.locked_badge_drag = Some(LockedBadgeDrag {
                                        start_x: f32::from(event.position.x),
                                        message: err_msg.clone(),
                                        line: jump_line,
                                        moved: false,
                                    });
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            .child(format!("loop L{loop_line}")),
                    )
                    .into_any_element(),
                )
            }
            Some((_, cadio_design::AstOwnership::SingleVar { name, def_line, .. })) => {
                let jump_line = *def_line;
                Some(
                    named_command(
                        format!("inspector:var:{}", row.key),
                        "ui.jump_source_line",
                        json!({ "line": jump_line }),
                        div()
                            .id(format!("inspector-var-{}", row.key))
                            .flex_none()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.accent_soft)
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.accent_ink)
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, _, cx| {
                                    cx.stop_propagation();
                                }),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = this.call(
                                    "ui.jump_source_line",
                                    json!({ "line": jump_line }),
                                    cx,
                                );
                                cx.notify();
                            }))
                            .child(format!("{name} · L{def_line}")),
                    )
                    .into_any_element(),
                )
            }
            _ => self
                .selected_feature()
                .filter(|_| row.command != "doc.set_pending_param")
                .and_then(|feature| {
                    self.session
                        .binding_for_feature_param(&feature.id, &row.key)
                })
                .map(|(_, expr)| {
                    named(
                        format!("param:{}:formula", row.key),
                        div()
                            .flex_none()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.accent_soft)
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.accent_ink)
                            .whitespace_nowrap()
                            .child(format!("= {expr}")),
                    )
                    .into_any_element()
                }),
        };
        let shown = match self.typed.as_ref() {
            Some((typed, text)) if typed.key == row.key => format!("{text}|"),
            _ => format!("{:.2}", row.value),
        };
        let dragged = row.clone();
        let row_div = div()
            .id(name.clone())
            .relative()
            .h(px(t.control_height + 2.))
            .w_full()
            .rounded(px(t.radius_control))
            .bg(t.status)
            .border_1()
            .border_color(if self.param_focus.is_focused(window) {
                t.accent
            } else {
                t.rule
            })
            .overflow_hidden();
        let row_div = if is_locked {
            row_div.cursor_pointer()
        } else {
            row_div.cursor_ew_resize()
        };
        named(
            name,
            row_div
                .hover(|style| style.border_color(t.dim))
                .track_focus(&self.param_focus)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event, window, cx| {
                        this.begin_param_drag(dragged.clone(), event, window, cx);
                        window.focus(&this.param_focus, cx);
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(relative(filled))
                        .bg(if is_locked { t.chip } else { t.accent_soft }),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .px_2()
                        .text_size(px(t.text_body))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .child(div().text_color(t.dim).child(label))
                                .children(ownership_badge),
                        )
                        .child(
                            div()
                                .flex_none()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if is_locked { t.muted } else { t.ink })
                                .child(shown),
                        ),
                ),
        )
    }

    pub(super) fn build_refusal_card(
        &self,
        command: &str,
        params: &Value,
        reason: &str,
    ) -> RefusalCard {
        let mut targets = extract_entity_params(params);
        let drawn: Vec<String> = self
            .session
            .scene()
            .into_iter()
            .filter(crate::gpu::drawn)
            .map(|entity| entity.id.to_string())
            .collect();
        for id in &drawn {
            if contains_entity_token(reason, id) && !targets.iter().any(|existing| existing == id) {
                targets.push(id.clone());
            }
        }
        let (numeric_param, exclusive_min) = extract_numeric_param(&self.registry, command, params);
        RefusalCard {
            command: command.to_owned(),
            params: params.clone(),
            reason: reason.to_owned(),
            targets,
            numeric_param,
            exclusive_min,
        }
    }

    pub(super) fn active_refusal_card(&self, error: &str) -> RefusalCard {
        if let Some(card) = &self.refusal_card {
            return card.clone();
        }
        if let Some(pending) = self.session.pending()
            && pending.error.as_deref() == Some(error)
        {
            return self.build_refusal_card(&pending.command, &pending.params, error);
        }
        let (cmd, reason) = match error.split_once(": ") {
            Some((prefix, rest))
                if prefix.contains('.') && !prefix.chars().any(char::is_whitespace) =>
            {
                (prefix, rest)
            }
            _ => ("command", error),
        };
        let mut targets = Vec::new();
        for id in self.resolve_refusal_entities(error) {
            if !targets.contains(&id) {
                targets.push(id);
            }
        }
        RefusalCard {
            command: cmd.to_owned(),
            params: Value::Null,
            reason: reason.to_owned(),
            targets,
            numeric_param: None,
            exclusive_min: None,
        }
    }

    pub(super) fn active_refusal_display(&self) -> Option<(RefusalCard, String)> {
        if let Some(pending) = self.session.pending()
            && let Some(error) = pending.error.as_ref()
        {
            let card = self.build_refusal_card(&pending.command, &pending.params, error);
            return Some((card, error.clone()));
        }
        if let Some(card) = &self.refusal_card {
            let error_text = match &self.last_outcome {
                Some(super::Outcome::Refused(text)) => text.clone(),
                _ => format!("{}: {}", card.command, card.reason),
            };
            return Some((card.clone(), error_text));
        }
        if let Some(super::Outcome::Refused(error)) = &self.last_outcome {
            return Some((self.active_refusal_card(error), error.clone()));
        }
        None
    }

    fn refusal_card_view(
        &self,
        t: &Tokens,
        card: &RefusalCard,
        error: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hover_error = error.to_owned();
        let command_badge = named(
            "outcome:refusal:command",
            div()
                .px(px(5.))
                .py(px(1.))
                .rounded(px(t.radius_chip))
                .bg(t.chip)
                .border_1()
                .border_color(t.rule)
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.warning)
                .child(card.command.clone()),
        );
        let entity_chip = (!card.targets.is_empty()).then(|| {
            named(
                "outcome:refusal:entity",
                div()
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(t.radius_chip))
                    .bg(t.accent_soft)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.accent_ink)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(card.targets.join(", ")),
            )
        });

        let can_open_task = self.task.is_none()
            && self.session.pending().is_none()
            && !card.command.starts_with("ui.")
            && self.registry.get(&card.command).is_some()
            && !params::task_fields(&self.registry, &card.command, &card.params).is_empty();
        let can_reduce_50 = card.can_reduce_50();
        let locate_target = card.locate_target(&self.session);

        let action_btn = |name: &'static str,
                          id: &'static str,
                          cmd: &'static str,
                          params: Value,
                          label: &'static str,
                          emphasized: bool| {
            let click_params = params.clone();
            named_command(
                name,
                cmd,
                params,
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(t.control_height))
                    .px(px(6.))
                    .rounded(px(t.radius_control))
                    .bg(if emphasized { t.accent_soft } else { t.card })
                    .border_1()
                    .border_color(if emphasized { t.accent } else { t.card_border })
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if emphasized { t.accent_ink } else { t.ink })
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(cmd, click_params.clone(), cx);
                        cx.notify();
                    }))
                    .child(label),
            )
        };

        let mut actions = div().flex().flex_wrap().items_center().gap(px(4.));
        if can_open_task {
            actions = actions.child(action_btn(
                "outcome:refusal:open_task",
                "outcome-refusal-open-task",
                "ui.task",
                json!({ "command": card.command, "params": card.params }),
                "Open in Task Card",
                false,
            ));
        }
        if can_reduce_50 {
            actions = actions.child(action_btn(
                "outcome:refusal:reduce_50",
                "outcome-refusal-reduce-50",
                "ui.refusal_recover",
                json!({ "action": "reduce_50" }),
                "Reduce parameter 50%",
                true,
            ));
        }
        if locate_target.is_some() {
            actions = actions.child(action_btn(
                "outcome:refusal:locate",
                "outcome-refusal-locate",
                "ui.refusal_recover",
                json!({ "action": "locate" }),
                "Locate target",
                false,
            ));
        }
        actions = actions.child(action_btn(
            "outcome:refusal:dismiss",
            "outcome-refusal-dismiss",
            "ui.dismiss_refusal",
            json!({}),
            "Dismiss",
            false,
        ));

        named(
            "outcome:refusal_card",
            div()
                .id("outcome-refusal-card")
                .p(px(6.))
                .rounded(px(t.radius_control))
                .bg(t.status)
                .border_1()
                .border_color(t.warning)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.))
                        .child(command_badge)
                        .children(entity_chip),
                )
                .child(named(
                    "panel:refusal",
                    div()
                        .id("panel-refusal")
                        .py(px(1.))
                        .text_size(px(t.text_micro))
                        .line_height(px(t.text_micro + 5.))
                        .text_color(t.warning)
                        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                            this.diagnostic_hover = if *hovered {
                                this.resolve_refusal_entities(&hover_error)
                            } else {
                                Vec::new()
                            };
                            cx.notify();
                        }))
                        .child(error.to_owned()),
                ))
                .child(actions),
        )
    }
}

/// Which heal rules ran, and how much each of them fixed or left behind.
fn rule_stats_text(
    stats: &std::collections::BTreeMap<String, crate::session::HealRuleStatsSummary>,
) -> String {
    if stats.is_empty() {
        return "Rules: none ran".to_owned();
    }
    let fixed: usize = stats.values().map(|rule| rule.fixed).sum();
    let remaining: usize = stats.values().map(|rule| rule.remaining).sum();
    let named: Vec<String> = stats
        .iter()
        .filter(|(_, rule)| rule.remaining > 0)
        .map(|(name, rule)| format!("{name} {}", rule.remaining))
        .collect();
    if named.is_empty() {
        format!("Rules: {} · Fixed: {fixed}", stats.len())
    } else {
        format!(
            "Rules: {} · Fixed: {fixed} · Left: {remaining} ({})",
            stats.len(),
            named.join(", ")
        )
    }
}

fn metric_strip(t: &Tokens, items: &[(&'static str, String)]) -> Div {
    let mut strip = div().flex().flex_row().items_stretch().gap(px(t.gap));
    for (label, value) in items {
        strip = strip.child(
            div()
                .flex_1()
                .min_w_0()
                .px_1()
                .py_1()
                .rounded(px(t.radius_control))
                .bg(t.status)
                .border_1()
                .border_color(t.rule)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(t.muted)
                        .child(*label),
                )
                .child(
                    div()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(t.text_ui))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.ink)
                        .child(value.clone()),
                ),
        );
    }
    strip
}

fn kv_row(t: &Tokens, label: &'static str, value: String) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .h(px(t.row_height))
        .gap_2()
        .child(
            div()
                .text_size(px(t.text_body))
                .text_color(t.muted)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_right()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(t.text_body))
                .text_color(t.ink)
                .child(value),
        )
}

fn side_by_side_buttons(t: &Tokens, left: impl IntoElement, right: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(t.gap))
        .child(div().flex_1().min_w_0().child(left))
        .child(div().flex_1().min_w_0().child(right))
}

impl Shell {
    #[inline(never)]
    fn render_provenance_rebinds(
        &self,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let rebinds = self.session.brep_scope().rebinds();
        if rebinds.is_empty() {
            return None;
        }
        let mut rebinds_box = div().flex().flex_col().gap(px(2.)).pt_1().child(
            div()
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(t.text_micro + 4.))
                .text_color(t.muted)
                .child(format!("TNP REBINDS ({})", rebinds.len())),
        );
        for (idx, rebind) in rebinds.iter().enumerate() {
            let (badge_label, badge_color) = match rebind.method {
                crate::session::brep_scope::RebindMethod::DirectIdentity => {
                    ("direct", t.accent_ink)
                }
                crate::session::brep_scope::RebindMethod::Lineage => ("lineage", t.ok),
                crate::session::brep_scope::RebindMethod::SignatureFallback => {
                    ("signature_fallback", t.warning)
                }
                crate::session::brep_scope::RebindMethod::Unresolved => ("unresolved", t.axis_x),
            };
            let resolved_str = if rebind.resolved_ids.is_empty() {
                "∅".to_owned()
            } else {
                rebind
                    .resolved_ids
                    .iter()
                    .map(|id| id.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let consumer = rebind.consumer_feature.clone();
            let nav_target = if self
                .session
                .features()
                .iter()
                .any(|f| f.id == rebind.consumer_feature)
            {
                rebind.consumer_feature.clone()
            } else {
                rebind.target_feature.clone()
            };
            let hover_consumer = nav_target.clone();
            let click_consumer = nav_target.clone();
            rebinds_box = rebinds_box.child(named_command(
                format!("inspector:rebind:{idx}"),
                "select.entity",
                json!({ "entity": nav_target }),
                div()
                    .id(("inspector-rebind", idx))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .px(px(4.))
                    .py(px(2.))
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_micro))
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.diagnostic_hover = if *hovered {
                            this.resolve_diagnostic_entities(&hover_consumer)
                        } else {
                            Vec::new()
                        };
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(
                            "select.entity",
                            json!({ "entity": click_consumer.clone() }),
                            cx,
                        );
                        this.diagnostic_focus = this.resolve_diagnostic_entities(&click_consumer);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(t.ink)
                            .child(format!("{consumer} · {}→{resolved_str}", rebind.origin_id)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.status)
                            .border_1()
                            .border_color(badge_color)
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(badge_color)
                            .child(badge_label),
                    ),
            ));
        }
        Some(named_div("inspector:rebinds", rebinds_box))
    }

    #[inline(never)]
    fn append_fillet_task_controls(
        &self,
        mut footer: Div,
        params: &Value,
        t: &Tokens,
        unit: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let chordal_active = params
            .get("chordal_width")
            .and_then(Value::as_f64)
            .is_some();
        let overflow_mode = params
            .get("overflow_mode")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let radius_mode = !chordal_active && overflow_mode.is_empty();
        let mut fillet_mode_row = div().flex().items_center().gap_1().w_full();
        for (mode_key, label, active) in [
            ("radius", "Radius", radius_mode),
            ("chordal", "Chordal", chordal_active),
            (
                "trim_at_keep_edge",
                "Trim Keep",
                overflow_mode == "trim_at_keep_edge",
            ),
            (
                "roll_over_keep_edge",
                "Roll Keep",
                overflow_mode == "roll_over_keep_edge",
            ),
        ] {
            let key_str = mode_key.to_owned();
            fillet_mode_row = fillet_mode_row.child(named(
                format!("task:fillet:mode:{mode_key}"),
                div()
                    .id(format!("task-fillet-mode-{mode_key}"))
                    .flex_1()
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(t.radius_control))
                    .bg(if active { t.accent_soft } else { t.chip })
                    .border_1()
                    .border_color(if active { t.accent } else { t.rule })
                    .text_size(px(t.text_micro))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { t.accent_ink } else { t.ink })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(task) = this.task.as_mut()
                            && let Some(map) = task.params.as_object_mut()
                        {
                            match key_str.as_str() {
                                "radius" => {
                                    map.remove("chordal_width");
                                    map.remove("overflow_mode");
                                    map.remove("keep_edges");
                                    let cur_r =
                                        map.get("radius").and_then(Value::as_f64).unwrap_or(0.0);
                                    if cur_r <= 0.0 {
                                        map.insert("radius".to_owned(), json!(2.0));
                                    }
                                }
                                "chordal" => {
                                    map.insert("radius".to_owned(), json!(0.0));
                                    map.remove("overflow_mode");
                                    map.remove("keep_edges");
                                    map.entry("chordal_width".to_owned())
                                        .or_insert_with(|| json!(2.0));
                                }
                                other => {
                                    map.remove("chordal_width");
                                    map.insert("overflow_mode".to_owned(), json!(other));
                                    let cur_r =
                                        map.get("radius").and_then(Value::as_f64).unwrap_or(0.0);
                                    if cur_r <= 0.0 {
                                        map.insert("radius".to_owned(), json!(1.5));
                                    }
                                    map.entry("keep_edges".to_owned())
                                        .or_insert_with(|| json!([1]));
                                }
                            }
                        }
                        this.refresh_task_preview();
                        cx.notify();
                    }))
                    .child(label),
            ));
        }
        footer = footer.child(fillet_mode_row);
        footer = footer.child(render_fillet_continuity_row(params, t, cx));
        footer = footer.child(named(
            "task:fillet:mode:variable",
            div()
                .id("task-fillet-mode-variable")
                .h(px(t.control_height))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(t.radius_control))
                .bg(t.chip)
                .border_1()
                .border_color(t.rule)
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink)
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    let (id_val, edges_val, cont_val, radius_val) =
                        if let Some(task) = this.task.as_ref() {
                            (
                                task.params.get("id").cloned(),
                                task.params.get("edges").cloned(),
                                task.params.get("continuity").cloned(),
                                task.params
                                    .get("radius")
                                    .and_then(Value::as_f64)
                                    .filter(|r| *r > 0.0)
                                    .unwrap_or(1.5),
                            )
                        } else {
                            (None, None, None, 1.5)
                        };
                    let mut prefill = serde_json::Map::new();
                    if let Some(id) = id_val {
                        prefill.insert("id".to_owned(), id);
                    }
                    if let Some(edges) = edges_val {
                        prefill.insert("edges".to_owned(), edges);
                    }
                    if let Some(cont) = cont_val {
                        prefill.insert("continuity".to_owned(), cont);
                    }
                    prefill.insert("r0".to_owned(), json!(radius_val));
                    prefill.insert("r1".to_owned(), json!((radius_val * 1.5).min(100.0)));
                    let _ = this.call(
                        "ui.task",
                        json!({
                            "command": cadio_model::commands::FILLET_VARIABLE,
                            "params": Value::Object(prefill),
                        }),
                        cx,
                    );
                    cx.notify();
                }))
                .child("Switch to Variable Fillet"),
        ));
        if chordal_active {
            let cw = params
                .get("chordal_width")
                .and_then(Value::as_f64)
                .unwrap_or(2.0);
            footer = footer.child(named(
                "task:fillet:chordal_width",
                div()
                    .h(px(t.control_height + 2.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .rounded(px(t.radius_control))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_body))
                    .child(div().text_color(t.muted).child("Chordal"))
                    .child(div().text_color(t.ink).child(format!("{cw:.2} {unit}"))),
            ));
        }
        footer.child(render_task_edges_row(params, false, t, cx))
    }

    #[inline(never)]
    fn append_fillet_variable_task_controls(
        &self,
        mut footer: Div,
        params: &Value,
        t: &Tokens,
        unit: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        footer = footer.child(named(
            "task:fillet:mode:constant",
            div()
                .id("task-fillet-mode-constant")
                .h(px(t.control_height))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(t.radius_control))
                .bg(t.chip)
                .border_1()
                .border_color(t.rule)
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink)
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    let (id_val, edges_val, cont_val, r0_val) =
                        if let Some(task) = this.task.as_ref() {
                            (
                                task.params.get("id").cloned(),
                                task.params.get("edges").cloned(),
                                task.params.get("continuity").cloned(),
                                task.params
                                    .get("r0")
                                    .and_then(Value::as_f64)
                                    .filter(|r| *r > 0.0)
                                    .unwrap_or(2.0),
                            )
                        } else {
                            (None, None, None, 2.0)
                        };
                    let mut prefill = serde_json::Map::new();
                    if let Some(id) = id_val {
                        prefill.insert("id".to_owned(), id);
                    }
                    if let Some(edges) = edges_val {
                        prefill.insert("edges".to_owned(), edges);
                    }
                    if let Some(cont) = cont_val {
                        prefill.insert("continuity".to_owned(), cont);
                    }
                    prefill.insert("radius".to_owned(), json!(r0_val));
                    let _ = this.call(
                        "ui.task",
                        json!({
                            "command": cadio_model::commands::FILLET,
                            "params": Value::Object(prefill),
                        }),
                        cx,
                    );
                    cx.notify();
                }))
                .child("Switch to Constant Fillet"),
        ));
        footer = footer.child(render_fillet_continuity_row(params, t, cx));
        let cur_law = params
            .get("law")
            .and_then(|v| v.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("none");
        let mut law_row = div().flex().items_center().gap_1().w_full();
        for (law_key, label) in [
            ("linear", "Linear"),
            ("smooth", "Smooth"),
            ("table", "Table"),
        ] {
            let active = cur_law == law_key;
            let key_str = law_key.to_owned();
            law_row = law_row.child(named(
                format!("task:fillet_variable:law:{law_key}"),
                div()
                    .id(format!("task-fillet-var-law-{law_key}"))
                    .flex_1()
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(t.radius_control))
                    .bg(if active { t.accent_soft } else { t.chip })
                    .border_1()
                    .border_color(if active { t.accent } else { t.rule })
                    .text_size(px(t.text_micro))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { t.accent_ink } else { t.ink })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(task) = this.task.as_mut()
                            && let Some(map) = task.params.as_object_mut()
                        {
                            let r0 = map
                                .get("r0")
                                .and_then(Value::as_f64)
                                .filter(|v| *v > 0.0)
                                .unwrap_or(1.0);
                            let r1 = map
                                .get("r1")
                                .and_then(Value::as_f64)
                                .filter(|v| *v > 0.0)
                                .unwrap_or(2.0);
                            let law_val = match key_str.as_str() {
                                "smooth" => json!({ "kind": "smooth", "r0": r0, "r1": r1 }),
                                "table" => json!({
                                    "kind": "table",
                                    "samples": [[0.0, r0], [0.5, (r0 + r1) * 0.5], [1.0, r1]]
                                }),
                                _ => json!({ "kind": "linear", "r0": r0, "r1": r1 }),
                            };
                            map.insert("law".to_owned(), law_val);
                        }
                        this.refresh_task_preview();
                        cx.notify();
                    }))
                    .child(label),
            ));
        }
        footer = footer.child(law_row);
        let chordal_active = params
            .get("chordal_width")
            .and_then(Value::as_f64)
            .is_some();
        let cw = params
            .get("chordal_width")
            .and_then(Value::as_f64)
            .unwrap_or(2.0);
        footer = footer.child(named(
            "task:fillet_variable:chordal",
            div()
                .id("task-fillet-var-chordal")
                .h(px(t.control_height + 2.))
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2()
                .rounded(px(t.radius_control))
                .bg(if chordal_active {
                    t.accent_soft
                } else {
                    t.chip
                })
                .border_1()
                .border_color(if chordal_active { t.accent } else { t.rule })
                .text_size(px(t.text_body))
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(task) = this.task.as_mut()
                        && let Some(map) = task.params.as_object_mut()
                    {
                        if map.get("chordal_width").and_then(Value::as_f64).is_some() {
                            map.remove("chordal_width");
                        } else {
                            map.insert("chordal_width".to_owned(), json!(2.0));
                        }
                    }
                    this.refresh_task_preview();
                    cx.notify();
                }))
                .child(
                    div()
                        .text_color(if chordal_active {
                            t.accent_ink
                        } else {
                            t.muted
                        })
                        .child("Chordal Width"),
                )
                .child(div().text_color(t.ink).child(if chordal_active {
                    format!("{cw:.2} {unit}")
                } else {
                    "Off".to_owned()
                })),
        ));
        footer.child(render_task_edges_row(params, true, t, cx))
    }

    #[inline(never)]
    fn append_partition_task_controls(
        &self,
        mut footer: Div,
        params: &Value,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> Div {
        let selected_bodies: Vec<String> = params
            .get("bodies")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let body_candidates: Vec<String> = self
            .session
            .features()
            .iter()
            .filter(|f| !f.suppressed && !f.hidden && f.body.is_some())
            .map(|f| f.id.clone())
            .collect();
        let clear_bodies_btn = (!selected_bodies.is_empty()).then(|| {
            named(
                "task:partition:bodies:clear",
                div()
                    .id("task-partition-bodies-clear")
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(t.radius_chip))
                    .bg(t.card)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_micro))
                    .text_color(t.dim)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(task) = this.task.as_mut() {
                            task.params["bodies"] = json!([]);
                        }
                        this.refresh_task_preview();
                        cx.notify();
                    }))
                    .child("Clear"),
            )
        });
        let mut bodies_chips = div().flex().flex_wrap().gap_1().w_full();
        for body_id in body_candidates {
            let is_selected = selected_bodies.iter().any(|b| b == &body_id);
            let toggle_id = body_id.clone();
            bodies_chips = bodies_chips.child(named(
                format!("task:partition:body:{body_id}"),
                div()
                    .id(format!("task-partition-body-{body_id}"))
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(t.radius_chip))
                    .bg(if is_selected { t.accent_soft } else { t.chip })
                    .border_1()
                    .border_color(if is_selected { t.accent } else { t.rule })
                    .text_size(px(t.text_micro))
                    .font_weight(if is_selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if is_selected { t.accent_ink } else { t.ink })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(task) = this.task.as_mut() {
                            let mut list: Vec<String> = task
                                .params
                                .get("bodies")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(Value::as_str)
                                        .map(str::to_owned)
                                        .collect()
                                })
                                .unwrap_or_default();
                            if let Some(pos) = list.iter().position(|b| b == &toggle_id) {
                                list.remove(pos);
                            } else {
                                list.push(toggle_id.clone());
                            }
                            task.params["bodies"] = json!(list);
                        }
                        this.refresh_task_preview();
                        cx.notify();
                    }))
                    .child(body_id),
            ));
        }
        footer = footer.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(t.text_micro))
                        .child(
                            div()
                                .text_color(t.muted)
                                .child(format!("Bodies ({})", selected_bodies.len())),
                        )
                        .children(clear_bodies_btn),
                )
                .child(bodies_chips),
        );
        let cur_keep = match params.get("keep") {
            Some(Value::String(s)) => s.as_str(),
            Some(Value::Object(obj)) if obj.contains_key("keep_origins") => "keep_origins",
            Some(Value::Object(obj)) if obj.contains_key("exclude_origins") => "exclude_origins",
            _ => "all_volumes",
        };
        for chunk in [
            [
                ("all_volumes", "All Vol"),
                ("only_volumes", "Only Vol"),
                ("sheets", "Sheets"),
            ],
            [
                ("wires", "Wires"),
                ("keep_origins", "Keep Orig"),
                ("exclude_origins", "Excl Orig"),
            ],
        ] {
            let mut keep_row = div().flex().items_center().gap_1().w_full();
            for (keep_key, label) in chunk {
                let active = cur_keep == keep_key;
                let key_str = keep_key.to_owned();
                keep_row = keep_row.child(named(
                    format!("task:partition:keep:{keep_key}"),
                    div()
                        .id(format!("task-partition-keep-{keep_key}"))
                        .flex_1()
                        .h(px(t.control_height))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(t.radius_control))
                        .bg(if active { t.accent_soft } else { t.chip })
                        .border_1()
                        .border_color(if active { t.accent } else { t.rule })
                        .text_size(px(t.text_micro))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active { t.accent_ink } else { t.ink })
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(task) = this.task.as_mut() {
                                let val = match key_str.as_str() {
                                    "keep_origins" => json!({ "keep_origins": { "indices": [0] } }),
                                    "exclude_origins" => {
                                        json!({ "exclude_origins": { "indices": [0] } })
                                    }
                                    other => json!(other),
                                };
                                task.params["keep"] = val;
                            }
                            this.refresh_task_preview();
                            cx.notify();
                        }))
                        .child(label),
                ));
            }
            footer = footer.child(keep_row);
        }
        let split_cells = params
            .get("split_cells")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        footer.child(named(
            "task:partition:split_cells",
            div()
                .id("task-partition-split-cells")
                .h(px(t.control_height + 2.))
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .px_2()
                .rounded(px(t.radius_control))
                .bg(if split_cells { t.accent_soft } else { t.chip })
                .border_1()
                .border_color(if split_cells { t.accent } else { t.rule })
                .text_size(px(t.text_body))
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(task) = this.task.as_mut() {
                        let cur = task
                            .params
                            .get("split_cells")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        task.params["split_cells"] = json!(!cur);
                    }
                    this.refresh_task_preview();
                    cx.notify();
                }))
                .child(
                    div()
                        .text_color(if split_cells { t.accent_ink } else { t.muted })
                        .child("Split Cells"),
                )
                .child(
                    div()
                        .text_color(t.ink)
                        .child(if split_cells { "On" } else { "Off" }),
                ),
        ))
    }
}

fn render_fillet_continuity_row(
    params: &Value,
    t: &Tokens,
    cx: &mut gpui_kit::Context<Shell>,
) -> Div {
    let cur_cont = params
        .get("continuity")
        .and_then(Value::as_str)
        .unwrap_or("g1");
    let mut row = div().flex().items_center().gap_1().w_full();
    for (cont_key, label) in [("g1", "G1 Tangent"), ("g2", "G2 Curvature")] {
        let active = cur_cont == cont_key;
        let key_str = cont_key.to_owned();
        row = row.child(named_command(
            format!("task:fillet:continuity:{cont_key}"),
            "ui.task_param",
            json!({ "key": "continuity", "value": cont_key }),
            div()
                .id(format!("task-fillet-continuity-{cont_key}"))
                .flex_1()
                .h(px(t.control_height))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(t.radius_control))
                .bg(if active { t.accent_soft } else { t.chip })
                .border_1()
                .border_color(if active { t.accent } else { t.rule })
                .text_size(px(t.text_micro))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active { t.accent_ink } else { t.ink })
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let _ = this.call(
                        "ui.task_param",
                        json!({ "key": "continuity", "value": key_str.clone() }),
                        cx,
                    );
                    cx.notify();
                }))
                .child(label),
        ));
    }
    row
}

fn render_task_edges_row(
    params: &Value,
    is_variable: bool,
    t: &Tokens,
    cx: &mut gpui_kit::Context<Shell>,
) -> impl IntoElement {
    let edges = params
        .get("edges")
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty());
    let edge_ids = params
        .get("edge_ids")
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty());
    let has_single = params.get("edge").is_some_and(|v| !v.is_null())
        || params.get("edge_id").is_some_and(|v| !v.is_null());
    let edges_count = edges
        .map(Vec::len)
        .or_else(|| edge_ids.map(Vec::len))
        .or_else(|| has_single.then_some(1));
    let edges_text = match edges_count {
        Some(n) => format!("{n} edges"),
        None if is_variable => "Pick edges".to_owned(),
        None => "All vertical edges".to_owned(),
    };
    let clear_btn = edges_count.is_some().then(|| {
        let clear_params = json!({ "key": "edges", "clear": true });
        named_command(
            "task:edges:clear",
            "ui.task_slot",
            clear_params.clone(),
            div()
                .id("task-edges-clear")
                .px(px(5.))
                .py(px(1.))
                .rounded(px(t.radius_chip))
                .bg(t.card)
                .border_1()
                .border_color(t.rule)
                .text_size(px(t.text_micro))
                .text_color(t.dim)
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let _ = this.call("ui.task_slot", clear_params.clone(), cx);
                    cx.notify();
                }))
                .child("Clear"),
        )
    });
    named(
        "task:edges",
        div()
            .h(px(t.control_height + 2.))
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2()
            .rounded(px(t.radius_control))
            .bg(t.chip)
            .border_1()
            .border_color(t.rule)
            .text_size(px(t.text_body))
            .child(div().text_color(t.muted).child("Edges"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().text_color(t.ink).child(edges_text))
                    .children(clear_btn),
            ),
    )
}

/// A measured number as the panel shows it: three decimals, and a zero is a zero
/// even when the sum that produced it is negative — a document with no bodies in
/// it read `Volume -0.000`, which looks like a fault rather than an empty sum.
fn measurement(value: f64) -> String {
    let value = if value == 0.0 { 0.0 } else { value };
    format!("{value:.3}")
}

/// The word a stated view's kind is shown with.
fn view_kind_name(spec: &cadio_model::drawing::DrawingViewSpec) -> &'static str {
    use cadio_model::drawing::DrawingViewSpec;
    match spec {
        DrawingViewSpec::Orthographic { .. } => "orthographic",
        DrawingViewSpec::Isometric { .. } => "isometric",
        DrawingViewSpec::Section { .. } => "section",
        DrawingViewSpec::Detail { .. } => "detail",
        DrawingViewSpec::Auxiliary { .. } => "auxiliary",
    }
}
