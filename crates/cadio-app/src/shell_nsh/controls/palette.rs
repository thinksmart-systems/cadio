//! Native command palette backed by `nsh_ui_sdk::CommandPaletteParts`.
use super::*;
use nsh_ui_sdk::{CommandPaletteItem, CommandPalettePartsConfig, use_command_palette_parts};

pub(super) fn render(w: Window) -> View {
    let query_rev = signal(0_u64);
    let palette_parts = use_command_palette_parts(
        CommandPalettePartsConfig::new(
            "cadio.command_palette",
            "Command palette",
            move || w.read(|s| s.palette),
            move |open| {
                if open {
                    if !w.read(|s| s.palette) {
                        w.run("ui.palette", json!({}))
                    } else {
                        Ok(())
                    }
                } else {
                    w.workbench_event(|s| {
                        s.palette = false;
                        s.query.clear();
                        Ok(())
                    });
                    Ok(())
                }
            },
        )
        .items_fn(move || {
            w.read(|s| {
                s.registry
                    .commands()
                    .iter()
                    .filter(|c| !matches!(c.id, "ui.palette_run" | "system.press" | "ui.task"))
                    .map(|c| {
                        let mut item = CommandPaletteItem::new(c.id, c.label)
                            .group(c.group.label())
                            .keywords([c.id, c.group.label()]);
                        if let Some(shortcut) = c.shortcut {
                            item = item.shortcut(super::super::shortcuts::label(shortcut));
                        }
                        if let Some(reason) = c.unavailable_reason(s.session()) {
                            item = item.disabled_reason(reason);
                        }
                        item
                    })
                    .collect()
            })
        })
        .on_select(move |id| {
            let _ = w.run("ui.palette_run", json!({"command": id}));
        }),
    );
    let query = computed(move || {
        w.changed.get();
        w.read(|s| s.query.clone())
    });
    let change_parts = palette_parts.clone();
    let search_input = use_input_parts(InputPartsConfig::search(
        "cadio.palette:query",
        "Command palette search",
        move || w.read(|s| s.query.clone()),
        move |v| {
            change_parts.set_query(v);
            let mut result = Ok(());
            batch(|| {
                query_rev.update(|n| *n = n.wrapping_add(1));
                result = w.run("ui.picker_query", json!({"query": v}));
            });
            result
        },
    ));
    let search_change = search_input.clone();
    let field = palette_parts
        .bind_input(
            input()
                .test_id("palette:query")
                .auto_focus(true)
                .value(move || query.get())
                .placeholder("Run command or agent edit (⌘K)")
                .h(px(30.))
                .px(px(10.))
                .bg(crate::theme::nsh::card)
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .text_color(crate::theme::nsh::foreground),
        )
        .on_change(move |v: &str| {
            let _ = search_change.set_value(v);
        });
    let alan_strip = dynamic(move || {
        w.changed.get();
        let (prompt_text, busy, status_line, output_preview, can_undo, rollback_steps) =
            w.read(|s| {
                let rev = s.session().revision();
                let undo_depth = s.session().undo_depth();
                let origin = s.document_origin();
                (
                    s.query.trim().to_owned(),
                    s.alan_bar.is_busy(),
                    s.alan_bar.status_line.clone(),
                    s.alan_bar.output_preview.clone(),
                    s.alan_bar.can_undo(rev, undo_depth, origin),
                    s.alan_bar.rollback_steps(rev, undo_depth, origin),
                )
            });
        let ask_label = if prompt_text.is_empty() {
            "Run with Agent".to_owned()
        } else {
            format!("Run: {prompt_text}")
        };
        let mut bar_row = row().gap(px(6.)).items_center();
        if !busy {
            bar_row = bar_row.child(local_button(w, "palette:ask_alan", &ask_label, move || {
                w.workbench_event(|s| {
                    let prompt = s.query.trim().to_owned();
                    let rev = s.session().revision();
                    let depth = s.session().undo_depth();
                    let origin = s.document_origin();
                    s.alan_bar.request_submit(&prompt, rev, depth, origin);
                    Ok(())
                });
            }));
        }
        if busy {
            bar_row = bar_row.child(local_button(w, "palette:alan_stop", "Stop", move || {
                w.workbench_event(|s| {
                    s.alan_bar.request_stop();
                    Ok(())
                });
            }));
        }
        if can_undo && rollback_steps > 0 {
            bar_row = bar_row.child(local_button(
                w,
                "palette:alan_undo",
                "Undo Alan",
                move || {
                    batch(|| {
                        for _ in 0..rollback_steps {
                            let _ = w.run("edit.undo", json!({}));
                        }
                        w.workbench_event(|s| {
                            let rev = s.session().revision();
                            s.alan_bar.mark_undone(rev);
                            Ok(())
                        });
                    });
                },
            ));
        }
        let mut container = col().gap(px(4.)).child(bar_row);
        if !status_line.is_empty() {
            container =
                container.child(text(status_line).text_color(crate::theme::nsh::muted_foreground));
        }
        if !output_preview.is_empty() {
            container =
                container.child(text(output_preview).text_color(crate::theme::nsh::foreground));
        }
        container
    });
    let t = w.colors();
    let card = col()
        .w(px(520.))
        .h(px(360.))
        .overflow_hidden()
        .bg(crate::theme::nsh::card)
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(field)
        .child(view().px(px(8.)).py(px(4.)).child(alan_strip))
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.))
                .overflow_hidden()
                .px(px(6.))
                .pb(px(6.))
                .child(dynamic(move || {
                    query_rev.get();
                    let q = query.get();
                    if palette_parts.query() != q {
                        palette_parts.set_query(&q);
                    }
                    let mut list = col().w_full().gap(px(2.));
                    for item in palette_parts.filtered_items() {
                        let id = item.key;
                        let label = item.label;
                        let disabled = item.disabled_reason.is_some();
                        let meta = item.shortcut.or(item.group).unwrap_or_default();
                        let accessible_label = if meta.is_empty() {
                            label.clone()
                        } else {
                            format!("{label} {meta}")
                        };
                        let params = json!({"command": id});
                        let parts = use_button_parts(
                            ButtonPartsConfig::new(
                                format!("cadio.palette:{id}"),
                                accessible_label,
                                {
                                    let params = params.clone();
                                    move || w.run("ui.palette_run", params.clone())
                                },
                            )
                            .disabled_fn(move || disabled),
                        );
                        let item_row = row()
                            .w_full()
                            .h(px(26.))
                            .px(px(8.))
                            .gap(px(8.))
                            .items_center()
                            .overflow_hidden()
                            .cursor(Cursor::Pointer)
                            .bg(AdaptiveColor::TRANSPARENT)
                            .hover(move |v| v.bg(crate::theme::nsh::secondary))
                            .active(move |v| v.bg(crate::theme::nsh::pressed))
                            .child(
                                text(label)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(t.text_body))
                                    .text_color(if disabled {
                                        crate::theme::nsh::muted_foreground
                                    } else {
                                        crate::theme::nsh::foreground
                                    }),
                            )
                            .child(
                                text(meta)
                                    .flex_shrink_0()
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::muted_foreground),
                            );
                        list = list.child(named(
                            w,
                            format!("palette:{id}"),
                            Some("ui.palette_run".into()),
                            Some(params),
                            parts.bind_trigger(item_row),
                        ));
                    }
                    list
                })),
        );

    view()
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .w_full()
        .h_full()
        .z_index(40)
        .flex()
        .flex_col()
        .items_center()
        .pt(px(80.))
        .child(
            view()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .w_full()
                .h_full()
                .on_press(move |_: &PressEvent| {
                    w.workbench_event(|s| {
                        s.palette = false;
                        s.query.clear();
                        Ok(())
                    });
                }),
        )
        .child(pane(w, "palette:modal", card))
}
