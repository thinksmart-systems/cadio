//! Inspector Appearance panel for studio finishes, triplanar engineering PBR materials,
//! per-body material overrides, and external PBR texture pack loading.

use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::json;

use super::{Window, col, input, pane, row, ui};

const STUDIO_MATERIALS: &[(&str, &str)] = &[
    ("clay", "Clay"),
    ("aluminum", "Aluminum"),
    ("slate", "Slate"),
    ("acrylic", "Acrylic"),
];

const ENGINEERING_PBR: &[(&str, &str)] = &[
    ("brushed_aluminum", "Brushed Al"),
    ("anodized_black", "Anodized"),
    ("carbon_fiber", "Carbon"),
    ("matte_abs", "Matte ABS"),
    ("knurled_steel", "Knurled"),
    ("rubber_grip", "Rubber"),
];

/// Collapsible `Appearance` section rendered inside the right Inspector dock.
pub(super) fn inspector_panel(w: Window) -> impl IntoElement {
    let open = signal(false);
    let pack_dir = signal(String::new());
    let pack_name = signal(String::new());
    let state = computed(move || {
        w.changed.get();
        w.read(|s| {
            let session = s.session();
            let view = session.view();
            let selected = session.selected_feature_id().map(str::to_owned);
            let global = view.material_name().to_owned();
            let entity_mats = session.entity_materials();
            let override_mat = selected
                .as_deref()
                .and_then(|id| entity_mats.get(id))
                .cloned();
            let unique_overrides: Vec<String> = entity_mats
                .values()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            let loaded_packs: Vec<String> = view.pbr_packs().keys().cloned().collect();
            (
                selected,
                global,
                override_mat,
                unique_overrides,
                loaded_packs,
            )
        })
    });

    dynamic(move || {
        let t = w.colors();
        let is_open = open.get();
        let (selected, global, override_mat, unique_overrides, loaded_packs) = state.get();
        let active_name = override_mat.as_deref().unwrap_or(&global).to_owned();
        let summary = match (&selected, &override_mat) {
            (Some(id), Some(mat)) => {
                let short = id.rsplit('/').next().unwrap_or(id);
                format!("{short}: {mat}")
            }
            (None, _) if unique_overrides.len() == 1 => unique_overrides[0].clone(),
            (None, _) if unique_overrides.len() > 1 => {
                format!("{} PBR", unique_overrides.len())
            }
            _ => global.clone(),
        };

        let chevron = if is_open { "▾" } else { "▸" };
        let toggle = use_button_parts(ButtonPartsConfig::new(
            "cadio.inspector.appearance.toggle",
            if is_open {
                "Collapse Appearance"
            } else {
                "Expand Appearance"
            },
            move || {
                open.update(|v| *v = !*v);
                Ok(())
            },
        ));
        let header = pane(
            w,
            "inspector:appearance:toggle",
            toggle.bind_trigger(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .px(px(6.))
                    .py(px(4.))
                    .bg(crate::theme::nsh::card)
                    .hover(|s| s.bg(crate::theme::nsh::secondary()))
                    .child(
                        row()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                text(chevron)
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::dim),
                            )
                            .child(
                                text("Appearance")
                                    .text_size(px(t.text_body))
                                    .text_color(crate::theme::nsh::foreground),
                            ),
                    )
                    .child(
                        text(summary)
                            .font_family("monospace")
                            .text_size(px(t.text_micro))
                            .text_color(crate::theme::nsh::dim),
                    ),
            ),
        );

        let mut container = col()
            .w_full()
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .bg(crate::theme::nsh::card)
            .child(header);

        if !is_open {
            return container;
        }

        let mut body = col()
            .w_full()
            .p(px(6.))
            .gap(px(6.))
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border);

        // Scope row: selected body vs global scene + Reset override button when active.
        let scope_label = match &selected {
            Some(id) => format!("Target: {id}"),
            None => "Target: All bodies".to_owned(),
        };
        let mut scope_row = row().w_full().items_center().justify_between().child(
            text(scope_label)
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::dim),
        );
        if let Some(ref entity_id) = selected
            && override_mat.is_some()
        {
            scope_row = scope_row.child(ui::command_button(
                w,
                "inspector:material:reset",
                "Reset",
                "view.material",
                json!({ "material": "default", "entity": entity_id }),
                ui::ButtonVariant::Quiet,
            ));
        }
        body = body.child(scope_row);

        let chip = |key: &str, label: &str| {
            let is_active = active_name == key;
            let params = match &selected {
                Some(id) => json!({ "material": key, "entity": id }),
                None => json!({ "material": key }),
            };
            ui::command_button(
                w,
                format!("inspector:material:{key}"),
                label,
                "view.material",
                params,
                if is_active {
                    ui::ButtonVariant::Accent
                } else {
                    ui::ButtonVariant::Outline
                },
            )
        };

        // Classic studio finishes
        let mut studio_row = row().flex_wrap().gap(px(4.));
        for &(key, label) in STUDIO_MATERIALS {
            studio_row = studio_row.child(chip(key, label));
        }
        body = body
            .child(
                text("Studio")
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::dim),
            )
            .child(studio_row);

        // Built-in procedural triplanar engineering PBR finishes
        let mut pbr_row = row().flex_wrap().gap(px(4.));
        for &(key, label) in ENGINEERING_PBR {
            pbr_row = pbr_row.child(chip(key, label));
        }
        body = body
            .child(
                text("Engineering PBR")
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::dim),
            )
            .child(pbr_row);

        // Loaded external PBR packs (if any)
        if !loaded_packs.is_empty() {
            let mut ext_row = row().flex_wrap().gap(px(4.));
            for pack_key in &loaded_packs {
                ext_row = ext_row.child(chip(pack_key, pack_key));
            }
            body = body
                .child(
                    text("Loaded Packs")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::dim),
                )
                .child(ext_row);
        }

        // External PBR texture pack folder loader (Comfy Tatami / Poly Haven / AmbientCG)
        let dir_input = input()
            .test_id("cadio.inspector:material:pack_dir")
            .value(pack_dir.get())
            .placeholder("PBR pack folder path")
            .font_family("monospace")
            .text_size(px(t.text_micro))
            .px(px(6.))
            .py(px(4.))
            .w_full()
            .border_1()
            .border_color(crate::theme::nsh::border)
            .bg(crate::theme::nsh::background)
            .text_color(crate::theme::nsh::foreground)
            .on_change(move |value: &str| pack_dir.set(value.to_owned()));

        let name_input = input()
            .test_id("cadio.inspector:material:pack_name")
            .value(pack_name.get())
            .placeholder("Pack name (optional)")
            .font_family("monospace")
            .text_size(px(t.text_micro))
            .px(px(6.))
            .py(px(4.))
            .flex_1()
            .min_w_0()
            .border_1()
            .border_color(crate::theme::nsh::border)
            .bg(crate::theme::nsh::background)
            .text_color(crate::theme::nsh::foreground)
            .on_change(move |value: &str| pack_name.set(value.to_owned()));

        let selected_for_load = selected.clone();
        let load_btn = use_button_parts(ButtonPartsConfig::new(
            "cadio.inspector.material.load_pack",
            "Load PBR pack",
            move || {
                let dir_val = pack_dir.get().trim().to_owned();
                if dir_val.is_empty() {
                    return Ok(());
                }
                let name_val = pack_name.get().trim().to_owned();
                let mut params = json!({
                    "material": name_val,
                    "pack_dir": dir_val,
                });
                if let Some(ref entity_id) = selected_for_load {
                    params["entity"] = json!(entity_id);
                }
                let _ = w.run("view.material", params);
                Ok(())
            },
        ));
        let load_action = pane(
            w,
            "inspector:material:load_pack",
            load_btn.bind_trigger(
                row()
                    .h(px(24.))
                    .px(px(8.))
                    .items_center()
                    .justify_center()
                    .bg(crate::theme::nsh::secondary)
                    .hover(|s| s.bg(crate::theme::nsh::pressed()))
                    .child(
                        text("Load")
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::foreground),
                    ),
            ),
        );

        body = body
            .child(
                text("External PBR Folder")
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::dim),
            )
            .child(dir_input)
            .child(
                row()
                    .w_full()
                    .gap(px(4.))
                    .items_center()
                    .child(name_input)
                    .child(load_action),
            );

        container = container.child(body);
        container
    })
}
