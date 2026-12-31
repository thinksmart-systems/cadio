//! Contextual mid-left Focus Sketch rail widgets: inline live dimension editor (`Value or =expr`)
//! and applied/conflicting constraints list with click-to-locate and one-click Remove (`×`).

use nsh_core::{element::input, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, InputPartsConfig, use_button_parts, use_input_parts};
use serde_json::json;

use super::controls::{Window, named, pane};
use super::focus::focus_icon;
use super::state::SketchPhase;

/// Inline numeric dimension editor mounted inside the mid-left Focus Sketch rail whenever
/// a user clicks a canvas dimension badge (`sketch:constraint:<idx>`) or selects a single edge
/// on a closed profile.
pub(in crate::shell_nsh) fn dimension_editor(w: Window) -> View {
    let t = w.colors();
    let dim_error: Signal<Option<String>> = signal(None);
    let edit_state = computed(move || {
        w.changed.get();
        w.read(|s| {
            let d = s.sketch_draft()?;
            if !d.can_edit_dimension() {
                return None;
            }
            let (editing, _) = d.input_context();
            let unit = s.session().unit().as_str();
            let label = if let Some(idx) = editing {
                format!("Dim {} · {unit}", idx + 1)
            } else {
                format!("Dimension · {unit}")
            };
            Some((editing, label))
        })
    });
    let undo_sig = computed(move || {
        w.changed.get();
        w.read(|s| (s.active_tab_id(), s.sketch_draft().map(|d| d.undo_depth())))
    });
    effect(move || {
        edit_state.get();
        undo_sig.get();
        let _ = dim_error.try_set(None);
    });

    view().child(dynamic(move || {
        let Some((editing, label)) = edit_state.get() else {
            return view();
        };
        let input_parts = use_input_parts(InputPartsConfig::new(
            "cadio.focus:sketch:dim_input",
            label.clone(),
            move || w.read(|s| s.sketch_buffer().to_owned()),
            move |raw| {
                let _ = dim_error.try_set(None);
                w.workbench_event(|s| {
                    s.set_sketch_buffer(raw);
                    Ok(())
                });
                Ok(())
            },
        ));
        let commit_dim = move |raw: String| {
            let trimmed = raw.trim().to_owned();
            if trimmed.is_empty() {
                let _ = dim_error.try_set(Some("Enter a positive value".to_owned()));
                return Err("Enter a positive value".to_owned());
            }
            match w.run("sketch.input", json!({"value": trimmed})) {
                Ok(()) => {
                    let _ = dim_error.try_set(None);
                    Ok(())
                }
                Err(err) => {
                    let _ = dim_error.try_set(Some(err.clone()));
                    Err(err)
                }
            }
        };
        let apply_parts = use_button_parts(ButtonPartsConfig::new(
            "cadio.focus:sketch:dim_apply",
            "Apply dimension",
            move || {
                let raw = w.read(|s| s.sketch_buffer().to_owned());
                commit_dim(raw)
            },
        ));
        let field = input_parts
            .bind_text_input(
                input()
                    .test_id("focus:sketch:dim_input")
                    .value(move || {
                        w.changed.get();
                        w.read(|s| s.sketch_buffer().to_owned())
                    })
                    .placeholder("Value or =expr")
                    .flex_1()
                    .min_w_0()
                    .h(px(22.))
                    .px(px(5.))
                    .font_family("monospace")
                    .tabular_nums()
                    .text_size(px(t.text_micro))
                    .bg(crate::theme::nsh::secondary)
                    .border(px(1.))
                    .border_color(move || {
                        if dim_error.get().is_some() {
                            crate::theme::nsh::destructive()
                        } else if editing.is_some() {
                            crate::theme::nsh::accent()
                        } else {
                            crate::theme::nsh::border()
                        }
                    })
                    .rounded(ely_nsh_base::tokens::radius::NONE)
                    .text_color(crate::theme::nsh::foreground),
            )
            .on_submit(move |v: &str| {
                let _ = commit_dim(v.to_owned());
            });
        let apply_btn = named(
            w,
            "focus:sketch:dim_apply".to_owned(),
            Some("sketch.input".to_owned()),
            None,
            apply_parts.bind_trigger(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .h(px(22.))
                    .px(px(6.))
                    .flex_shrink_0()
                    .cursor(Cursor::Pointer)
                    .bg(crate::theme::nsh::accent)
                    .hover(|v| v.bg(crate::theme::nsh::pressed))
                    .child(
                        text("Set")
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(crate::theme::nsh::accent_foreground),
                    ),
            ),
        );
        let mut header_row = view()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(4.))
            .child(
                text(label)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(crate::theme::nsh::dim),
            );
        if editing.is_some() {
            let cancel_parts = use_button_parts(ButtonPartsConfig::new(
                "cadio.focus:sketch:dim_cancel",
                "Cancel dimension edit",
                move || {
                    let _ = dim_error.try_set(None);
                    w.run("ui.escape", json!({}))
                },
            ));
            header_row = header_row.child(named(
                w,
                "focus:sketch:dim_cancel".to_owned(),
                Some("ui.escape".to_owned()),
                Some(json!({})),
                cancel_parts.bind_trigger(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .w(px(16.))
                        .h(px(16.))
                        .cursor(Cursor::Pointer)
                        .hover(|v| v.bg(crate::theme::nsh::secondary))
                        .child(focus_icon(crate::icons::FocusIcon::Close, t.dim, 11.)),
                ),
            ));
        }

        pane(
            w,
            "focus:sketch:dim_editor",
            view()
                .flex()
                .flex_col()
                .gap(px(4.))
                .px(px(8.))
                .py(px(6.))
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(header_row)
                .child(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .w_full()
                        .child(field)
                        .child(apply_btn),
                )
                .child(dynamic(move || match dim_error.get() {
                    Some(msg) => text(msg)
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::warning),
                    None => text("").hidden(),
                })),
        )
    }))
}

