//! The native panel presents exactly the comparison or patch that the registry returned.
use super::controls::{Window, ely, pane};
use crate::review::PendingPatchReview;
use ely_nsh_base::{BadgeVariant, ButtonVariant, Size};
use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::{Value, json};
use std::path::Path;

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

#[derive(Clone, Copy)]
enum ChangeTone {
    Added,
    Removed,
    Changed,
    Info,
}

struct ChangeRow {
    key: String,
    tone: ChangeTone,
    badge: &'static str,
    subject: String,
    detail: String,
}

struct PatchSummary {
    file_name: String,
    parent_dir: String,
    metrics: Vec<(SharedString, SharedString)>,
    drift: Option<String>,
    changes: Vec<ChangeRow>,
}

fn split_path(raw: &str) -> (String, String) {
    let path = Path::new(raw);
    let file = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| raw.to_owned());
    let parent = path
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_default();
    (file, parent)
}

fn choose(w: Window, id: &'static str, title: &'static str, error: Signal<String>) -> View {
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
    view().flex_shrink_0().child(
        ely_nsh_base::button()
            .label(title)
            .variant(ButtonVariant::Outline)
            .size(Size::Small)
            .on_press(move || {
                let _ = parts.press();
            }),
    )
}

fn patch_actions(w: Window, accept: &'static str, reject: &'static str) -> View {
    view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .child(ely::command_button(
            w,
            accept,
            "Accept",
            "ui.patch_accept",
            json!({}),
            ButtonVariant::Accent,
        ))
        .child(ely::command_button(
            w,
            reject,
            "Reject",
            "ui.patch_reject",
            json!({}),
            ButtonVariant::Outline,
        ))
}

fn summarize_patch(p: &PendingPatchReview, reasons: Vec<String>) -> PatchSummary {
    let review = &p.review;
    let (file_name, parent_dir) = split_path(&p.path);
    let metrics = vec![
        (
            SharedString::from("Δ Volume"),
            SharedString::from(review.volume_delta.map_or_else(
                || "Unavailable".into(),
                |v| format!("{v:+.2} {}³", review.unit),
            )),
        ),
        (
            SharedString::from("Δ Faces"),
            SharedString::from(format!("{:+}", review.faces_delta)),
        ),
        (
            SharedString::from("Δ Edges"),
            SharedString::from(format!("{:+}", review.edges_delta)),
        ),
    ];
    let drift = (!reasons.is_empty()).then(|| reasons.join(" · "));
    let mut changes = Vec::new();
    for (kind, tone, badge, ids) in [
        ("added", ChangeTone::Added, "Added", &p.added_ids),
        ("removed", ChangeTone::Removed, "Removed", &p.removed_ids),
    ] {
        changes.extend(ids.iter().map(|id| ChangeRow {
            key: format!("diff:{kind}:{id}"),
            tone,
            badge,
            subject: id.clone(),
            detail: String::new(),
        }));
    }
    for (index, change) in review.changes.iter().enumerate() {
        let id = p
            .record_to_entity
            .get(&change.entity)
            .unwrap_or(&change.entity);
        match change.kind.as_str() {
            kind @ ("added" | "removed") => {
                let key = format!("diff:{kind}:{id}");
                if !changes.iter().any(|c| c.key == key)
                    && !(kind == "added"
                        && (p.removed_ids.contains(id) || p.modified_ids.contains(id)))
                {
                    let (tone, badge) = if kind == "added" {
                        (ChangeTone::Added, "Added")
                    } else {
                        (ChangeTone::Removed, "Removed")
                    };
                    changes.push(ChangeRow {
                        key,
                        tone,
                        badge,
                        subject: id.clone(),
                        detail: String::new(),
                    });
                }
            }
            _ => {
                let param = change.parameter.as_deref().unwrap_or("value");
                let display = |v: &Option<crate::session::builtin::AnyJson>| {
                    v.as_ref()
                        .map(|v| v.0.to_string())
                        .unwrap_or_else(|| "none".into())
                };
                changes.push(ChangeRow {
                    key: format!("diff:row:{id}:{param}"),
                    tone: ChangeTone::Changed,
                    badge: "Changed",
                    subject: format!("{id} · {param}"),
                    detail: format!("{} → {}", display(&change.before), display(&change.after)),
                });
            }
        }
        for (number, comment) in change.comments.iter().enumerate() {
            let field = change.parameter.as_deref().unwrap_or(&change.kind);
            changes.push(ChangeRow {
                key: format!("diff:comment:{index}:{number}"),
                tone: ChangeTone::Info,
                badge: "Note",
                subject: format!("{id} · {field}"),
                detail: comment.clone(),
            });
        }
    }
    if changes.is_empty() {
        changes.push(ChangeRow {
            key: "diff:unchanged".into(),
            tone: ChangeTone::Info,
            badge: "No diff",
            subject: "Geometry matches current document".into(),
            detail: String::new(),
        });
    }
    PatchSummary {
        file_name,
        parent_dir,
        metrics,
        drift,
        changes,
    }
}

