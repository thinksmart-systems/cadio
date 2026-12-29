mod mate;
use super::*;

fn mode_choices(command: &str) -> &'static [(&'static str, &'static str)] {
    match command {
        "ui.begin_push_pull" => &[("offset", "Offset"), ("move", "Move"), ("delete", "Delete")],
        "ui.begin_chamfer" => &[
            ("symmetric", "Equal"),
            ("asymmetric", "Two sides"),
            ("distance_angle", "Angle"),
        ],
        _ => &[],
    }
}

/// The typed commands supply the card schema and its commit and cancel behavior.
pub(super) fn panel(w: Window) -> impl IntoElement {
    let active = computed(move || {
        w.changed.get();
        w.read(|s| {
            let (id, mut info) = s.typed.active()?;
            // Button choices can change the layout. Free text, even a field
            // named "mode", stays in its original input while it is edited.
            let mode = info["mode"]
                .as_str()
                .filter(|_| !mode_choices(id).is_empty())
                .unwrap_or_default()
                .to_owned();
            for (key, draft) in &s.typed.inputs {
                info[key] = Value::String(draft.text.clone());
            }
            Some((id, mode, info))
        })
    });
    // Only a change of mode changes the field set. Retargeting or typing must
    // preserve both the focused input and its current numeric draft.
    let command_id = computed(move || {
        active.with(|task| task.as_ref().map(|(id, mode, _)| (*id, mode.clone())))
    });
    let advanced = signal(false);
    col().child(mate_preview_buttons(w)).child(dynamic(move || {
        let Some((id, mode)) = command_id.get() else {
            return view();
        };
        let t = w.colors();
        let Some((label, schema)) = w.read(|s| {
            s.registry
                .get(id)
                .map(|command| (command.label, command.params_schema()))
        }) else {
            return view();
        };
        let short = id.trim_start_matches("ui.begin_");
        let _ = label;
        let mut rows = col().gap(px(4.));
        let modes = mode_choices(id);
        if !modes.is_empty() {
            let mut choices = row().gap(px(2.));
            for &(value, caption) in modes {
                let selected = mode == value;
                choices = choices.child(
                    button(
                        w,
                        format!("task:{short}:choose:{value}"),
                        caption,
                        id,
                        json!({"mode":value}),
                    )
                    .px(px(5.))
                    .bg(move || {
                        if selected {
                            crate::theme::nsh::accent_soft()
                        } else {
                            crate::theme::nsh::secondary()
                        }
                    }),
                );
            }
            rows = rows.child(pane(w, format!("task:{short}:mode"), choices));
        }
        if short == "push_pull" {
            rows = rows
                .child(local_button(
                    w,
                    "task:push_pull:advanced",
                    if advanced.get() {
                        "Hide target fields"
                    } else {
                        "Edit target fields"
                    },
                    move || advanced.set(!advanced.get_untracked()),
                ))
                .child(
                    text(move || {
                        active.with(|a| {
                            a.as_ref()
                                .map(|(_, _, p)| {
                                    format!(
                                        "{}  ·  Faces {}",
                                        p["id"].as_str().unwrap_or("Select a body"),
                                        p["faces"]
                                    )
                                })
                                .unwrap_or_default()
                        })
                    })
                    .truncate()
                    .text_color(crate::theme::nsh::dim),
                );
        }
        if let Some(fields) = schema["properties"].as_object() {
            for (key, spec) in fields {
                // Change and Return can both assign a field. One-shot actions
                // must never run through this input path.
                if matches!(key.as_str(), "open" | "commit" | "cancel" | "toggle_mode") {
                    continue;
                }
                if !crate::typed_tasks::field_in_mode(id, &mode, key)
                    || (short == "push_pull"
                        && matches!(key.as_str(), "translation" | "id" | "faces")
                        && !advanced.get())
                {
                    continue;
                }
                if id == "ui.mate_wizard" && key != "id" {
                    if key == "kind" {
                        rows = rows.child(mate::editor(w));
                    }
                    continue;
                }
                let key = key.clone();
                let field = key.clone();
                let value = computed(move || {
                    active.with(|task| {
                        task.as_ref()
                            .filter(|(command, _, _)| *command == id)
                            .and_then(|(_, _, info)| info.get(&field))
                            .cloned()
                            .unwrap_or_default()
                    })
                });
                let kind = &spec["type"];
                let expects_string = kind == "string"
                    || kind
                        .as_array()
                        .is_some_and(|kinds| kinds.iter().any(|kind| kind == "string"));
                let unit = w.read(|s| s.session().unit().as_str());
                let title = match key.as_str() {
                    "id" => "Target",
                    "dx" => "X",
                    "dy" => "Y",
                    "dz" => "Z",
                    "distance" => "Distance",
                    "distance_a" => "First setback",
                    "distance_b" => "Second setback",
                    "angle" => "Angle · °",
                    "tangent_chain" => "Tangent chain",
                    "seed_edge" => "Seed edge",
                    _ => spec["title"].as_str().unwrap_or(&key),
                };
                let title = if matches!(
                    key.as_str(),
                    "dx" | "dy" | "dz" | "distance" | "distance_a" | "distance_b"
                ) {
                    format!("{title} · {unit}")
                } else {
                    title.to_string()
                };
                let edit_key = key.clone();
                let get_key = key.clone();
                let input_parts = use_input_parts(InputPartsConfig::new(
                    format!("cadio.task:{short}:{key}"),
                    title.clone(),
                    move || {
                        w.read(|s| {
                            if let Some(draft) = s.typed.inputs.get(&get_key) {
                                return draft.text.clone();
                            }
                            s.typed
                                .active()
                                .filter(|(command, _)| *command == id)
                                .and_then(|(_, info)| info.get(&get_key).cloned())
                                .map_or_else(String::new, |v| match v {
                                    Value::Null => String::new(),
                                    Value::String(text) => text,
                                    other => other.to_string(),
                                })
                        })
                    },
                    move |v| {
                        w.workbench_event(|s| {
                            s.edit_typed_field(id, &edit_key, v, expects_string);
                            Ok(())
                        });
                        Ok(())
                    },
                ));
                let submit_parts = input_parts.clone();
                rows = rows.child(pane(
                    w,
                    format!("task:{short}:{key}"),
                    col()
                        .child(text(title).text_color(crate::theme::nsh::dim))
                        .child(
                            input_parts
                                .bind_text_input(
                                    input()
                                        .test_id(&format!("task:{short}:{key}:input"))
                                        .value(move || {
                                            value.with(|value| match value {
                                                Value::Null => String::new(),
                                                Value::String(text) => text.clone(),
                                                value => value.to_string(),
                                            })
                                        })
                                        .h(px(t.control_height))
                                        .tabular_nums()
                                        .text_color(crate::theme::nsh::foreground)
                                        .bg(crate::theme::nsh::secondary),
                                )
                                .on_submit(move |v: &str| {
                                    let _ = submit_parts.set_value(v);
                                }),
                        ),
                ));
            }
        }
        if id == "ui.mate_wizard" {
            let mate_err = computed(move || {
                w.changed.get();
                w.read(|s| {
                    s.typed_preview_error.clone().or_else(|| {
                        s.refusal_card()
                            .filter(|c| {
                                matches!(
                                    c.command.as_str(),
                                    "ui.mate_wizard" | "doc.mate_from_picks"
                                )
                            })
                            .map(|c| c.reason.clone())
                    })
                })
            });
            rows = rows.child(dynamic(move || match mate_err.get() {
                Some(message) => pane(
                    w,
                    "task:ui.mate_wizard:refusal",
                    col().py(px(2.)).child(
                        text(message)
                            .text_color(crate::theme::nsh::warning)
                            .text_size(px(t.text_caption)),
                    ),
                ),
                None => view(),
            }));
        } else if id != "ui.config_draft" {
            let state = computed(move || {
                w.changed.get();
                w.read(|s| {
                    (
                        s.typed_preview_error.clone(),
                        s.task_preview_scene().is_some(),
                    )
                })
            });
            rows = rows.child(dynamic(move || {
                let (error, ready) = state.get();
                let (key, message, ink): (&str, String, fn() -> AdaptiveColor) =
                    if let Some(error) = error {
                        ("refusal", error, crate::theme::nsh::warning)
                    } else {
                        (
                            "preview",
                            if ready {
                                "Live preview ready"
                            } else {
                                "No preview yet"
                            }
                            .into(),
                            crate::theme::nsh::dim,
                        )
                    };
                pane(
                    w,
                    format!("task:{short}:{key}"),
                    col()
                        .h(px(t.row_height * 2.))
                        .justify_center()
                        .overflow_hidden()
                        .child(text(message).text_color(ink).text_size(px(t.text_caption))),
                )
            }));
        }
        pane(
            w,
            format!("task:{short}"),
            rows.p(px(6.))
                .gap(px(6.))
                .bg(crate::theme::nsh::card)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    row()
                        .gap(px(6.))
                        .child(ui::command_button(
                            w,
                            format!("task:{short}:confirm"),
                            "Apply",
                            id,
                            json!({"commit":true}),
                            ui::ButtonVariant::Accent,
                        ))
                        .child(ui::command_button(
                            w,
                            format!("task:{short}:cancel"),
                            "Cancel",
                            id,
                            json!({"cancel":true}),
                            ui::ButtonVariant::Outline,
                        )),
                ),
        )
    }))
}

