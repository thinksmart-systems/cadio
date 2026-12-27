//! Focus `History` card tabs: timeline row helpers plus de-shelled `Diff` and `Agent` views.

use std::path::Path;

use nsh_core::prelude::*;
use nsh_ui_sdk::{AgentScope, ButtonPartsConfig, provide_agent_scope, use_button_parts};
use serde_json::{Value, json};

use super::swiss_outline_button;
use crate::review::PendingPatchReview;
use crate::session::builtin::AgentFilterName;
use crate::shell_nsh::controls::{Window, named, pane, ui};
use crate::shell_nsh::focus_panels::clean_name;
use crate::shell_nsh::state::Workbench;

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct FocusHistoryStep {
    pub raw_idx: usize,
    pub id: String,
    pub title: String,
    pub selected: bool,
    pub rolled_back: bool,
    pub is_head: bool,
}

pub(in crate::shell_nsh) fn collect_history(
    wb: &Workbench,
) -> (usize, usize, Vec<FocusHistoryStep>) {
    let doc = wb.session();
    let rollback = doc.rollback();
    let total = doc.features().len();
    let picked = doc.view().selection().picks();
    let steps = doc
        .features()
        .iter()
        .enumerate()
        .filter(|(_, f)| !(f.suppressed && f.id.contains("__")))
        .map(|(raw_idx, f)| {
            let selected = picked
                .iter()
                .any(|pick| pick.entity == cadio_viewer::EntityId::new(&f.id));
            FocusHistoryStep {
                raw_idx,
                id: f.id.clone(),
                title: clean_name(&f.name, &f.id),
                selected,
                rolled_back: raw_idx >= rollback,
                is_head: raw_idx + 1 == rollback,
            }
        })
        .collect();
    (rollback, total, steps)
}

