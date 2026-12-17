use super::*;
use cadio_model::mate::MateKind;

const COMMAND: &str = "ui.mate_wizard";

pub(super) fn editor(w: Window) -> View {
    let t = w.colors();
    let picked = move || {
        w.changed.get();
        w.read(|s| {
            let Some(wizard) = &s.typed.mate_wizard else {
                return String::new();
            };
            let mut picks = Vec::new();
            for (body, face, _) in [&wizard.parent, &wizard.child].into_iter().flatten() {
                picks.push(format!("{body} · face {face}"));
            }
            if picks.len() < 2 {
                picks.push("Pick a face".into());
            }
            picks.join(" → ")
        })
    };
    let mut fields = col()
        .gap(px(4.))
        .child(text(picked).text_color(crate::theme::nsh::dim));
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
        let mut choices = row();
        for (label, kind) in pair {
            choices = choices.child(button(
                w,
                format!("task:ui.mate_wizard:kind:{}", kind.name()),
                *label,
                COMMAND,
                json!({"kind":kind}),
            ));
        }
        fields = fields.child(choices);
    }
    let selected = computed(move || {
        w.changed.get();
        w.read(|s| s.typed.mate_wizard.as_ref().map(|m| m.kind.name()))
    });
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
