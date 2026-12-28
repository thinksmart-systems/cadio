//! Compact Swiss Material swatch popover anchored beside the Body Adaptive Context Rail.
//!
//! Replaces the Pro Inspector Appearance form in Focus Mode with a 1-click swatch grid whose
//! preview colours derive directly from `crate::gpu::MaterialPreset::studio_uniforms()`.

use nsh_core::{
    PointerEvents,
    element::{KeyOptions, on_key_with},
    keymap::When,
    prelude::*,
};
use nsh_ui_sdk::{
    ButtonPartsConfig, PopoverParts, PopoverPartsConfig, use_button_parts, use_popover_parts,
};
use serde_json::json;

use super::{
    controls::{Window, named, pane},
    state::Workbench,
};

const POPOVER_WIDTH: f32 = 224.0;

const STUDIO_SWATCHES: &[(&str, &str)] = &[
    ("clay", "Clay"),
    ("aluminum", "Aluminum"),
    ("slate", "Slate"),
    ("acrylic", "Acrylic"),
];

const ENGINEERING_SWATCHES: &[(&str, &str)] = &[
    ("brushed_aluminum", "Brushed Al"),
    ("anodized_black", "Anodized"),
    ("anodized_red", "Anod. Red"),
    ("anodized_cobalt", "Cobalt"),
    ("polished_brass", "Brass"),
    ("copper", "Copper"),
    ("carbon_fiber", "Carbon"),
    ("matte_abs", "Matte ABS"),
    ("knurled_steel", "Knurled"),
    ("rubber_grip", "Rubber"),
];

#[derive(Clone, PartialEq)]
struct MaterialSnapshot {
    entity_id: String,
    entity_label: String,
    active_material: String,
    has_override: bool,
    loaded_packs: Vec<String>,
    vp_w: f32,
    vp_h: f32,
    dark: bool,
}

fn linear_to_srgb(c: f32) -> f32 {
    let clamped = c.clamp(0.0, 1.0);
    if clamped <= 0.003_130_8 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    }
}

/// Convert a GPU PBR material preset's linear base colour into an sRGB swatch `Rgba`
/// without introducing hardcoded colour literals outside `theme.rs`.
pub(super) fn swatch_rgba(material: &str, fallback: nsh_core::Rgba) -> nsh_core::Rgba {
    let Some(preset) = crate::gpu::MaterialPreset::parse(material) else {
        return fallback;
    };
    let ([r, g, b, _], _) = preset.studio_uniforms();
    nsh_core::Rgba {
        r: linear_to_srgb(r),
        g: linear_to_srgb(g),
        b: linear_to_srgb(b),
        a: 1.0,
    }
}

/// Resolve the active material key for the currently selected single Body.
pub(super) fn selected_body_material(wb: &Workbench) -> Option<(String, String, bool)> {
    let session = wb.session();
    let picks = session.view().selection().picks();
    if picks.is_empty()
        || !picks
            .iter()
            .all(|p| p.kind == cadio_viewer::PickKind::Entity)
    {
        return None;
    }
    let ids = session.selected_feature_ids();
    let [id] = ids.as_slice() else {
        return None;
    };
    let feature = session.document_feature(id)?;
    feature.body.as_ref()?;
    let entity_override = session.entity_materials().get(id).cloned();
    let active = entity_override
        .clone()
        .unwrap_or_else(|| session.view().material_name().to_owned());
    Some((id.clone(), active, entity_override.is_some()))
}

fn conflicting_overlay_open(wb: &Workbench) -> bool {
    !wb.focus_mode()
        || wb.start
        || wb.sketch_open()
        || wb.drawing().is_open()
        || wb.previewed_task().is_some()
        || wb.session().pending().is_some()
        || wb.task.is_some()
        || wb.typed.active().is_some()
        || wb.panels().measure
        || wb.palette
        || wb.switcher
        || wb.picker
        || wb.share_open
        || wb.ribbon_menu.is_some()
        || wb.quit_dialog
        || wb.closing_tab().is_some()
        || wb.menu.is_some()
        || wb.agent_bar_expanded()
        || wb.focus_parts_open()
        || wb.focus_history_open()
        || wb.focus_parameters_open()
        || selected_body_material(wb).is_none()
}

