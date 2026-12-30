//! Swiss Focus-mode Inspector section for custom feature instances (`.rs` DSL packages,
//! sandboxed `.wasm` compute modules, and compiled-in reference custom features).
//!
//! Renders typed parameters (`length`, `angle`, `count`, `bool`, `enum`, `string`/`body_ref`)
//! with declared units, `−`/`+` steppers, live numeric entry, inline `min`/`max` validation,
//! and single-step `doc.undo`/`doc.redo` through `doc.edit_custom_feature`.

use std::collections::BTreeMap;

use cadio_model::CustomFeatureParamKind;
use nsh_core::{element::input, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, InputPartsConfig, use_button_parts, use_input_parts};
use serde_json::{Value, json};

use super::controls::{Window, named, pane, ui};
use super::state::Workbench;

#[derive(Clone, PartialEq)]
pub(super) struct CustomFeatureFieldSnapshot {
    pub id: String,
    pub label: String,
    pub kind: CustomFeatureParamKind,
    pub value: Value,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub unit: String,
}

#[derive(Clone, PartialEq)]
pub(super) struct CustomFeatureParamSnapshot {
    pub instance_id: String,
    pub type_id: String,
    pub display_name: String,
    pub version: String,
    pub runtime_badge: &'static str,
    pub suppressed: bool,
    pub plugin_loaded: bool,
    pub fields: Vec<CustomFeatureFieldSnapshot>,
    pub read_only_params: BTreeMap<String, String>,
}

/// Collect a [`CustomFeatureParamSnapshot`] when `feature_id` belongs to a custom feature.
pub(super) fn collect_custom_feature_params(
    wb: &Workbench,
    feature_id: &str,
) -> Option<CustomFeatureParamSnapshot> {
    let doc = wb.session();
    let inst = doc.custom_feature_owner(feature_id)?;
    let runtime_badge = doc
        .custom_feature_runtime(&inst.type_id)
        .map_or("EXT", crate::plugins::PackageRuntime::badge);
    let doc_unit = doc.unit().as_str();

    if let Some(schema) = doc.custom_feature_schema(&inst.type_id) {
        let fields = schema
            .params
            .into_iter()
            .map(|p| {
                let value = inst.params.get(&p.name).unwrap_or(&p.default).clone();
                let explicit_unit = doc.custom_feature_param_unit(&inst.type_id, &p.name);
                let unit = resolve_unit(&p.kind, explicit_unit.as_deref(), doc_unit);
                CustomFeatureFieldSnapshot {
                    id: p.name,
                    label: p.label,
                    kind: p.kind,
                    value,
                    min: p.min,
                    max: p.max,
                    unit,
                }
            })
            .collect();
        Some(CustomFeatureParamSnapshot {
            instance_id: inst.id.clone(),
            type_id: inst.type_id.clone(),
            display_name: inst.display_name.clone(),
            version: inst.version.clone(),
            runtime_badge,
            suppressed: inst.suppressed,
            plugin_loaded: true,
            fields,
            read_only_params: BTreeMap::new(),
        })
    } else {
        let read_only_params = inst
            .params
            .iter()
            .map(|(k, v)| (k.clone(), format_json_scalar(v)))
            .collect();
        Some(CustomFeatureParamSnapshot {
            instance_id: inst.id.clone(),
            type_id: inst.type_id.clone(),
            display_name: inst.display_name.clone(),
            version: inst.version.clone(),
            runtime_badge,
            suppressed: inst.suppressed,
            plugin_loaded: false,
            fields: Vec::new(),
            read_only_params,
        })
    }
}

fn resolve_unit(kind: &CustomFeatureParamKind, explicit: Option<&str>, doc_unit: &str) -> String {
    if let Some(u) = explicit.map(str::trim).filter(|u| !u.is_empty()) {
        return if u == "deg" {
            "°".to_owned()
        } else {
            u.to_owned()
        };
    }
    match kind {
        CustomFeatureParamKind::Length => doc_unit.to_owned(),
        CustomFeatureParamKind::Angle => "°".to_owned(),
        _ => String::new(),
    }
}

