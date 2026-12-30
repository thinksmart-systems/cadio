//! Focus Mode creation surfaces:
//! - Collapsed `32×32` `+` trigger button anchored on the mid-left edge (`left: 16px`,
//!   vertically centered) when nothing is selected, keeping the top-center viewport bar pure;
//! - Anchored floating Swiss Create popover opening cleanly to the right of `+` (`Sketch`,
//!   `Box`, `Cylinder`, whisper hairline divider, `Import STEP`, plus a quiet collapsible
//!   `More shapes ▸` disclosure exposing only true creation commands);
//! - Quiet horizontal empty-document starter strip floating above the resting Agent Bar when
//!   the active document has 0 solid bodies.

use cadio_model::CustomFeatureParamKind;
use nsh_core::{PointerEvents, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, PopoverPartsConfig, use_button_parts, use_popover_parts};
use serde_json::{Value, json};

use crate::plugins::PackageRuntime;

use super::controls::{Window, named, pane};
use super::state::Workbench;

#[derive(Clone)]
struct CreateAction {
    key: &'static str,
    label: &'static str,
    shortcut: &'static str,
    command: &'static str,
    params: Value,
    enabled: bool,
    divider_before: bool,
}

#[derive(Clone)]
struct CustomFeatureCreateAction {
    type_id: String,
    label: String,
    runtime_badge: &'static str,
    enabled: bool,
}

fn create_actions(wb: &Workbench) -> Vec<CreateAction> {
    let sketch_params = json!({});
    let box_params = json!({"command": "doc.create_body"});
    let cyl_params = json!({"command": "doc.create_cylinder"});
    let step_params = json!({"command": "doc.import_step"});
    vec![
        CreateAction {
            key: "sketch",
            label: "Sketch",
            shortcut: "S",
            command: "sketch.begin",
            params: sketch_params.clone(),
            enabled: wb.control_available("sketch.begin", Some(&sketch_params)),
            divider_before: false,
        },
        CreateAction {
            key: "box",
            label: "Box",
            shortcut: "",
            command: "ui.task",
            params: box_params.clone(),
            enabled: wb.control_available("ui.task", Some(&box_params)),
            divider_before: false,
        },
        CreateAction {
            key: "cylinder",
            label: "Cylinder",
            shortcut: "",
            command: "ui.task",
            params: cyl_params.clone(),
            enabled: wb.control_available("ui.task", Some(&cyl_params)),
            divider_before: false,
        },
        CreateAction {
            key: "import_step",
            label: "Import STEP",
            shortcut: "",
            command: "ui.task",
            params: step_params.clone(),
            enabled: wb.control_available("ui.task", Some(&step_params)),
            divider_before: true,
        },
    ]
}

fn default_solid_body_id(wb: &Workbench) -> Option<String> {
    wb.session()
        .computed_features()
        .iter()
        .rev()
        .find(|f| f.body.is_some() && !f.suppressed)
        .map(|f| f.id.clone())
}

fn more_shape_actions(wb: &Workbench) -> Vec<CreateAction> {
    let occurrence_params = match default_solid_body_id(wb) {
        Some(id) => json!({"command": "doc.occurrence", "params": {"definition": id}}),
        None => json!({"command": "doc.occurrence"}),
    };
    let entries: [(&str, &str, &str, Value, bool); 7] = [
        (
            "slot",
            "Slot",
            "ui.task",
            json!({"command": "doc.create_slot"}),
            false,
        ),
        (
            "revolve",
            "Revolve",
            "ui.task",
            json!({"command": "doc.revolve"}),
            false,
        ),
        (
            "sweep",
            "Sweep",
            "ui.task",
            json!({"command": "doc.sweep"}),
            false,
        ),
        ("loft", "Loft", "ui.begin_loft", json!({}), false),
        (
            "extrude_to_limit",
            "Extrude to limit",
            "ui.task",
            json!({"command": "doc.extrude_to_limit"}),
            false,
        ),
        (
            "datum_plane",
            "Datum Plane",
            "ui.task",
            json!({"command": "doc.create_datum_plane"}),
            true,
        ),
        (
            "occurrence",
            "Occurrence",
            "ui.task",
            occurrence_params,
            false,
        ),
    ];
    entries
        .into_iter()
        .map(
            |(key, label, command, params, divider_before)| CreateAction {
                key,
                label,
                shortcut: "",
                command,
                enabled: wb.control_available(command, Some(&params)),
                params,
                divider_before,
            },
        )
        .collect()
}