/// Register the `cadio.focus:material_popover` controller and lifecycle auto-close effect.
pub(super) fn use_material_popover(w: Window, open: Signal<bool>) -> PopoverParts {
    let target_entity: Signal<Option<String>> = signal(None);

    effect(move || {
        w.changed.get();
        if open.get_untracked() {
            let expected = target_entity.get_untracked();
            let should_close = w.read(|s| {
                let current = selected_body_material(s).map(|(id, _, _)| id);
                conflicting_overlay_open(s) || current != expected || s.status == "ui.escape"
            });
            if should_close {
                let _ = open.try_set(false);
                let _ = target_entity.try_set(None);
            }
        }
    });

    use_popover_parts(
        PopoverPartsConfig::new(
            "cadio.focus:material_popover",
            "Material",
            move || open.try_get().unwrap_or(false),
            move |next| {
                if next {
                    let current = w.read(|s| {
                        (!conflicting_overlay_open(s))
                            .then(|| selected_body_material(s).map(|(id, _, _)| id))
                            .flatten()
                    });
                    let Some(entity_id) = current else {
                        let _ = open.try_set(false);
                        let _ = target_entity.try_set(None);
                        return Err("material popover unavailable".to_owned());
                    };
                    let _ = target_entity.try_set(Some(entity_id));
                    w.workbench_event(|s| {
                        if s.status == "ui.escape" {
                            s.status.clear();
                        }
                        Ok(())
                    });
                } else {
                    let _ = target_entity.try_set(None);
                }
                if open.try_set(next) {
                    Ok(())
                } else {
                    Err("material popover signal disposed".to_owned())
                }
            },
        )
        .close_on_escape(true)
        .close_on_outside_click(true)
        .disabled_fn(move || w.read(conflicting_overlay_open)),
    )
}

