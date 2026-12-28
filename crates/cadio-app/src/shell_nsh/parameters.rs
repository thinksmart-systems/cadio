//! Editable feature parameters from the same schema and source ownership used by the workbench.
use super::controls::{Window, button, pane};
use crate::session::params::{ParamRow, feature_rows_selected};
use nsh_core::{element::input, prelude::*};
use serde_json::Value;

#[derive(Default)]
pub(super) struct FeatureEdit {
    pending: Option<(u64, String)>,
    first: Option<(u64, String, ElementRef)>,
}

fn parameter_focus(w: Window, owner: &str, is_first: bool, field: Input) -> Input {
    if !is_first {
        return field;
    }
    let element = element_ref();
    let owner = owner.to_owned();
    let tab = w.read(|s| s.active_tab_id());
    field
        .element_ref(&element)
        .on_layout(move |_: &Bounds<Points>| {
            let requested = w.feature_edit.with(|s| {
                s.first = Some((tab, owner.clone(), element));
                if s.pending
                    .as_ref()
                    .is_some_and(|(doc, id)| *doc == tab && id == &owner)
                {
                    s.pending = None;
                    true
                } else {
                    false
                }
            });
            if requested {
                element.focus();
            }
        })
}

fn edit(w: Window, id: &str, row: &ParamRow, value: f32) -> Result<(&'static str, Value), String> {
    w.read(|s| {
        let doc = s.session();
        if doc.selected_feature_id() != Some(id) {
            return Err("The selection changed".into());
        }
        crate::dimension_edit::resolve(doc, row, value)
    })
}

