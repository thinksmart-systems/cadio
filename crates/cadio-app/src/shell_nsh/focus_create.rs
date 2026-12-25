//! Focus Mode creation surfaces:
//! - Collapsed `32×32` `+` trigger button anchored on the mid-left edge (`left: 16px`,
//!   vertically centered) when nothing is selected, keeping the top-center viewport bar pure;
//! - Anchored floating Swiss Create popover opening cleanly to the right of `+` (`Sketch`,
//!   `Box`, `Cylinder`, whisper hairline divider, `Import STEP`);
//! - Quiet horizontal empty-document starter strip floating above the resting Agent Bar when
//!   the active document has 0 solid bodies.

use nsh_core::{PointerEvents, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, PopoverPartsConfig, use_button_parts, use_popover_parts};
use serde_json::{Value, json};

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

/// Whether the active document currently contains at least one non-suppressed solid body feature.
pub(in crate::shell_nsh) fn has_solid_bodies(wb: &Workbench) -> bool {
    wb.session()
        .features()
        .iter()
        .any(|f| f.geometry && f.datum.is_none() && !f.suppressed)
}

/// Whether the mid-left collapsed `+` Create trigger should render in Focus Mode.
pub(in crate::shell_nsh) fn show_left_trigger(wb: &Workbench) -> bool {
    wb.focus_mode()
        && !wb.start
        && !wb.sketch_open()
        && !wb.drawing().is_open()
        && wb.previewed_task().is_none()
        && !wb.picker
        && wb.session().pending().is_none()
        && wb.session().view().selection().picks().is_empty()
}

/// Whether the quiet bottom empty-document starter strip should render in Focus Mode.
pub(in crate::shell_nsh) fn show_empty_doc_starter(wb: &Workbench) -> bool {
    if !wb.focus_mode()
        || wb.start
        || wb.sketch_open()
        || wb.drawing().is_open()
        || wb.task.is_some()
        || wb.typed.active().is_some()
        || wb.previewed_task().is_some()
        || wb.picker
        || wb.quit_dialog
        || wb.palette
        || wb.closing_tab().is_some()
        || wb.agent_bar_expanded()
        || wb.pin_mode()
        || wb.active_pin_target().is_some()
        || wb.review().pending.is_some()
        || wb.refusal_card().is_some()
    {
        return false;
    }
    if wb.session().pending().is_some() {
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

fn popover_row(w: Window, action: CreateAction) -> View {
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
        .h(px(28.))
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

/// Anchored floating Swiss Create popover opening to the right of the mid-left `+` trigger.
pub(super) fn popover_overlay(w: Window) -> impl IntoElement {
    let state = computed(move || {
        w.changed.get();
        w.read(|s| (s.focus_create_open(), s.dark))
    });
    let popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.focus:create_popover",
        "Create",
        move || w.read(Workbench::focus_create_open),
        move |next| {
            w.workbench_event(|s| {
                if next {
                    s.close_focus_popovers();
                }
                s.focus_create = next;
                Ok(())
            });
        },
    ));
    dynamic(move || {
        let (is_open, _dark) = state.get();
        if !is_open {
            return view().hidden();
        }
        let t = w.colors();
        let popover_w = 180.0_f32;
        let (x, y) = w.read(|s| {
            s.handles
                .get("focus:create_trigger")
                .map(|h| {
                    let right_x = (h.x + h.width + 8.0)
                        .min((s.window_width - popover_w - 8.0).max(8.0))
                        .max(8.0);
                    let aligned_y = h.y.max(t.app_bar_height + 8.0);
                    (right_x, aligned_y)
                })
                .unwrap_or_else(|| {
                    let vp_h = s.session().view().viewport().height;
                    let fallback_y = if vp_h > 64.0 {
                        t.app_bar_height + ((vp_h - 32.0) * 0.5).max(8.0)
                    } else {
                        t.app_bar_height + 240.0
                    };
                    (16.0 + 32.0 + 8.0, fallback_y)
                })
        });
        let actions = w.read(create_actions);
        let mut menu = view()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(popover_w))
            .py(px(3.))
            .flex()
            .flex_col()
            .rounded(ely_nsh_base::tokens::radius::NONE)
            .bg(crate::theme::nsh::card)
            .border(px(1.))
            .border_color(crate::theme::nsh::border);
        for action in actions {
            if action.divider_before {
                menu = menu.child(
                    view()
                        .w_full()
                        .h(px(1.))
                        .my(px(3.))
                        .bg(crate::theme::nsh::border),
                );
            }
            menu = menu.child(popover_row(w, action));
        }
        let card = popover.bind_content(menu);
        view()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w_full()
            .h_full()
            .z_index(33)
            .child(popover.bind_backdrop(view().absolute().w_full().h_full()))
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