/// Body Adaptive Context Rail trigger button for `Material` with a live `10×10` swatch preview.
pub(super) fn rail_trigger_button(
    w: Window,
    open: Signal<bool>,
    popover: PopoverParts,
    enabled: bool,
) -> View {
    let t = w.colors();
    let fallback = color!(t, body_face);
    let swatch = computed(move || {
        w.changed.get();
        let mat = w.read(|s| {
            selected_body_material(s)
                .map(|(_, active, _)| active)
                .unwrap_or_default()
        });
        swatch_rgba(&mat, fallback)
    });
    let toggle = popover.clone();
    let parts = use_button_parts(
        ButtonPartsConfig::new("cadio.focus:rail:material", "Material", move || {
            if !enabled {
                return Err("material unavailable".into());
            }
            toggle.toggle()
        })
        .disabled_fn(move || !enabled),
    );
    let item = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(26.))
        .pl(px(8.))
        .pr(px(10.))
        .border_l(px(2.))
        .border_color(move || {
            if open.get() {
                crate::theme::nsh::accent()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .bg(move || {
            if open.get() {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            v.bg(move || {
                if !enabled {
                    AdaptiveColor::TRANSPARENT
                } else if open.get() {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        })
        .opacity(if enabled { 1.0_f32 } else { 0.55_f32 })
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .child(
            text("Material")
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::NORMAL)
                .text_color(move || {
                    if open.get() {
                        crate::theme::nsh::accent_ink()
                    } else if enabled {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::dim()
                    }
                }),
        )
        .child(
            view()
                .w(px(10.))
                .h(px(10.))
                .flex_shrink_0()
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(move || swatch.get()),
        );
    named(
        w,
        "focus:rail:material".to_owned(),
        None,
        None,
        parts.bind_trigger(item),
    )
}

pub(super) fn backdrop_overlay(
    w: Window,
    open: Signal<bool>,
    popover: PopoverParts,
) -> impl IntoElement {
    dynamic(move || {
        w.changed.get();
        if !open.get() || w.read(conflicting_overlay_open) {
            return view().pointer_events(PointerEvents::None);
        }
        pane(
            w,
            "focus:material:backdrop",
            popover.bind_backdrop(
                view()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .w_full()
                    .h_full()
                    .z_index(29)
                    .pointer_events(PointerEvents::Auto),
            ),
        )
    })
}

fn swatch_tile(w: Window, key: String, label: String, entity_id: String, active: bool) -> View {
    let t = w.colors();
    let fallback = color!(t, body_face);
    let swatch_color = swatch_rgba(&key, fallback);
    let handle_name = format!("focus:material:{key}");
    let params = json!({ "material": key, "entity": entity_id });
    let run_params = params.clone();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{handle_name}"),
        label.clone(),
        move || w.run("view.material", run_params.clone()),
    ));
    let mut tile = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .flex_1()
        .min_w_0()
        .h(px(26.))
        .px(px(6.))
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .border(px(1.))
        .border_color(move || {
            if active {
                crate::theme::nsh::accent()
            } else {
                crate::theme::nsh::border()
            }
        })
        .bg(move || {
            if active {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            v.bg(move || {
                if active {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        })
        .cursor(Cursor::Pointer)
        .child(
            view()
                .w(px(11.))
                .h(px(11.))
                .flex_shrink_0()
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(swatch_color),
        )
        .child(
            text(label)
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(t.text_micro))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(move || {
                    if active {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    if active {
        tile = tile.child(
            text("✓")
                .flex_shrink_0()
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::accent_ink),
        );
    }
    named(
        w,
        handle_name,
        Some("view.material".to_owned()),
        Some(params),
        parts.bind_trigger(tile),
    )
}

fn swatch_grid(w: Window, items: &[(&str, &str)], entity_id: &str, active_material: &str) -> View {
    let mut grid = view().flex().flex_col().gap(px(4.)).w_full();
    for pair in items.chunks(2) {
        let mut r = view().flex().flex_row().items_center().gap(px(4.)).w_full();
        for &(key, label) in pair {
            r = r.child(swatch_tile(
                w,
                key.to_owned(),
                label.to_owned(),
                entity_id.to_owned(),
                active_material == key,
            ));
        }
        if pair.len() < 2 {
            r = r.child(view().flex_1());
        }
        grid = grid.child(r);
    }
    grid
}

pub(super) fn popover_card(
    w: Window,
    open: Signal<bool>,
    popover: PopoverParts,
) -> impl IntoElement {
    let snapshot = computed(move || {
        w.changed.get();
        if !open.get() {
            return None;
        }
        w.read(|s| {
            if conflicting_overlay_open(s) {
                return None;
            }
            let (entity_id, active_material, has_override) = selected_body_material(s)?;
            let session = s.session();
            let raw_name = session
                .document_feature(&entity_id)
                .map(|f| f.name.as_str())
                .unwrap_or(&entity_id);
            let entity_label = super::adaptive_rail::short_body_name(raw_name, &entity_id);
            let loaded_packs: Vec<String> = session.view().pbr_packs().keys().cloned().collect();
            let vp = session.view().viewport();
            Some(MaterialSnapshot {
                entity_id,
                entity_label,
                active_material,
                has_override,
                loaded_packs,
                vp_w: vp.width.round(),
                vp_h: vp.height.round(),
                dark: s.dark,
            })
        })
    });

    dynamic(move || {
        let Some(snap) = snapshot.get() else {
            return view().pointer_events(PointerEvents::None);
        };
        let t = w.colors();

        // Escape dismisses ONLY the Material popover while preserving the selected body.
        on_key_with(
            "escape",
            KeyOptions {
                when: When::Always,
                ..Default::default()
            },
            move |_| {
                if open.get_untracked() && !w.read(conflicting_overlay_open) {
                    let _ = open.try_set(false);
                }
            },
        );

        let est_h = if snap.loaded_packs.is_empty() {
            284.0_f32
        } else {
            336.0_f32
        };
        let max_h = if snap.vp_h > 48.0 {
            (snap.vp_h - 32.0).max(140.0)
        } else {
            est_h
        };
        let card_w = if snap.vp_w > 64.0 {
            POPOVER_WIDTH.min((snap.vp_w - 32.0).max(172.0))
        } else {
            POPOVER_WIDTH
        };

        let (left_px, top_px) = w.read(|s| {
            let app_bar_h = t.app_bar_height;
            let rail_rect = s.handles.get("focus:adaptive_rail");
            let desired_x = rail_rect
                .map(|h| h.x + h.width + 8.0)
                .unwrap_or(16.0 + 136.0 + 8.0);
            let max_x = if snap.vp_w > card_w + 16.0 {
                snap.vp_w - card_w - 8.0
            } else {
                8.0
            };
            let clamped_x = desired_x.clamp(8.0, max_x);

            let desired_y = rail_rect
                .map(|h| (h.y - app_bar_h).max(12.0))
                .unwrap_or_else(|| ((snap.vp_h - est_h.min(max_h)) * 0.5).max(12.0));
            let max_y = (snap.vp_h - est_h.min(max_h) - 16.0).max(12.0);
            (clamped_x, desired_y.clamp(12.0, max_y))
        });

        let close_parts = use_button_parts(ButtonPartsConfig::new(
            "cadio.focus:material:close",
            "Close material",
            move || {
                let _ = open.try_set(false);
                Ok(())
            },
        ));
        let close_btn = named(
            w,
            "focus:material:close".to_owned(),
            None,
            None,
            close_parts.bind_trigger(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .w(px(18.))
                    .h(px(18.))
                    .flex_shrink_0()
                    .cursor(Cursor::Pointer)
                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                    .child(super::focus::focus_icon(
                        crate::icons::FocusIcon::Close,
                        t.dim,
                        11.,
                    )),
            ),
        );

        let mut header_right = view()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .flex_shrink_0();
        if snap.has_override {
            let reset_params = json!({ "material": "default", "entity": snap.entity_id });
            let run_reset = reset_params.clone();
            let reset_parts = use_button_parts(ButtonPartsConfig::new(
                "cadio.focus:material:reset",
                "Reset material",
                move || w.run("view.material", run_reset.clone()),
            ));
            header_right = header_right.child(named(
                w,
                "focus:material:reset".to_owned(),
                Some("view.material".to_owned()),
                Some(reset_params),
                reset_parts.bind_trigger(
                    view()
                        .h(px(18.))
                        .px(px(5.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .cursor(Cursor::Pointer)
                        .border(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .hover(|v| v.bg(crate::theme::nsh::secondary))
                        .child(
                            text("Reset")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::dim),
                        ),
                ),
            ));
        }
        header_right = header_right.child(close_btn);

        let header = view()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .px(px(10.))
            .py(px(6.))
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        text("Material")
                            .flex_shrink_0()
                            .text_size(px(t.text_caption))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(crate::theme::nsh::foreground),
                    )
                    .child(
                        text(snap.entity_label.clone())
                            .truncate()
                            .min_w_0()
                            .font_family("monospace")
                            .text_size(px(t.text_micro))
                            .text_color(crate::theme::nsh::muted_foreground),
                    ),
            )
            .child(header_right);

        let section_heading = |title: &'static str| {
            text(title)
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::muted_foreground)
        };

        let mut content = view()
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(section_heading("Studio"))
            .child(swatch_grid(
                w,
                STUDIO_SWATCHES,
                &snap.entity_id,
                &snap.active_material,
            ))
            .child(view().w_full().h(px(1.)).bg(crate::theme::nsh::border))
            .child(section_heading("Engineering"))
            .child(swatch_grid(
                w,
                ENGINEERING_SWATCHES,
                &snap.entity_id,
                &snap.active_material,
            ));

        if !snap.loaded_packs.is_empty() {
            let mut packs_grid = view().flex().flex_col().gap(px(4.)).w_full();
            for pair in snap.loaded_packs.chunks(2) {
                let mut r = view().flex().flex_row().items_center().gap(px(4.)).w_full();
                for pack in pair {
                    r = r.child(swatch_tile(
                        w,
                        pack.clone(),
                        pack.clone(),
                        snap.entity_id.clone(),
                        snap.active_material == *pack,
                    ));
                }
                if pair.len() < 2 {
                    r = r.child(view().flex_1());
                }
                packs_grid = packs_grid.child(r);
            }
            content = content
                .child(view().w_full().h(px(1.)).bg(crate::theme::nsh::border))
                .child(section_heading("Packs"))
                .child(packs_grid);
        }

        let card = view()
            .flex()
            .flex_col()
            .w(px(card_w))
            .max_h(px(max_h))
            .overflow_hidden()
            .rounded(ely_nsh_base::tokens::radius::NONE)
            .border(px(1.))
            .border_color(crate::theme::nsh::border)
            .bg(crate::theme::nsh::card)
            .pointer_events(PointerEvents::Auto)
            .child(header)
            .child(
                scroll()
                    .max_h(px((max_h - 32.0).max(96.0)))
                    .min_h(px(0.))
                    .child(content),
            );

        view()
            .absolute()
            .left(px(left_px))
            .top(px(top_px))
            .z_index(31)
            .pointer_events(PointerEvents::Auto)
            .child(pane(
                w,
                "focus:material_popover",
                popover.bind_content(card),
            ))
    })
}
