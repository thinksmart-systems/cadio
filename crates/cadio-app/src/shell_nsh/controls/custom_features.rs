//! Feature-tree folding and schema-driven Inspector forms for custom features.

use std::collections::BTreeMap;

use cadio_model::{CustomFeatureInstance, CustomFeatureParam, CustomFeatureParamKind};
use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::{Value, json};

use super::{Window, assembly_browser, button, col, pane, ribbon, row};

/// Render feature-tree rows inside `Bodies`, folding member records owned by a
/// [`CustomFeatureInstance`] into an expandable composite row.
pub(super) fn tree_entries(
    w: Window,
    rows: Vec<assembly_browser::FeatureRow>,
    expanded: Signal<Vec<String>>,
) -> View {
    let instances: Vec<CustomFeatureInstance> = w.read(|s| s.session().custom_features().to_vec());
    let t = w.colors();
    let mut rail = col()
        .w_full()
        .min_w(px(0.))
        .pl(px(5.))
        .border_l(px(1.))
        .border_color(crate::theme::nsh::border);

    let expanded_keys = expanded.get();

    let large_tree = rows.len() > 24;
    if instances.is_empty() {
        let mut visible_rows = Vec::new();
        let mut hidden_rows = Vec::new();
        let mut internal_operands = Vec::new();
        for row_item in rows {
            if row_item.internal_operand {
                internal_operands.push(row_item);
            } else if row_item.hidden && (large_tree || row_item.group_key.is_none()) {
                hidden_rows.push(row_item);
            } else {
                visible_rows.push(row_item);
            }
        }
        rail = append_visible_rows(w, rail, visible_rows, expanded, &expanded_keys);
        rail = append_collapsible_group(
            w,
            rail,
            hidden_rows,
            expanded,
            &expanded_keys,
            "hidden_definitions",
            "tree:hidden_definitions",
            "Hidden / Definitions",
        );
        rail = append_internal_operands(w, rail, internal_operands, expanded, &expanded_keys);
        return view()
            .w_full()
            .min_w(px(0.))
            .pl(px(14.))
            .pr(px(4.))
            .child(rail);
    }

    let mut owner_of: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, inst) in instances.iter().enumerate() {
        for member in &inst.member_records {
            owner_of.insert(member.clone(), idx);
        }
    }

    // Preserve rows owned by a custom feature so suppressing the instance keeps its
    // grouped header and unsuppress toggle visible in the tree.
    let mut visible_rows = Vec::new();
    let mut hidden_rows = Vec::new();
    let mut internal_operands = Vec::new();
    for row_item in rows {
        if owner_of.contains_key(&row_item.id) {
            visible_rows.push(row_item);
        } else if row_item.internal_operand {
            internal_operands.push(row_item);
        } else if row_item.hidden && (large_tree || row_item.group_key.is_none()) {
            hidden_rows.push(row_item);
        } else {
            visible_rows.push(row_item);
        }
    }

    let mut member_rows: Vec<Vec<assembly_browser::FeatureRow>> = vec![Vec::new(); instances.len()];
    let mut order: Vec<Entry> = Vec::new();
    let mut emitted = vec![false; instances.len()];

    for row_item in visible_rows {
        if let Some(&inst_idx) = owner_of.get(&row_item.id) {
            if !emitted[inst_idx] {
                emitted[inst_idx] = true;
                order.push(Entry::Custom(inst_idx));
            }
            member_rows[inst_idx].push(row_item);
        } else {
            order.push(Entry::Plain(row_item));
        }
    }

    for entry in order {
        match entry {
            Entry::Plain(feature) => {
                rail = rail.child(assembly_browser::feature(w, feature));
            }
            Entry::Custom(idx) => {
                let inst = &instances[idx];
                let members = std::mem::take(&mut member_rows[idx]);
                let expand_key = format!("cf:{}", inst.id);
                let is_open = expanded_keys.iter().any(|k| k == &expand_key);
                let select_target = members
                    .last()
                    .map(|m| m.id.clone())
                    .or_else(|| inst.member_records.last().cloned())
                    .unwrap_or_default();
                let is_selected = members.iter().any(|m| m.selected);
                let subtitle = if inst.suppressed {
                    format!(
                        "{} · {} ops · Suppressed",
                        inst.type_id,
                        inst.member_records.len()
                    )
                } else {
                    format!("{} · {} ops", inst.type_id, inst.member_records.len())
                };
                let toggle_key = expand_key.clone();
                let toggle_parts = use_button_parts(ButtonPartsConfig::new(
                    format!("cadio.tree:cf:toggle:{}", inst.id),
                    if is_open { "Collapse" } else { "Expand" },
                    move || {
                        let mut next = expanded.get_untracked();
                        if let Some(pos) = next.iter().position(|k| k == &toggle_key) {
                            next.remove(pos);
                        } else {
                            next.push(toggle_key.clone());
                        }
                        expanded.set(next);
                        Ok(())
                    },
                ));
                let toggle_btn = toggle_parts.bind_trigger(
                    row()
                        .w(px(18.))
                        .h(px(22.))
                        .justify_center()
                        .items_center()
                        .cursor(Cursor::Pointer)
                        .child(
                            text(if is_open { "▾" } else { "▸" })
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::dim),
                        ),
                );

                let select_target_run = select_target.clone();
                let select_parts = use_button_parts(ButtonPartsConfig::new(
                    format!("cadio.tree:cf:{}", inst.id),
                    inst.display_name.clone(),
                    move || {
                        let _ = w.run(
                            "select.entity",
                            json!({ "entity": select_target_run, "additive": false }),
                        );
                        Ok(())
                    },
                ));
                let select_btn = select_parts.bind_trigger(
                    row()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .h(px(22.))
                        .items_center()
                        .cursor(Cursor::Pointer)
                        .child(
                            text(inst.display_name.clone())
                                .truncate()
                                .text_size(px(t.text_body))
                                .text_color(crate::theme::nsh::foreground),
                        ),
                );

                let suppress_id = inst.id.clone();
                let next_suppressed = !inst.suppressed;
                let suppress_parts = use_button_parts(ButtonPartsConfig::new(
                    format!("cadio.tree:cf:suppress:{}", inst.id),
                    if inst.suppressed {
                        "Unsuppress custom feature"
                    } else {
                        "Suppress custom feature"
                    },
                    move || {
                        let _ = w.run(
                            "doc.set_custom_feature_suppressed",
                            json!({ "id": suppress_id, "suppressed": next_suppressed }),
                        );
                        Ok(())
                    },
                ));
                let suppress_btn = suppress_parts.bind_trigger(
                    row()
                        .w(px(20.))
                        .h(px(20.))
                        .flex_shrink_0()
                        .justify_center()
                        .items_center()
                        .rounded(px(t.radius_chip))
                        .cursor(Cursor::Pointer)
                        .child(
                            text(if inst.suppressed { "○" } else { "◉" })
                                .text_size(px(t.text_caption))
                                .text_color(if inst.suppressed {
                                    crate::theme::nsh::dim()
                                } else {
                                    crate::theme::nsh::foreground()
                                }),
                        ),
                );

                let header = pane(
                    w,
                    format!("tree:cf:row:{}", inst.id),
                    col()
                        .gap(px(1.))
                        .px(px(4.))
                        .py(px(3.))
                        .rounded(px(t.radius_chip))
                        .bg(if is_selected {
                            crate::theme::nsh::accent_soft()
                        } else {
                            crate::theme::nsh::card()
                        })
                        .child(
                            row()
                                .gap(px(3.))
                                .items_center()
                                .child(toggle_btn)
                                .child(ribbon::glyph(
                                    &t,
                                    crate::icons::CadioIcon::DisplayLayers,
                                    is_selected,
                                    12.,
                                ))
                                .child(select_btn)
                                .child(suppress_btn),
                        )
                        .child(
                            text(subtitle)
                                .truncate()
                                .pl(px(22.))
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::dim),
                        ),
                );
                rail = rail.child(header);

                if is_open {
                    let mut child_rail = col()
                        .w_full()
                        .min_w(px(0.))
                        .pl(px(5.))
                        .border_l(px(1.))
                        .border_color(crate::theme::nsh::border);
                    for member in members {
                        child_rail = child_rail.child(assembly_browser::feature(w, member));
                    }
                    rail = rail.child(view().w_full().min_w(px(0.)).pl(px(12.)).child(child_rail));
                }
            }
        }
    }
    rail = append_collapsible_group(
        w,
        rail,
        hidden_rows,
        expanded,
        &expanded_keys,
        "hidden_definitions",
        "tree:hidden_definitions",
        "Hidden / Definitions",
    );
    rail = append_internal_operands(w, rail, internal_operands, expanded, &expanded_keys);
    view()
        .w_full()
        .min_w(px(0.))
        .pl(px(14.))
        .pr(px(4.))
        .child(rail)
}