fn sketch_relation_button(w: Window, name: String, label: String, remove: bool) -> View {
    let t = w.colors();
    let key = stored(name.clone());
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        if remove {
            format!("Remove {label}")
        } else {
            label.clone()
        },
        move || {
            let mut err_out = None;
            w.workbench_event(|s| {
                let res = key.with(|k| {
                    s.sketch_ui_action(k).unwrap_or_else(|| {
                        Err(crate::session::CommandError::Refused(
                            "constraint action is no longer available".into(),
                        ))
                    })
                });
                if let Err(err) = res {
                    err_out = Some(err.to_string());
                    return Err(err);
                }
                Ok(())
            });
            match err_out {
                Some(msg) => Err(msg),
                None => Ok(()),
            }
        },
    ));
    let body = if remove {
        view()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .w(px(20.))
            .h(px(20.))
            .flex_shrink_0()
            .cursor(Cursor::Pointer)
            .hover(|v| v.bg(crate::theme::nsh::secondary))
            .child(focus_icon(crate::icons::FocusIcon::Close, t.dim, 11.))
    } else {
        view()
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w_0()
            .h(px(22.))
            .px(px(4.))
            .cursor(Cursor::Pointer)
            .hover(|v| v.bg(crate::theme::nsh::secondary))
            .child(
                text(label)
                    .truncate()
                    .min_w_0()
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::foreground),
            )
    };
    named(
        w,
        name.clone(),
        Some("system.press".to_owned()),
        Some(json!({"name": name})),
        parts.bind_trigger(body),
    )
}

/// Applied & conflicting constraints section inside the mid-left Focus Sketch rail so pure-mouse
/// users can locate, edit, and remove constraints (and resolve conflicts) without Pro panels.
pub(in crate::shell_nsh) fn applied_constraints(w: Window) -> View {
    let t = w.colors();
    let applied_state = computed(move || {
        w.changed.get();
        w.read(|s| {
            let d = s.sketch_draft()?;
            let ctx = d.context();
            if ctx.applied.is_empty() {
                return None;
            }
            let vp_h = s.session().view().viewport().height;
            let list_max_h = if vp_h > 0.0 {
                (vp_h - 320.0).clamp(88.0, 220.0)
            } else {
                200.0
            };
            Some((ctx.phase == SketchPhase::Conflict, ctx.applied, list_max_h))
        })
    });

    view().child(dynamic(move || {
        let Some((is_conflict, applied, list_max_h)) = applied_state.get() else {
            return view();
        };
        let mut rows = view().flex().flex_col().w_full();
        for (index, label, implicated) in applied {
            let mut row = view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .w_full()
                .px(px(4.))
                .h(px(22.));
            if implicated {
                row = row.child(
                    text("!")
                        .px(px(3.))
                        .font_family("monospace")
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::warning),
                );
            }
            row = row
                .child(sketch_relation_button(
                    w,
                    format!("sketch:relation:locate:{index}"),
                    label.clone(),
                    false,
                ))
                .child(sketch_relation_button(
                    w,
                    format!("sketch:relation:remove:{index}"),
                    label,
                    true,
                ));
            rows = rows.child(row);
        }
        let section = view()
            .flex()
            .flex_col()
            .w_full()
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                view().px(px(8.)).pt(px(5.)).pb(px(3.)).child(
                    text(if is_conflict { "Conflicts" } else { "Applied" })
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if is_conflict {
                                crate::theme::nsh::warning()
                            } else {
                                crate::theme::nsh::muted_foreground()
                            }
                        }),
                ),
            )
            .child(scroll().max_h(px(list_max_h)).min_h(px(0.)).child(rows));
        pane(w, "focus:sketch:applied_constraints", section)
    }))
}