fn custom_feature_actions(wb: &Workbench) -> Vec<CustomFeatureCreateAction> {
    let session = wb.session();
    let mut items: Vec<(u8, String, CustomFeatureCreateAction)> = session
        .list_custom_feature_schemas()
        .into_iter()
        .filter(|schema| {
            // Standalone custom features can be inserted with one click on an empty document.
            !schema.params.iter().any(|p| {
                p.kind == CustomFeatureParamKind::BodyRef
                    && p.default.as_str().unwrap_or_default().is_empty()
                    && !p.label.to_ascii_lowercase().contains("optional")
            })
        })
        .map(|schema| {
            let runtime = session
                .custom_feature_runtime(&schema.type_id)
                .unwrap_or(PackageRuntime::Builtin);
            let order = match runtime {
                PackageRuntime::Dsl => 0,
                PackageRuntime::Wasm => 1,
                PackageRuntime::Builtin => 2,
            };
            let params = json!({"type_id": schema.type_id, "params": {}});
            let enabled = wb.control_available("doc.apply_custom_feature", Some(&params));
            let sort_key = schema.display_name.clone();
            (
                order,
                sort_key,
                CustomFeatureCreateAction {
                    type_id: schema.type_id,
                    label: schema.display_name,
                    runtime_badge: runtime.badge(),
                    enabled,
                },
            )
        })
        .collect();
    items.sort_by(|a, b| (a.0, &a.1, &a.2.type_id).cmp(&(b.0, &b.1, &b.2.type_id)));
    items.into_iter().map(|(_, _, action)| action).collect()
}

/// Whether the active document currently contains at least one non-suppressed solid body feature.
pub(in crate::shell_nsh) fn has_solid_bodies(wb: &Workbench) -> bool {
    wb.session()
        .features()
        .iter()
        .any(|f| f.geometry && f.datum.is_none() && !f.suppressed)
}

/// Whether the mid-left collapsed `+` Create trigger should render in Focus Mode.
pub(in crate::shell_nsh) fn show_left_trigger(wb: &Workbench) -> bool {
    wb.can_open_focus_create()
}

/// Whether the quiet bottom empty-document starter strip should render in Focus Mode.
pub(in crate::shell_nsh) fn show_empty_doc_starter(wb: &Workbench) -> bool {
    if !wb.can_open_focus_create()
        || wb.focus_create_open()
        || wb.switcher
        || wb.share_open
        || wb.ribbon_menu.is_some()
        || wb.mate_preview.is_some()
        || wb.agent_bar_expanded()
        || wb.pin_mode()
        || wb.active_pin_target().is_some()
        || wb.review().pending.is_some()
        || wb.refusal_card().is_some()
    {
        return false;
    }
    !has_solid_bodies(wb)
}

/// Compact `32×32` quiet `+` Create button anchored on the mid-left edge when nothing is selected.
pub(super) fn left_trigger(w: Window) -> View {
    let t = w.colors();
    let open = computed(move || {
        w.changed.get();
        w.read(Workbench::focus_create_open)
    });
    let icon_state = computed(move || {
        w.changed.get();
        w.read(|s| (s.focus_create_open(), s.dark))
    });
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:create_trigger",
        "Create",
        move || {
            w.workbench_event(|s| {
                s.workspace_action("focus:create_trigger");
                Ok(())
            });
            Ok(())
        },
    ));
    named(
        w,
        "focus:create_trigger".to_owned(),
        Some("system.press".to_owned()),
        Some(json!({"name": "focus:create_trigger"})),
        parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(32.))
                .h(px(32.))
                .flex_shrink_0()
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .pointer_events(PointerEvents::Auto)
                .cursor(Cursor::Pointer)
                .tooltip(super::controls::tooltip_text(t, "Create".to_owned()))
                .bg(move || {
                    if open.get() {
                        crate::theme::nsh::accent_soft()
                    } else {
                        crate::theme::nsh::card()
                    }
                })
                .hover(move |v| {
                    v.bg(move || {
                        if open.get() {
                            crate::theme::nsh::accent_soft()
                        } else {
                            crate::theme::nsh::secondary()
                        }
                    })
                })
                .active(|v| v.bg(crate::theme::nsh::pressed))
                .child(dynamic(move || {
                    let (is_open, dark) = icon_state.get();
                    let colors = crate::theme::tokens(dark);
                    let ink = if is_open {
                        colors.accent_ink
                    } else {
                        colors.ink
                    };
                    super::focus::focus_icon(crate::icons::FocusIcon::Plus, ink, 16.)
                })),
        ),
    )
}

