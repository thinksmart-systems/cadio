//! Swiss Focus-mode editable feature dimensions and collapsible Transform controls inside the
//! `Parameters` card (`Params` tab) so pure-mouse parts (Box, Cylinder, Extruded Sketch, Fillet,
//! Shell, Cut Hole, Slot, Revolve) are directly inspectable and editable without Rust DSL.

use nsh_core::{element::input, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, InputPartsConfig, use_button_parts, use_input_parts};
use serde_json::Value;

use super::controls::{Window, named, pane, ui};
use super::focus_custom_feature_params::{
    CustomFeatureParamSnapshot, collect_custom_feature_params,
};
use super::focus_panels::clean_name;
use super::state::Workbench;
use crate::session::params::{ParamRow, feature_rows_selected};

#[derive(Clone, PartialEq)]
pub(super) enum FeatureParamSnapshot {
    Standard(StandardFeatureParamSnapshot),
    CustomFeature(CustomFeatureParamSnapshot),
}

#[derive(Clone, PartialEq)]
pub(super) struct StandardFeatureParamSnapshot {
    pub id: String,
    pub title: String,
    pub unit: &'static str,
    pub dimensions: Vec<(ParamRow, Option<String>, bool)>,
    pub transforms: Vec<(ParamRow, Option<String>, bool)>,
}

/// Resolve the feature whose parameters should appear in the Focus `Parameters` card.
///
/// Prefers the active selection; when nothing is selected and the document has no declared
/// `#[param]` or document parameters, falls back to the sole visible solid body so clicking
/// `Parameters` right after creating a part shows its dimensions immediately.
pub(super) fn target_feature_id(wb: &Workbench, has_doc_params: bool) -> Option<String> {
    let doc = wb.session();
    if let Some(selected) = doc.selected_feature_id()
        && doc.document_feature(selected).is_some()
    {
        return Some(selected.to_owned());
    }
    if has_doc_params {
        return None;
    }
    let mut visible_solids = doc
        .computed_features()
        .iter()
        .filter(|f| f.geometry && f.datum.is_none() && !f.suppressed && !f.hidden);
    let first = visible_solids.next()?;
    if visible_solids.next().is_none() {
        Some(first.id.clone())
    } else {
        None
    }
}

pub(super) fn collect_feature_params(
    wb: &Workbench,
    has_doc_params: bool,
) -> Option<FeatureParamSnapshot> {
    let id = target_feature_id(wb, has_doc_params)?;
    if let Some(cf) = collect_custom_feature_params(wb, &id) {
        return Some(FeatureParamSnapshot::CustomFeature(cf));
    }
    let doc = wb.session();
    let feature = doc.document_feature(&id)?;
    let rows = feature_rows_selected(&wb.registry, feature, doc.selected_vertical_edges(&id));
    if rows.is_empty() {
        return None;
    }
    let mut dimensions = Vec::new();
    let mut transforms = Vec::new();
    for row in rows {
        let formula = doc
            .binding_for_feature_param(&id, &row.key)
            .map(|(_, expr)| expr.to_owned());
        let editable = crate::dimension_edit::resolve(doc, &row, row.value).is_ok();
        if row.command == "doc.place" {
            transforms.push((row, formula, editable));
        } else {
            dimensions.push((row, formula, editable));
        }
    }
    if dimensions.is_empty() && transforms.is_empty() {
        return None;
    }
    Some(FeatureParamSnapshot::Standard(
        StandardFeatureParamSnapshot {
            title: clean_name(&feature.name, &id),
            id,
            unit: doc.unit().as_str(),
            dimensions,
            transforms,
        },
    ))
}

fn step_for_feature_row(row: &ParamRow) -> f32 {
    if matches!(row.key.as_str(), "spin" | "tilt" | "roll" | "angle") {
        return 5.0;
    }
    let span = (row.max - row.min).abs();
    if span <= 20.0 {
        0.5
    } else if span <= 200.0 {
        1.0
    } else {
        5.0
    }
}

fn unit_for_row(row: &ParamRow, doc_unit: &'static str) -> &'static str {
    if matches!(row.key.as_str(), "spin" | "tilt" | "roll" | "angle") {
        "°"
    } else if row.choices.is_some() {
        ""
    } else {
        doc_unit
    }
}

fn apply_feature_edit(w: Window, id: &str, row: &ParamRow, next: f32) -> Result<(), String> {
    let resolved: Result<(&'static str, Value), String> = w.read(|s| {
        let doc = s.session();
        if doc.document_feature(id).is_none() {
            return Err("feature is no longer available".into());
        }
        crate::dimension_edit::resolve(doc, row, next)
    });
    match resolved {
        Ok((cmd, args)) => w.run(cmd, args),
        Err(msg) => Err(msg),
    }
}