fn mate_preview_buttons(w: Window) -> View {
    let mates_open = signal(None::<bool>);
    let mates = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.session()
                .mates()
                .iter()
                .filter_map(|m| m.kind.scalar_value().map(|v| (m.id.clone(), v)))
                .collect::<Vec<_>>()
        })
    });
    let active = computed(move || {
        w.changed.get();
        w.read(|s| s.mate_preview.clone())
    });
    let joint = computed(move || active.with(|m| m.as_ref().map(|(id, _)| id.clone())));
    col()
        .child(dynamic(move || {
            let items = mates.get();
            if w.read(Workbench::focus_mode) || items.is_empty() {
                return view();
            }
            let t = w.colors();
            let default_open = items.len() <= 5;
            let is_open = mates_open.get().unwrap_or(default_open);
            let toggle = use_button_parts(ButtonPartsConfig::new(
                "cadio.inspector.mates.toggle",
                if is_open {
                    "Collapse Mates"
                } else {
                    "Expand Mates"
                },
                move || {
                    let current = mates_open.get_untracked().unwrap_or(default_open);
                    mates_open.set(Some(!current));
                    Ok(())
                },
            ));
            let header = pane(
                w,
                "inspector:mates:toggle",
                toggle.bind_trigger(
                    row()
                        .w_full()
                        .h(px(t.row_height))
                        .px(px(6.))
                        .gap(px(5.))
                        .items_center()
                        .bg(crate::theme::nsh::card)
                        .hover(|s| s.bg(crate::theme::nsh::secondary()))
                        .child(
                            text(if is_open { "▾" } else { "▸" })
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::dim),
                        )
                        .child(
                            text("MATES")
                                .flex_1()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::muted_foreground),
                        )
                        .child(
                            text(items.len().to_string())
                                .font_family("monospace")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::dim),
                        ),
                ),
            );
            let mut group = col()
                .w_full()
                .min_w(px(0.))
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(header);
            if !is_open {
                return pane(w, "inspector:mates", group);
            }
            for (id, val) in items {
                let item_block = col()
                    .w_full()
                    .min_w(px(0.))
                    .gap(px(2.))
                    .px(px(6.))
                    .py(px(3.))
                    .border_t(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(
                        row()
                            .w_full()
                            .min_w(px(0.))
                            .gap(px(6.))
                            .child(
                                text(id.clone())
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(t.text_caption))
                                    .text_color(crate::theme::nsh::foreground),
                            )
                            .child(document_metadata::mate_slider(w, id.clone(), val)),
                    )
                    .child(
                        row()
                            .gap(px(4.))
                            .child(
                                ui::command_button(
                                    w,
                                    format!("mate:preview:{id}"),
                                    "Preview",
                                    "ui.mate_preview",
                                    json!({"id":id,"value":val}),
                                    ui::ButtonVariant::Outline,
                                )
                                .h(px(18.))
                                .px(px(6.)),
                            )
                            .child(
                                ui::command_button(
                                    w,
                                    format!("inspector:mate:remove:{id}"),
                                    "Remove",
                                    "doc.remove_mate",
                                    json!({"id":id}),
                                    ui::ButtonVariant::Quiet,
                                )
                                .h(px(18.))
                                .px(px(5.)),
                            ),
                    );
                group = group.child(pane(w, format!("inspector:mate:{id}"), item_block));
            }
            pane(w, "inspector:mates", group)
        }))
        .child(dynamic(move || {
            let Some(id) = joint.get() else { return view() };
            let t = w.colors();
            let input_parts = use_input_parts(InputPartsConfig::new(
                "cadio.mate:preview:value",
                format!("{id} value"),
                move || {
                    w.read(|s| {
                        if let Some(draft) = &s.mate_input {
                            return draft.text.clone();
                        }
                        s.mate_preview
                            .as_ref()
                            .map(|(_, value)| ui::format_trimmed_number(*value))
                            .unwrap_or_default()
                    })
                },
                move |v| {
                    w.workbench_event(|s| {
                        s.edit_joint_input(v);
                        Ok(())
                    });
                    Ok(())
                },
            ));
            let submit_parts = input_parts.clone();
            pane(
                w,
                "mate:preview",
                col()
                    .child(text(id.clone()).text_color(crate::theme::nsh::foreground))
                    .child(
                        input_parts
                            .bind_text_input(
                                input()
                                    .test_id("mate:preview:value")
                                    .value(move || {
                                        w.changed.get();
                                        w.read(|s| {
                                            if let Some(draft) = &s.mate_input {
                                                return draft.text.clone();
                                            }
                                            s.mate_preview
                                                .as_ref()
                                                .map(|(_, value)| ui::format_trimmed_number(*value))
                                                .unwrap_or_default()
                                        })
                                    })
                                    .h(px(t.control_height))
                                    .text_color(crate::theme::nsh::foreground),
                            )
                            .on_submit(move |v: &str| {
                                let _ = submit_parts.set_value(v);
                            }),
                    )
                    .child(
                        row()
                            .gap(px(6.))
                            .child(dynamic(move || {
                                let Some((id, value)) = active.get() else {
                                    return view();
                                };
                                ui::command_button(
                                    w,
                                    "mate:commit",
                                    "Apply",
                                    "ui.mate_preview",
                                    json!({"id":id,"value":value,"commit":true}),
                                    ui::ButtonVariant::Accent,
                                )
                            }))
                            .child(ui::command_button(
                                w,
                                "mate:cancel",
                                "Cancel",
                                "ui.mate_preview",
                                json!({"id":id,"cancel":true}),
                                ui::ButtonVariant::Outline,
                            )),
                    ),
            )
        }))
}
