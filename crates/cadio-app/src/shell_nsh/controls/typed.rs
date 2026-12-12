use super::*;
/// The typed commands supply the card schema and its commit and cancel behavior.
pub(super) fn panel(w: Window) -> impl IntoElement {
    let active = computed(move || {
        w.changed.get();
        w.read(|s| s.typed.active())
    });
    let command_id = computed(move || active.with(|task| task.as_ref().map(|(id, _)| *id)));
    col().child(mate_preview_buttons(w)).child(dynamic(move || {
        let Some(id) = command_id.get() else {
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
        let mut rows = col()
            .gap(px(4.))
            .child(text(label).text_color(color!(t, ink)));
        if let Some(fields) = schema["properties"].as_object() {
            for (key, spec) in fields {
                if matches!(key.as_str(), "open" | "commit" | "cancel") {
                    continue;
                }
                let key = key.clone();
                let field = key.clone();
                let value = computed(move || {
                    active.with(|task| {
                        task.as_ref()
                            .filter(|(command, _)| *command == id)
                            .and_then(|(_, info)| info.get(&field))
                            .cloned()
                            .unwrap_or_default()
                    })
                });
                let kind = &spec["type"];
                let expects_string = kind == "string"
                    || kind
                        .as_array()
                        .is_some_and(|kinds| kinds.iter().any(|kind| kind == "string"));
                let title = spec["title"].as_str().unwrap_or(&key).to_string();
                rows = rows.child(pane(
                    w,
                    format!("task:{short}:{key}"),
                    col().child(text(title).text_color(color!(t, dim))).child(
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
                            .text_color(color!(t, ink))
                            .bg(color!(t, chip))
                            .on_submit(move |v: &str| {
                                let value = if expects_string || value.with(Value::is_string) {
                                    Value::String(v.into())
                                } else {
                                    serde_json::from_str(v)
                                        .unwrap_or_else(|_| Value::String(v.into()))
                                };
                                let _ = w.run(id, json!({key.clone():value}));
                            }),
                    ),
                ));
            }
        }
        if !matches!(id, "ui.mate_wizard" | "ui.config_draft") {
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
                let (key, message, ink) = if let Some(error) = error {
                    ("refusal", error, color!(t, warning))
                } else {
                    (
                        "preview",
                        if ready {
                            "Live preview ready"
                        } else {
                            "No preview yet"
                        }
                        .into(),
                        color!(t, dim),
                    )
                };
                pane(
                    w,
                    format!("task:{short}:{key}"),
                    col().child(text(message).text_color(ink).text_size(px(t.text_caption))),
                )
            }));
        }
        pane(
            w,
            format!("task:{short}"),
            rows.child(
                row()
                    .child(button(
                        w,
                        format!("task:{short}:confirm"),
                        "Apply",
                        id,
                        json!({"commit":true}),
                    ))
                    .child(button(
                        w,
                        format!("task:{short}:cancel"),
                        "Cancel",
                        id,
                        json!({"cancel":true}),
                    )),
            ),
        )
    }))
}

fn mate_preview_buttons(w: Window) -> View {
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
    col()
        .child(dynamic(move || {
            let items = mates.get();
            if items.is_empty() {
                return view();
            }
            let mut group = col();
            for (id, val) in items {
                let row = col()
                    .child(button(
                        w,
                        format!("mate:preview:{id}"),
                        format!("Preview {id}"),
                        "ui.mate_preview",
                        json!({"id":id,"value":val}),
                    ))
                    .child(document_metadata::mate_slider(w, id.clone(), val))
                    .child(button(
                        w,
                        format!("inspector:mate:remove:{id}"),
                        "Remove mate",
                        "doc.remove_mate",
                        json!({"id":id}),
                    ));
                group = group.child(pane(w, format!("inspector:mate:{id}"), row));
            }
            pane(w, "inspector:mates", group)
        }))
        .child(dynamic(move || {
            let Some((id, value)) = active.get() else {
                return view();
            };
            let t = w.colors();
            let input_id = id.clone();
            pane(
                w,
                "mate:preview",
                col()
                    .child(text(id.clone()).text_color(color!(t, ink)))
                    .child(
                        input()
                            .value(value.to_string())
                            .h(px(t.control_height))
                            .text_color(color!(t, ink))
                            .on_submit(move |v: &str| {
                                if let Ok(v) = v.parse::<f64>() {
                                    let _ =
                                        w.run("ui.mate_preview", json!({"id":input_id,"value":v}));
                                }
                            }),
                    )
                    .child(
                        row()
                            .child(button(
                                w,
                                "mate:commit",
                                "Apply",
                                "ui.mate_preview",
                                json!({"id":id,"value":value,"commit":true}),
                            ))
                            .child(button(
                                w,
                                "mate:cancel",
                                "Cancel",
                                "ui.mate_preview",
                                json!({"id":id,"cancel":true}),
                            )),
                    ),
            )
        }))
}
