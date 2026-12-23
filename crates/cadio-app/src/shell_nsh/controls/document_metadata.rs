//! Named dimensions and configurations belonging to the active document.
use super::*;

pub(super) fn panel(w: Window) -> impl IntoElement {
    let mate_bindings_open = signal(false);
    let model = computed(move || {
        w.changed.get();
        w.read(|s| {
            let d = s.session();
            let mate_ids: std::collections::BTreeSet<String> =
                d.mates().iter().map(|m| m.id.clone()).collect();
            (
                d.parameters().clone(),
                d.evaluated_parameters().clone(),
                d.configurations().keys().cloned().collect::<Vec<_>>(),
                d.active_configuration().unwrap_or("base").to_owned(),
                d.bindings().clone(),
                mate_ids,
                d.selected_body_inputs(),
            )
        })
    });
    dynamic(move || {
        let (parameters, evaluated, configs, active, bindings, mate_ids, selected) = model.get();
        let t = w.colors();
        let title = |label| {
            text(label)
                .text_color(crate::theme::nsh::muted_foreground)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(t.text_micro))
                .flex_1()
        };
        let caption = |label: String| {
            text(label)
                .truncate()
                .text_color(crate::theme::nsh::dim)
                .text_size(px(t.text_caption))
        };
        let header = pane(
            w,
            "inspector:configurations:header",
            row()
                .h(px(t.row_height))
                .gap(px(4.))
                .child(title("CONFIGURATIONS"))
                .child(caption(active.clone()))
                .child(
                    button(
                        w,
                        "inspector:config:add",
                        "+ Config",
                        "ui.config_draft",
                        json!({}),
                    )
                    .h(px(t.row_height))
                    .px(px(5.)),
                ),
        );
        let mut panel = col().gap(px(3.)).pt(px(2.)).child(header);
        let show_columns = !configs.is_empty() && !parameters.is_empty();
        if !configs.is_empty() {
            let mut list = col().gap(px(2.));
            for n in configs {
                list = list.child(
                    row()
                        .gap(px(4.))
                        .child(button(
                            w,
                            format!("inspector:config:{n}"),
                            n.clone(),
                            "doc.activate_configuration",
                            json!({"name":n}),
                        ))
                        .child(button(
                            w,
                            format!("inspector:config:remove:{n}"),
                            "Remove",
                            "doc.remove_configuration",
                            json!({"name":n}),
                        )),
                );
            }
            panel = panel.child(pane(w, "inspector:configurations", list));
        }
        let count = parameters.len();
        let count_caption = if count == 0 {
            "none".into()
        } else {
            count.to_string()
        };
        let heading = row().h(px(t.row_height)).child(title("PARAMETERS"));
        let heading = if show_columns {
            heading
                .child(caption("Base".into()).flex_1())
                .child(caption("Active".into()))
        } else {
            heading.child(caption(count_caption))
        };
        let mut list = col()
            .gap(px(2.))
            .pt(px(5.))
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(heading);
        if let Some((id, _)) = &selected {
            list = list.child(
                text(format!("Inputs · {id} · {active}"))
                    .truncate()
                    .text_color(crate::theme::nsh::primary)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(t.text_caption)),
            );
        }
        for (n, expr) in parameters {
            let value = evaluated.get(&n).map(|v| format!("{v:.3}"));
            let input = selected
                .as_ref()
                .is_some_and(|(_, inputs)| inputs.contains(&n));
            list = list.child(parameter(w, n, expr, value, input));
        }
        let mut feature_bindings = Vec::new();
        let mut mate_bindings = Vec::new();
        for (target, expr) in bindings {
            if let Some((record, key)) = target.split_once('.') {
                let record = record.to_owned();
                let key = key.to_owned();
                if mate_ids.contains(&record)
                    || key.starts_with("kind.")
                    || key.starts_with("parent.")
                    || key.starts_with("child.")
                {
                    mate_bindings.push((target, record, key, expr));
                } else {
                    feature_bindings.push((target, key, expr));
                }
            }
        }
        for (target, key, expr) in feature_bindings {
            let line = format!("{key} = {expr}");
            list = list.child(pane(
                w,
                format!("binding:{target}"),
                view()
                    .h(px(t.row_height - 3.))
                    .min_w(px(0.))
                    .overflow_hidden()
                    .tooltip(tooltip_text(t, line.clone()))
                    .child(caption(line)),
            ));
        }
        panel = panel.child(pane(w, "inspector:parameters", list));
        if !mate_bindings.is_empty() {
            let open = mate_bindings_open.get();
            let toggle = use_button_parts(ButtonPartsConfig::new(
                "cadio.inspector:mate_bindings:toggle",
                if open {
                    "Collapse mate bindings"
                } else {
                    "Expand mate bindings"
                },
                move || {
                    mate_bindings_open.set(!mate_bindings_open.get_untracked());
                    Ok(())
                },
            ));
            let mut mates_section = col()
                .gap(px(2.))
                .pt(px(5.))
                .border_t(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    toggle.bind_trigger(
                        row()
                            .h(px(t.row_height))
                            .gap(px(4.))
                            .cursor(Cursor::Pointer)
                            .hover(|v| v.bg(crate::theme::nsh::secondary))
                            .child(
                                text(if open { "▾" } else { "▸" })
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::dim),
                            )
                            .child(title("MATE BINDINGS"))
                            .child(caption(mate_bindings.len().to_string())),
                    ),
                );
            if open {
                for (target, record, key, expr) in mate_bindings {
                    let short_key = key.strip_prefix("kind.").unwrap_or(&key);
                    let line = format!("{record}.{short_key} = {expr}");
                    mates_section = mates_section.child(pane(
                        w,
                        format!("binding:{target}"),
                        view()
                            .h(px(t.row_height - 3.))
                            .min_w(px(0.))
                            .overflow_hidden()
                            .tooltip(tooltip_text(t, line.clone()))
                            .child(caption(line)),
                    ));
                }
            }
            panel = panel.child(pane(w, "inspector:mate_bindings", mates_section));
        }
        panel
    })
}

