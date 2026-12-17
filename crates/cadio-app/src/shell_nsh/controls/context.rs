//! Context actions bind explicit geometry and preserve selection order.
use super::*;
use crate::workspace::Mode;
use cadio_viewer::PickKind;

#[derive(Clone, PartialEq)]
pub(in crate::shell_nsh) struct Actions {
    title: String,
    items: Vec<(&'static str, &'static str, &'static str, Value)>,
}
impl Actions {
    fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            items: vec![],
        }
    }
    fn add(&mut self, key: &'static str, label: &'static str, id: &'static str, p: Value) {
        self.items.push((key, label, id, p));
    }
    fn task(&mut self, key: &'static str, label: &'static str, id: &str, p: Value) {
        self.add(key, label, "ui.task", json!({"command":id,"params":p}));
    }
}

pub(in crate::shell_nsh) fn suggestions(s: &Workbench) -> Option<Actions> {
    let d = s.session();
    let picks = d.view().selection().picks();
    if s.sketch_open()
        || s.drawing().is_open()
        || s.previewed_task().is_some()
        || s.panels().measure
        || s.panels().marquee
    {
        return None;
    }
    if s.source_scrubbing() {
        let mut a = Actions::new("Rust DSL");
        a.add(
            "apply",
            "Commit value",
            "ui.source_scrub",
            json!({"commit":true}),
        );
        a.add("cancel", "Cancel", "ui.source_scrub_cancel", json!({}));
        return Some(a);
    }
    if let Some(task) = &s.task {
        let title = match task.command.as_str() {
            "doc.boolean" if task.params["a"].is_string() && task.params["b"].is_string() => {
                format!(
                    "{}  {}  {}",
                    task.params["a"].as_str()?,
                    match task.params["operation"].as_str() {
                        Some("difference") => "−",
                        Some("intersection") => "∩",
                        _ => "∪",
                    },
                    task.params["b"].as_str()?
                )
            }
            "doc.fillet" => "Fillet".into(),
            "doc.fillet_variable" => "Variable fillet".into(),
            _ => s.registry.get(&task.command)?.label.into(),
        };
        let mut a = Actions::new(title);
        if crate::typed_tasks::preview_tone(&task.command, &task.params).is_some() {
            a.add(
                "preview",
                if task.preview {
                    "Hide preview"
                } else {
                    "Preview"
                },
                "ui.task_preview",
                json!({}),
            );
        }
        a.add("apply", "Apply", "ui.task_commit", json!({}));
        a.add("cancel", "Cancel", "ui.task_cancel", json!({}));
        return Some(a);
    }
    if let Some((id, info)) = s.typed.active() {
        let mut a = Actions::new(match id {
            "ui.begin_push_pull" => format!(
                "{} · {}",
                info["id"].as_str().unwrap_or("Face"),
                match info["mode"].as_str() {
                    Some("move") => "Move",
                    Some("delete") => "Delete",
                    _ => "Offset",
                }
            ),
            "ui.begin_chamfer" => "Chamfer".into(),
            "ui.mate_wizard" => "Mate".into(),
            _ => s.registry.get(id)?.label.into(),
        });
        a.add("apply", "Apply", id, json!({"commit":true}));
        a.add("cancel", "Cancel", id, json!({"cancel":true}));
        return Some(a);
    }
    if picks.is_empty() || d.pending().is_some() {
        return None;
    }
    let ids = d.selected_feature_ids();
    let mut a = Actions::new("");
    let imported = ids.iter().any(|id| {
        d.document_feature(id).is_some_and(|f| {
            f.occurrence().is_some()
                || f.recipe.as_ref().is_some_and(|r| {
                    matches!(
                        r.command.as_str(),
                        "doc.import_step" | "doc.import_assembly"
                    )
                })
        })
    });
    let count = s.face_count();
    let faces = count == picks.len();
    let bodies = picks.iter().all(|p| p.kind == PickKind::Entity);
    if count > 0 && !faces {
        return None;
    }
    if let [id] = ids.as_slice() {
        let f = d.document_feature(id)?;
        f.body.as_ref()?;
        a.title = id.clone();
        if imported {
            if d.view().isolated().is_none() {
                a.add("isolate", "Isolate", "ui.isolate", json!({"id":id}));
            } else {
                a.add("restore", "Show all", "ui.unisolate", json!({}));
            }
            if faces && picks.len() == 1 && f.occurrence().is_some() && s.mode() == Mode::Model {
                a.add(
                    "mate",
                    "Mate",
                    "ui.mate_wizard",
                    json!({"parent_entity":id,"parent_face":picks[0].index}),
                );
            } else {
                a.add("section", "Section", "view.section", json!({}));
            }
        } else if s.mode() == Mode::Model && faces {
            let selected = d.selected_body_faces(id);
            if selected.len() != picks.len() {
                return None;
            }
            a.title = format!(
                "{} · {} face{}",
                id,
                picks.len(),
                if picks.len() == 1 { "" } else { "s" }
            );
            a.add(
                "push",
                "Push / pull",
                "ui.begin_push_pull",
                json!({"id":id,"faces":selected}),
            );
            if picks.len() == 1 && d.selected_planar_face_target().ok().flatten().is_some() {
                a.add("sketch", "Sketch", "sketch.begin", json!({"on_face":true}));
                a.add("normal", "Normal", "view.normal_to", json!({}));
            }
        } else if s.mode() == Mode::Model && picks.iter().all(|p| p.kind == PickKind::Edge) {
            let edges = d.selected_body_edges(id);
            if edges.len() != picks.len() {
                return None;
            }
            a.title = format!(
                "{} · {} edge{}",
                id,
                edges.len(),
                if edges.len() == 1 { "" } else { "s" }
            );
            if let Some(v) = d
                .selected_vertical_edges(id)
                .filter(|v| v.len() == edges.len())
            {
                a.task("fillet", "Fillet", "doc.fillet", json!({"id":id,"edges":v}));
            }
            if edges.len() == 1 {
                a.task(
                    "variable",
                    "Variable fillet",
                    "doc.fillet_variable",
                    json!({"id":id,"edges":edges}),
                );
            }
            a.add(
                "chamfer",
                "Chamfer",
                "ui.begin_chamfer",
                json!({"id":id,"edges":edges}),
            );
        } else if bodies && s.mode() == Mode::Model {
            a.add("isolate", "Isolate", "ui.isolate", json!({"id":id}));
            a.add("source", "Source", "ui.source_mode", json!({"mode":"rust"}));
        } else {
            return None;
        }
    } else if ids.len() == 2
        && picks.len() == 2
        && ids
            .iter()
            .all(|id| d.document_feature(id).is_some_and(|f| f.body.is_some()))
    {
        // Pick order matters for subtraction. selected_feature_ids is in document order.
        let first = picks[0].entity.to_string();
        let second = picks[1].entity.to_string();
        a.title = format!("{first} → {second}");
        if imported {
            if let Some(hit) = s.reports().clash(d) {
                a.title = if hit { "Clash detected" } else { "No clash" }.into();
            }
            a.add(
                "clash",
                "Check clash",
                "observe.clash",
                json!({"a":first,"b":second}),
            );
            if s.mode() == Mode::Model
                && ids.iter().all(|id| {
                    d.document_feature(id)
                        .and_then(|f| f.occurrence())
                        .is_some()
                })
            {
                let p = if faces {
                    json!({"parent_entity":first,"parent_face":picks[0].index,"child_entity":second,"child_face":picks[1].index})
                } else {
                    json!({})
                };
                a.add("mate", "Mate", "ui.mate_wizard", p);
            }
        } else if bodies && s.mode() == Mode::Model {
            for (op, label) in [
                ("union", "Union"),
                ("difference", "Subtract"),
                ("intersection", "Intersect"),
            ] {
                a.task(
                    op,
                    label,
                    "doc.boolean",
                    json!({"a":first,"b":second,"operation":op}),
                );
            }
        } else {
            return None;
        }
    } else {
        return None;
    }
    a.add("measure", "Measure", "ui.toggle_measure", json!({}));
    a.items
        .retain(|(_, _, id, p)| s.control_available(id, Some(p)));
    (!a.items.is_empty()).then_some(a)
}

