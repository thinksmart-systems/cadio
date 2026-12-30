//! Swiss / Orthographic Industrial Mid-Left `0px` Adaptive Context Rail (`Focus` mode)
//! and Bottom-Center `0px` Live Measurement Strip built with `ely-nsh-base 0.3.4`.

use cadio_viewer::PickKind;
use nsh_core::{PointerEvents, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::{Value, json};

use super::{
    controls::{Window, named, pane},
    state::{SketchContext, Workbench},
    viewport::direct_gizmo::{self, DirectKind},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell_nsh) enum SelectionKind {
    Face,
    Edge,
    Body,
    MultiBody,
    MultiPick,
    Sketch,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct RailAction {
    pub key: &'static str,
    pub label: &'static str,
    pub shortcut: &'static str,
    pub command: &'static str,
    pub params: Value,
    pub active: bool,
    pub enabled: bool,
    pub divider_before: bool,
}

impl RailAction {
    #[allow(clippy::too_many_arguments)]
    fn new(
        key: &'static str,
        label: &'static str,
        shortcut: &'static str,
        command: &'static str,
        params: Value,
        active: bool,
        enabled: bool,
    ) -> Self {
        Self {
            key,
            label,
            shortcut,
            command,
            params,
            active,
            enabled,
            divider_before: false,
        }
    }

    fn with_divider(mut self) -> Self {
        self.divider_before = true;
        self
    }
}

fn measure_action(wb: &Workbench, active: bool) -> RailAction {
    RailAction::new(
        "measure",
        "Measure",
        "M",
        "ui.toggle_measure",
        json!({}),
        active,
        wb.control_available("ui.toggle_measure", None),
    )
    .with_divider()
}

fn agent_action(active: bool) -> RailAction {
    RailAction::new(
        "ask_agent",
        "Agent",
        agent_shortcut(),
        "system.press",
        json!({"name": "focus:rail:ask_agent"}),
        active,
        true,
    )
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct RailModel {
    pub kind: SelectionKind,
    pub header_meta: Option<String>,
    pub actions: Vec<RailAction>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct LiveMeasurement {
    pub primary: String,
    pub metrics: Option<String>,
    pub hint: Option<String>,
}

/// Shorten verbose boolean-recipe or namespaced body labels for the compact
/// `Live Measurement Strip`, Material popover, and Physical Properties micro-card.
pub(super) fn short_body_name(raw_name: &str, feature_id: &str) -> String {
    let trimmed = raw_name.trim();
    let is_boolean_recipe = [" difference ", " union ", " intersect "]
        .iter()
        .any(|op| trimmed.contains(op));
    let candidate = if is_boolean_recipe {
        let from_id = feature_id
            .rsplit('/')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(leaf) = from_id {
            leaf
        } else {
            let lhs = [" difference ", " union ", " intersect "]
                .iter()
                .filter_map(|op| trimmed.split_once(op).map(|(left, _)| left))
                .next()
                .unwrap_or(trimmed);
            lhs.rsplit('/').next().map(str::trim).unwrap_or(lhs)
        }
    } else {
        trimmed
            .rsplit('/')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(trimmed)
    };
    if candidate.is_empty() {
        "body".to_owned()
    } else {
        candidate.to_owned()
    }
}

fn agent_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘I"
    } else {
        "Ctrl+I"
    }
}

/// Keys that can dispatch contextual Adaptive Context Rail actions in Focus mode.
pub(in crate::shell_nsh) const RAIL_SHORTCUT_KEYS: &[&str] = &[
    "e", "o", "s", "m", "f", "c", "v", "g", "h", "u", "x", "mod+i",
];

/// Resolve a keyboard chord to the matching enabled Adaptive Context Rail action in Focus mode.
pub(in crate::shell_nsh) fn rail_shortcut_action(
    wb: &Workbench,
    key: &str,
) -> Option<(&'static str, Value)> {
    let model = actions_for_selection(wb)?;
    let normalized = key.trim().to_ascii_lowercase();
    let action = model.actions.into_iter().find(|a| {
        if !a.enabled || a.key == "material" {
            return false;
        }
        if a.key == "ask_agent" {
            normalized == "mod+i"
        } else {
            !a.shortcut.is_empty() && a.shortcut.eq_ignore_ascii_case(&normalized)
        }
    })?;
    Some((action.command, action.params))
}

fn angle_constraint_params(ctx: &SketchContext) -> Option<Value> {
    if ctx.selected != 2 {
        return None;
    }
    let has_two_lines = ctx
        .choices
        .iter()
        .any(|(k, _)| matches!(*k, "parallel" | "perpendicular" | "eq"))
        && !ctx
            .choices
            .iter()
            .any(|(k, _)| matches!(*k, "concentric" | "tangent"));
    if !has_two_lines {
        return None;
    }
    if ctx
        .applied
        .iter()
        .any(|(_, label, _)| label.starts_with("Angle "))
    {
        return None;
    }
    let raw = ctx
        .facts
        .iter()
        .find(|(k, _)| k == "Angle")
        .map(|(_, v)| v.trim().trim_end_matches('°'))?;
    let degrees = raw.parse::<f64>().ok()?;
    (degrees.is_finite() && (0.0..=180.0).contains(&degrees))
        .then(|| json!({"kind": "angle", "value": degrees}))
}

fn sketch_constraint_action(key: &str, params: Value) -> Option<RailAction> {
    let (rail_key, label) = match key {
        "h" => ("constrain:h", "Horizontal"),
        "v" => ("constrain:v", "Vertical"),
        "dist" => ("constrain:dist", "Distance"),
        "fixed" => ("constrain:fixed", "Fix Start"),
        "parallel" => ("constrain:parallel", "Parallel"),
        "perpendicular" => ("constrain:perpendicular", "Perpendicular"),
        "eq" => ("constrain:eq", "Equal"),
        "angle" => ("constrain:angle", "Angle"),
        "coincident" => ("constrain:coincident", "Coincident"),
        "radius" => ("constrain:radius", "Radius"),
        "concentric" => ("constrain:concentric", "Concentric"),
        "tangent" => ("constrain:tangent", "Tangent"),
        _ => return None,
    };
    Some(RailAction {
        key: rail_key,
        label,
        shortcut: "",
        command: "sketch.constrain",
        params,
        active: false,
        enabled: true,
        divider_before: false,
    })
}

/// Build the mid-left Sketch Constraint rail strictly from currently valid constraints
/// (zero disabled gray wall; stays completely hidden when idle with 0 sketch segments selected,
/// no active dimension edit, and no constraint conflict).
fn sketch_constraint_rail(wb: &Workbench) -> Option<RailModel> {
    let draft = wb.sketch_draft()?;
    let ctx = draft.context();
    let editing_dim = draft.input_context().0.is_some();
    let has_conflict = ctx.phase == super::state::SketchPhase::Conflict;
    if draft.selection_count() == 0 && !editing_dim && !has_conflict {
        return None;
    }
    let mut actions = Vec::new();
    for (key, params) in &ctx.choices {
        if wb.control_available("sketch.constrain", Some(params))
            && let Some(action) = sketch_constraint_action(key, params.clone())
        {
            actions.push(action);
        }
    }
    if let Some(angle_params) = angle_constraint_params(&ctx)
        && wb.control_available("sketch.constrain", Some(&angle_params))
        && let Some(action) = sketch_constraint_action("angle", angle_params)
    {
        actions.push(action);
    }
    if let Some(points) = draft.coincident_pair() {
        let coinc_params = json!({"kind": "coincident", "points": points});
        if wb.control_available("sketch.constrain", Some(&coinc_params))
            && let Some(action) = sketch_constraint_action("coincident", coinc_params)
        {
            actions.push(action);
        }
    }
    let clear_params = json!({"clear": true});
    if draft.selection_count() > 0
        && wb.control_available("sketch.select_segment", Some(&clear_params))
    {
        actions.push(RailAction {
            key: "sketch_clear",
            label: "Clear Selection",
            shortcut: "",
            command: "sketch.select_segment",
            params: clear_params,
            active: false,
            enabled: true,
            divider_before: !actions.is_empty(),
        });
    }
    if actions.is_empty() && !editing_dim && !has_conflict && ctx.applied.is_empty() {
        return None;
    }
    Some(RailModel {
        kind: SelectionKind::Sketch,
        header_meta: (!ctx.title.is_empty()).then_some(ctx.title),
        actions,
    })
}

/// Filter strictly to valid actions for the active selection in Focus mode.
pub(in crate::shell_nsh) fn actions_for_selection(wb: &Workbench) -> Option<RailModel> {
    if !wb.focus_mode() || wb.drawing().is_open() || wb.previewed_task().is_some() || wb.picker {
        return None;
    }
    let session = wb.session();
    if session.pending().is_some() {
        return None;
    }
    if wb.sketch_open() {
        return sketch_constraint_rail(wb);
    }
    let active_task_cmd = wb.task.as_ref().map(|t| t.command.as_str());
    let picks = session.view().selection().picks();
    if picks.is_empty() {
        return None;
    }
    let ids = session.selected_feature_ids();
    let active_typed_cmd = wb.typed.active().map(|(cmd, _)| cmd);
    let measure_active = wb.panels().measure;
    let agent_active = wb.agent_bar_expanded();

    let all_faces = picks.iter().all(|p| p.kind == PickKind::Face);
    let all_edges = picks.iter().all(|p| p.kind == PickKind::Edge);
    let all_bodies = picks.iter().all(|p| p.kind == PickKind::Entity);

    let (kind, mut actions) = if ids.len() >= 2 {
        // Preserve pick order because subtraction (`a - b`) and mate parent/child depend on it.
        let mut valid_ids: Vec<String> = Vec::new();
        for pick in picks {
            let entity = pick.entity.to_string();
            if !valid_ids.iter().any(|existing| existing == &entity)
                && session
                    .document_feature(&entity)
                    .is_some_and(|f| !f.suppressed && f.body.is_some())
            {
                valid_ids.push(entity);
            }
        }
        if valid_ids.len() < 2 {
            return None;
        }
        if all_bodies {
            let first = &valid_ids[0];
            let second = &valid_ids[1];
            let extra_tools = &valid_ids[2..];
            let boolean_params = |operation: &str| {
                let mut params = json!({
                    "a": first,
                    "b": second,
                    "operation": operation,
                });
                if !extra_tools.is_empty() {
                    params["tools"] = json!(extra_tools);
                }
                json!({"command": "doc.boolean", "params": params})
            };
            let active_bool_op = wb
                .task
                .as_ref()
                .filter(|t| t.command == "doc.boolean")
                .and_then(|t| t.params["operation"].as_str());
            let union_params = boolean_params("union");
            let subtract_params = boolean_params("difference");
            let intersect_params = boolean_params("intersection");
            let mate_params = json!({});
            (
                SelectionKind::MultiBody,
                vec![
                    RailAction::new(
                        "union",
                        "Union",
                        "U",
                        "ui.task",
                        union_params.clone(),
                        active_bool_op == Some("union"),
                        wb.control_available("ui.task", Some(&union_params)),
                    ),
                    RailAction::new(
                        "subtract",
                        "Subtract",
                        "X",
                        "ui.task",
                        subtract_params.clone(),
                        active_bool_op == Some("difference"),
                        wb.control_available("ui.task", Some(&subtract_params)),
                    ),
                    RailAction::new(
                        "intersect",
                        "Intersect",
                        "",
                        "ui.task",
                        intersect_params.clone(),
                        active_bool_op == Some("intersection"),
                        wb.control_available("ui.task", Some(&intersect_params)),
                    ),
                    RailAction::new(
                        "mate",
                        "Mate",
                        "",
                        "ui.mate_wizard",
                        mate_params.clone(),
                        active_typed_cmd == Some("ui.mate_wizard"),
                        wb.control_available("ui.mate_wizard", Some(&mate_params)),
                    ),
                    measure_action(wb, measure_active),
                    agent_action(agent_active),
                ],
            )
        } else if picks
            .iter()
            .any(|p| matches!(p.kind, PickKind::Face | PickKind::Edge))
        {
            let mut face_picks: Vec<(String, usize)> = Vec::new();
            for pick in picks.iter().filter(|p| p.kind == PickKind::Face) {
                let entity = pick.entity.to_string();
                if valid_ids.iter().any(|id| id == &entity)
                    && !face_picks.iter().any(|(existing, _)| existing == &entity)
                {
                    face_picks.push((entity, pick.index));
                }
                if face_picks.len() == 2 {
                    break;
                }
            }
            let mate_params = match face_picks.as_slice() {
                [(pe, pf), (ce, cf)] => json!({
                    "parent_entity": pe,
                    "parent_face": pf,
                    "child_entity": ce,
                    "child_face": cf,
                }),
                [(pe, pf)] => json!({
                    "parent_entity": pe,
                    "parent_face": pf,
                }),
                _ => json!({}),
            };
            (
                SelectionKind::MultiPick,
                vec![
                    RailAction::new(
                        "mate",
                        "Mate",
                        "",
                        "ui.mate_wizard",
                        mate_params.clone(),
                        active_typed_cmd == Some("ui.mate_wizard"),
                        wb.control_available("ui.mate_wizard", Some(&mate_params)),
                    ),
                    measure_action(wb, measure_active),
                    agent_action(agent_active),
                ],
            )
        } else {
            return None;
        }
    } else if let [id] = ids.as_slice() {
        let feature = session.document_feature(id)?;
        feature.body.as_ref()?;
        if all_faces {
            let selected_faces = session.selected_body_faces(id);
            if selected_faces.is_empty() {
                return None;
            }
            let planar_single = picks.len() == 1
                && session
                    .selected_planar_face_target()
                    .ok()
                    .flatten()
                    .is_some();
            let push_params = json!({"id": id, "faces": selected_faces});
            let push_active = active_typed_cmd == Some("ui.begin_push_pull")
                || direct_gizmo::active_target(wb)
                    .is_some_and(|t| matches!(t.kind, DirectKind::FacePushPull { .. }));
            let is_cuttable_box = feature
                .recipe
                .as_ref()
                .is_some_and(|r| r.command == cadio_model::commands::CREATE_BODY);
            let cut_hole_params = json!({"command": "doc.cut_hole", "params": {"id": id}});
            let draft_params = json!({"id": id, "faces": selected_faces});
            (
                SelectionKind::Face,
                vec![
                    RailAction::new(
                        "extrude",
                        "Extrude",
                        "E",
                        "ui.begin_push_pull",
                        push_params.clone(),
                        push_active,
                        wb.control_available("ui.begin_push_pull", Some(&push_params)),
                    ),
                    RailAction::new(
                        "offset",
                        "Offset",
                        "O",
                        "ui.begin_push_pull",
                        push_params.clone(),
                        active_typed_cmd == Some("ui.begin_push_pull"),
                        wb.control_available("ui.begin_push_pull", Some(&push_params)),
                    ),
                    RailAction::new(
                        "sketch",
                        "Sketch",
                        "S",
                        "sketch.begin",
                        json!({"on_face": true}),
                        wb.sketch_open(),
                        planar_single
                            && wb
                                .control_available("sketch.begin", Some(&json!({"on_face": true}))),
                    ),
                    RailAction::new(
                        "cut_hole",
                        "Cut Hole",
                        "",
                        "ui.task",
                        cut_hole_params.clone(),
                        active_task_cmd == Some("doc.cut_hole"),
                        is_cuttable_box && wb.control_available("ui.task", Some(&cut_hole_params)),
                    ),
                    RailAction::new(
                        "draft",
                        "Draft",
                        "",
                        "ui.begin_draft",
                        draft_params.clone(),
                        active_typed_cmd == Some("ui.begin_draft"),
                        wb.control_available("ui.begin_draft", Some(&draft_params)),
                    ),
                    measure_action(wb, measure_active),
                    agent_action(agent_active),
                ],
            )
        } else if all_edges {
            let edges = session.selected_body_edges(id);
            if edges.is_empty() {
                return None;
            }
            let body = feature.body.as_ref()?;
            let edge_ids: Vec<u64> = edges
                .iter()
                .filter_map(|&idx| body.edges.get(idx).map(|e| e.id.value()))
                .collect();
            let fillet_params = if let Some(v) = session
                .selected_vertical_edges(id)
                .filter(|v| v.len() == edges.len())
            {
                json!({"command": "doc.fillet", "params": {"id": id, "edges": v}})
            } else {
                json!({"command": "doc.fillet", "params": {"id": id, "edge_ids": edge_ids}})
            };
            let chamfer_params = json!({"id": id, "edges": edges});
            let var_fillet_params =
                json!({"command": "doc.fillet_variable", "params": {"id": id, "edges": edges}});
            let edge_drag = direct_gizmo::active_target(wb)
                .filter(|t| matches!(t.kind, DirectKind::EdgeBlend { .. }));
            let fillet_active = active_task_cmd == Some("doc.fillet")
                || edge_drag.as_ref().is_some_and(|t| t.delta >= 0.0);
            let chamfer_active = active_typed_cmd == Some("ui.begin_chamfer")
                || edge_drag.as_ref().is_some_and(|t| t.delta < 0.0);
            (
                SelectionKind::Edge,
                vec![
                    RailAction::new(
                        "fillet",
                        "Fillet",
                        "F",
                        "ui.task",
                        fillet_params.clone(),
                        fillet_active,
                        wb.control_available("ui.task", Some(&fillet_params)),
                    ),
                    RailAction::new(
                        "chamfer",
                        "Chamfer",
                        "C",
                        "ui.begin_chamfer",
                        chamfer_params.clone(),
                        chamfer_active,
                        wb.control_available("ui.begin_chamfer", Some(&chamfer_params)),
                    ),
                    RailAction::new(
                        "variable_fillet",
                        "Var Fillet",
                        "V",
                        "ui.task",
                        var_fillet_params.clone(),
                        active_task_cmd == Some("doc.fillet_variable"),
                        edges.len() == 1
                            && wb.control_available("ui.task", Some(&var_fillet_params)),
                    ),
                    measure_action(wb, measure_active),
                    agent_action(agent_active),
                ],
            )
        } else if all_bodies {
            let move_params = json!({"mode": "move"});
            let fillet_params = json!({"command": "doc.fillet", "params": {"id": id}});
            let shell_params = json!({"command": "doc.shell", "params": {"id": id}});
            let mirror_params = json!({"id": id});
            let pattern_params = json!({"definition": id});
            let mut body_actions = Vec::with_capacity(9);
            if session.custom_feature_owner(id).is_some() {
                body_actions.push(RailAction::new(
                    "custom_params",
                    "Edit Feature",
                    "",
                    "system.press",
                    json!({"name": "focus:rail:custom_params"}),
                    wb.focus_parameters_open(),
                    true,
                ));
            }
            body_actions.extend([
                RailAction::new(
                    "move",
                    "Move",
                    "G",
                    "ui.gizmo_mode",
                    move_params.clone(),
                    wb.gizmo().mode == crate::manipulator::GizmoMode::Move,
                    wb.control_available("ui.gizmo_mode", Some(&move_params)),
                ),
                RailAction::new(
                    "fillet",
                    "Fillet",
                    "F",
                    "ui.task",
                    fillet_params.clone(),
                    active_task_cmd == Some("doc.fillet"),
                    wb.control_available("ui.task", Some(&fillet_params)),
                ),
                RailAction::new(
                    "shell",
                    "Shell",
                    "H",
                    "ui.task",
                    shell_params.clone(),
                    active_task_cmd == Some("doc.shell"),
                    wb.control_available("ui.task", Some(&shell_params)),
                ),
                RailAction::new(
                    "mirror",
                    "Mirror",
                    "",
                    "ui.begin_mirror",
                    mirror_params.clone(),
                    active_typed_cmd == Some("ui.begin_mirror"),
                    wb.control_available("ui.begin_mirror", Some(&mirror_params)),
                ),
                RailAction::new(
                    "pattern",
                    "Pattern",
                    "",
                    "ui.begin_pattern",
                    pattern_params.clone(),
                    active_typed_cmd == Some("ui.begin_pattern"),
                    wb.control_available("ui.begin_pattern", Some(&pattern_params)),
                ),
                RailAction::new(
                    "material",
                    "Material",
                    "",
                    "view.material",
                    json!({"entity": id}),
                    false,
                    wb.control_available("view.material", None),
                ),
                measure_action(wb, measure_active),
                agent_action(agent_active),
            ]);
            (SelectionKind::Body, body_actions)
        } else {
            return None;
        }
    } else {
        return None;
    };

    if actions.iter().all(|a| !a.enabled) {
        return None;
    }
    actions.retain(|a| {
        a.enabled
            || matches!(
                a.key,
                "ask_agent" | "measure" | "offset" | "sketch" | "variable_fillet"
            )
    });
    if !actions.iter().any(|a| a.active)
        && let Some(primary) = actions
            .iter_mut()
            .find(|a| a.enabled && !matches!(a.key, "ask_agent" | "measure" | "material"))
    {
        primary.active = true;
    }
    Some(RailModel {
        kind,
        header_meta: None,
        actions,
    })
}

fn format_axis_component(v: f64) -> String {
    let clean = if v.abs() < 1e-3 { 0.0 } else { v };
    if (clean - 1.0).abs() < 1e-3 {
        "+1".to_owned()
    } else if (clean + 1.0).abs() < 1e-3 {
        "-1".to_owned()
    } else if clean == 0.0 {
        "0".to_owned()
    } else {
        format!("{clean:+.2}")
    }
}

pub(in crate::shell_nsh) fn format_two_decimals(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let ch = input[i..].chars().next().unwrap_or('\0');
        if ch.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'.' {
                let frac_start = i + 1;
                let mut j = frac_start;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j - frac_start >= 3
                    && let Ok(val) = input[start..j].parse::<f64>()
                {
                    out.push_str(&format!("{val:.2}"));
                    i = j;
                    continue;
                }
            }
            out.push_str(&input[start..i]);
        } else {
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Compute the instant quantitative readout for the Bottom-Center `0px` Live Measurement Strip.
pub(in crate::shell_nsh) fn live_measurement_summary(wb: &Workbench) -> Option<LiveMeasurement> {
    if wb.sketch_open() || wb.drawing().is_open() || wb.previewed_task().is_some() {
        return None;
    }
    let session = wb.session();
    let picks = session.view().selection().picks();
    if picks.is_empty() {
        return None;
    }
    let unit = session.unit().as_str();

    // Live drag readout takes precedence when actively dragging a direct gizmo.
    if let Some(drag) = wb.gizmo().direct.drag.as_ref() {
        let delta = drag.current_delta;
        return match &drag.target.kind {
            DirectKind::FacePushPull { face_ids, .. } => {
                let count = face_ids.len();
                let noun = if count == 1 { "face" } else { "faces" };
                Some(LiveMeasurement {
                    primary: format!("{count} {noun} · {delta:+.2} {unit}"),
                    metrics: None,
                    hint: Some("Push / Pull · Release to commit".to_owned()),
                })
            }
            DirectKind::EdgeBlend {
                edge_ids,
                vertical_edges,
                current_radius,
                ..
            } => {
                let count = edge_ids.len();
                let noun = if count == 1 { "edge" } else { "edges" };
                let has_vertical = vertical_edges.as_ref().is_some_and(|v| !v.is_empty());
                let op = if delta > 0.0 {
                    let r = direct_gizmo::effective_edge_fillet_radius(
                        *current_radius,
                        has_vertical,
                        delta,
                    );
                    format!("Fillet R {r:.2} {unit}")
                } else if delta < 0.0 {
                    format!("Chamfer {:.2} {unit}", delta.abs())
                } else {
                    "← Chamfer · Fillet →".to_owned()
                };
                Some(LiveMeasurement {
                    primary: format!("{count} {noun} · {op}"),
                    metrics: None,
                    hint: Some("Release to commit".to_owned()),
                })
            }
            DirectKind::Callout { .. } => None,
        };
    }

    let report = session.measure_selection();
    let all_edges = picks.iter().all(|p| p.kind == PickKind::Edge);
    let all_faces = picks.iter().all(|p| p.kind == PickKind::Face);
    let all_bodies = picks.iter().all(|p| p.kind == PickKind::Entity);

    if all_edges {
        let count = picks.len();
        let noun = if count == 1 { "edge" } else { "edges" };
        let primary = if count == 1 && !report.formatted.is_empty() {
            format!("1 edge · {}", format_two_decimals(&report.formatted))
        } else {
            format!("{count} {noun}")
        };
        return Some(LiveMeasurement {
            primary,
            metrics: None,
            hint: Some("← Chamfer · Fillet →".to_owned()),
        });
    }

    if all_faces {
        let count = picks.len();
        let noun = if count == 1 { "face" } else { "faces" };
        let mut parts = vec![format!("{count} {noun}")];
        if count == 1 && !report.formatted.is_empty() {
            parts.push(format_two_decimals(&report.formatted));
        }
        if count == 1 {
            let id = picks[0].entity.to_string();
            if let Some(frame) = session.selected_planar_face(Some((&id, picks[0].index))) {
                parts.push(format!(
                    "N({}, {}, {})",
                    format_axis_component(frame.normal.x),
                    format_axis_component(frame.normal.y),
                    format_axis_component(frame.normal.z),
                ));
            }
        }
        let push_pull_ready = direct_gizmo::active_target(wb)
            .is_some_and(|t| matches!(t.kind, DirectKind::FacePushPull { .. }));
        return Some(LiveMeasurement {
            primary: parts.join(" · "),
            metrics: None,
            hint: push_pull_ready.then(|| "↕ Push / Pull".to_owned()),
        });
    }

    if all_bodies {
        let ids = session.selected_feature_ids();
        if let [id] = ids.as_slice()
            && let Some(feature) = session.document_feature(id)
        {
            let label = short_body_name(&feature.name, id);
            let mut metric_parts = Vec::new();
            if let Some(vol) = feature.volume() {
                metric_parts.push(format!("{vol:.2} {unit}³"));
            }
            if let Some(area) = feature.area() {
                metric_parts.push(format!("{area:.2} {unit}²"));
            }
            if !metric_parts.is_empty() {
                return Some(LiveMeasurement {
                    primary: label,
                    metrics: Some(metric_parts.join(" · ")),
                    hint: None,
                });
            }
        }
        if ids.len() >= 2 {
            let count = ids.len();
            let total_vol: f64 = ids
                .iter()
                .filter_map(|id| session.document_feature(id).and_then(|f| f.volume()))
                .sum();
            let metrics = if total_vol > 0.0 {
                Some(format!("{total_vol:.2} {unit}³"))
            } else if !report.formatted.is_empty() && !report.formatted.starts_with("Select ") {
                Some(format_two_decimals(&report.formatted))
            } else {
                None
            };
            return Some(LiveMeasurement {
                primary: format!("{count} bodies"),
                metrics,
                hint: None,
            });
        }
        if !report.formatted.is_empty() {
            return Some(LiveMeasurement {
                primary: short_body_name(&report.primary_label, ""),
                metrics: Some(format_two_decimals(&report.formatted)),
                hint: None,
            });
        }
    }

    if !report.formatted.is_empty() {
        return Some(LiveMeasurement {
            primary: short_body_name(&report.primary_label, ""),
            metrics: Some(format_two_decimals(&report.formatted)),
            hint: None,
        });
    }
    None
}

/// Render the Mid-Left `0px` modeling-action anchor (`Focus` mode):
/// - When nothing is selected: a single compact `32×32` `+` Create trigger (`focus:create_trigger`).
/// - When a `Face`, `Edge`, `Body`, `Bodies`, or Sketch segment(s) are selected: transitions cleanly
///   into the Adaptive Context Rail, plus the anchored Swiss Material swatch popover for Bodies.
pub(super) fn rail(w: Window) -> View {
    let material_open = signal(false);
    let material_popover = super::focus_material_popover::use_material_popover(w, material_open);
    let backdrop_popover = material_popover.clone();
    let card_popover = material_popover.clone();
    let btn_popover = material_popover;

    let model = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                actions_for_selection(s),
                super::focus_create::show_left_trigger(s),
                s.dark,
            )
        })
    });
    view()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .pointer_events(PointerEvents::BoxNone)
        .child(super::focus_material_popover::backdrop_overlay(
            w,
            material_open,
            backdrop_popover,
        ))
        .child(
            view()
                .absolute()
                .left(px(16.))
                .top(px(0.))
                .bottom(px(0.))
                .z_index(30)
                .flex()
                .flex_col()
                .justify_center()
                .pointer_events(PointerEvents::BoxNone)
                .child(dynamic(move || {
                    let t = w.colors();
                    let (maybe_rail, show_create, _dark) = model.get();
                    let Some(rail_model) = maybe_rail else {
                        if show_create {
                            return super::focus_create::left_trigger(w);
                        }
                        return view().pointer_events(PointerEvents::None);
                    };
                    let header_label = match rail_model.kind {
                        SelectionKind::Face => "Face",
                        SelectionKind::Edge => "Edge",
                        SelectionKind::Body => "Body",
                        SelectionKind::MultiBody => "Bodies",
                        SelectionKind::MultiPick => "Selection",
                        SelectionKind::Sketch => "Constraints",
                    };
                    let mut header = view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .px(px(10.))
                        .py(px(5.))
                        .border_b(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .child(
                            text(header_label)
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(crate::theme::nsh::muted_foreground),
                        );
                    if let Some(meta) = rail_model.header_meta {
                        header = header.child(
                            text(meta)
                                .truncate()
                                .min_w_0()
                                .font_family("monospace")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::dim),
                        );
                    }
                    let is_sketch = rail_model.kind == SelectionKind::Sketch;
                    let mut list = view()
                        .flex()
                        .flex_col()
                        .w(px(if is_sketch { 172. } else { 138. }))
                        .border(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .bg(crate::theme::nsh::card)
                        .pointer_events(PointerEvents::Auto)
                        .child(header);
                    if is_sketch {
                        list = list.child(super::focus_sketch_rail::dimension_editor(w));
                    }
                    let mut clear_action = None;
                    for action in rail_model.actions {
                        if is_sketch && action.key == "sketch_clear" {
                            clear_action = Some(action);
                            continue;
                        }
                        if action.divider_before {
                            list =
                                list.child(view().w_full().h(px(1.)).bg(crate::theme::nsh::border));
                        }
                        if action.key == "material" {
                            list = list.child(super::focus_material_popover::rail_trigger_button(
                                w,
                                material_open,
                                btn_popover.clone(),
                                action.enabled,
                            ));
                        } else {
                            list = list.child(rail_button(w, action));
                        }
                    }
                    if is_sketch {
                        list = list.child(super::focus_sketch_rail::applied_constraints(w));
                    }
                    if let Some(clear) = clear_action {
                        list = list
                            .child(view().w_full().h(px(1.)).bg(crate::theme::nsh::border))
                            .child(rail_button(w, clear));
                    }
                    pane(w, "focus:adaptive_rail", list)
                })),
        )
        .child(super::focus_material_popover::popover_card(
            w,
            material_open,
            card_popover,
        ))
}