fn feature_choice_row(w: Window, row: ParamRow, choices: &'static [&'static str]) -> View {
    let t = w.colors();
    let current = row.word.clone().unwrap_or_default();
    let next_word = choices
        .get(
            choices
                .iter()
                .position(|&v| v == current.as_str())
                .map_or(0, |i| (i + 1) % choices.len()),
        )
        .copied()
        .unwrap_or_default();
    let params = row.parameters_for_word(next_word);
    let run_params = params.clone();
    let cmd = row.command;
    let handle = format!("focus:feat_param:{}", row.key);
    let label = row.label.clone();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{handle}"),
        format!("{label} {current}"),
        move || w.run(cmd, run_params.clone()),
    ));
    let trigger = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(26.))
        .px(px(12.))
        .cursor(Cursor::Pointer)
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .child(
            text(label)
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        )
        .child(
            text(current)
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::foreground),
        );
    named(
        w,
        handle,
        Some(cmd.to_owned()),
        Some(params),
        parts.bind_trigger(trigger),
    )
}

fn feature_number_row(
    w: Window,
    owner_id: String,
    row: ParamRow,
    formula: Option<String>,
    editable: bool,
    doc_unit: &'static str,
) -> View {
    let t = w.colors();
    let key = row.key.clone();
    let label = row.label.clone();
    let unit = unit_for_row(&row, doc_unit);
    let current = row.value;
    let formatted = ui::format_trimmed_number(f64::from(current));
    let step = step_for_feature_row(&row);
    let min = row.min;
    let max = row.max;
    let draft: Signal<Option<String>> = signal(None);
    let error: Signal<Option<String>> = signal(None);
    let stored_row = stored(row);
    let stored_owner = stored(owner_id);

    let mut header = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .child(
            text(label.clone())
                .truncate()
                .min_w_0()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        );
    if let Some(expr) = formula {
        header = header.child(
            text(format!("= {expr}"))
                .truncate()
                .max_w(px(110.))
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    }

    if !editable {
        let ro_val = if unit.is_empty() {
            formatted
        } else if unit == "°" {
            format!("{formatted}°")
        } else {
            format!("{formatted} {unit}")
        };
        return pane(
            w,
            format!("focus:feat_param:{key}"),
            view()
                .flex()
                .flex_col()
                .gap(px(2.))
                .px(px(12.))
                .py(px(6.))
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(header)
                .child(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text(ro_val)
                                .font_family("monospace")
                                .tabular_nums()
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::dim),
                        )
                        .child(
                            text("Read-only")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::muted_foreground),
                        ),
                ),
        );
    }

    let step_btn = |suffix: &'static str, glyph: &'static str, delta: f32| {
        let handle = format!("focus:feat_param:{key}:{suffix}");
        let parts = use_button_parts(ButtonPartsConfig::new(
            format!("cadio.{handle}"),
            format!("{label} {glyph}"),
            move || {
                let next = (current + delta).clamp(min, max);
                let res =
                    stored_owner.with(|id| stored_row.with(|r| apply_feature_edit(w, id, r, next)));
                match res {
                    Ok(()) => {
                        let _ = draft.try_set(None);
                        let _ = error.try_set(None);
                        Ok(())
                    }
                    Err(msg) => {
                        let _ = error.try_set(Some(msg.clone()));
                        Err(msg)
                    }
                }
            },
        ));
        named(
            w,
            handle,
            None,
            None,
            parts.bind_trigger(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .w(px(22.))
                    .h(px(22.))
                    .flex_shrink_0()
                    .cursor(Cursor::Pointer)
                    .bg(crate::theme::nsh::card)
                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                    .child(
                        text(glyph)
                            .font_family("monospace")
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::foreground),
                    ),
            ),
        )
    };

    let input_handle = format!("focus:feat_param:{key}:input");
    let formatted_get = formatted.clone();
    let formatted_display = formatted;
    let commit_value = move |raw: &str| -> Result<(), String> {
        let parsed = raw
            .trim()
            .parse::<f32>()
            .map_err(|_| "Enter a finite number".to_owned())?;
        if !parsed.is_finite() {
            return Err("Enter a finite number".to_owned());
        }
        if parsed < min || parsed > max {
            return Err(format!(
                "Must be between {} and {}",
                ui::format_trimmed_number(f64::from(min)),
                ui::format_trimmed_number(f64::from(max)),
            ));
        }
        stored_owner.with(|id| stored_row.with(|r| apply_feature_edit(w, id, r, parsed)))
    };
    let input_parts = use_input_parts(InputPartsConfig::new(
        format!("cadio.{input_handle}"),
        label.clone(),
        move || {
            draft
                .get_untracked()
                .unwrap_or_else(|| formatted_get.clone())
        },
        move |raw| match commit_value(raw) {
            Ok(()) => {
                let _ = draft.try_set(None);
                let _ = error.try_set(None);
                Ok(())
            }
            Err(msg) => {
                let _ = draft.try_set(Some(raw.to_owned()));
                let _ = error.try_set(Some(msg.clone()));
                Err(msg)
            }
        },
    ));
    let submit_parts = input_parts.clone();
    let field = input_parts
        .bind_input(
            input()
                .test_id(&input_handle)
                .value(move || draft.get().unwrap_or_else(|| formatted_display.clone()))
                .flex_1()
                .min_w_0()
                .h(px(22.))
                .px(px(6.))
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::foreground)
                .bg(crate::theme::nsh::card),
        )
        .on_change(move |v: &str| {
            let _ = draft.try_set(Some(v.to_owned()));
            let _ = error.try_set(None);
        })
        .on_submit(move |v: &str| {
            let _ = submit_parts.set_value(v);
        });

    let mut stepper_box = view()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(24.))
        .border(px(1.))
        .border_color(move || {
            if error.get().is_some() {
                crate::theme::nsh::destructive()
            } else {
                crate::theme::nsh::border()
            }
        })
        .bg(crate::theme::nsh::card)
        .child(
            step_btn("dec", "−", -step)
                .border_r(px(1.))
                .border_color(crate::theme::nsh::border),
        )
        .child(field);
    if !unit.is_empty() {
        stepper_box = stepper_box.child(
            text(unit)
                .flex_shrink_0()
                .px(px(4.))
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    }
    stepper_box = stepper_box.child(
        step_btn("inc", "+", step)
            .border_l(px(1.))
            .border_color(crate::theme::nsh::border),
    );

    pane(
        w,
        format!("focus:feat_param:{key}"),
        view()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(12.))
            .py(px(7.))
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(header)
            .child(stepper_box)
            .child(dynamic(move || match error.get() {
                Some(msg) => text(msg)
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::warning),
                None => text("").hidden(),
            })),
    )
}