pub(in crate::shell_nsh) fn bar(w: Window, model: Actions, width: f32) -> View {
    let t = w.colors();
    let mut bar = row()
        .gap(px(2.))
        .p(px(2.))
        .h(px(31.))
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .bg(crate::theme::nsh::card);
    let small = width < model.items.len() as f32 * 112. + 136.;
    if !small && !model.title.is_empty() {
        bar = bar.child(
            text(model.title)
                .max_w(px(118.))
                .truncate()
                .px(px(6.))
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        );
    }
    for (key, label, id, p) in model.items {
        let confirm = matches!(key, "apply" | "cancel" | "preview");
        // The two fillet types share a 3D glyph. Keep the variable label visible.
        let icon = small && key != "variable" && (!confirm || width < 350.);
        let b = command_button(w, format!("context:action:{key}"), label, id, p, icon)
            .h(px(25.))
            .bg(move || {
                if key == "apply" {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::card()
                }
            });
        bar = bar.child(if icon {
            b.w(px(29.)).px(px(0.))
        } else {
            b.px(px(5.))
        });
    }
    bar.child(navigation(w))
}

pub(in crate::shell_nsh) fn navigation(w: Window) -> View {
    workspace::action(
        w,
        "context:navigation",
        "⋯",
        w.read(|s| s.panels().navigation),
    )
    .w(px(28.))
    .tooltip(tooltip_text(w.colors(), "View controls".into()))
}

pub(in crate::shell_nsh) fn command(w: Window, id: &str, label: &str) -> View {
    let t = w.colors();
    inspection::press(
        w,
        id,
        label,
        row().justify_center().h(px(25.)).child(
            text(label.to_owned())
                .text_size(px(t.text_ui))
                .text_color(crate::theme::nsh::foreground),
        ),
    )
}