fn comparison_rows(v: &Value) -> Vec<ChangeRow> {
    let mut rows = Vec::new();
    for (kind, tone, badge) in [
        ("added", ChangeTone::Added, "Added"),
        ("removed", ChangeTone::Removed, "Removed"),
    ] {
        for id in v[kind]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            rows.push(ChangeRow {
                key: format!("diff:{kind}:{id}"),
                tone,
                badge,
                subject: id.to_owned(),
                detail: String::new(),
            });
        }
    }
    for change in v["changed"].as_array().into_iter().flatten() {
        let id = change["id"].as_str().unwrap_or_default();
        let param = change["parameter"].as_str().unwrap_or_default();
        rows.push(ChangeRow {
            key: format!("diff:row:{id}:{param}"),
            tone: ChangeTone::Changed,
            badge: "Changed",
            subject: format!("{id} · {param}"),
            detail: format!("{} → {}", change["before"], change["after"]),
        });
    }
    for volume in v["volumes"].as_array().into_iter().flatten() {
        let id = volume["id"].as_str().unwrap_or_default();
        let detail = if let Some(refused) = volume["refusal"].as_str() {
            refused.to_owned()
        } else {
            let unit = volume["unit"].as_str().unwrap_or_default();
            let a = volume["added"].as_f64().unwrap_or(0.);
            let r = volume["removed"].as_f64().unwrap_or(0.);
            let precision = volume["resolution"]
                .as_f64()
                .map(|n| format!(" (grid {n} {unit})"))
                .unwrap_or_default();
            format!("+{a:.2} / −{r:.2} {unit}³{precision}")
        };
        rows.push(ChangeRow {
            key: format!("diff:volume:{id}"),
            tone: ChangeTone::Info,
            badge: "Volume",
            subject: id.to_owned(),
            detail,
        });
    }
    if rows.is_empty() {
        rows.push(ChangeRow {
            key: "diff:unchanged".into(),
            tone: ChangeTone::Info,
            badge: "Match",
            subject: "No changes".into(),
            detail: String::new(),
        });
    }
    rows
}

fn render_change_row(w: Window, item: ChangeRow) -> View {
    let t = w.colors();
    let variant = match item.tone {
        ChangeTone::Added => BadgeVariant::Accent,
        ChangeTone::Removed => BadgeVariant::Ink,
        ChangeTone::Changed | ChangeTone::Info => BadgeVariant::Outline,
    };
    let has_detail = !item.detail.is_empty();
    let mut line = view()
        .flex()
        .flex_row()
        .items_start()
        .w_full()
        .gap(px(8.))
        .px(px(8.))
        .py(px(4.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(ely::status_badge(item.badge, variant, Size::Small))
        .child(
            text(item.subject)
                .style_when(move || !has_detail, |v| v.flex_1().min_w_0())
                .style_when(move || has_detail, |v| v.flex_shrink_0())
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(t.text_ui))
                .text_color(crate::theme::nsh::foreground),
        );
    if has_detail {
        line = line.child(
            text(item.detail)
                .flex_1()
                .min_w_0()
                .font_family("monospace")
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        );
    }
    pane(w, item.key, line)
}

fn kpi_cell(t: crate::theme::Tokens, label: SharedString, value: SharedString) -> View {
    view()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .px(px(10.))
        .py(px(8.))
        .child(
            text(label)
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::dim),
        )
        .child(
            text(value)
                .font_family("monospace")
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(t.text_lead))
                .text_color(crate::theme::nsh::foreground),
        )
}

fn kpi_grid(t: crate::theme::Tokens, metrics: &[(SharedString, SharedString)]) -> View {
    let mut grid = view()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(t.radius_control))
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .bg(crate::theme::nsh::muted);
    if let Some((label, value)) = metrics.first() {
        grid = grid.child(kpi_cell(t, label.clone(), value.clone()));
    }
    if metrics.len() > 1 {
        let mut second_row = view()
            .flex()
            .flex_row()
            .w_full()
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border);
        for (i, (label, value)) in metrics.iter().skip(1).enumerate() {
            let mut cell = kpi_cell(t, label.clone(), value.clone());
            if i > 0 {
                cell = cell
                    .border_l(px(1.))
                    .border_color(crate::theme::nsh::border);
            }
            second_row = second_row.child(cell);
        }
        grid = grid.child(second_row);
    }
    grid
}