/// Order visible assembly occurrences first, and for large assemblies (>24 visible items)
/// group occurrences sharing a part definition into collapsible part folders.
fn append_visible_rows(
    w: Window,
    mut rail: View,
    visible_rows: Vec<assembly_browser::FeatureRow>,
    expanded: Signal<Vec<String>>,
    expanded_keys: &[String],
) -> View {
    let has_occurrences = visible_rows.iter().any(|r| r.group_key.is_some());
    if visible_rows.len() <= 24 || !has_occurrences {
        for feature in visible_rows {
            rail = rail.child(assembly_browser::feature(w, feature));
        }
        return rail;
    }

    let mut groups: Vec<(String, Vec<assembly_browser::FeatureRow>)> = Vec::new();
    let mut group_index: BTreeMap<String, usize> = BTreeMap::new();
    let mut standalone = Vec::new();
    for row_item in visible_rows {
        if let Some(key) = row_item.group_key.clone() {
            if let Some(&idx) = group_index.get(&key) {
                groups[idx].1.push(row_item);
            } else {
                let idx = groups.len();
                group_index.insert(key.clone(), idx);
                groups.push((key, vec![row_item]));
            }
        } else {
            standalone.push(row_item);
        }
    }

    let t = w.colors();
    for (group_name, mut members) in groups {
        if members.len() == 1 {
            rail = rail.child(assembly_browser::feature(w, members.remove(0)));
            continue;
        }
        let key = format!("group:{group_name}");
        let any_selected = members.iter().any(|m| m.selected);
        let is_open = any_selected || expanded_keys.iter().any(|k| k == &key);
        let toggle_key = key.clone();
        let toggle = use_button_parts(ButtonPartsConfig::new(
            format!("cadio.tree:group:{group_name}"),
            format!(
                "{} {group_name} ({})",
                if is_open { "Collapse" } else { "Expand" },
                members.len()
            ),
            move || {
                let mut next = expanded.get_untracked();
                if let Some(pos) = next.iter().position(|k| k == &toggle_key) {
                    next.remove(pos);
                } else {
                    next.push(toggle_key.clone());
                }
                expanded.set(next);
                Ok(())
            },
        ));
        let header = pane(
            w,
            format!("tree:group:{group_name}"),
            toggle.bind_trigger(
                row()
                    .w_full()
                    .min_w(px(0.))
                    .h(px(t.row_height))
                    .px(px(4.))
                    .gap(px(4.))
                    .items_center()
                    .rounded(px(t.radius_control))
                    .cursor(Cursor::Pointer)
                    .bg(if any_selected {
                        crate::theme::nsh::accent_soft()
                    } else {
                        crate::theme::nsh::card()
                    })
                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                    .child(
                        text(if is_open { "▾" } else { "▸" })
                            .text_size(px(t.text_micro))
                            .text_color(crate::theme::nsh::dim),
                    )
                    .child(
                        text(group_name)
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(t.text_ui))
                            .text_color(crate::theme::nsh::foreground),
                    )
                    .child(
                        text(format!("×{}", members.len()))
                            .flex_shrink_0()
                            .tabular_nums()
                            .text_size(px(t.text_micro))
                            .text_color(crate::theme::nsh::dim),
                    ),
            ),
        );
        rail = rail.child(header);
        if is_open {
            let mut child_rail = col()
                .w_full()
                .min_w(px(0.))
                .pl(px(5.))
                .border_l(px(1.))
                .border_color(crate::theme::nsh::border);
            for member in members {
                child_rail = child_rail.child(assembly_browser::feature(w, member));
            }
            rail = rail.child(view().w_full().min_w(px(0.)).pl(px(10.)).child(child_rail));
        }
    }
    for feature in standalone {
        rail = rail.child(assembly_browser::feature(w, feature));
    }
    rail
}

