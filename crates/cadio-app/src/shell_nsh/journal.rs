//! The window displays the same authenticated command history returned by agent.status.
use super::controls::{Window, ely, named, pane};
use crate::session::builtin::AgentFilterName;
use ely_nsh_base::{BadgeVariant, ButtonVariant, Size};
use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::json;

pub(super) fn filters(w: Window) -> View {
    let mut tools = view().flex().flex_row().items_center().gap(px(4.));
    for (name, label, filter, value) in [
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
        let active = computed(move || {
            w.changed.get();
            w.read(|s| s.agent_filter == value)
        });
        let params = json!({"filter": filter});
        let parts = use_button_parts(ButtonPartsConfig::new(format!("cadio.{name}"), label, {
            let params = params.clone();
            move || w.run("ui.agent_filter", params.clone())
        }));
        let btn = ely_nsh_base::button()
            .label(label)
            .size(Size::Small)
            .variant(move || {
                if active.get() {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Quiet
                }
            })
            .on_press(move || {
                let _ = parts.press();
            });
        tools = tools.child(named(
            w,
            name.to_owned(),
            Some("ui.agent_filter".into()),
            Some(params),
            view().child(btn),
        ));
    }
    tools
}

pub(super) fn panel(w: Window, side: bool) -> View {
    let t = w.colors();
    let review = computed(move || {
        w.changed.get();
        w.read(|s| s.mode() == crate::workspace::Mode::Review)
    });
    let mut tools = view().flex().flex_row().items_center().gap(px(3.));
    let listening = computed(move || {
        w.changed.get();
        w.read(|s| s.agent.listening)
    });
    tools = tools.child({
        let in_bar = computed(move || {
            w.changed.get();
            w.read(|s| s.mode_tools(crate::workspace::Mode::Review))
        });
        dynamic(move || if in_bar.get() { view() } else { filters(w) })
    });
    tools = tools.child(view().flex_1()).child(dynamic(move || {
        if listening.get() {
            ely::command_button(
                w,
                "agent.close",
                "Disable",
                "agent.close",
                json!({}),
                ButtonVariant::Outline,
            )
        } else {
            ely::command_button(
                w,
                "agent.listen",
                "Enable",
                "agent.listen",
                json!({}),
                ButtonVariant::Accent,
            )
        }
    }));
    let preview = computed(move || {
        w.changed.get();
        w.read(|s| s.previewed_task())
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
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    // Observations can evict older journal entries. Keep the task controls mounted
    // while unrelated rows change between observe.handles and system.press.
    let tasks = computed(move || {
        let review = review.get();
        entries
            .get()
            .into_iter()
            .filter_map(|(e, here, revision, _, delta)| {
                if !review || !here {
                    return None;
                }
                Some((e.sequence, revision, delta?))
            })
            .collect::<Vec<_>>()
    });
    pane(
        w,
        "agent:journal",
        view()
            .flex()
            .flex_col()
            .style_when(move || side, |v| v.h_full())
            .style_when(move || !side, |v| v.max_h(px(180.)))
            .px(px(10.))
            .bg(crate::theme::nsh::card)
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .border_b(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(
                        text("Review")
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(crate::theme::nsh::foreground)
                            .text_size(px(t.text_lead)),
                    )
                    .child(dynamic(move || {
                        if listening.get() {
                            ely::status_badge("Agent connected", BadgeVariant::Live, Size::Small)
                        } else {
                            ely::status_badge("Agent offline", BadgeVariant::Outline, Size::Small)
                        }
                    })),
            )
            .child(
                scroll()
                    .min_h(px(0.))
                    .style_when(move || side, |v| v.flex_1())
                    .child(
                        view()
                            .flex()
                            .flex_col()
                            .child(dynamic(move || {
                                let selected = preview.get();
                                let mut list = view().flex().flex_col();
                                for (seq, rev, delta) in tasks.get() {
                                    list = list.child(result(w, seq, rev, delta, selected));
                                }
                                list
                            }))
                            .child(dynamic(move || {
                                let mut list = view().flex().flex_col();
                                let rows = entries.get();
                                let review = review.get();
                                if rows.is_empty() {
                                    list = list.child(
                                        text("No matching agent activity")
                                            .text_size(px(t.text_caption))
                                            .text_color(color!(t, dim)),
                                    );
                                }
                                for (e, here, revision, failure, restore) in rows {
                                    if review && here && restore.is_some() {
                                        continue;
                                    }
                                    let (outcome, badge_variant) = if !e.ok || failure.is_some() {
                                        ("Failed", BadgeVariant::Accent)
                                    } else if e.command == "doc.patch" {
                                        ("Proposed", BadgeVariant::Live)
                                    } else if e.mutated {
                                        ("Applied", BadgeVariant::Ink)
                                    } else {
                                        ("Done", BadgeVariant::Outline)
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
                                        .gap(px(6.))
                                        .py(px(3.))
                                        .border_b(px(1.))
                                        .border_color(crate::theme::nsh::border)
                                        .child(
                                            text(format!("#{}", e.sequence))
                                                .flex_shrink_0()
                                                .font_family("monospace")
                                                .text_size(px(t.text_caption))
                                                .text_color(crate::theme::nsh::dim),
                                        )
                                        .child(ely::status_badge(
                                            outcome,
                                            badge_variant,
                                            Size::Small,
                                        ))
                                        .child(
                                            text(detail)
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(px(t.text_caption))
                                                .text_color(crate::theme::nsh::foreground),
                                        );
                                    if let Some(id) = e.locate_target().filter(|_| here) {
                                        row = row.child(ely::command_button(
                                            w,
                                            format!("agent:locate:{}", e.sequence),
                                            "Locate",
                                            "ui.agent_locate",
                                            json!({"target":id}),
                                            ButtonVariant::Outline,
                                        ));
                                    }
                                    if here && let Some(restore) = restore {
                                        let sequence = e.sequence;
                                        row = match restore {
                                            Ok(delta) => row.child(restore_button(
                                                w, sequence, revision, &delta,
                                            )),
                                            Err(reason) => row.child(
                                                text(format!("Kept current · {reason}"))
                                                    .text_size(px(t.text_caption))
                                                    .text_color(crate::theme::nsh::dim),
                                            ),
                                        };
                                    } else if here
                                        && e.revision_after == revision
                                        && e.mutated
                                        && e.ok
                                        && e.command != "plan.run"
                                    {
                                        row = row.child(ely::command_button(
                                            w,
                                            format!("agent:undo:{}", e.sequence),
                                            "Undo",
                                            "ui.agent_undo",
                                            json!({"sequence":e.sequence}),
                                            ButtonVariant::Outline,
                                        ));
                                    }
                                    list = list.child(row);
                                }
                                list
                            })),
                    ),
            )
            .child(
                tools
                    .h(px(36.))
                    .flex_shrink_0()
                    .border_t(px(1.))
                    .border_color(crate::theme::nsh::border),
            ),
    )
}

fn restore_button(w: Window, sequence: u64, revision: u64, delta: &str) -> View {
    let t = w.colors();
    let name = format!("agent:restore:{sequence}");
    let title = format!("Restore task  ·  {delta}");
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        title.clone(),
        move || {
            w.workbench_event(|s| s.restore_task(sequence, revision));
            Ok(())
        },
    ));
    let control = view()
        .flex_shrink_0()
        .h(px(t.control_height))
        .px(px(6.))
        .justify_center()
        .bg(color!(t, chip))
        .child(
            text(title)
                .text_size(px(t.text_ui))
                .text_color(color!(t, chip_ink)),
        );
    named(
        w,
        name,
        Some("system.press".into()),
        Some(json!({"sequence":sequence,"revision":revision})),
        parts.bind_trigger(control),
    )
}

fn switch(w: Window, sequence: u64, revision: u64, preview: Option<u64>) -> View {
    let t = w.colors();
    let mut row = view()
        .flex()
        .flex_row()
        .gap(px(3.))
        .h(px(31.))
        .mx(px(8.))
        .py(px(3.));
    for (key, label, before) in [("before", "Before", true), ("current", "Current", false)] {
        let name = format!("agent:{key}:{sequence}");
        let active = if before {
            preview == Some(sequence)
        } else {
            preview.is_none()
        };
        let parts = use_button_parts(ButtonPartsConfig::new(
            format!("cadio.{name}"),
            label,
            move || {
                w.workbench_event(|s| s.compare_task(sequence, revision, before));
                Ok(())
            },
        ));
        let control = view()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .bg(if active {
                color!(t, ink)
            } else {
                color!(t, card)
            })
            .hover(move |v| {
                v.bg(if active {
                    color!(t, ink)
                } else {
                    color!(t, hover)
                })
            })
            .child(text(label).text_size(px(t.text_ui)).text_color(if active {
                color!(t, card)
            } else {
                color!(t, ink)
            }));
        row = row.child(named(
            w,
            name,
            Some("system.press".into()),
            Some(json!({"sequence":sequence,"revision":revision})),
            parts.bind_trigger(control),
        ));
    }
    row
}

fn result(
    w: Window,
    sequence: u64,
    revision: u64,
    delta: Result<String, String>,
    preview: Option<u64>,
) -> View {
    let t = w.colors();
    let mut body = view()
        .flex()
        .flex_col()
        .py(px(11.))
        .gap(px(5.))
        .border_b(px(1.))
        .border_color(color!(t, rule));
    let heading = |label: &str| {
        text(label.to_owned())
            .text_size(px(t.text_body))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color!(t, ink))
    };
    let field = |key: &str, value: String| {
        view()
            .flex()
            .flex_row()
            .items_center()
            .min_h(px(t.row_height))
            .child(
                text(key.to_owned())
                    .flex_1()
                    .text_size(px(t.text_ui))
                    .text_color(color!(t, dim)),
            )
            .child(
                text(value)
                    .font_family("monospace")
                    .text_size(px(t.text_ui))
                    .text_color(color!(t, ink)),
            )
    };
    body = body.child(
        text(format!("AGENT     /     APPLIED     #{sequence}"))
            .font_family("monospace")
            .text_size(px(t.text_caption))
            .text_color(color!(t, dim)),
    );
    body = w.read(|s| {
        let Some((changes, volume)) = s.task_result(sequence) else {
            return body;
        };
        let title = if changes.len() == 1 && changes.contains_key("bore") {
            "Bore updated"
        } else {
            "Parameters updated"
        };
        let subtitle = if preview == Some(sequence) {
            "Preview only · later edits retained".to_owned()
        } else if let Some((_, value)) = changes
            .get("bore")
            .filter(|_| s.motor_available() && changes.len() == 1)
        {
            format!("Set bore to Ø{value} {}", s.session().unit().as_str())
        } else {
            format!(
                "Applied {} parameter change{}",
                changes.len(),
                if changes.len() == 1 { "" } else { "s" }
            )
        };
        body = body
            .child(
                text(title)
                    .text_size(px(crate::theme::type_scale::TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color!(t, ink)),
            )
            .child(
                text(subtitle)
                    .text_size(px(t.text_body))
                    .text_color(color!(t, dim))
                    .mb(px(10.)),
            );
        if delta.is_ok() {
            body = body.child(switch(w, sequence, revision, preview));
        }
        body = body.child(
            view()
                .mt(px(8.))
                .pt(px(10.))
                .border_t(px(1.))
                .border_color(color!(t, rule))
                .child(heading("Task result")),
        );
        for (key, (before, after)) in changes {
            let label = if key == "bore" && s.motor_available() {
                "Bore diameter"
            } else {
                key
            };
            body = body.child(field(label, format!("{before}  →  {after}")));
        }
        let doc = s.session();
        if let Some(v) = volume {
            body = body.child(field(
                "Volume Δ",
                format!("{v:+.2} {}³", doc.unit().as_str()),
            ));
        }
        if s.comparison_bore().is_some_and(|(seq, _)| seq == sequence) {
            body = body.child(
                text(if preview.is_some() {
                    "Dashed outline · Current bore"
                } else {
                    "Dashed outline · Original bore"
                })
                .text_size(px(t.text_body))
                .text_color(color!(t, dim)),
            );
        }
        body = body.child(
            view()
                .mt(px(8.))
                .pt(px(10.))
                .border_t(px(1.))
                .border_color(color!(t, rule))
                .child(heading("Current model")),
        );
        for (key, value) in doc.parameters() {
            if changes.contains_key(key) || (s.motor_available() && key == "thickness") {
                let (label, value) = match (
                    s.motor_available(),
                    key.as_str(),
                    doc.evaluated_parameters().get(key),
                ) {
                    (true, "bore", Some(n)) => ("Bore", format!("Ø{n:.2}")),
                    (true, "thickness", Some(n)) => {
                        ("Thickness", format!("{n:.2} {}", doc.unit().as_str()))
                    }
                    _ => (key.as_str(), value.clone()),
                };
                body = body.child(field(label, value));
            }
        }
        body
    });
    body = body.child(
        view()
            .mt(px(8.))
            .pt(px(10.))
            .border_t(px(1.))
            .border_color(color!(t, rule))
            .child(heading("Task rollback")),
    );
    match delta {
        Ok(label) => body
            .child(
                text("Keep edits to other parameters.")
                    .text_color(color!(t, dim))
                    .text_size(px(t.text_ui)),
            )
            .child(
                restore_button(w, sequence, revision, &label)
                    .border_l(px(3.))
                    .border_color(color!(t, accent)),
            ),
        Err(reason) => body.child(
            text(format!("Kept current · {reason}"))
                .text_size(px(t.text_ui))
                .text_color(color!(t, warning)),
        ),
    }
}