/// Floating top-center viewport capsule shown only when a pending patch preview
/// is active while the right-dock Patch Review panel is hidden or switched away.
pub(super) fn viewport_banner(
    w: Window,
    showing_side_diff: Memo<bool>,
    on_details: impl Fn() + Send + Sync + 'static,
) -> View {
    let key = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.active_tab_id(),
                s.dark,
                s.review().pending.is_some(),
                s.review().generation,
                showing_side_diff.get(),
            )
        })
    });
    let on_details = std::sync::Arc::new(on_details);
    view()
        .absolute()
        .top(px(46.))
        .left(px(0.))
        .right(px(0.))
        .flex()
        .flex_row()
        .justify_center()
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(dynamic(move || {
            let (_, _, pending, _, side_visible) = key.get();
            if !pending || side_visible {
                return view();
            }
            let t = w.colors();
            let file_name = w.read(|s| {
                s.review()
                    .pending
                    .as_ref()
                    .map(|p| split_path(&p.path).0)
                    .unwrap_or_default()
            });
            let open_details = on_details.clone();
            let details_parts = use_button_parts(ButtonPartsConfig::new(
                "cadio.diff:open",
                "Details",
                move || {
                    open_details();
                    Ok(())
                },
            ));
            pane(
                w,
                "patch:bar",
                view()
                    .pointer_events(nsh_core::PointerEvents::Auto)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(5.))
                    .rounded(px(t.radius_card))
                    .bg(crate::theme::nsh::card)
                    .border(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(ely::status_badge(
                        "Patch preview",
                        BadgeVariant::Live,
                        Size::Small,
                    ))
                    .child(
                        text(file_name)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(t.text_ui))
                            .text_color(crate::theme::nsh::foreground),
                    )
                    .child(patch_actions(w, "patch:accept", "patch:reject"))
                    .child(
                        ely_nsh_base::button()
                            .label("Details")
                            .variant(ButtonVariant::Quiet)
                            .size(Size::Small)
                            .on_press(move || {
                                let _ = details_parts.press();
                            }),
                    ),
            )
        }))
}

/// Full-height right-dock panel for Patch Review and document Compare.
pub(super) fn side_panel(w: Window) -> View {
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
    view().w_full().h_full().child(dynamic(move || {
        let _ = key.get();
        let t = w.colors();
        let patch_summary = w.read(|s| {
            s.review()
                .pending
                .as_ref()
                .map(|p| summarize_patch(p, p.drift_reasons(s.session())))
        });
        let comparison = if patch_summary.is_none() {
            w.read(|s| {
                s.review()
                    .comparison
                    .as_ref()
                    .map(comparison_rows)
                    .unwrap_or_else(|| {
                        vec![ChangeRow {
                            key: "diff:empty".into(),
                            tone: ChangeTone::Info,
                            badge: "Ready",
                            subject: "Choose a document to compare or review".into(),
                            detail: String::new(),
                        }]
                    })
            })
        } else {
            Vec::new()
        };

        let is_patch = patch_summary.is_some();
        let header = view()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .bg(crate::theme::nsh::muted)
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(ely::status_badge(
                if is_patch { "Patch preview" } else { "Compare" },
                if is_patch {
                    BadgeVariant::Live
                } else {
                    BadgeVariant::Outline
                },
                Size::Small,
            ))
            .child(view().flex_1())
            .child(ely::command_button(
                w,
                "diff:close",
                "Close",
                "ui.toggle_diff",
                json!({}),
                ButtonVariant::Quiet,
            ));

        let err_bar = dynamic(move || {
            let msg = error.get();
            if msg.is_empty() {
                view()
            } else {
                view()
                    .px(px(10.))
                    .py(px(4.))
                    .border_b(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(
                        text(msg)
                            .text_color(crate::theme::nsh::warning)
                            .text_size(px(t.text_micro)),
                    )
            }
        });

        let body = if let Some(summary) = patch_summary {
            let mut top = view()
                .flex()
                .flex_col()
                .w_full()
                .flex_shrink_0()
                .gap(px(8.))
                .p(px(10.))
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    view()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            text(summary.file_name)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(t.text_lead))
                                .text_color(crate::theme::nsh::foreground),
                        )
                        .child(
                            text(summary.parent_dir)
                                .truncate()
                                .font_family("monospace")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::dim),
                        ),
                )
                .child(patch_actions(w, "patch:accept", "patch:reject"))
                .child(kpi_grid(t, &summary.metrics));
            if let Some(drift) = summary.drift {
                top = top.child(pane(
                    w,
                    "diff:patch_drift",
                    view()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(6.))
                        .child(ely::status_badge(
                            "Drift",
                            BadgeVariant::Accent,
                            Size::Small,
                        ))
                        .child(
                            text(drift)
                                .flex_1()
                                .min_w_0()
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::warning),
                        ),
                ));
            }
            let mut list = view().flex().flex_col().w_full();
            for item in summary.changes {
                list = list.child(render_change_row(w, item));
            }
            view()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .child(top)
                .child(scroll().flex_1().min_h(px(0.)).child(list))
        } else {
            let actions = view()
                .flex()
                .flex_col()
                .w_full()
                .flex_shrink_0()
                .gap(px(6.))
                .p(px(10.))
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    text("Compare with saved document")
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(t.text_ui))
                        .text_color(crate::theme::nsh::foreground),
                )
                .child(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(choose(w, "doc.compare", "Compare…", error))
                        .child(choose(w, "doc.patch", "Review patch…", error)),
                );
            let mut list = view().flex().flex_col().w_full();
            for item in comparison {
                list = list.child(render_change_row(w, item));
            }
            view()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .child(actions)
                .child(scroll().flex_1().min_h(px(0.)).child(list))
        };

        pane(
            w,
            "diff:panel",
            view()
                .flex()
                .flex_col()
                .w_full()
                .h_full()
                .bg(crate::theme::nsh::card)
                .border_l(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(header)
                .child(err_bar)
                .child(body),
        )
    }))
}