#[allow(clippy::too_many_arguments)]
fn append_collapsible_group(
    w: Window,
    mut rail: View,
    items: Vec<assembly_browser::FeatureRow>,
    expanded: Signal<Vec<String>>,
    expanded_keys: &[String],
    expand_key: &'static str,
    handle_name: &'static str,
    title: &'static str,
) -> View {
    if items.is_empty() {
        return rail;
    }
    let t = w.colors();
    let is_open = expanded_keys.iter().any(|k| k == expand_key);
    let toggle = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{handle_name}:toggle"),
        if is_open {
            format!("Hide {title}")
        } else {
            format!("Show {title}")
        },
        move || {
            let mut next = expanded.get_untracked();
            if let Some(pos) = next.iter().position(|k| k == expand_key) {
                next.remove(pos);
            } else {
                next.push(expand_key.to_owned());
            }
            expanded.set(next);
            Ok(())
        },
    ));
    let header = pane(
        w,
        handle_name,
        toggle.bind_trigger(
            row()
                .w_full()
                .min_w(px(0.))
                .h(px(22.))
                .px(px(4.))
                .gap(px(4.))
                .items_center()
                .cursor(Cursor::Pointer)
                .hover(|v| v.bg(crate::theme::nsh::secondary))
                .child(
                    text(if is_open { "▾" } else { "▸" })
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::dim),
                )
                .child(
                    text(format!("{title} ({})", items.len()))
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::dim),
                ),
        ),
    );
    rail = rail.child(header);
    if is_open {
        for feature in items {
            rail = rail.child(assembly_browser::feature(w, feature));
        }
    }
    rail
}