pub(in crate::shell_nsh) fn history_step_row(
    w: Window,
    display_idx: usize,
    step: FocusHistoryStep,
) -> View {
    let t = w.colors();
    let FocusHistoryStep {
        raw_idx,
        title,
        selected,
        rolled_back,
        is_head,
        ..
    } = step;
    let target_rollback = raw_idx + 1;
    let name = format!("focus:history:step:{raw_idx}");
    let params = json!({"index": target_rollback});
    let run_params = params.clone();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        title.clone(),
        move || w.run("doc.rollback", run_params.clone()),
    ));
    let active = is_head || (selected && !rolled_back);
    let mut row = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .w_full()
        .h(px(26.))
        .px(px(10.))
        .border_l(px(2.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .cursor(Cursor::Pointer)
        .opacity(if rolled_back { 0.48_f32 } else { 1.0_f32 })
        .style_when(active, |v| {
            v.border_l(px(2.))
                .border_color(crate::theme::nsh::accent)
                .bg(crate::theme::nsh::accent_soft)
        })
        .hover(move |v| {
            if active {
                v.bg(crate::theme::nsh::accent_soft)
            } else {
                v.bg(crate::theme::nsh::secondary)
            }
        })
        .child(
            text(format!("{:02}", display_idx + 1))
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        )
        .child(
            text(title)
                .truncate()
                .flex_1()
                .min_w_0()
                .text_size(px(t.text_caption))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(move || {
                    if rolled_back {
                        crate::theme::nsh::muted_foreground()
                    } else if active {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    if rolled_back {
        row = row.child(
            text("Rolled back")
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    }
    named(
        w,
        name,
        Some("doc.rollback".into()),
        Some(params),
        parts.bind_trigger(row),
    )
}

#[derive(Clone, Copy)]
enum DiffTone {
    Added,
    Removed,
    Changed,
    Info,
}

struct DiffRow {
    key: String,
    tone: DiffTone,
    badge: &'static str,
    subject: String,
    detail: String,
}

fn split_file_path(raw: &str) -> (String, String) {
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

fn collect_patch_rows(p: &PendingPatchReview) -> Vec<DiffRow> {
    let mut rows = Vec::new();
    for (kind, tone, badge, ids) in [
        ("added", DiffTone::Added, "Added", &p.added_ids),
        ("removed", DiffTone::Removed, "Removed", &p.removed_ids),
    ] {
        rows.extend(ids.iter().map(|id| DiffRow {
            key: format!("diff:{kind}:{id}"),
            tone,
            badge,
            subject: id.clone(),
            detail: String::new(),
        }));
    }
    for (index, change) in p.review.changes.iter().enumerate() {
        let id = p
            .record_to_entity
            .get(&change.entity)
            .unwrap_or(&change.entity);
        match change.kind.as_str() {
            kind @ ("added" | "removed") => {
                let key = format!("diff:{kind}:{id}");
                if !rows.iter().any(|c| c.key == key)
                    && !(kind == "added"
                        && (p.removed_ids.contains(id) || p.modified_ids.contains(id)))
                {
                    let (tone, badge) = if kind == "added" {
                        (DiffTone::Added, "Added")
                    } else {
                        (DiffTone::Removed, "Removed")
                    };
                    rows.push(DiffRow {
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
                let fmt_val = |v: &Option<crate::session::builtin::AnyJson>| {
                    v.as_ref()
                        .map(|v| v.0.to_string())
                        .unwrap_or_else(|| "none".into())
                };
                rows.push(DiffRow {
                    key: format!("diff:row:{id}:{param}"),
                    tone: DiffTone::Changed,
                    badge: "Changed",
                    subject: format!("{id} · {param}"),
                    detail: format!("{} → {}", fmt_val(&change.before), fmt_val(&change.after)),
                });
            }
        }
        for (n, comment) in change.comments.iter().enumerate() {
            let field = change.parameter.as_deref().unwrap_or(&change.kind);
            rows.push(DiffRow {
                key: format!("diff:comment:{index}:{n}"),
                tone: DiffTone::Info,
                badge: "Note",
                subject: format!("{id} · {field}"),
                detail: comment.clone(),
            });
        }
    }
    if rows.is_empty() {
        rows.push(DiffRow {
            key: "diff:unchanged".into(),
            tone: DiffTone::Info,
            badge: "Match",
            subject: "Geometry matches current document".into(),
            detail: String::new(),
        });
    }
    rows
}

fn collect_comparison_rows(v: &Value) -> Vec<DiffRow> {
    let mut rows = Vec::new();
    for (kind, tone, badge) in [
        ("added", DiffTone::Added, "Added"),
        ("removed", DiffTone::Removed, "Removed"),
    ] {
        for id in v[kind]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            rows.push(DiffRow {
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
        rows.push(DiffRow {
            key: format!("diff:row:{id}:{param}"),
            tone: DiffTone::Changed,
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
            format!("+{a:.2} / −{r:.2} {unit}³")
        };
        rows.push(DiffRow {
            key: format!("diff:volume:{id}"),
            tone: DiffTone::Info,
            badge: "Volume",
            subject: id.to_owned(),
            detail,
        });
    }
    if rows.is_empty() {
        rows.push(DiffRow {
            key: "diff:unchanged".into(),
            tone: DiffTone::Info,
            badge: "Match",
            subject: "No changes".into(),
            detail: String::new(),
        });
    }
    rows
}

fn diff_row_view(w: Window, item: DiffRow) -> View {
    let t = w.colors();
    let badge_color: fn() -> AdaptiveColor = match item.tone {
        DiffTone::Added => crate::theme::nsh::ok,
        DiffTone::Removed => crate::theme::nsh::warning,
        DiffTone::Changed => crate::theme::nsh::accent_ink,
        DiffTone::Info => crate::theme::nsh::muted_foreground,
    };
    let mut row = view()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .min_h(px(26.))
        .px(px(12.))
        .py(px(4.))
        .gap(px(8.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(
            text(item.badge)
                .flex_shrink_0()
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(badge_color),
        )
        .child(
            text(item.subject)
                .truncate()
                .flex_1()
                .min_w_0()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::foreground),
        );
    if !item.detail.is_empty() {
        row = row.child(
            text(item.detail)
                .truncate()
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::dim),
        );
    }
    pane(w, item.key, row)
}

fn choose_diff_file(
    w: Window,
    id: &'static str,
    title: &'static str,
    error: Signal<String>,
) -> View {
    let handle = if id == "doc.compare" {
        "diff:choose_doc.compare"
    } else {
        "diff:choose_doc.patch"
    };
    swiss_outline_button(w, handle, title, None, move || {
        if let Err(reason) = crate::shell_nsh::native_panel::guard_open_panel() {
            error.set(reason.clone());
            return Err(reason);
        }
        let started = w.read(Workbench::active_tab_id);
        spawn(async move {
            let dialog = file_dialog()
                .title(title)
                .button_label(title)
                .filter(FileFilter::new("Cadio documents", ["cadio"]));
            match crate::shell_nsh::native_panel::open_file(dialog).await {
                Ok(Some(path)) if started == w.read(Workbench::active_tab_id) => {
                    error.set(w.run(id, json!({"path": path})).err().unwrap_or_default());
                }
                Ok(_) => {}
                Err(why) => error.set(why),
            }
        });
        Ok(())
    })
}

/// De-shelled Compare & Diff body mounted inside the Focus `History` card (`Diff` tab).
/// Renders ZERO outer header and ZERO extra left border.
pub(in crate::shell_nsh) fn history_diff_body(w: Window, max_h: Memo<f32>) -> View {
    provide_agent_scope(AgentScope::section("diff:panel"));
    let t = w.colors();
    let error = signal(String::new());
    let key = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.active_tab_id(),
                s.session().revision(),
                s.review().open,
                s.review().generation,
                s.review().comparison_generation,
            )
        })
    });
    pane(
        w,
        "diff:panel",
        view()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .child(dynamic(move || {
                let _ = key.get();
                let err_msg = error.get();
                let patch_data = w.read(|s| {
                    s.review().pending.as_ref().map(|p| {
                        let (file_name, parent_dir) = split_file_path(&p.path);
                        let rev = &p.review;
                        let vol = rev
                            .volume_delta
                            .map_or_else(|| "—".into(), |v| format!("{v:+.2} {}³", rev.unit));
                        let faces = format!("{:+}", rev.faces_delta);
                        let edges = format!("{:+}", rev.edges_delta);
                        let drift = p.drift_reasons(s.session());
                        let drift = (!drift.is_empty()).then(|| drift.join(" · "));
                        (
                            file_name,
                            parent_dir,
                            vol,
                            faces,
                            edges,
                            drift,
                            collect_patch_rows(p),
                        )
                    })
                });

                let mut root = view().flex().flex_col().w_full().min_w_0();
                if !err_msg.is_empty() {
                    root = root.child(
                        view()
                            .px(px(12.))
                            .py(px(5.))
                            .border_b(px(1.))
                            .border_color(crate::theme::nsh::border)
                            .child(
                                text(err_msg)
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::warning),
                            ),
                    );
                }

                if let Some((file_name, parent_dir, vol, faces, edges, drift, rows)) = patch_data {
                    let mut top = view()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .px(px(12.))
                        .py(px(10.))
                        .border_b(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .child(
                            view()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    text(file_name)
                                        .truncate()
                                        .text_size(px(t.text_body))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(crate::theme::nsh::foreground),
                                )
                                .child(
                                    text(parent_dir)
                                        .truncate()
                                        .font_family("monospace")
                                        .text_size(px(t.text_micro))
                                        .text_color(crate::theme::nsh::muted_foreground),
                                ),
                        )
                        .child(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(ui::command_button(
                                    w,
                                    "patch:accept",
                                    "Accept",
                                    "ui.patch_accept",
                                    json!({}),
                                    ui::ButtonVariant::Accent,
                                ))
                                .child(ui::command_button(
                                    w,
                                    "patch:reject",
                                    "Reject",
                                    "ui.patch_reject",
                                    json!({}),
                                    ui::ButtonVariant::Outline,
                                )),
                        )
                        .child(
                            view()
                                .flex()
                                .flex_row()
                                .w_full()
                                .border(px(1.))
                                .border_color(crate::theme::nsh::border)
                                .bg(crate::theme::nsh::muted)
                                .child(
                                    view()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .px(px(8.))
                                        .py(px(5.))
                                        .child(
                                            text("Δ Volume")
                                                .text_size(px(t.text_micro))
                                                .text_color(crate::theme::nsh::muted_foreground),
                                        )
                                        .child(
                                            text(vol)
                                                .font_family("monospace")
                                                .tabular_nums()
                                                .text_size(px(t.text_caption))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(crate::theme::nsh::foreground),
                                        ),
                                )
                                .child(
                                    view()
                                        .flex()
                                        .flex_col()
                                        .px(px(8.))
                                        .py(px(5.))
                                        .border_l(px(1.))
                                        .border_color(crate::theme::nsh::border)
                                        .child(
                                            text("Faces")
                                                .text_size(px(t.text_micro))
                                                .text_color(crate::theme::nsh::muted_foreground),
                                        )
                                        .child(
                                            text(faces)
                                                .font_family("monospace")
                                                .tabular_nums()
                                                .text_size(px(t.text_caption))
                                                .text_color(crate::theme::nsh::foreground),
                                        ),
                                )
                                .child(
                                    view()
                                        .flex()
                                        .flex_col()
                                        .px(px(8.))
                                        .py(px(5.))
                                        .border_l(px(1.))
                                        .border_color(crate::theme::nsh::border)
                                        .child(
                                            text("Edges")
                                                .text_size(px(t.text_micro))
                                                .text_color(crate::theme::nsh::muted_foreground),
                                        )
                                        .child(
                                            text(edges)
                                                .font_family("monospace")
                                                .tabular_nums()
                                                .text_size(px(t.text_caption))
                                                .text_color(crate::theme::nsh::foreground),
                                        ),
                                ),
                        );
                    if let Some(drift) = drift {
                        top = top.child(pane(
                            w,
                            "diff:patch_drift",
                            view()
                                .px(px(8.))
                                .py(px(5.))
                                .bg(crate::theme::nsh::muted)
                                .border(px(1.))
                                .border_color(crate::theme::nsh::border)
                                .child(
                                    text(format!("Drift · {drift}"))
                                        .text_size(px(t.text_micro))
                                        .text_color(crate::theme::nsh::warning),
                                ),
                        ));
                    }
                    let mut list = view().flex().flex_col().w_full();
                    for item in rows {
                        list = list.child(diff_row_view(w, item));
                    }
                    return root.child(top).child(
                        scroll()
                            .max_h(move || px((max_h.get() - 210.0).max(120.0)))
                            .min_h(px(0.))
                            .child(list),
                    );
                }

                let comparison =
                    w.read(|s| s.review().comparison.as_ref().map(collect_comparison_rows));
                let actions = view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .px(px(12.))
                    .py(px(8.))
                    .border_b(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(choose_diff_file(w, "doc.compare", "Compare…", error))
                    .child(choose_diff_file(w, "doc.patch", "Review patch…", error));

                let mut list = view().flex().flex_col().w_full();
                match comparison {
                    Some(rows) => {
                        for item in rows {
                            list = list.child(diff_row_view(w, item));
                        }
                    }
                    None => {
                        list = list.child(pane(
                        w,
                        "diff:empty",
                        view().px(px(12.)).py(px(12.)).child(
                            text("Choose a saved document to compare geometry or review a patch.")
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::dim),
                        ),
                    ));
                    }
                }

                root.child(actions).child(
                    scroll()
                        .max_h(move || px((max_h.get() - 114.0).max(140.0)))
                        .min_h(px(0.))
                        .child(list),
                )
            })),
    )
}

/// De-shelled Agent Journal body mounted inside the Focus `History` card (`Agent` tab).
/// Renders ZERO outer header and ZERO extra left border.
pub(in crate::shell_nsh) fn history_agent_body(w: Window, max_h: Memo<f32>) -> View {
    provide_agent_scope(AgentScope::section("agent:journal"));
    let t = w.colors();
    let controls = computed(move || {
        w.changed.get();
        w.read(|s| (s.agent.listening, s.agent_filter))
    });
    let entries = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.agent
                .journal
                .iter()
                .filter(|e| match s.agent_filter {
                    AgentFilterName::All => true,
                    AgentFilterName::Mutations => {
                        e.mutated && e.ok && !s.failed_plans.contains_key(&e.sequence)
                    }
                    AgentFilterName::Refused => !e.ok || s.failed_plans.contains_key(&e.sequence),
                })
                .map(|e| {
                    (
                        e.clone(),
                        s.owns_entry(e.sequence),
                        s.session().revision(),
                        s.failed_plans.get(&e.sequence).cloned(),
                        s.restore_label(e.sequence),
                        s.previewed_task() == Some(e.sequence),
                    )
                })
                .collect::<Vec<_>>()
        })
    });

    pane(
        w,
        "agent:journal",
        view()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .child(dynamic(move || {
                let (listening, active_filter) = controls.get();

                // Compact Swiss filter + connection strip.
                let mut filter_bar = view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.))
                    .flex_1()
                    .min_w_0();
                for (name, label, filter_key, filter_val) in [
                    ("agent:filter:all", "All", "all", AgentFilterName::All),
                    (
                        "agent:filter:mutations",
                        "Edits",
                        "mutations",
                        AgentFilterName::Mutations,
                    ),
                    (
                        "agent:filter:refused",
                        "Failures",
                        "refused",
                        AgentFilterName::Refused,
                    ),
                ] {
                    let selected = active_filter == filter_val;
                    let params = json!({"filter": filter_key});
                    let run_params = params.clone();
                    let parts = use_button_parts(ButtonPartsConfig::new(
                        format!("cadio.{name}"),
                        label,
                        move || w.run("ui.agent_filter", run_params.clone()),
                    ));
                    let chip = view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .h(px(20.))
                        .px(px(6.))
                        .cursor(Cursor::Pointer)
                        .bg(move || {
                            if selected {
                                crate::theme::nsh::card()
                            } else {
                                AdaptiveColor::TRANSPARENT
                            }
                        })
                        .hover(move |v| {
                            v.bg(move || {
                                if selected {
                                    crate::theme::nsh::card()
                                } else {
                                    crate::theme::nsh::secondary()
                                }
                            })
                        })
                        .child(
                            text(label)
                                .text_size(px(t.text_micro))
                                .font_weight(if selected {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(move || {
                                    if selected {
                                        crate::theme::nsh::foreground()
                                    } else {
                                        crate::theme::nsh::muted_foreground()
                                    }
                                }),
                        );
                    filter_bar = filter_bar.child(named(
                        w,
                        name.to_owned(),
                        Some("ui.agent_filter".into()),
                        Some(params),
                        parts.bind_trigger(chip),
                    ));
                }

                let toggle_cmd = if listening {
                    "agent.close"
                } else {
                    "agent.listen"
                };
                let toggle_label = if listening { "Disable" } else { "Enable" };
                let toggle_parts = use_button_parts(ButtonPartsConfig::new(
                    format!("cadio.{toggle_cmd}"),
                    toggle_label,
                    move || w.run(toggle_cmd, json!({})),
                ));
                let toggle_btn = named(
                    w,
                    toggle_cmd.to_owned(),
                    Some(toggle_cmd.to_owned()),
                    Some(json!({})),
                    toggle_parts.bind_trigger(
                        view()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .h(px(20.))
                            .px(px(7.))
                            .cursor(Cursor::Pointer)
                            .border(px(1.))
                            .border_color(crate::theme::nsh::border)
                            .bg(crate::theme::nsh::card)
                            .hover(|v| v.bg(crate::theme::nsh::secondary))
                            .child(
                                text(toggle_label)
                                    .text_size(px(t.text_micro))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || {
                                        if listening {
                                            crate::theme::nsh::dim()
                                        } else {
                                            crate::theme::nsh::accent_ink()
                                        }
                                    }),
                            ),
                    ),
                );

                let top_strip = view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .h(px(28.))
                    .px(px(10.))
                    .gap(px(6.))
                    .bg(crate::theme::nsh::muted)
                    .border_b(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(filter_bar)
                    .child(toggle_btn);

                // A handles query adds a journal entry. Preserve existing controls
                // across insertions so a subsequent press needs no new layout pass.
                let list = view().flex().flex_col().w_full()
                    .child(when(move || entries.with(Vec::is_empty), move || {
                        view().px(px(12.)).py(px(12.)).child(
                            text("No matching agent activity.")
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::dim),
                        )
                    }))
                    .child(each(entries, |entry| entry.0.sequence, move |entry, index| dynamic(move || {
                        let w = w.in_list(index);
                        let (e, here, revision, failure, restore, previewing) = entry.get();
                        let (outcome, outcome_color): (&'static str, fn() -> AdaptiveColor) =
                            if !e.ok || failure.is_some() {
                                ("Failed", crate::theme::nsh::warning)
                            } else if e.command == "doc.patch" {
                                ("Proposed", crate::theme::nsh::accent_ink)
                            } else if e.mutated {
                                ("Applied", crate::theme::nsh::ok)
                            } else {
                                ("Done", crate::theme::nsh::muted_foreground)
                            };
                        let detail = format!(
                            "{}{}",
                            e.command,
                            failure
                                .or(e.message.clone())
                                .as_ref()
                                .map(|m| format!(" · {m}"))
                                .unwrap_or_default()
                        );
                        let mut row = view()
                            .flex()
                            .flex_row()
                            .items_center()
                            .w_full()
                            .min_h(px(26.))
                            .px(px(12.))
                            .py(px(4.))
                            .gap(px(6.))
                            .border_b(px(1.))
                            .border_color(crate::theme::nsh::border)
                            .child(
                                text(format!("#{}", e.sequence))
                                    .flex_shrink_0()
                                    .font_family("monospace")
                                    .tabular_nums()
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::muted_foreground),
                            )
                            .child(
                                text(outcome)
                                    .flex_shrink_0()
                                    .font_family("monospace")
                                    .text_size(px(t.text_micro))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(outcome_color),
                            )
                            .child(
                                text(detail)
                                    .truncate()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(t.text_caption))
                                    .text_color(crate::theme::nsh::foreground),
                            );
                        if let Some(id) = e.locate_target().filter(|_| here) {
                            row = row.child(
                                ui::command_button(
                                    w,
                                    format!("agent:locate:{}", e.sequence),
                                    "Locate",
                                    "ui.agent_locate",
                                    json!({"target": id}),
                                    ui::ButtonVariant::Quiet,
                                )
                                .h(px(20.))
                                .px(px(5.)),
                            );
                        }
                        if here && let Some(Ok(delta)) = restore {
                            let seq = e.sequence;
                            let preview_name = if previewing {
                                format!("agent:current:{seq}")
                            } else {
                                format!("agent:before:{seq}")
                            };
                            let preview_label = if previewing { "Current" } else { "Before" };
                            let preview_parts = use_button_parts(ButtonPartsConfig::new(
                                format!("cadio.{preview_name}"),
                                preview_label,
                                move || {
                                    w.workbench_event(|s| {
                                        s.compare_task(seq, revision, !previewing)
                                    });
                                    Ok(())
                                },
                            ));
                            row = row.child(named(
                                w,
                                preview_name,
                                Some("system.press".into()),
                                Some(json!({"sequence": seq, "revision": revision, "before": !previewing})),
                                preview_parts.bind_trigger(
                                    view()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .h(px(20.))
                                        .px(px(6.))
                                        .cursor(Cursor::Pointer)
                                        .bg(move || {
                                            if previewing {
                                                crate::theme::nsh::accent_soft()
                                            } else {
                                                crate::theme::nsh::muted()
                                            }
                                        })
                                        .hover(|v| v.bg(crate::theme::nsh::secondary))
                                        .child(
                                            text(preview_label)
                                                .text_size(px(t.text_micro))
                                                .text_color(move || {
                                                    if previewing {
                                                        crate::theme::nsh::accent_ink()
                                                    } else {
                                                        crate::theme::nsh::foreground()
                                                    }
                                                }),
                                        ),
                                ),
                            ));
                            let name = format!("agent:restore:{seq}");
                            let parts = use_button_parts(ButtonPartsConfig::new(
                                format!("cadio.{name}"),
                                format!("Restore · {delta}"),
                                move || {
                                    w.workbench_event(|s| s.restore_task(seq, revision));
                                    Ok(())
                                },
                            ));
                            row = row.child(named(
                                w,
                                name,
                                Some("system.press".into()),
                                Some(json!({"sequence": seq, "revision": revision})),
                                parts.bind_trigger(
                                    view()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .h(px(20.))
                                        .px(px(6.))
                                        .cursor(Cursor::Pointer)
                                        .bg(crate::theme::nsh::muted)
                                        .hover(|v| v.bg(crate::theme::nsh::secondary))
                                        .child(
                                            text("Restore")
                                                .text_size(px(t.text_micro))
                                                .text_color(crate::theme::nsh::accent_ink),
                                        ),
                                ),
                            ));
                        } else if here
                            && e.revision_after == revision
                            && e.mutated
                            && e.ok
                            && !matches!(e.command.as_str(), "plan.run" | "ui.sdk_act")
                        {
                            row = row.child(
                                ui::command_button(
                                    w,
                                    format!("agent:undo:{}", e.sequence),
                                    "Undo",
                                    "ui.agent_undo",
                                    json!({"sequence": e.sequence}),
                                    ui::ButtonVariant::Quiet,
                                )
                                .h(px(20.))
                                .px(px(5.)),
                            );
                        }
                        row
                    })));

                view()
                    .flex()
                    .flex_col()
                    .w_full()
                    .min_w_0()
                    .child(top_strip)
                    .child(
                        scroll()
                            .max_h(move || px((max_h.get() - 100.0).max(140.0)))
                            .min_h(px(0.))
                            .child(list),
                    )
            })),
    )
}