fn popover_row(w: Window, action: CreateAction, more_open: Signal<bool>, compact: bool) -> View {
    let t = w.colors();
    let name = format!("focus:create:{}", action.key);
    let command = action.command;
    let params = action.params.clone();
    let enabled = action.enabled;
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{name}"), action.label, {
            let params = params.clone();
            move || {
                if !enabled {
                    return Err("action unavailable".into());
                }
                let _ = more_open.try_set(false);
                w.workbench_event(|s| {
                    s.focus_create = false;
                    Ok(())
                });
                w.run(command, params.clone())
            }
        })
        .disabled_fn(move || !enabled),
    );
    let mut row = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(if compact { 25. } else { 28. }))
        .px(px(10.))
        .bg(AdaptiveColor::TRANSPARENT)
        .hover(move |v| {
            if enabled {
                v.bg(crate::theme::nsh::secondary)
            } else {
                v
            }
        })
        .active(move |v| {
            if enabled {
                v.bg(crate::theme::nsh::pressed)
            } else {
                v
            }
        })
        .opacity(if enabled { 1.0_f32 } else { 0.5_f32 })
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .child(
            text(action.label)
                .truncate()
                .min_w_0()
                .text_size(px(t.text_caption))
                .font_weight(if compact {
                    FontWeight::NORMAL
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(move || {
                    if enabled {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::dim()
                    }
                }),
        );
    if !action.shortcut.is_empty() {
        row = row.child(
            text(action.shortcut)
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    }
    named(
        w,
        name,
        Some(command.to_owned()),
        Some(params),
        parts.bind_trigger(row),
    )
}

fn custom_feature_row(
    w: Window,
    action: CustomFeatureCreateAction,
    more_open: Signal<bool>,
) -> View {
    let t = w.colors();
    let name = format!("focus:create:cf:{}", action.type_id);
    let params = json!({"type_id": action.type_id, "params": {}});
    let enabled = action.enabled;
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{name}"), action.label.clone(), {
            let params = params.clone();
            move || {
                if !enabled {
                    return Err("action unavailable".into());
                }
                let _ = more_open.try_set(false);
                w.workbench_event(|s| {
                    s.focus_create = false;
                    Ok(())
                });
                w.run("doc.apply_custom_feature", params.clone())?;
                w.workbench_event(|s| {
                    if let Some(inst_id) =
                        s.session().custom_features().last().map(|c| c.id.clone())
                        && let Some(primary) = s.session().custom_feature_primary_output(&inst_id)
                        && let Some(pick) = s.session().pick_entity(&primary)
                    {
                        s.session_mut().view_mut().selection_mut().hover(Some(pick));
                        s.session_mut().view_mut().selection_mut().click(false);
                    }
                    s.open_focus_custom_feature_params();
                    Ok(())
                });
                Ok(())
            }
        })
        .disabled_fn(move || !enabled),
    );
    let row = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .w_full()
        .h(px(26.))
        .px(px(10.))
        .bg(AdaptiveColor::TRANSPARENT)
        .hover(move |v| {
            if enabled {
                v.bg(crate::theme::nsh::secondary)
            } else {
                v
            }
        })
        .active(move |v| {
            if enabled {
                v.bg(crate::theme::nsh::pressed)
            } else {
                v
            }
        })
        .opacity(if enabled { 1.0_f32 } else { 0.5_f32 })
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .child(
            text(action.label)
                .truncate()
                .min_w_0()
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if enabled {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::dim()
                    }
                }),
        )
        .child(
            text(action.runtime_badge)
                .flex_shrink_0()
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    named(
        w,
        name,
        Some("doc.apply_custom_feature".to_owned()),
        Some(params),
        parts.bind_trigger(row),
    )
}

fn chevron_icon(expanded: bool, color: crate::theme::Rgba) -> View {
    let markup = if expanded {
        crate::icons::FocusIcon::ChevronDown.markup(color)
    } else {
        crate::icons::CadioIcon::ChevronRight
            .svg()
            .replace("currentColor", &crate::theme::rgba_hex(color))
    };
    view()
        .w(px(11.))
        .h(px(11.))
        .flex_shrink_0()
        .pointer_events(PointerEvents::None)
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(&markup))
                .w_full()
                .h_full(),
        )
}