fn rail_button(w: Window, action: RailAction) -> View {
    let t = w.colors();
    let name = format!("focus:rail:{}", action.key);
    let command = action.command;
    let params = action.params.clone();
    let enabled = action.enabled;
    let active = action.active;
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{name}"), action.label, {
            let params = params.clone();
            move || {
                if !enabled {
                    return Err("action unavailable".into());
                }
                w.run(command, params.clone())
            }
        })
        .disabled_fn(move || !enabled),
    );
    let mut item = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(26.))
        .pl(px(8.))
        .pr(px(10.))
        .border_l(px(2.))
        .border_color(move || {
            if active {
                crate::theme::nsh::accent()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .bg(move || {
            if active {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            v.bg(move || {
                if !enabled {
                    AdaptiveColor::TRANSPARENT
                } else if active {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        })
        .opacity(if enabled { 1.0_f32 } else { 0.55_f32 })
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .child(
            text(action.label)
                .truncate()
                .min_w_0()
                .text_size(px(t.text_caption))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(move || {
                    if active {
                        crate::theme::nsh::accent_ink()
                    } else if enabled {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::dim()
                    }
                }),
        );
    if !action.shortcut.is_empty() {
        item = item.child(
            text(action.shortcut)
                .flex_shrink_0()
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    }
    named(
        w,
        name,
        Some(command.to_owned()),
        Some(params),
        parts.bind_trigger(item),
    )
}

/// Render the Bottom-Center `0px` Live Measurement Strip stacked cleanly above the Command Bar,
/// clickable when a body/face is selected to toggle the upward-anchored Physical Properties card.
pub(super) fn measurement_strip(w: Window) -> View {
    let detail_open = signal(false);
    let detail_popover = super::focus_measure_detail::use_detail_popover(w, detail_open);
    let backdrop_popover = detail_popover.clone();
    let card_popover = detail_popover.clone();
    let trigger_popover = detail_popover;

    let summary = computed(move || {
        w.changed.get();
        w.read(|s| {
            let vp_w = s.session().view().viewport().width;
            let strip_w = if vp_w > 0.0 {
                (vp_w - 24.0).clamp(220.0, 420.0)
            } else {
                420.0
            };
            (
                live_measurement_summary(s),
                super::focus_measure_detail::detail_available(s),
                s.dark,
                strip_w.round(),
            )
        })
    });
    let t = w.colors();

    view()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .pointer_events(PointerEvents::BoxNone)
        .child(super::focus_measure_detail::backdrop_overlay(
            w,
            detail_open,
            backdrop_popover,
        ))
        .child(
            view()
                .absolute()
                .left(px(0.))
                .right(px(0.))
                .bottom(px(48.))
                .z_index(28)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .pointer_events(PointerEvents::BoxNone)
                .child(super::focus_measure_detail::detail_card(
                    w,
                    detail_open,
                    card_popover,
                ))
                .child(dynamic(move || {
                    let (maybe_m, can_detail, _dark, strip_w) = summary.get();
                    let Some(m) = maybe_m else {
                        return view().pointer_events(PointerEvents::None);
                    };
                    let vdiv = || view().w(px(1.)).h(px(12.)).bg(crate::theme::nsh::border);
                    let mut row = view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .w(px(strip_w))
                        .max_w(px(strip_w))
                        .h(px(26.))
                        .px(px(10.))
                        .overflow_hidden()
                        .border(px(1.))
                        .border_color(move || {
                            if can_detail && detail_open.get() {
                                crate::theme::nsh::accent()
                            } else {
                                crate::theme::nsh::border()
                            }
                        })
                        .bg(move || {
                            if can_detail && detail_open.get() {
                                crate::theme::nsh::accent_soft()
                            } else {
                                crate::theme::nsh::card()
                            }
                        })
                        .child(
                            view().flex_1().min_w_0().overflow_hidden().child(
                                text(m.primary)
                                    .truncate()
                                    .min_w_0()
                                    .font_family("monospace")
                                    .tabular_nums()
                                    .text_size(px(t.text_caption))
                                    .text_color(crate::theme::nsh::dim),
                            ),
                        );
                    if let Some(metrics) = m.metrics {
                        row = row.child(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .flex_shrink_0()
                                .child(vdiv())
                                .child(
                                    text(metrics)
                                        .flex_shrink_0()
                                        .font_family("monospace")
                                        .tabular_nums()
                                        .text_size(px(t.text_caption))
                                        .text_color(crate::theme::nsh::foreground),
                                ),
                        );
                    }
                    if let Some(hint) = m.hint {
                        row = row.child(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .flex_shrink_0()
                                .child(vdiv())
                                .child(
                                    text(hint)
                                        .font_family("monospace")
                                        .text_size(px(t.text_micro))
                                        .text_color(crate::theme::nsh::muted_foreground),
                                ),
                        );
                    }
                    if can_detail {
                        row = row
                            .pointer_events(PointerEvents::Auto)
                            .cursor(Cursor::Pointer)
                            .hover(move |v| {
                                v.bg(move || {
                                    if detail_open.get() {
                                        crate::theme::nsh::accent_soft()
                                    } else {
                                        crate::theme::nsh::secondary()
                                    }
                                })
                            })
                            .child(
                                text(move || if detail_open.get() { "▾" } else { "▴" })
                                    .flex_shrink_0()
                                    .text_size(px(t.text_micro))
                                    .text_color(move || {
                                        if detail_open.get() {
                                            crate::theme::nsh::accent_ink()
                                        } else {
                                            crate::theme::nsh::muted_foreground()
                                        }
                                    }),
                            );
                        let toggle = trigger_popover.clone();
                        let parts = use_button_parts(ButtonPartsConfig::new(
                            "cadio.focus:measurement_detail_trigger",
                            "Physical properties",
                            move || toggle.toggle(),
                        ));
                        let trigger = named(
                            w,
                            "focus:measurement_detail_trigger".to_owned(),
                            None,
                            None,
                            parts.bind_trigger(row),
                        );
                        pane(w, "focus:measurement_strip", view().child(trigger))
                    } else {
                        pane(
                            w,
                            "focus:measurement_strip",
                            row.pointer_events(PointerEvents::None),
                        )
                    }
                })),
        )
}

#[cfg(test)]
mod tests {
    use super::short_body_name;

    #[test]
    fn short_body_name_condenses_boolean_recipes_and_paths() {
        assert_eq!(
            short_body_name(
                "crankcase_half/case_body__od difference crankcase_half/case_body__id",
                "radial5/crankcase_half#1"
            ),
            "crankcase_half#1"
        );
        assert_eq!(
            short_body_name(
                "crankcase_half/case_body__od difference crankcase_half/case_body__id",
                ""
            ),
            "case_body__od"
        );
        assert_eq!(
            short_body_name("assembly/subpart/piston_head union ring_boss", ""),
            "piston_head"
        );
        assert_eq!(
            short_body_name("crankcase_half/case_body__od", "ignored"),
            "case_body__od"
        );
        assert_eq!(short_body_name("  ", ""), "body");
    }
}
