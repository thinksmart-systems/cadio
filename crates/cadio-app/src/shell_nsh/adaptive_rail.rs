//! Swiss / Orthographic Industrial Mid-Left `0px` Adaptive Context Rail (`Focus` mode)
//! and Bottom-Center `0px` Live Measurement Strip built with `ely-nsh-base 0.3.4`.

use cadio_viewer::PickKind;
use nsh_core::{PointerEvents, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::{Value, json};

use super::{
    controls::{Window, named, pane},
    state::Workbench,
    viewport::direct_gizmo::{self, DirectKind},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell_nsh) enum SelectionKind {
    Face,
    Edge,
    Body,
    MultiBody,
    MultiPick,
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
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct RailModel {
    pub kind: SelectionKind,
    pub actions: Vec<RailAction>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct LiveMeasurement {
    pub primary: String,
    pub metrics: Option<String>,
    pub hint: Option<String>,
}

/// Shorten verbose boolean-recipe or namespaced body labels for the compact
/// `Live Measurement Strip` so numeric volume/area readouts are never crowded.
fn short_body_display_name(raw_name: &str, feature_id: &str) -> String {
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
        if !a.enabled {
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

/// Filter strictly to valid actions for the active selection in Focus mode.
pub(in crate::shell_nsh) fn actions_for_selection(wb: &Workbench) -> Option<RailModel> {
    if !wb.focus_mode()
        || wb.sketch_open()
        || wb.drawing().is_open()
        || wb.previewed_task().is_some()
        || wb.picker
    {
        return None;
    }
    let session = wb.session();
    if session.pending().is_some() {
        return None;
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
                    RailAction {
                        key: "union",
                        label: "Union",
                        shortcut: "U",
                        command: "ui.task",
                        params: union_params.clone(),
                        active: active_bool_op == Some("union"),
                        enabled: wb.control_available("ui.task", Some(&union_params)),
                    },
                    RailAction {
                        key: "subtract",
                        label: "Subtract",
                        shortcut: "X",
                        command: "ui.task",
                        params: subtract_params.clone(),
                        active: active_bool_op == Some("difference"),
                        enabled: wb.control_available("ui.task", Some(&subtract_params)),
                    },
                    RailAction {
                        key: "intersect",
                        label: "Intersect",
                        shortcut: "",
                        command: "ui.task",
                        params: intersect_params.clone(),
                        active: active_bool_op == Some("intersection"),
                        enabled: wb.control_available("ui.task", Some(&intersect_params)),
                    },
                    RailAction {
                        key: "mate",
                        label: "Mate",
                        shortcut: "",
                        command: "ui.mate_wizard",
                        params: mate_params.clone(),
                        active: active_typed_cmd == Some("ui.mate_wizard"),
                        enabled: wb.control_available("ui.mate_wizard", Some(&mate_params)),
                    },
                    RailAction {
                        key: "measure",
                        label: "Measure",
                        shortcut: "M",
                        command: "ui.toggle_measure",
                        params: json!({}),
                        active: measure_active,
                        enabled: wb.control_available("ui.toggle_measure", None),
                    },
                    RailAction {
                        key: "ask_agent",
                        label: "Agent",
                        shortcut: agent_shortcut(),
                        command: "system.press",
                        params: json!({"name": "focus:rail:ask_agent"}),
                        active: agent_active,
                        enabled: true,
                    },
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
                    RailAction {
                        key: "mate",
                        label: "Mate",
                        shortcut: "",
                        command: "ui.mate_wizard",
                        params: mate_params.clone(),
                        active: active_typed_cmd == Some("ui.mate_wizard"),
                        enabled: wb.control_available("ui.mate_wizard", Some(&mate_params)),
                    },
                    RailAction {
                        key: "measure",
                        label: "Measure",
                        shortcut: "M",
                        command: "ui.toggle_measure",
                        params: json!({}),
                        active: measure_active,
                        enabled: wb.control_available("ui.toggle_measure", None),
                    },
                    RailAction {
                        key: "ask_agent",
                        label: "Agent",
                        shortcut: agent_shortcut(),
                        command: "system.press",
                        params: json!({"name": "focus:rail:ask_agent"}),
                        active: agent_active,
                        enabled: true,
                    },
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
            (
                SelectionKind::Face,
                vec![
                    RailAction {
                        key: "extrude",
                        label: "Extrude",
                        shortcut: "E",
                        command: "ui.begin_push_pull",
                        params: push_params.clone(),
                        active: push_active,
                        enabled: wb.control_available("ui.begin_push_pull", Some(&push_params)),
                    },
                    RailAction {
                        key: "offset",
                        label: "Offset",
                        shortcut: "O",
                        command: "ui.begin_push_pull",
                        params: push_params.clone(),
                        active: active_typed_cmd == Some("ui.begin_push_pull"),
                        enabled: wb.control_available("ui.begin_push_pull", Some(&push_params)),
                    },
                    RailAction {
                        key: "sketch",
                        label: "Sketch",
                        shortcut: "S",
                        command: "sketch.begin",
                        params: json!({"on_face": true}),
                        active: wb.sketch_open(),
                        enabled: planar_single
                            && wb
                                .control_available("sketch.begin", Some(&json!({"on_face": true}))),
                    },
                    RailAction {
                        key: "measure",
                        label: "Measure",
                        shortcut: "M",
                        command: "ui.toggle_measure",
                        params: json!({}),
                        active: measure_active,
                        enabled: wb.control_available("ui.toggle_measure", None),
                    },
                    RailAction {
                        key: "ask_agent",
                        label: "Agent",
                        shortcut: agent_shortcut(),
                        command: "system.press",
                        params: json!({"name": "focus:rail:ask_agent"}),
                        active: agent_active,
                        enabled: true,
                    },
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
                    RailAction {
                        key: "fillet",
                        label: "Fillet",
                        shortcut: "F",
                        command: "ui.task",
                        params: fillet_params.clone(),
                        active: fillet_active,
                        enabled: wb.control_available("ui.task", Some(&fillet_params)),
                    },
                    RailAction {
                        key: "chamfer",
                        label: "Chamfer",
                        shortcut: "C",
                        command: "ui.begin_chamfer",
                        params: chamfer_params.clone(),
                        active: chamfer_active,
                        enabled: wb.control_available("ui.begin_chamfer", Some(&chamfer_params)),
                    },
                    RailAction {
                        key: "variable_fillet",
                        label: "Var Fillet",
                        shortcut: "V",
                        command: "ui.task",
                        params: var_fillet_params.clone(),
                        active: active_task_cmd == Some("doc.fillet_variable"),
                        enabled: edges.len() == 1
                            && wb.control_available("ui.task", Some(&var_fillet_params)),
                    },
                    RailAction {
                        key: "measure",
                        label: "Measure",
                        shortcut: "M",
                        command: "ui.toggle_measure",
                        params: json!({}),
                        active: measure_active,
                        enabled: wb.control_available("ui.toggle_measure", None),
                    },
                    RailAction {
                        key: "ask_agent",
                        label: "Agent",
                        shortcut: agent_shortcut(),
                        command: "system.press",
                        params: json!({"name": "focus:rail:ask_agent"}),
                        active: agent_active,
                        enabled: true,
                    },
                ],
            )
        } else if all_bodies {
            let move_params = json!({"mode": "move"});
            let fillet_params = json!({"command": "doc.fillet", "params": {"id": id}});
            let shell_params = json!({"command": "doc.shell", "params": {"id": id}});
            (
                SelectionKind::Body,
                vec![
                    RailAction {
                        key: "move",
                        label: "Move",
                        shortcut: "G",
                        command: "ui.gizmo_mode",
                        params: move_params.clone(),
                        active: wb.gizmo().mode == crate::manipulator::GizmoMode::Move,
                        enabled: wb.control_available("ui.gizmo_mode", Some(&move_params)),
                    },
                    RailAction {
                        key: "fillet",
                        label: "Fillet",
                        shortcut: "F",
                        command: "ui.task",
                        params: fillet_params.clone(),
                        active: active_task_cmd == Some("doc.fillet"),
                        enabled: wb.control_available("ui.task", Some(&fillet_params)),
                    },
                    RailAction {
                        key: "shell",
                        label: "Shell",
                        shortcut: "H",
                        command: "ui.task",
                        params: shell_params.clone(),
                        active: active_task_cmd == Some("doc.shell"),
                        enabled: wb.control_available("ui.task", Some(&shell_params)),
                    },
                    RailAction {
                        key: "measure",
                        label: "Measure",
                        shortcut: "M",
                        command: "ui.toggle_measure",
                        params: json!({}),
                        active: measure_active,
                        enabled: wb.control_available("ui.toggle_measure", None),
                    },
                    RailAction {
                        key: "ask_agent",
                        label: "Agent",
                        shortcut: agent_shortcut(),
                        command: "system.press",
                        params: json!({"name": "focus:rail:ask_agent"}),
                        active: agent_active,
                        enabled: true,
                    },
                ],
            )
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
            .find(|a| a.enabled && !matches!(a.key, "ask_agent" | "measure"))
    {
        primary.active = true;
    }
    Some(RailModel { kind, actions })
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
            let label = short_body_display_name(&feature.name, id);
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
                hint: Some("U Union · X Subtract".to_owned()),
            });
        }
        if !report.formatted.is_empty() {
            return Some(LiveMeasurement {
                primary: short_body_display_name(&report.primary_label, ""),
                metrics: Some(format_two_decimals(&report.formatted)),
                hint: None,
            });
        }
    }

    if !report.formatted.is_empty() {
        return Some(LiveMeasurement {
            primary: short_body_display_name(&report.primary_label, ""),
            metrics: Some(format_two_decimals(&report.formatted)),
            hint: None,
        });
    }
    None
}

/// Render the Mid-Left `0px` modeling-action anchor (`Focus` mode):
/// - When nothing is selected: a single compact `32×32` `+` Create trigger (`focus:create_trigger`).
/// - When a `Face`, `Edge`, or `Body` is selected: transitions cleanly into the Adaptive Context Rail.
pub(super) fn rail(w: Window) -> View {
    let model = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                actions_for_selection(s),
                super::focus_create::show_left_trigger(s),
            )
        })
    });
    view()
        .absolute()
        .left(px(16.))
        .top(px(0.))
        .bottom(px(0.))
        .flex()
        .flex_col()
        .justify_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            let t = w.colors();
            let (maybe_rail, show_create) = model.get();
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
            };
            let mut list = view()
                .flex()
                .flex_col()
                .w(px(132.))
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(crate::theme::nsh::card)
                .pointer_events(PointerEvents::Auto)
                .child(
                    view()
                        .px(px(10.))
                        .py(px(5.))
                        .border_b(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .child(
                            text(header_label)
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(crate::theme::nsh::muted_foreground),
                        ),
                );
            for action in rail_model.actions {
                list = list.child(rail_button(w, action));
            }
            pane(w, "focus:adaptive_rail", list)
        }))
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
            if active {
                v.bg(crate::theme::nsh::accent_soft)
            } else {
                v.bg(crate::theme::nsh::secondary)
            }
        })
        .opacity(if enabled { 1.0_f32 } else { 0.55_f32 })
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .child(
            text(action.label)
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

/// Render the Bottom-Center `0px` Live Measurement Strip stacked cleanly `4px` above the Command Bar.
pub(super) fn measurement_strip(w: Window) -> View {
    let summary = computed(move || {
        w.changed.get();
        w.read(live_measurement_summary)
    });
    let t = w.colors();
    view()
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .bottom(px(48.))
        .flex()
        .flex_col()
        .items_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            let Some(m) = summary.get() else {
                return view().pointer_events(PointerEvents::None);
            };
            let vdiv = || view().w(px(1.)).h(px(12.)).bg(crate::theme::nsh::border);
            let mut row = view()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .w(px(420.))
                .max_w(px(460.))
                .h(px(26.))
                .px(px(10.))
                .overflow_hidden()
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(crate::theme::nsh::card)
                .pointer_events(PointerEvents::None)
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
            pane(w, "focus:measurement_strip", row)
        }))
}

#[cfg(test)]
mod tests {
    use super::short_body_display_name;

    #[test]
    fn short_body_display_name_condenses_boolean_recipes_and_paths() {
        assert_eq!(
            short_body_display_name(
                "crankcase_half/case_body__od difference crankcase_half/case_body__id",
                "radial5/crankcase_half#1"
            ),
            "crankcase_half#1"
        );
        assert_eq!(
            short_body_display_name(
                "crankcase_half/case_body__od difference crankcase_half/case_body__id",
                ""
            ),
            "case_body__od"
        );
        assert_eq!(
            short_body_display_name("assembly/subpart/piston_head union ring_boss", ""),
            "piston_head"
        );
        assert_eq!(
            short_body_display_name("crankcase_half/case_body__od", "ignored"),
            "case_body__od"
        );
        assert_eq!(short_body_display_name("  ", ""), "body");
    }
}
