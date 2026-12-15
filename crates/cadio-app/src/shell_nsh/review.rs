//! The native panel presents exactly the comparison or patch that the registry returned.
use super::controls::{Window, button, pane};
use crate::review::PendingPatchReview;
use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::{Value, json};

pub(super) struct RollbackPreview {
    pub sequence: u64,
    pub scene: Vec<cadio_viewer::SceneEntity>,
    pub bore: Option<PreviewBore>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct PreviewBore {
    pub face: usize,
    pub origin: cadio_viewer::Vec3,
    pub diameter: f32,
}

#[derive(Default)]
pub(super) struct ReviewPanel {
    pub(super) open: bool,
    pub(super) pending: Option<PendingPatchReview>,
    pub(super) comparison: Option<Value>,
    pub(super) rollback_preview: Option<RollbackPreview>,
    pub(super) generation: u64,
    pub(super) comparison_generation: u64,
}

fn row(w: Window, name: String, label: String) -> View {
    let t = w.colors();
    pane(
        w,
        name,
        view().flex_shrink_0().child(
            text(label)
                .text_color(color!(t, ink))
                .text_size(px(t.text_ui)),
        ),
    )
}

fn choose(w: Window, id: &'static str, title: &'static str, error: Signal<String>) -> View {
    let t = w.colors();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.diff:choose_{id}"),
        title,
        move || {
            let started = w.read(|s| s.active_tab_id());
            spawn(async move {
                use nsh_core::file_dialog::{FileFilter, OpenDialog};
                let dialog = OpenDialog::files()
                    .title(title)
                    .button_label(title)
                    .filter(FileFilter::new("Cadio documents", ["cadio"]));
                match pick_paths(dialog).await {
                    Ok(Some(files)) if started == w.read(|s| s.active_tab_id()) => {
                        if let Some(path) = files.first() {
                            error.set(w.run(id, json!({"path":path})).err().unwrap_or_default());
                        }
                    }
                    Ok(_) => {}
                    Err(why) => error.set(why),
                }
            });
            Ok(())
        },
    ));
    parts.bind_trigger(
        view()
            .px(px(8.))
            .h(px(t.control_height))
            .justify_center()
            .bg(color!(t, chip))
            .rounded(px(t.radius_control))
            .child(
                text(title)
                    .text_size(px(t.text_ui))
                    .text_color(color!(t, chip_ink)),
            ),
    )
}

fn actions(w: Window, accept: &'static str, reject: &'static str) -> View {
    view()
        .flex()
        .flex_row()
        .gap(px(6.))
        .child(button(w, accept, "Accept", "ui.patch_accept", json!({})))
        .child(button(w, reject, "Reject", "ui.patch_reject", json!({})))
}

fn patch_rows(p: &PendingPatchReview, reasons: Vec<String>) -> Vec<(String, String)> {
    let review = &p.review;
    let mut rows = Vec::new();
    if !reasons.is_empty() {
        rows.push((
            "diff:patch_drift".into(),
            format!("Drift detected · {}", reasons.join(" · ")),
        ));
    }
    rows.extend([
        (
            "diff:patch_delta_volume".into(),
            review.volume_delta.map_or_else(
                || "Δ volume   Unavailable".into(),
                |v| format!("Δ volume   {v:+.2} {}³", review.unit),
            ),
        ),
        (
            "diff:patch_delta_faces".into(),
            format!("Δ faces   {:+}", review.faces_delta),
        ),
        (
            "diff:patch_delta_edges".into(),
            format!("Δ edges   {:+}", review.edges_delta),
        ),
    ]);
    for (kind, ids) in [("added", &p.added_ids), ("removed", &p.removed_ids)] {
        rows.extend(
            ids.iter()
                .map(|id| (format!("diff:{kind}:{id}"), format!("{kind}   {id}"))),
        );
    }
    for (index, change) in review.changes.iter().enumerate() {
        let id = p
            .record_to_entity
            .get(&change.entity)
            .unwrap_or(&change.entity);
        match change.kind.as_str() {
            kind @ ("added" | "removed") => {
                let key = format!("diff:{kind}:{id}");
                if !rows.iter().any(|(k, _)| k == &key)
                    && !(kind == "added"
                        && (p.removed_ids.contains(id) || p.modified_ids.contains(id)))
                {
                    rows.push((key, format!("{kind}   {id}")));
                }
            }
            _ => {
                let param = change.parameter.as_deref().unwrap_or("value");
                let display = |v: &Option<crate::session::builtin::AnyJson>| {
                    v.as_ref()
                        .map(|v| v.0.to_string())
                        .unwrap_or_else(|| "none".into())
                };
                rows.push((
                    format!("diff:row:{id}:{param}"),
                    format!(
                        "{id} {param}   {} → {}",
                        display(&change.before),
                        display(&change.after)
                    ),
                ));
            }
        }
        for (number, comment) in change.comments.iter().enumerate() {
            let field = change.parameter.as_deref().unwrap_or(&change.kind);
            rows.push((
                format!("diff:comment:{index}:{number}"),
                format!("Comment on {id} {field}   {comment}"),
            ));
        }
    }
    rows
}