/// Render the editable feature parameters section inside the Focus `Parameters` card.
pub(super) fn section(
    w: Window,
    snap: FeatureParamSnapshot,
    show_divider_top: bool,
    transform_open: Signal<bool>,
) -> View {
    let snap = match snap {
        FeatureParamSnapshot::CustomFeature(cf) => {
            return super::focus_custom_feature_params::section(w, cf, show_divider_top);
        }
        FeatureParamSnapshot::Standard(std_snap) => std_snap,
    };
    let t = w.colors();
    let mut col = view()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .style_when(show_divider_top, |v| {
            v.border_t(px(1.)).border_color(crate::theme::nsh::border)
        })
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .h(px(24.))
                .px(px(12.))
                .bg(crate::theme::nsh::muted)
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    text(format!("Feature · {}", snap.title))
                        .truncate()
                        .min_w_0()
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(crate::theme::nsh::foreground),
                )
                .child(
                    text(snap.id.clone())
                        .flex_shrink_0()
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                ),
        );

    for (row, formula, editable) in snap.dimensions {
        if let Some(choices) = row.choices {
            col = col.child(feature_choice_row(w, row, choices));
        } else {
            col = col.child(feature_number_row(
                w,
                snap.id.clone(),
                row,
                formula,
                editable,
                snap.unit,
            ));
        }
    }

    if !snap.transforms.is_empty() {
        let transforms = snap.transforms;
        let owner = snap.id;
        let unit = snap.unit;
        let toggle_parts = use_button_parts(ButtonPartsConfig::new(
            "cadio.focus:feat_param:transform_toggle",
            "Toggle transform",
            move || {
                transform_open.update(|v| *v = !*v);
                Ok(())
            },
        ));
        let toggle_btn = named(
            w,
            "focus:feat_param:transform_toggle".to_owned(),
            None,
            None,
            toggle_parts.bind_trigger(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .h(px(24.))
                    .px(px(12.))
                    .cursor(Cursor::Pointer)
                    .bg(crate::theme::nsh::muted)
                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                    .border_b(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(
                        text(move || {
                            if transform_open.get() {
                                "▾ Transform"
                            } else {
                                "▸ Transform"
                            }
                        })
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(crate::theme::nsh::dim),
                    ),
            ),
        );
        col = col.child(toggle_btn).child(dynamic(move || {
            if !transform_open.get() {
                return view();
            }
            let mut body = view().flex().flex_col().w_full().min_w_0();
            for (row, formula, editable) in &transforms {
                body = body.child(feature_number_row(
                    w,
                    owner.clone(),
                    row.clone(),
                    formula.clone(),
                    *editable,
                    unit,
                ));
            }
            body
        }));
    }

    pane(w, "focus:feature_params", col)
}
