use super::*;
use cadio_model::mate::MateKind;

const COMMAND: &str = "ui.mate_wizard";

pub(super) fn editor(w: Window) -> View {
    let t = w.colors();
    let wizard_meta = computed(move || {
        w.changed.get();
        w.read(|s| {
            let wizard = s.typed.mate_wizard.as_ref()?;
            Some((
                wizard.parent.as_ref().map(|(b, f, _)| (b.clone(), *f)),
                wizard.child.as_ref().map(|(b, f, _)| (b.clone(), *f)),
                wizard.kind.clone(),
            ))
        })
    });
    let selected = computed(move || wizard_meta.get().map(|(_, _, kind)| kind.name()));

    let header = dynamic(move || {
        let Some((parent, child, kind)) = wizard_meta.get() else {
            return view();
        };
        let step_label = match (&parent, &child) {
            (None, _) => "Step 1/2 · Click parent face",
            (Some(_), None) => "Step 2/2 · Click child face",
            (Some(_), Some(_)) => "Ready · Click Apply",
        };
        let ready = parent.is_some() && child.is_some();
        let picks_text = {
            let mut picks = Vec::new();
            for (body, face) in [parent.as_ref(), child.as_ref()].into_iter().flatten() {
                picks.push(format!("{body} · face {face}"));
            }
            if picks.len() < 2 {
                picks.push("Pick a face".into());
            }
            picks.join(" → ")
        };
        let mut top_row = row().w_full().justify_between().gap(px(4.)).child(
            text(step_label)
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if ready {
                        crate::theme::nsh::ok()
                    } else {
                        crate::theme::nsh::accent_ink()
                    }
                }),
        );
        if parent.is_some() || child.is_some() {
            let reset_kind = kind;
            let reset_parts = use_button_parts(ButtonPartsConfig::new(
                "cadio.task:ui.mate_wizard:reset",
                "Reset picks",
                move || {
                    w.run(COMMAND, json!({"cancel": true}))?;
                    w.run(COMMAND, json!({"kind": reset_kind}))
                },
            ));
            top_row = top_row.child(named(
                w,
                "task:ui.mate_wizard:reset".to_owned(),
                Some(COMMAND.to_owned()),
                Some(json!({"cancel": true})),
                reset_parts.bind_trigger(
                    view()
                        .px(px(5.))
                        .h(px(18.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .cursor(Cursor::Pointer)
                        .border(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .bg(crate::theme::nsh::card)
                        .hover(|v| v.bg(crate::theme::nsh::secondary))
                        .child(
                            text("Reset picks")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::dim),
                        ),
                ),
            ));
        }
        col().gap(px(3.)).child(top_row).child(
            text(picks_text)
                .truncate()
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::dim),
        )
    });

    let mut fields = col().gap(px(4.)).child(header);
    for pair in [
        ("Coincident", MateKind::Coincident),
        ("Concentric", MateKind::Concentric),
        ("Parallel", MateKind::Parallel),
        ("Perpendicular", MateKind::Perpendicular),
        ("Distance", MateKind::Distance { value: 0. }),
        ("Angle", MateKind::Angle { degrees: 0. }),
        ("Revolute", MateKind::Revolute { angle: 0. }),
        ("Slider", MateKind::Slider { offset: 0. }),
        (
            "Fastened",
            MateKind::Fastened {
                offset: [0.; 3],
                angles: [0.; 3],
            },
        ),
    ]
    .chunks(2)
    {
        let mut choices = row().gap(px(4.)).w_full();
        for (label, kind) in pair {
            let kind_name = kind.name();
            let handle = format!("task:ui.mate_wizard:kind:{kind_name}");
            let params = json!({"kind": kind});
            let run_params = params.clone();
            let is_active = move || selected.get() == Some(kind_name);
            let parts = use_button_parts(ButtonPartsConfig::new(
                format!("cadio.{handle}"),
                *label,
                move || w.run(COMMAND, run_params.clone()),
            ));
            let btn = view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .flex_1()
                .h(px(t.control_height))
                .px(px(6.))
                .cursor(Cursor::Pointer)
                .border(px(1.))
                .border_color(move || {
                    if is_active() {
                        crate::theme::nsh::accent()
                    } else {
                        crate::theme::nsh::border()
                    }
                })
                .bg(move || {
                    if is_active() {
                        crate::theme::nsh::accent_soft()
                    } else {
                        crate::theme::nsh::secondary()
                    }
                })
                .hover(move |v| {
                    v.bg(move || {
                        if is_active() {
                            crate::theme::nsh::accent_soft()
                        } else {
                            crate::theme::nsh::pressed()
                        }
                    })
                })
                .child(
                    text(*label)
                        .truncate()
                        .text_size(px(t.text_caption))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if is_active() {
                                crate::theme::nsh::accent_ink()
                            } else {
                                crate::theme::nsh::foreground()
                            }
                        }),
                );
            choices = choices.child(named(
                w,
                handle,
                Some(COMMAND.to_owned()),
                Some(params),
                parts.bind_trigger(btn),
            ));
        }
        fields = fields.child(choices);
    }
    fields.child(dynamic(move || {
        let Some(kind) = selected.get() else {
            return view();
        };
        let label = match kind {
            "distance" | "slider" => {
                format!("{kind} ({})", w.read(|s| s.session().unit().as_str()))
            }
            "angle" | "revolute" => format!("{kind} (degrees)"),
            _ => kind.to_owned(),
        };
        let mut field = col().child(text(label.clone()).text_color(crate::theme::nsh::foreground));
        if matches!(
            kind,
            "distance" | "slider" | "angle" | "revolute" | "fastened"
        ) {
            let input_parts = use_input_parts(InputPartsConfig::new(
                "cadio.task:ui.mate_wizard:value",
                label,
                move || {
                    w.read(|s| {
                        if let Some(draft) = s.typed.inputs.get("kind") {
                            return draft.text.clone();
                        }
                        let Some(mate) = &s.typed.mate_wizard else {
                            return String::new();
                        };
                        mate.kind
                            .scalar_value()
                            .map_or_else(|| json!(mate.kind).to_string(), |v| v.to_string())
                    })
                },
                move |v| {
                    w.workbench_event(|s| {
                        s.edit_typed_field(COMMAND, "kind", v, false);
                        Ok(())
                    });
                    Ok(())
                },
            ));
            let submit_parts = input_parts.clone();
            field = field.child(
                input_parts
                    .bind_text_input(
                        input()
                            .test_id("task:ui.mate_wizard:value")
                            .value(move || {
                                w.changed.get();
                                w.read(|s| {
                                    if let Some(draft) = s.typed.inputs.get("kind") {
                                        return draft.text.clone();
                                    }
                                    let Some(mate) = &s.typed.mate_wizard else {
                                        return String::new();
                                    };
                                    mate.kind.scalar_value().map_or_else(
                                        || json!(mate.kind).to_string(),
                                        |v| v.to_string(),
                                    )
                                })
                            })
                            .h(px(t.control_height))
                            .text_color(crate::theme::nsh::foreground)
                            .bg(crate::theme::nsh::secondary),
                    )
                    .on_submit(move |v: &str| {
                        let _ = submit_parts.set_value(v);
                    }),
            );
        }
        field
    }))
}