fn comparison_rows(v: &Value) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for kind in ["added", "removed"] {
        for id in v[kind]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            rows.push((format!("diff:{kind}:{id}"), format!("{kind}   {id}")));
        }
    }
    for change in v["changed"].as_array().into_iter().flatten() {
        let id = change["id"].as_str().unwrap_or_default();
        let param = change["parameter"].as_str().unwrap_or_default();
        rows.push((
            format!("diff:row:{id}:{param}"),
            format!("{id} {param}   {} → {}", change["before"], change["after"]),
        ));
    }
    for volume in v["volumes"].as_array().into_iter().flatten() {
        let id = volume["id"].as_str().unwrap_or_default();
        let label = if let Some(refused) = volume["refusal"].as_str() {
            format!("{id}   {refused}")
        } else {
            let unit = volume["unit"].as_str().unwrap_or_default();
            let a = volume["added"].as_f64().unwrap_or(0.);
            let r = volume["removed"].as_f64().unwrap_or(0.);
            let precision = volume["resolution"]
                .as_f64()
                .map(|n| format!(" (grid {n} {unit})"))
                .unwrap_or_default();
            format!("{id} material   +{a:.2} / −{r:.2} {unit}³{precision}")
        };
        rows.push((format!("diff:volume:{id}"), label));
    }
    if rows.is_empty() {
        rows.push(("diff:unchanged".into(), "No changes".into()));
    }
    rows
}

pub(super) fn panels(w: Window) -> View {
    let key = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.active_tab_id(),
                s.dark,
                s.session().revision(),
                s.review().open,
                s.review().generation,
                s.review().comparison_generation,
            )
        })
    });
    let error = signal(String::new());
    view().flex_shrink_0().child(dynamic(move || {
        let (_, _, _, open, _, _) = key.get();
        let t = w.colors();
        let mut col = view().flex().flex_col().w_full().gap(px(3.));
        let pending = w.read(|s| s.review().pending.is_some());
        if pending {
            col = col.child(pane(
                w,
                "patch:bar",
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .bg(color!(t, card_header))
                    .px(px(8.))
                    .child(text("Patch preview").text_color(color!(t, ink)))
                    .child(actions(w, "patch:accept", "patch:reject")),
            ));
        }
        if !open {
            return col;
        }
        let (heading, rows) = w.read(|s| {
            let r = s.review();
            if let Some(p) = &r.pending {
                (
                    format!("Review patch · {}", p.path),
                    patch_rows(p, p.drift_reasons(s.session())),
                )
            } else if let Some(v) = &r.comparison {
                ("Compare with saved document".into(), comparison_rows(v))
            } else {
                (
                    "Compare with saved document".into(),
                    vec![(
                        "diff:empty".into(),
                        "Choose a document to compare or review".into(),
                    )],
                )
            }
        });
        let mut bar = view()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(text(heading).text_color(color!(t, ink)));
        if pending {
            bar = bar.child(actions(w, "diff:patch_accept", "diff:patch_reject"));
        } else {
            bar = bar
                .child(choose(w, "doc.compare", "Compare…", error))
                .child(choose(w, "doc.patch", "Review patch…", error));
        }
        bar = bar.child(button(
            w,
            "diff:close",
            "Close",
            "ui.toggle_diff",
            json!({}),
        ));
        let mut list = view().flex().flex_col().gap(px(2.));
        for (id, label) in rows {
            list = list.child(row(w, id, label));
        }
        col.child(pane(
            w,
            "diff:panel",
            view()
                .flex()
                .flex_col()
                .w_full()
                .h(px(155.))
                .px(px(8.))
                .py(px(4.))
                .bg(color!(t, card))
                .child(bar)
                .child(
                    text(move || error.get())
                        .text_color(color!(t, warning))
                        .text_size(px(t.text_micro)),
                )
                .child(scroll().flex_1().child(list)),
        ))
    }))
}