fn parameter(w: Window, n: String, expr: String, value: Option<String>, selected: bool) -> View {
    let t = w.colors();
    let name = format!("inspector:param:{n}");

    let param_get = n.clone();
    let param_set = n.clone();
    let input_parts = use_input_parts(InputPartsConfig::new(
        format!("cadio.{name}:input"),
        n.clone(),
        move || {
            w.read(|s| {
                s.session()
                    .parameters()
                    .get(&param_get)
                    .cloned()
                    .unwrap_or_default()
            })
        },
        move |v| w.run("doc.set_parameter", json!({"name": param_set, "expr": v})),
    ));
    let submit_parts = input_parts.clone();
    let edit = input_parts
        .bind_input(
            input()
                .test_id(&format!("{name}:input"))
                .value(expr)
                .text_color(crate::theme::nsh::foreground)
                .bg(crate::theme::nsh::card)
                .text_size(px(t.text_body))
                .flex_1()
                .min_w_0()
                .h(px(t.control_height - 2.)),
        )
        .on_submit(move |v: &str| {
            let _ = submit_parts.set_value(v);
        });
    let label = if selected { format!("• {n}") } else { n };
    let mut line = row()
        .gap(px(3.))
        .h(px(t.control_height))
        .px(px(4.))
        .rounded(px(t.radius_control))
        .bg(if selected {
            crate::theme::nsh::accent_soft()
        } else {
            crate::theme::nsh::card()
        })
        .child(
            text(label)
                .w(px(90.))
                .truncate()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::foreground),
        )
        .child(edit);
    if let Some(value) = value {
        line = line.child(
            text(value)
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        );
    }
    pane(w, name, line)
}