fn format_json_scalar(v: &Value) -> String {
    match v {
        Value::Number(n) => n
            .as_f64()
            .map(ui::format_trimmed_number)
            .unwrap_or_else(|| n.to_string()),
        Value::Bool(b) => if *b { "On" } else { "Off" }.to_owned(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn step_for_field(field: &CustomFeatureFieldSnapshot) -> f64 {
    match field.kind {
        CustomFeatureParamKind::Integer => 1.0,
        CustomFeatureParamKind::Angle => 5.0,
        _ => {
            if let (Some(lo), Some(hi)) = (field.min, field.max) {
                let span = (hi - lo).abs();
                if span <= 20.0 {
                    0.5
                } else if span <= 200.0 {
                    1.0
                } else {
                    5.0
                }
            } else {
                1.0
            }
        }
    }
}

fn clamp_bounds(val: f64, min: Option<f64>, max: Option<f64>) -> f64 {
    let mut out = val;
    if let Some(lo) = min {
        out = out.max(lo);
    }
    if let Some(hi) = max {
        out = out.min(hi);
    }
    out
}

fn custom_number_row(
    w: Window,
    instance_id: String,
    field: CustomFeatureFieldSnapshot,
    is_integer: bool,
) -> View {
    let t = w.colors();
    let key = field.id.clone();
    let label = field.label.clone();
    let unit = field.unit.clone();
    let min = field.min;
    let max = field.max;
    let step = step_for_field(&field);
    let current = if is_integer {
        field.value.as_i64().map(|v| v as f64).unwrap_or(0.0)
    } else {
        field.value.as_f64().unwrap_or(0.0)
    };
    let formatted = if is_integer {
        format!("{}", current.round() as i64)
    } else {
        ui::format_trimmed_number(current)
    };

    let draft: Signal<Option<String>> = signal(None);
    let error: Signal<Option<String>> = signal(None);
    let stored_inst = stored(instance_id);
    let stored_key = stored(key.clone());

    let apply_num = move |next_val: f64| -> Result<(), String> {
        let param_val = if is_integer {
            json!(next_val.round() as i64)
        } else {
            json!(next_val)
        };
        let payload = stored_inst.with(|id| {
            stored_key.with(|k| {
                json!({
                    "id": id.as_str(),
                    "params": { k.as_str(): param_val }
                })
            })
        });
        w.run("doc.edit_custom_feature", payload)
    };

    let step_btn = |suffix: &'static str, glyph: &'static str, delta: f64| {
        let handle = format!("focus:cf_param:{key}:{suffix}");
        let parts = use_button_parts(ButtonPartsConfig::new(
            format!("cadio.{handle}"),
            format!("{label} {glyph}"),
            move || {
                let live = stored_inst
                    .with(|id| {
                        stored_key.with(|k| {
                            w.read(|s| {
                                s.session()
                                    .custom_feature_by_id(id)
                                    .and_then(|cf| cf.params.get(k))
                                    .and_then(|v| {
                                        if is_integer {
                                            v.as_i64().map(|n| n as f64)
                                        } else {
                                            v.as_f64()
                                        }
                                    })
                            })
                        })
                    })
                    .unwrap_or(current);
                let next = clamp_bounds(live + delta, min, max);
                match apply_num(next) {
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

    let input_handle = format!("focus:cf_param:{key}:input");
    let formatted_get = formatted.clone();
    let formatted_display = formatted;
    let commit_value = move |raw: &str| -> Result<(), String> {
        let trimmed = raw.trim();
        let parsed = if is_integer {
            trimmed
                .parse::<i64>()
                .map(|v| v as f64)
                .map_err(|_| "Enter a whole number".to_owned())?
        } else {
            let v = trimmed
                .parse::<f64>()
                .map_err(|_| "Enter a finite number".to_owned())?;
            if !v.is_finite() {
                return Err("Enter a finite number".to_owned());
            }
            v
        };
        if let Some(lo) = min
            && parsed < lo
        {
            return Err(format_bounds_error(min, max));
        }
        if let Some(hi) = max
            && parsed > hi
        {
            return Err(format_bounds_error(min, max));
        }
        apply_num(parsed)
    };
    let input_parts = use_input_parts(InputPartsConfig::new(
        format!("cadio.{input_handle}"),
        label.clone(),
        move || {
            if let Some(d) = draft.get_untracked() {
                return d;
            }
            stored_inst
                .with(|id| {
                    stored_key.with(|k| {
                        w.read(|s| {
                            s.session()
                                .custom_feature_by_id(id)
                                .and_then(|cf| cf.params.get(k))
                                .map(|v| {
                                    if is_integer {
                                        format!("{}", v.as_i64().unwrap_or(0))
                                    } else {
                                        ui::format_trimmed_number(v.as_f64().unwrap_or(0.0))
                                    }
                                })
                        })
                    })
                })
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
    let field_input = input_parts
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
        .child(field_input);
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
        format!("focus:cf_param:{key}"),
        view()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(12.))
            .py(px(7.))
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                text(label)
                    .truncate()
                    .min_w_0()
                    .text_size(px(t.text_caption))
                    .text_color(crate::theme::nsh::dim),
            )
            .child(stepper_box)
            .child(dynamic(move || match error.get() {
                Some(msg) => text(msg)
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::warning),
                None => text("").hidden(),
            })),
    )
}

fn format_bounds_error(min: Option<f64>, max: Option<f64>) -> String {
    match (min, max) {
        (Some(lo), Some(hi)) => format!(
            "Must be between {} and {}",
            ui::format_trimmed_number(lo),
            ui::format_trimmed_number(hi)
        ),
        (Some(lo), None) => format!("Must be at least {}", ui::format_trimmed_number(lo)),
        (None, Some(hi)) => format!("Must be at most {}", ui::format_trimmed_number(hi)),
        (None, None) => "Out of bounds".to_owned(),
    }
}

fn custom_bool_row(w: Window, instance_id: String, field: CustomFeatureFieldSnapshot) -> View {
    let t = w.colors();
    let enabled = field.value.as_bool().unwrap_or(false);
    let handle = format!("focus:cf_param:{}:toggle", field.id);
    let params = json!({
        "id": instance_id,
        "params": { field.id: !enabled }
    });
    let run_params = params.clone();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{handle}"),
        format!("{} {}", field.label, if enabled { "On" } else { "Off" }),
        move || w.run("doc.edit_custom_feature", run_params.clone()),
    ));
    let trigger = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(28.))
        .px(px(12.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .cursor(Cursor::Pointer)
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .child(
            text(field.label)
                .truncate()
                .min_w_0()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        )
        .child(
            view()
                .px(px(6.))
                .h(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(if enabled {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::muted()
                })
                .child(
                    text(if enabled { "On" } else { "Off" })
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if enabled {
                            crate::theme::nsh::accent_ink()
                        } else {
                            crate::theme::nsh::dim()
                        }),
                ),
        );
    named(
        w,
        handle,
        Some("doc.edit_custom_feature".to_owned()),
        Some(params),
        parts.bind_trigger(trigger),
    )
}

fn custom_enum_row(
    w: Window,
    instance_id: String,
    field: CustomFeatureFieldSnapshot,
    options: Vec<String>,
) -> View {
    let t = w.colors();
    let current = field.value.as_str().unwrap_or_default().to_owned();
    let next = if options.is_empty() {
        current.clone()
    } else {
        options
            .iter()
            .position(|opt| opt == &current)
            .and_then(|idx| options.get((idx + 1) % options.len()))
            .or_else(|| options.first())
            .cloned()
            .unwrap_or_default()
    };
    let handle = format!("focus:cf_param:{}:choice", field.id);
    let params = json!({
        "id": instance_id,
        "params": { field.id: next }
    });
    let run_params = params.clone();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{handle}"),
        format!("{} {current}", field.label),
        move || w.run("doc.edit_custom_feature", run_params.clone()),
    ));
    let trigger = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(28.))
        .px(px(12.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .cursor(Cursor::Pointer)
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .child(
            text(field.label)
                .truncate()
                .min_w_0()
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
        Some("doc.edit_custom_feature".to_owned()),
        Some(params),
        parts.bind_trigger(trigger),
    )
}

fn custom_readonly_row(w: Window, key: String, label: String, value: String) -> View {
    let t = w.colors();
    pane(
        w,
        format!("focus:cf_param:{key}"),
        view()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .h(px(26.))
            .px(px(12.))
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                text(label)
                    .truncate()
                    .min_w_0()
                    .text_size(px(t.text_caption))
                    .text_color(crate::theme::nsh::dim),
            )
            .child(
                text(if value.is_empty() {
                    "—".to_owned()
                } else {
                    value
                })
                .truncate()
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
            ),
    )
}

/// Render the Swiss Focus Inspector section for a custom feature instance.
pub(super) fn section(w: Window, snap: CustomFeatureParamSnapshot, show_divider_top: bool) -> View {
    let t = w.colors();
    let suppress_label = if snap.suppressed {
        "Unsuppress"
    } else {
        "Suppress"
    };
    let suppress_params = json!({
        "id": snap.instance_id,
        "suppressed": !snap.suppressed
    });
    let run_suppress = suppress_params.clone();
    let suppress_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:cf_param:suppress",
        suppress_label,
        move || w.run("doc.set_custom_feature_suppressed", run_suppress.clone()),
    ));
    let suppress_btn = named(
        w,
        "focus:cf_param:suppress".to_owned(),
        Some("doc.set_custom_feature_suppressed".to_owned()),
        Some(suppress_params),
        suppress_parts.bind_trigger(
            view()
                .flex()
                .items_center()
                .justify_center()
                .h(px(18.))
                .px(px(5.))
                .flex_shrink_0()
                .cursor(Cursor::Pointer)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(crate::theme::nsh::card)
                .hover(|v| v.bg(crate::theme::nsh::secondary))
                .child(
                    text(suppress_label)
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::dim),
                ),
        ),
    );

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
                .h(px(26.))
                .px(px(12.))
                .bg(crate::theme::nsh::muted)
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .min_w_0()
                        .child(
                            text(snap.display_name)
                                .truncate()
                                .min_w_0()
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(crate::theme::nsh::foreground),
                        )
                        .child(
                            text(snap.runtime_badge)
                                .flex_shrink_0()
                                .font_family("monospace")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::accent_ink),
                        ),
                )
                .child(suppress_btn),
        )
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .h(px(20.))
                .px(px(12.))
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    text(format!("{} · v{}", snap.type_id, snap.version))
                        .truncate()
                        .min_w_0()
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(
                    text(snap.instance_id.clone())
                        .flex_shrink_0()
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                ),
        );

    if snap.plugin_loaded {
        for field in snap.fields {
            match field.kind.clone() {
                CustomFeatureParamKind::Length
                | CustomFeatureParamKind::Angle
                | CustomFeatureParamKind::Number => {
                    col = col.child(custom_number_row(w, snap.instance_id.clone(), field, false));
                }
                CustomFeatureParamKind::Integer => {
                    col = col.child(custom_number_row(w, snap.instance_id.clone(), field, true));
                }
                CustomFeatureParamKind::Bool => {
                    col = col.child(custom_bool_row(w, snap.instance_id.clone(), field));
                }
                CustomFeatureParamKind::Enum { options } => {
                    col = col.child(custom_enum_row(w, snap.instance_id.clone(), field, options));
                }
                CustomFeatureParamKind::String
                | CustomFeatureParamKind::FaceSelector
                | CustomFeatureParamKind::EdgeSelector
                | CustomFeatureParamKind::BodyRef => {
                    let display = format_json_scalar(&field.value);
                    col = col.child(custom_readonly_row(w, field.id, field.label, display));
                }
            }
        }
    } else {
        col = col.child(
            view()
                .px(px(12.))
                .py(px(6.))
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    text("Package not loaded — parameters are read-only")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::dim),
                ),
        );
        for (k, v) in snap.read_only_params {
            col = col.child(custom_readonly_row(w, k.clone(), k, v));
        }
    }

    pane(w, "focus:custom_feature_params", col)
}