fn append_internal_operands(
    w: Window,
    rail: View,
    operands: Vec<assembly_browser::FeatureRow>,
    expanded: Signal<Vec<String>>,
    expanded_keys: &[String],
) -> View {
    append_collapsible_group(
        w,
        rail,
        operands,
        expanded,
        expanded_keys,
        "internal_operands",
        "tree:internal_operands",
        "Internal operands",
    )
}

enum Entry {
    Plain(assembly_browser::FeatureRow),
    Custom(usize),
}

/// Logical item count for the Model panel badge (folding custom feature members into 1 each).
pub(super) fn logical_item_count(s: &crate::shell_nsh::state::Workbench) -> usize {
    let doc = s.session();
    let instances = doc.custom_features();
    if instances.is_empty() {
        return doc.features().len();
    }
    let plain = doc
        .features()
        .iter()
        .filter(|f| {
            !instances
                .iter()
                .any(|inst| inst.member_records.iter().any(|m| m == &f.id))
        })
        .count();
    plain + instances.len()
}

/// Model-panel catalog allowing users to insert any registered custom feature in one click.
pub(super) fn insert_panel(w: Window) -> View {
    let schemas = computed(move || {
        w.command_context.get();
        w.read(|s| {
            let doc = s.session();
            let target = doc.selected_feature_id().map(str::to_owned).or_else(|| {
                doc.features()
                    .iter()
                    .rev()
                    .find(|f| !f.suppressed && f.body.is_some())
                    .map(|f| f.id.clone())
            });
            (doc.list_custom_feature_schemas(), target)
        })
    });
    let t = w.colors();
    view().child(dynamic(move || {
        let (list, target) = schemas.get();
        if list.is_empty() {
            return view();
        }
        let mut section = col()
            .mt(px(6.))
            .pt(px(6.))
            .gap(px(2.))
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                text("Custom Features")
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(crate::theme::nsh::dim)
                    .px(px(4.)),
            );
        for schema in list {
            let mut params = serde_json::Map::new();
            if let Some(ref target_id) = target
                && schema
                    .params
                    .iter()
                    .any(|p| p.name == "target" && p.kind == CustomFeatureParamKind::BodyRef)
            {
                params.insert("target".to_owned(), json!(target_id));
            }
            section = section.child(button(
                w,
                format!("tree:cf:add:{}", schema.type_id),
                format!("+ {}", schema.display_name),
                "doc.apply_custom_feature",
                json!({
                    "type_id": schema.type_id,
                    "params": Value::Object(params),
                }),
            ));
        }
        section
    }))
}

/// Auto-generated Inspector parameter form when the selected feature belongs to a
/// [`CustomFeatureInstance`].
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