pub(super) fn panel(w: Window) -> impl IntoElement {
    let rows = computed(move || {
        w.command_context.get();
        w.read(|s| {
            let doc = s.session();
            let id = doc.selected_feature_id()?;
            let feature = doc.document_feature(id)?;
            let rows = feature_rows_selected(&s.registry, feature, doc.selected_vertical_edges(id))
                .into_iter()
                .map(|row| {
                    let formula = doc
                        .binding_for_feature_param(id, &row.key)
                        .map(|(_, expr)| expr.to_owned());
                    (row, formula)
                })
                .collect::<Vec<_>>();
            Some((id.to_owned(), feature.name.clone(), rows))
        })
    });
    dynamic(move || {
        let mut list = view().flex().flex_col().gap(px(2.));
        let Some((id, title, rows)) = rows.get() else {
            return list;
        };
        let t = w.colors();
        let size = t.control_height + 2.;
        let heading = |label: String| {
            text(label)
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(crate::theme::nsh::muted_foreground)
        };
        list = list.child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .h(px(t.row_height))
                .gap(px(4.))
                .child(heading(format!("PARAMETERS · {id}")).flex_1())
                .child(
                    text(title)
                        .truncate()
                        .px(px(4.))
                        .text_size(px(t.text_micro))
                        .rounded(px(t.radius_chip))
                        .text_color(crate::theme::nsh::accent_ink)
                        .bg(crate::theme::nsh::accent_soft),
                ),
        );
        let mut first_editable = true;
        let mut transform = false;
        for (r, formula) in rows {
            if !transform && r.command == "doc.place" {
                list = list.child(
                    view()
                        .h(px(t.row_height))
                        .mt(px(3.))
                        .child(heading("TRANSFORM".into())),
                );
                transform = true;
            }
            let key = format!("param:{}", r.key);
            if let Some(choices) = r.choices {
                if let Some(next) = choices.get(
                    choices
                        .iter()
                        .position(|&v| Some(v) == r.word.as_deref())
                        .map_or(0, |i| (i + 1) % choices.len()),
                ) {
                    list = list.child(
                        button(
                            w,
                            key,
                            format!("{}   {}", r.label, r.word.as_deref().unwrap_or("")),
                            r.command,
                            r.parameters_for_word(next),
                        )
                        .h(px(size))
                        .w_full(),
                    );
                }
                continue;
            }

            let current = r.value;
            let row_label = r.label.clone();
            let min = f64::from(r.min);
            let max = f64::from(r.max);
            let span = (max - min).max(0.0);
            let step = if span > 0.0 { span.min(0.01) } else { 0.01 };
            let stored_row = stored(r);
            let owner = stored(id.clone());
            let editable = stored_row.with(|row| edit(w, &id, row, current).is_ok());
            let fraction = stored_row.with(|row| row.fraction());
            let change = move |value| {
                let result = owner.with(|id| stored_row.with(|row| edit(w, id, row, value)));
                match result {
                    Ok((cmd, args)) => {
                        let _ = w.run(cmd, args);
                    }
                    Err(msg) => {
                        w.workbench_event(|_| Err(crate::session::CommandError::Refused(msg)))
                    }
                }
            };
            let number_field = nsh_ui_sdk::use_number_field_parts(
                nsh_ui_sdk::RangePartsConfig::new(
                    format!("cadio.{key}"),
                    row_label.clone(),
                    move || f64::from(current),
                    move |next| {
                        change(next as f32);
                        Ok(())
                    },
                )
                .bounds(min, max, step)
                .scrub_config(
                    nsh_ui_sdk::ScrubConfig::new()
                        .range(min, max)
                        .step(step)
                        .sensitivity(if span > 0.0 { span / 160.0 } else { 0.01 })
                        .drag_threshold(0.0),
                )
                .disabled_fn(move || !editable),
            );
            let nf_fraction = number_field.clone();
            let preview_fraction = move || {
                nf_fraction.scrub_draft().map_or(fraction, |v| {
                    stored_row.with(|row| {
                        let mut probe = row.clone();
                        probe.value = v as f32;
                        probe.fraction()
                    })
                })
            };
            let mut label = view()
                .flex()
                .flex_row()
                .items_center()
                .h_full()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .child(
                    text(row_label)
                        .truncate()
                        .text_size(px(t.text_caption))
                        .text_color(crate::theme::nsh::dim),
                );
            if let Some(expr) = formula {
                label = label.child(pane(
                    w,
                    format!("{key}:formula"),
                    view()
                        .min_w_0()
                        .px(px(3.))
                        .rounded(px(t.radius_chip))
                        .bg(crate::theme::nsh::secondary)
                        .child(
                            text(format!("= {expr}"))
                                .truncate()
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::accent_ink),
                        ),
                ));
            }
            if editable {
                label = number_field.bind_scrub_responder(
                    label
                        .test_id(&format!("{key}:drag"))
                        .cursor(Cursor::ColResize),
                );
            }
            let mut content = view()
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .h(px(size))
                .gap(px(3.))
                .px(px(6.))
                .overflow_hidden()
                .rounded(px(t.radius_control))
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(crate::theme::nsh::card)
                .hover(move |v| v.border_color(crate::theme::nsh::dim))
                .child(
                    view()
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .bottom(px(0.))
                        .w(move || percentage(preview_fraction()))
                        .pointer_events(nsh_core::PointerEvents::None)
                        .bg(move || {
                            if editable {
                                crate::theme::nsh::accent_soft()
                            } else {
                                crate::theme::nsh::secondary()
                            }
                        }),
                )
                .child(label);
            if editable {
                for (suffix, label, delta) in [("decrease", "−", -0.025), ("increase", "+", 0.025)]
                {
                    let next = stored_row.with(|r| r.value_at(fraction + delta));
                    if let Ok((command, args)) = stored_row.with(|r| edit(w, &id, r, next)) {
                        content = content.child(
                            button(w, format!("{key}:{suffix}"), label, command, args)
                                .h(px(15.))
                                .w(px(14.))
                                .px(px(0.))
                                .justify_center()
                                .bg(crate::theme::nsh::card),
                        );
                    }
                }
                let input_parts = nsh_ui_sdk::use_input_parts(nsh_ui_sdk::InputPartsConfig::new(
                    format!("cadio.{key}:input"),
                    format!("{} input", stored_row.with(|r| r.label.clone())),
                    move || format!("{current:.2}"),
                    move |text| match text.trim().parse::<f32>() {
                        Ok(value) if value.is_finite() => {
                            change(value);
                            Ok(())
                        }
                        _ => {
                            w.workbench_event(|_| {
                                Err(crate::session::CommandError::Refused(
                                    "Enter a finite number".into(),
                                ))
                            });
                            Err("Enter a finite number".into())
                        }
                    },
                ));
                let submit_parts = input_parts.clone();
                let field = number_field.bind_input(
                    parameter_focus(w, &id, std::mem::take(&mut first_editable), input())
                        .test_id(&format!("{key}:input"))
                        .value(move || format!("{current:.2}"))
                        .w(px(53.))
                        .h(px(t.control_height - 2.))
                        .px(px(0.))
                        .text_size(px(t.text_caption))
                        .tabular_nums()
                        .text_color(crate::theme::nsh::foreground)
                        .text_right()
                        .bg(crate::theme::nsh::card)
                        .on_submit(move |text: &str| {
                            let _ = submit_parts.set_value(text);
                        }),
                );
                let nf_overlay = number_field.clone();
                content = content.child(view().relative().child(field).child(dynamic(move || {
                    if let Some(draft) = nf_overlay.scrub_draft() {
                        text(format!("{draft:.2}"))
                            .absolute()
                            .top(px(0.))
                            .right(px(0.))
                            .bg(crate::theme::nsh::card)
                            .text_size(px(t.text_caption))
                            .tabular_nums()
                            .text_color(crate::theme::nsh::foreground)
                            .pointer_events(nsh_core::PointerEvents::None)
                    } else {
                        text("").hidden()
                    }
                })));
            } else {
                content = content.child(
                    text(format!("{current:.2} · Source"))
                        .text_size(px(t.text_caption))
                        .tabular_nums()
                        .text_color(crate::theme::nsh::dim),
                );
            }
            list = list.child(pane(w, &key, content));
        }
        list
    })
}