fn more_toggle_row(w: Window, more_open: Signal<bool>, expanded: bool) -> View {
    let t = w.colors();
    let label = "More shapes";
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:create:more_toggle",
        label,
        move || {
            more_open.update(|v| *v = !*v);
            Ok(())
        },
    ));
    let row = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(26.))
        .px(px(10.))
        .bg(if expanded {
            crate::theme::nsh::muted()
        } else {
            AdaptiveColor::TRANSPARENT
        })
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .active(|v| v.bg(crate::theme::nsh::pressed))
        .cursor(Cursor::Pointer)
        .child(
            text(label)
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::dim),
        )
        .child(chevron_icon(expanded, t.muted));
    named(
        w,
        "focus:create:more_toggle".to_owned(),
        None,
        None,
        parts.bind_trigger(row),
    )
}

/// Anchored floating Swiss Create popover opening to the right of the mid-left `+` trigger.
pub(super) fn popover_overlay(w: Window) -> impl IntoElement {
    let state = computed(move || {
        w.changed.get();
        w.read(|s| (s.focus_create_open(), s.dark))
    });
    let more_open = signal(false);
    effect(move || {
        if !state.get().0 && more_open.get_untracked() {
            let _ = more_open.try_set(false);
        }
    });
    let popover = use_popover_parts(
        PopoverPartsConfig::new(
            "cadio.focus:create_popover",
            "Create",
            move || w.read(Workbench::focus_create_open),
            move |next| {
                if !next {
                    let _ = more_open.try_set(false);
                }
                w.workbench_event(|s| {
                    s.set_focus_create(next);
                    Ok(())
                });
            },
        )
        .disabled_fn(move || !w.read(Workbench::can_open_focus_create)),
    );
    dynamic(move || {
        let (is_open, _dark) = state.get();
        if !is_open {
            return view().hidden();
        }
        let expanded = more_open.get();
        let t = w.colors();
        let actions = w.read(create_actions);
        let custom_features = w.read(custom_feature_actions);
        let cf_section_h = if custom_features.is_empty() {
            0.0_f32
        } else {
            28.0 + (custom_features.len() as f32) * 26.0
        };
        let popover_w = 196.0_f32;
        let max_compact_h = 368.0_f32;
        let collapsed_h = 162.0_f32 + cf_section_h;
        let expanded_natural_h = 351.0_f32 + cf_section_h;
        let (x, y, max_popover_h) = w.read(|s| {
            let vp_h = s.session().view().viewport().height;
            let avail_h = if vp_h > 32.0 {
                (vp_h - 16.0).max(120.0).min(max_compact_h)
            } else {
                max_compact_h
            };
            let target_h = if expanded {
                expanded_natural_h.min(avail_h)
            } else {
                collapsed_h.min(avail_h)
            };
            let min_y = t.app_bar_height + 8.0;
            let max_y = if vp_h > target_h + 16.0 {
                t.app_bar_height + vp_h - target_h - 8.0
            } else {
                min_y
            };
            let (px_x, px_y) = s
                .handles
                .get("focus:create_trigger")
                .map(|h| {
                    let right_x = (h.x + h.width + 8.0)
                        .min((s.window_width - popover_w - 8.0).max(8.0))
                        .max(8.0);
                    (right_x, h.y.clamp(min_y, max_y))
                })
                .unwrap_or_else(|| {
                    let fallback_y = if vp_h > 64.0 {
                        (t.app_bar_height + ((vp_h - 32.0) * 0.5).max(8.0)).clamp(min_y, max_y)
                    } else {
                        min_y
                    };
                    (16.0 + 32.0 + 8.0, fallback_y)
                });
            (px_x, px_y, avail_h)
        });
        let divider = || {
            view()
                .w_full()
                .h(px(1.))
                .my(px(3.))
                .bg(crate::theme::nsh::border)
        };
        let mut body = view().flex().flex_col().w_full().pb(px(2.));
        for action in actions {
            if action.divider_before {
                body = body.child(divider());
            }
            body = body.child(popover_row(w, action, more_open, false));
        }
        body = body
            .child(divider())
            .child(more_toggle_row(w, more_open, expanded));
        if expanded {
            let shapes = w.read(more_shape_actions);
            body = body.child(divider());
            for action in shapes {
                if action.divider_before {
                    body = body.child(divider());
                }
                body = body.child(popover_row(w, action, more_open, true));
            }
        }
        if !custom_features.is_empty() {
            body = body.child(divider()).child(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(20.))
                    .px(px(10.))
                    .child(
                        text("Custom features")
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(crate::theme::nsh::muted_foreground),
                    ),
            );
            for cf in custom_features {
                body = body.child(custom_feature_row(w, cf, more_open));
            }
        }
        let natural_h = if expanded {
            expanded_natural_h
        } else {
            collapsed_h
        };
        let mut menu = view()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(popover_w))
            .max_h(px(max_popover_h))
            .overflow_hidden()
            .py(px(3.))
            .flex()
            .flex_col()
            .rounded(ely_nsh_base::tokens::radius::NONE)
            .bg(crate::theme::nsh::card)
            .border(px(1.))
            .border_color(crate::theme::nsh::border);
        if natural_h > max_popover_h - 8.0 {
            menu = menu.child(
                scroll()
                    .max_h(px((max_popover_h - 8.0).max(64.0)))
                    .min_h(px(0.))
                    .child(body),
            );
        } else {
            menu = menu.child(body);
        }
        let card = popover.bind_content(menu);
        view()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w_full()
            .h_full()
            .z_index(33)
            .child(pane(
                w,
                "focus:create_backdrop",
                popover.bind_backdrop(view().absolute().w_full().h_full()),
            ))
            .child(pane(w, "focus:create_popover", card))
    })
}

