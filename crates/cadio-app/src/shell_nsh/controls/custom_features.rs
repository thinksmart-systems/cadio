//! Feature-tree folding and schema-driven Inspector forms for custom features.

use std::collections::BTreeMap;

use cadio_model::{CustomFeatureParam, CustomFeatureParamKind};
use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::{Window, button, col, row};

/// Auto-generated Inspector parameter form when the selected feature belongs to a
/// [`cadio_model::CustomFeatureInstance`].
pub(super) fn inspector_panel(w: Window) -> View {
    let active = computed(move || {
        w.changed.get();
        w.read(|s| {
            let doc = s.session();
            let selected = doc.selected_feature_id()?;
            let inst = doc.custom_feature_owner(selected)?.clone();
            let schema = doc
                .custom_feature_registry()
                .get(&inst.type_id)
                .map(|f| f.schema());
            let friendly_targets: BTreeMap<String, String> = doc
                .custom_features()
                .iter()
                .flat_map(|cf| {
                    cf.member_records
                        .iter()
                        .map(move |m| (m.clone(), format!("{} ({})", cf.display_name, cf.id)))
                })
                .collect();
            Some((
                inst,
                schema,
                doc.unit().as_str().to_owned(),
                friendly_targets,
            ))
        })
    });
    let t = w.colors();
    view().child(dynamic(move || {
        let Some((inst, schema, unit, friendly_targets)) = active.get() else {
            return view();
        };
        let mut card = col()
            .gap(px(4.))
            .p(px(6.))
            .mb(px(6.))
            .rounded(px(t.radius_chip))
            .border(px(1.))
            .border_color(crate::theme::nsh::border)
            .bg(crate::theme::nsh::secondary)
            .child(
                row()
                    .gap(px(4.))
                    .items_center()
                    .child(
                        text(inst.display_name.clone())
                            .text_size(px(t.text_ui))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(crate::theme::nsh::foreground)
                            .flex_1(),
                    )
                    .child(
                        text(format!("v{}", inst.version))
                            .text_size(px(t.text_micro))
                            .text_color(crate::theme::nsh::dim),
                    ),
            )
            .child(
                row()
                    .gap(px(4.))
                    .items_center()
                    .child(
                        text(inst.type_id.clone())
                            .text_size(px(t.text_micro))
                            .text_color(crate::theme::nsh::dim)
                            .flex_1(),
                    )
                    .child(button(
                        w,
                        format!("inspector:cf:suppress:{}", inst.id),
                        if inst.suppressed {
                            "Unsuppress"
                        } else {
                            "Suppress"
                        },
                        "doc.set_custom_feature_suppressed",
                        json!({ "id": inst.id, "suppressed": !inst.suppressed }),
                    )),
            );

        if let Some(schema) = schema {
            for param in &schema.params {
                let current = inst.params.get(&param.name).unwrap_or(&param.default);
                card = card.child(param_row(
                    w,
                    &inst.id,
                    param,
                    current,
                    &unit,
                    &friendly_targets,
                ));
            }
        } else {
            card = card.child(
                text("Plugin not loaded — parameters are read-only")
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::dim),
            );
            for (k, v) in &inst.params {
                card = card.child(
                    row()
                        .gap(px(4.))
                        .child(
                            text(k.clone())
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::dim)
                                .flex_1(),
                        )
                        .child(
                            text(v.to_string())
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::foreground),
                        ),
                );
            }
        }
        card
    }))
}