pub(super) fn tree_mates(w: Window) -> impl IntoElement {
    let mates = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.session()
                .mates()
                .iter()
                .map(|m| m.id.clone())
                .collect::<Vec<_>>()
        })
    });
    dynamic(move || {
        let ids = mates.get();
        if ids.is_empty() {
            return view();
        }
        let mut list = col().child(text("Mates").text_color(crate::theme::nsh::dim));
        for id in ids {
            list = list.child(pane(
                w,
                format!("tree:mate:{id}"),
                view().child(text(id).text_color(crate::theme::nsh::foreground)),
            ));
        }
        pane(w, "tree:mates", list)
    })
}
pub(super) fn mate_slider(w: Window, id: String, value: f64) -> View {
    let t = w.colors();
    let name = format!("inspector:mate:dof:{id}");
    let formatted = ui::format_trimmed_number(value);
    let target = stored(id);
    let origin = signal(None::<f32>);
    pane(
        w,
        name,
        row()
            .flex_shrink_0()
            .h(px(20.))
            .px(px(6.))
            .rounded(px(t.radius_chip))
            .bg(crate::theme::nsh::secondary)
            .hover(move |v| v.bg(crate::theme::nsh::pressed))
            .focusable(true)
            .tooltip(tooltip_text(t, "Drag horizontally to adjust".into()))
            .child(
                text(formatted)
                    .font_family("monospace")
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::secondary_foreground),
            )
            .on_press_down(move |e: &PressEvent| {
                origin.set(Some(e.position.x.0));
                target.with(|id| {
                    let _ = w.run("ui.mate_preview", json!({"id":id,"value":value}));
                });
            })
            .on_mouse_move(move |e: &MouseEvent| {
                if e.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                if let Some(start) = origin.get_untracked() {
                    target.with(|id| {
                        if w.read(|s| {
                            s.mate_preview
                                .as_ref()
                                .is_some_and(|(active, _)| active == id)
                        }) {
                            let _ = w.run(
                                "ui.mate_preview",
                                json!({"id":id,"value":value+f64::from(e.position.x.0-start)}),
                            );
                        }
                    });
                }
            })
            .on_press_up(move |_: &PressEvent| {
                if origin.get_untracked().is_some() {
                    origin.set(None);
                    target.with(|id| {
                        if let Some((_, last)) = w.read(|s| {
                            s.mate_preview
                                .as_ref()
                                .filter(|(active, _)| active == id)
                                .cloned()
                        }) {
                            let _ = w.run(
                                "ui.mate_preview",
                                json!({"id":id,"value":last,"commit":true}),
                            );
                        }
                    });
                }
            }),
    )
}

/// Surface the same kernel claims and refusals as observe.report, including the active operation refusal.
pub(super) fn provenance(w: Window) -> impl IntoElement {
    let meta = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.provenance_collapsed,
                s.refusal_card().map(|r| r.reason.clone()),
            )
        })
    });
    let t = w.colors();
    dynamic(move || {
        let (compact, reason) = meta.get();
        let detailed = !compact || reason.is_some();
        let (claims, refusals) =
            crate::session::builtin::report_capabilities(&cadio_kernel::matrix());
        let line = |v: String| {
            view().child(
                text(v)
                    .text_color(crate::theme::nsh::dim)
                    .text_size(px(t.text_caption)),
            )
        };
        let mut group = col().gap(px(3.));
        if !refusals.is_empty() {
            group = group.child(pane(
                w,
                "report:refusals",
                line(format!("{} unsupported operations", refusals.len())),
            ));
            if detailed {
                for (n, reason) in refusals.into_iter().enumerate() {
                    group = group.child(pane(w, format!("report:refusal:{n}"), line(reason)));
                }
            }
        }
        let mut capabilities =
            col().child(line(format!("{} supported capabilities", claims.len())));
        if detailed {
            for claim in claims {
                capabilities = capabilities.child(line(claim));
            }
        }
        group.child(pane(w, "report:claims", capabilities))
    })
}