fn starter_chip(w: Window, action: CreateAction) -> View {
    let t = w.colors();
    let name = format!("focus:empty_starter:{}", action.key);
    let command = action.command;
    let params = action.params.clone();
    let enabled = action.enabled;
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{name}"), action.label, {
            let params = params.clone();
            move || {
                if !enabled {
                    return Err("action unavailable".into());
                }
                w.run(command, params.clone())
            }
        })
        .disabled_fn(move || !enabled),
    );
    let mut chip = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(5.))
        .h_full()
        .px(px(10.))
        .flex_shrink_0()
        .bg(AdaptiveColor::TRANSPARENT)
        .hover(move |v| {
            if enabled {
                v.bg(crate::theme::nsh::secondary)
            } else {
                v
            }
        })
        .active(move |v| {
            if enabled {
                v.bg(crate::theme::nsh::pressed)
            } else {
                v
            }
        })
        .opacity(if enabled { 1.0_f32 } else { 0.5_f32 })
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .child(
            text(action.label)
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if enabled {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::dim()
                    }
                }),
        );
    if !action.shortcut.is_empty() {
        chip = chip.child(
            text(action.shortcut)
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    }
    named(
        w,
        name,
        Some(command.to_owned()),
        Some(params),
        parts.bind_trigger(chip),
    )
}

/// Quiet horizontal starter strip rendered above the resting Agent Bar ONLY when the active
/// Focus document has 0 solid bodies.
pub(super) fn empty_doc_starter(w: Window) -> View {
    let visible = computed(move || {
        w.changed.get();
        w.read(|s| (show_empty_doc_starter(s), s.dark))
    });
    view()
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .bottom(px(50.))
        .flex()
        .flex_col()
        .items_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            let (show, _dark) = visible.get();
            if !show {
                return view().pointer_events(PointerEvents::None);
            }
            let actions = w.read(create_actions);
            let mut strip = view()
                .flex()
                .flex_row()
                .items_center()
                .h(px(26.))
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(crate::theme::nsh::card)
                .pointer_events(PointerEvents::Auto);
            for (idx, action) in actions.into_iter().enumerate() {
                if idx > 0 {
                    strip = strip.child(view().w(px(1.)).h(px(12.)).bg(crate::theme::nsh::border));
                }
                strip = strip.child(starter_chip(w, action));
            }
            pane(w, "focus:empty_starter", strip)
        }))
}

#[cfg(test)]
mod tests {
    use super::Workbench;
    use serde_json::json;

    #[test]
    fn dirty_close_and_quit_dialog_clear_focus_create_without_eating_escape() {
        let mut wb = Workbench::new();
        wb.call("doc.create_body", json!({})).unwrap();

        wb.set_focus_create(true);
        assert!(wb.focus_create_open());

        // Dirty tab close confirmation clears focus_create instead of letting its backdrop occlude confirm.
        wb.press_control("ui.close_tab", json!({"index": 0}), None)
            .unwrap();
        assert!(wb.closing_tab().is_some());
        assert!(!wb.focus_create_open());
        assert!(!wb.focus_create);

        // Escape dismisses the close confirmation directly (not a stale focus_create flag).
        let esc = wb.call("ui.escape", json!({})).unwrap();
        assert_eq!(esc.result["escaped"], "confirm");
        assert!(wb.closing_tab().is_none());
        assert!(!wb.focus_create_open());

        // Setting focus_create while quit_dialog is open is denied cleanly with no zombie reopen.
        wb.quit_dialog = true;
        wb.set_focus_create(true);
        assert!(!wb.focus_create_open());
        assert!(!wb.focus_create);
        wb.quit_dialog = false;
        assert!(!wb.focus_create_open());
    }
}