fn param_row(
    w: Window,
    instance_id: &str,
    param: &CustomFeatureParam,
    current: &Value,
    unit: &str,
    friendly_targets: &BTreeMap<String, String>,
) -> View {
    let t = w.colors();
    let label = text(param.label.clone())
        .text_size(px(t.text_caption))
        .text_color(crate::theme::nsh::foreground)
        .flex_1();

    match &param.kind {
        CustomFeatureParamKind::Length
        | CustomFeatureParamKind::Angle
        | CustomFeatureParamKind::Number => {
            let val = current.as_f64().unwrap_or(0.0);
            let step = match param.kind {
                CustomFeatureParamKind::Angle => 5.0,
                _ => 1.0,
            };
            let dec = clamp_opt(val - step, param.min, param.max);
            let inc = clamp_opt(val + step, param.min, param.max);
            let suffix = match param.kind {
                CustomFeatureParamKind::Length => format!(" {unit}"),
                CustomFeatureParamKind::Angle => "°".to_owned(),
                _ => String::new(),
            };
            row()
                .gap(px(4.))
                .items_center()
                .child(label)
                .child(button(
                    w,
                    format!("inspector:cf:{}:{}:dec", instance_id, param.name),
                    "-",
                    "doc.edit_custom_feature",
                    json!({ "id": instance_id, "params": { &param.name: dec } }),
                ))
                .child(
                    text(format!("{val:.2}{suffix}"))
                        .text_size(px(t.text_caption))
                        .text_color(crate::theme::nsh::foreground),
                )
                .child(button(
                    w,
                    format!("inspector:cf:{}:{}:inc", instance_id, param.name),
                    "+",
                    "doc.edit_custom_feature",
                    json!({ "id": instance_id, "params": { &param.name: inc } }),
                ))
        }
        CustomFeatureParamKind::Integer => {
            let val = current.as_i64().unwrap_or(0);
            let dec = clamp_opt((val - 1) as f64, param.min, param.max) as i64;
            let inc = clamp_opt((val + 1) as f64, param.min, param.max) as i64;
            row()
                .gap(px(4.))
                .items_center()
                .child(label)
                .child(button(
                    w,
                    format!("inspector:cf:{}:{}:dec", instance_id, param.name),
                    "-",
                    "doc.edit_custom_feature",
                    json!({ "id": instance_id, "params": { &param.name: dec } }),
                ))
                .child(
                    text(val.to_string())
                        .text_size(px(t.text_caption))
                        .text_color(crate::theme::nsh::foreground),
                )
                .child(button(
                    w,
                    format!("inspector:cf:{}:{}:inc", instance_id, param.name),
                    "+",
                    "doc.edit_custom_feature",
                    json!({ "id": instance_id, "params": { &param.name: inc } }),
                ))
        }
        CustomFeatureParamKind::Bool => {
            let enabled = current.as_bool().unwrap_or(false);
            row().gap(px(4.)).items_center().child(label).child(button(
                w,
                format!("inspector:cf:{}:{}", instance_id, param.name),
                if enabled { "On" } else { "Off" },
                "doc.edit_custom_feature",
                json!({ "id": instance_id, "params": { &param.name: !enabled } }),
            ))
        }
        CustomFeatureParamKind::Enum { options } => {
            let chosen = current.as_str().unwrap_or_default();
            let mut choices = row().gap(px(3.)).items_center();
            for opt in options {
                let text_label = if opt == chosen {
                    format!("• {opt}")
                } else {
                    opt.clone()
                };
                choices = choices.child(button(
                    w,
                    format!("inspector:cf:{}:{}:{opt}", instance_id, param.name),
                    text_label,
                    "doc.edit_custom_feature",
                    json!({ "id": instance_id, "params": { &param.name: opt } }),
                ));
            }
            col().gap(px(2.)).child(label).child(choices)
        }
        CustomFeatureParamKind::String
        | CustomFeatureParamKind::FaceSelector
        | CustomFeatureParamKind::EdgeSelector
        | CustomFeatureParamKind::BodyRef => {
            let raw = current.as_str().unwrap_or("");
            let val = if raw.is_empty() {
                "—".to_owned()
            } else {
                friendly_targets
                    .get(raw)
                    .cloned()
                    .unwrap_or_else(|| raw.to_owned())
            };
            row().gap(px(4.)).items_center().child(label).child(
                text(val)
                    .truncate()
                    .text_size(px(t.text_caption))
                    .text_color(crate::theme::nsh::dim),
            )
        }
    }
}

fn clamp_opt(value: f64, min: Option<f64>, max: Option<f64>) -> f64 {
    let mut v = value;
    if let Some(lo) = min {
        v = v.max(lo);
    }
    if let Some(hi) = max {
        v = v.min(hi);
    }
    v
}
