//! Sleek single-row `0px` Swiss Sketch toolbar for Focus Mode + whisper-quiet blank-canvas
//! top-left Plane chip.
//!
//! Keeps the resting drawing bar strictly single-row above the bottom Agent Bar with ZERO
//! center-covering matrix popovers:
//! `[ Line · Rect · Circle · Arc · Slot | Offset · Trim · Mirror | Auto · Constr · Snap · Project | Undo | Finish · Cancel ]`.
//! On narrow viewports (`< 820px`), only the 3 secondary modifiers (`Constr`, `Snap`, `Project`)
//! plus `Center Rect` overflow into a compact `148px` menu anchored right above the overflow button.
//! Contextual constraints live in the mid-left Adaptive Context Rail (`adaptive_rail.rs`).

use super::controls::{Window, named, pane};
use super::state::Workbench;
use nsh_core::{
    PointerEvents,
    element::{KeyOptions, input, on_key_with},
    keymap::When,
    prelude::*,
};
use nsh_ui_sdk::{
    ButtonPartsConfig, InputPartsConfig, PopoverParts, PopoverPartsConfig, use_button_parts,
    use_input_parts, use_popover_parts,
};
use serde_json::{Value, json};

const COMPACT_OVERFLOW_BREAKPOINT: f32 = 600.0;
const NARROW_OVERFLOW_BREAKPOINT: f32 = 820.0;
const OVERFLOW_MENU_WIDTH: f32 = 148.0;

#[derive(Clone, PartialEq)]
struct FocusSketchBarState {
    narrow: bool,
    compact: bool,
    dark: bool,
}

fn conflicting_overlay_open(wb: &Workbench) -> bool {
    !wb.sketch_open()
        || !wb.focus_mode()
        || wb.palette
        || wb.switcher
        || wb.picker
        || wb.share_open
        || wb.ribbon_menu.is_some()
        || wb.quit_dialog
        || wb.closing_tab().is_some()
        || wb.menu.is_some()
        || wb.agent_bar_expanded()
        || wb.workspace.focus_parts
        || wb.workspace.focus_history
        || wb.workspace.focus_parameters
}

fn format_depth(depth: f64) -> String {
    let s = format!("{depth:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Compact inline or overflow extrusion-depth control (`focus:sketch:depth` -> `sketch.set_depth`).
fn sketch_depth_control(w: Window, show_label: bool) -> View {
    let t = w.colors();
    let depth_draft: Signal<Option<String>> = signal(None);
    let depth_invalid: Signal<bool> = signal(false);
    let depth_sig = computed(move || {
        w.changed.get();
        w.read(|s| {
            let d = s.sketch_draft()?;
            Some((format_depth(d.depth()), s.session().unit().as_str()))
        })
    });
    let sketch_depth_key = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.active_tab_id(),
                s.sketch_draft().map(|d| d.depth().to_bits()),
            )
        })
    });
    effect(move || {
        sketch_depth_key.get();
        let _ = depth_draft.try_set(None);
        let _ = depth_invalid.try_set(false);
    });
    let depth_parts = use_input_parts(InputPartsConfig::new(
        "cadio.focus:sketch:depth",
        "Extrude depth",
        move || depth_sig.get().map(|(d, _)| d).unwrap_or_default(),
        move |raw| {
            let trimmed = raw.trim();
            let val = trimmed
                .parse::<f64>()
                .map_err(|_| "enter a positive depth".to_owned())?;
            if !val.is_finite() || val <= 0.0 {
                return Err("depth must be positive".to_owned());
            }
            let res = w.run("sketch.set_depth", json!({"depth": val}));
            if res.is_ok() {
                let _ = depth_draft.try_set(None);
                let _ = depth_invalid.try_set(false);
            }
            res
        },
    ));
    let depth_submit = depth_parts.clone();
    let field_w = if show_label { 52.0 } else { 42.0 };
    let depth_field = depth_parts
        .bind_text_input(
            input()
                .test_id("focus:sketch:depth")
                .value(move || {
                    if let Some(draft) = depth_draft.get() {
                        return draft;
                    }
                    depth_sig.get().map(|(d, _)| d).unwrap_or_default()
                })
                .w(px(field_w))
                .h(px(22.))
                .px(px(5.))
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .bg(crate::theme::nsh::secondary)
                .border(px(1.))
                .border_color(move || {
                    if depth_invalid.get() {
                        crate::theme::nsh::destructive()
                    } else {
                        crate::theme::nsh::border()
                    }
                })
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .text_color(crate::theme::nsh::foreground),
        )
        .on_change(move |v: &str| {
            let _ = depth_draft.try_set(Some(v.to_owned()));
            let _ = depth_invalid.try_set(false);
        })
        .on_submit(move |v: &str| match depth_submit.set_value(v) {
            Ok(()) => {
                let _ = depth_draft.try_set(None);
                let _ = depth_invalid.try_set(false);
            }
            Err(_) => {
                let _ = depth_invalid.try_set(true);
            }
        });

    let mut row = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .flex_shrink_0();
    if show_label {
        row = row.w_full().justify_between().px(px(8.)).py(px(3.)).child(
            text("Depth")
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::muted_foreground),
        );
    } else {
        row = row.px(px(2.));
    }
    row.child(
        view()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(3.))
            .child(depth_field)
            .child(
                text(move || depth_sig.get().map_or("mm", |(_, u)| u))
                    .test_id("focus:sketch:depth_unit")
                    .font_family("monospace")
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::muted_foreground),
            ),
    )
}

fn v_divider() -> View {
    view()
        .w(px(1.))
        .h(px(15.))
        .mx(px(2.))
        .flex_shrink_0()
        .bg(crate::theme::nsh::border)
}

/// Stable reactive single-row toolbar button. Reads live `Workbench` state inside click and
/// disabled closures so multi-step `ui.sdk_act` batches observe updated state immediately.
#[allow(clippy::too_many_arguments)]
fn reactive_bar_btn(
    w: Window,
    key: &'static str,
    label: &'static str,
    primary: bool,
    command: &'static str,
    is_active: impl Fn(&Workbench) -> bool + Copy + Send + Sync + 'static,
    resolve_params: impl Fn(&Workbench) -> Option<Value> + Copy + Send + Sync + 'static,
) -> View {
    let t = w.colors();
    let active_sig = computed(move || {
        w.changed.get();
        w.read(is_active)
    });
    let enabled_sig = computed(move || {
        w.changed.get();
        w.read(|s| resolve_params(s).is_some())
    });
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{key}"), label, move || {
            let Some(params) = w.read(resolve_params) else {
                return Err("sketch action unavailable".into());
            };
            w.run(command, params)
        })
        .disabled_fn(move || w.read(|s| resolve_params(s).is_none())),
    );
    let item = view()
        .test_id(key)
        .h(px(24.))
        .px(px(7.))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .cursor(Cursor::Pointer)
        .bg(move || {
            if primary {
                crate::theme::nsh::accent()
            } else if active_sig.get() {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            v.bg(move || {
                if !enabled_sig.get() {
                    AdaptiveColor::TRANSPARENT
                } else if primary {
                    crate::theme::nsh::accent()
                } else if active_sig.get() {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        })
        .opacity(move || if enabled_sig.get() { 1.0_f32 } else { 0.42_f32 })
        .child(
            text(label)
                .text_size(px(t.text_caption))
                .font_weight(if primary {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(move || {
                    if primary {
                        crate::theme::nsh::accent_foreground()
                    } else if active_sig.get() {
                        crate::theme::nsh::accent_ink()
                    } else if enabled_sig.get() {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::dim()
                    }
                }),
        );
    named(
        w,
        key.to_owned(),
        Some(command.to_owned()),
        None,
        parts.bind_trigger(item),
    )
}

fn finish_bar_btn(w: Window) -> View {
    let t = w.colors();
    let resolve = |s: &Workbench| -> (&'static str, Value) {
        let buf = s.sketch_buffer().trim().to_owned();
        let can_close = s
            .sketch_draft()
            .is_some_and(|d| d.drawing_state().2 || !buf.is_empty());
        if !buf.is_empty() {
            ("sketch.input", json!({"value": buf}))
        } else if can_close {
            ("sketch.close", json!({}))
        } else {
            ("sketch.cancel", json!({}))
        }
    };
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:sketch:finish",
        "Finish",
        move || {
            let (cmd, params) = w.read(resolve);
            w.run(cmd, params)
        },
    ));
    let item = view()
        .test_id("focus:sketch:finish")
        .h(px(24.))
        .px(px(9.))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .cursor(Cursor::Pointer)
        .bg(crate::theme::nsh::accent)
        .hover(|v| v.bg(crate::theme::nsh::accent))
        .child(
            text("Finish")
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::accent_foreground),
        );
    named(
        w,
        "focus:sketch:finish".to_owned(),
        Some("sketch.close".to_owned()),
        Some(json!({})),
        parts.bind_trigger(item),
    )
}

fn overflow_row(
    w: Window,
    key: &'static str,
    label: &'static str,
    command: &'static str,
    overflow_open: Signal<bool>,
    is_active: impl Fn(&Workbench) -> bool + Copy + Send + Sync + 'static,
    resolve_params: impl Fn(&Workbench) -> Option<Value> + Copy + Send + Sync + 'static,
) -> View {
    let t = w.colors();
    let active_sig = computed(move || {
        w.changed.get();
        w.read(is_active)
    });
    let enabled_sig = computed(move || {
        w.changed.get();
        w.read(|s| resolve_params(s).is_some())
    });
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{key}"), label, move || {
            let Some(params) = w.read(resolve_params) else {
                return Err("sketch action unavailable".into());
            };
            let res = w.run(command, params);
            if res.is_ok() && matches!(command, "sketch.tool" | "sketch.arc" | "sketch.offset") {
                let _ = overflow_open.try_set(false);
            }
            res
        })
        .disabled_fn(move || w.read(|s| resolve_params(s).is_none())),
    );
    let row = view()
        .test_id(key)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(26.))
        .px(px(9.))
        .bg(move || {
            if active_sig.get() {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            v.bg(move || {
                if !enabled_sig.get() {
                    AdaptiveColor::TRANSPARENT
                } else if active_sig.get() {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        })
        .opacity(move || if enabled_sig.get() { 1.0_f32 } else { 0.42_f32 })
        .cursor(Cursor::Pointer)
        .child(
            text(label)
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::NORMAL)
                .text_color(move || {
                    if active_sig.get() {
                        crate::theme::nsh::accent_ink()
                    } else if enabled_sig.get() {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::dim()
                    }
                }),
        )
        .child(
            text(move || if active_sig.get() { "✓" } else { "" })
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::accent_ink),
        );
    named(
        w,
        key.to_owned(),
        Some(command.to_owned()),
        None,
        parts.bind_trigger(row),
    )
}

fn overflow_trigger_btn(w: Window, popover: PopoverParts, open: Signal<bool>) -> View {
    let t = w.colors();
    let body = view()
        .test_id("focus:sketch:overflow")
        .h(px(24.))
        .w(px(26.))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .cursor(Cursor::Pointer)
        .bg(move || {
            if open.get() {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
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
        .child(
            text("•••")
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if open.get() {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    named(
        w,
        "focus:sketch:overflow".to_owned(),
        None,
        None,
        popover.bind_trigger(body),
    )
}

fn overflow_popover_menu(
    w: Window,
    popover: PopoverParts,
    overflow_open: Signal<bool>,
    vp_w: f32,
    vp_h: f32,
    compact: bool,
) -> View {
    on_key_with(
        "escape",
        KeyOptions {
            when: When::Always,
            ..Default::default()
        },
        move |_| {
            if !w.read(conflicting_overlay_open) {
                let _ = overflow_open.try_set(false);
            }
        },
    );

    let left_px = w.read(|s| {
        let max_left = (vp_w - OVERFLOW_MENU_WIDTH - 8.0).max(8.0);
        s.handles
            .get("focus:sketch:overflow")
            .map(|h| (h.x + h.width - OVERFLOW_MENU_WIDTH).clamp(8.0, max_left))
            .unwrap_or_else(|| (vp_w - OVERFLOW_MENU_WIDTH - 16.0).clamp(8.0, max_left))
    });
    let max_h = if vp_h > 140.0 {
        (vp_h - 110.0).clamp(120.0, 280.0)
    } else {
        220.0
    };

    let mut rows = view().flex().flex_col().w_full().py(px(3.));
    rows = rows.child(sketch_depth_control(w, true)).child(
        view()
            .w_full()
            .h(px(1.))
            .my(px(2.))
            .bg(crate::theme::nsh::border),
    );
    if compact {
        rows = rows
            .child(overflow_row(
                w,
                "focus:sketch:arc",
                "Arc",
                "sketch.arc",
                overflow_open,
                |s| s.sketch_draft().is_some_and(|d| d.active_tool() == "arc"),
                |s| s.sketch_open().then(|| json!({})),
            ))
            .child(overflow_row(
                w,
                "focus:sketch:tool:slot",
                "Slot",
                "sketch.tool",
                overflow_open,
                |s| s.sketch_draft().is_some_and(|d| d.active_tool() == "slot"),
                |s| s.sketch_open().then(|| json!({"tool": "slot"})),
            ))
            .child(overflow_row(
                w,
                "focus:sketch:offset",
                "Offset",
                "sketch.offset",
                overflow_open,
                |_| false,
                |s| {
                    let d = s.sketch_draft()?;
                    let ctx = d.context();
                    (ctx.can_finish && !d.sizing_rectangle())
                        .then(|| json!({"distance": ctx.offset}))
                },
            ))
            .child(overflow_row(
                w,
                "focus:sketch:tool:trim",
                "Trim",
                "sketch.tool",
                overflow_open,
                |s| s.sketch_draft().is_some_and(|d| d.active_tool() == "trim"),
                |s| {
                    s.sketch_draft().and_then(|d| {
                        let (tool, _, has_geo) = d.drawing_state();
                        (has_geo || tool == "trim").then(|| json!({"tool": "trim"}))
                    })
                },
            ))
            .child(overflow_row(
                w,
                "focus:sketch:tool:mirror",
                "Mirror",
                "sketch.tool",
                overflow_open,
                |s| {
                    s.sketch_draft()
                        .is_some_and(|d| d.active_tool() == "mirror")
                },
                |s| {
                    s.sketch_draft().and_then(|d| {
                        let (tool, _, has_geo) = d.drawing_state();
                        (has_geo || tool == "mirror").then(|| json!({"tool": "mirror"}))
                    })
                },
            ))
            .child(
                view()
                    .w_full()
                    .h(px(1.))
                    .my(px(2.))
                    .bg(crate::theme::nsh::border),
            );
    }
    rows = rows
        .child(overflow_row(
            w,
            "focus:sketch:construction",
            "Construction",
            "sketch.construction",
            overflow_open,
            |s| s.sketch_draft().is_some_and(|d| d.drawing_state().1),
            |s| s.sketch_open().then(|| json!({})),
        ))
        .child(overflow_row(
            w,
            "focus:sketch:snap",
            "Snap",
            "sketch.toggle_snap",
            overflow_open,
            |s| s.sketch_grid_snap,
            |s| s.sketch_open().then(|| json!({})),
        ))
        .child(overflow_row(
            w,
            "focus:sketch:project_picked",
            "Project",
            "sketch.project_picked",
            overflow_open,
            |_| false,
            |s| {
                (s.sketch_open() && !s.session().view().selection().picks().is_empty())
                    .then(|| json!({}))
            },
        ))
        .child(
            view()
                .w_full()
                .h(px(1.))
                .my(px(2.))
                .bg(crate::theme::nsh::border),
        )
        .child(overflow_row(
            w,
            "focus:sketch:tool:center_rect",
            "Center Rect",
            "sketch.tool",
            overflow_open,
            |s| {
                s.sketch_draft()
                    .is_some_and(|d| d.active_tool() == "center_rect")
            },
            |s| s.sketch_open().then(|| json!({"tool": "center_rect"})),
        ));

    let menu = view()
        .w(px(OVERFLOW_MENU_WIDTH))
        .max_h(px(max_h))
        .overflow_hidden()
        .flex()
        .flex_col()
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(crate::theme::nsh::border)
        .bg(crate::theme::nsh::card)
        .pointer_events(PointerEvents::Auto)
        .child(scroll().max_h(px(max_h)).min_h(px(0.)).child(rows));

    view()
        .absolute()
        .left(px(left_px))
        .bottom(px(94.))
        .z_index(30)
        .pointer_events(PointerEvents::Auto)
        .child(pane(
            w,
            "focus:sketch:overflow_popover",
            popover.bind_content(menu),
        ))
}

fn plane_chip_btn(w: Window, plane_key: &'static str, label: &'static str) -> View {
    let key = match plane_key {
        "xy" => "focus:sketch:plane:xy",
        "xz" => "focus:sketch:plane:xz",
        _ => "focus:sketch:plane:yz",
    };
    let t = w.colors();
    let active_sig = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.sketch_draft()
                .is_some_and(|d| d.plane_label().eq_ignore_ascii_case(plane_key))
        })
    });
    let enabled_sig = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.sketch_draft()
                .is_some_and(|d| d.can_switch_plane_unhosted())
        })
    });
    let parts = use_button_parts(
        ButtonPartsConfig::new(
            format!("cadio.{key}"),
            format!("Plane {label}"),
            move || {
                if !w.read(|s| {
                    s.sketch_draft()
                        .is_some_and(|d| d.can_switch_plane_unhosted())
                }) {
                    return Err("sketch plane cannot be switched now".into());
                }
                w.run("sketch.plane", json!({"plane": plane_key}))
            },
        )
        .disabled_fn(move || {
            !w.read(|s| {
                s.sketch_draft()
                    .is_some_and(|d| d.can_switch_plane_unhosted())
            })
        }),
    );
    let btn = view()
        .test_id(key)
        .h(px(22.))
        .px(px(7.))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .cursor(Cursor::Pointer)
        .bg(move || {
            if active_sig.get() {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            v.bg(move || {
                if !enabled_sig.get() {
                    AdaptiveColor::TRANSPARENT
                } else if active_sig.get() {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        })
        .child(
            text(label)
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if active_sig.get() {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    named(
        w,
        key.to_owned(),
        Some("sketch.plane".to_owned()),
        Some(json!({"plane": plane_key})),
        parts.bind_trigger(btn),
    )
}

/// Whisper-quiet top-left `Plane XY / XZ / YZ` chip shown ONLY on an empty blank-canvas sketch
/// (hidden when attached to a face, editing a body, or once drawing begins).
fn blank_canvas_plane_chip(w: Window) -> View {
    let t = w.colors();
    let chip = view()
        .flex()
        .flex_row()
        .items_center()
        .h(px(26.))
        .px(px(2.))
        .gap(px(2.))
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(crate::theme::nsh::border)
        .bg(crate::theme::nsh::card)
        .pointer_events(PointerEvents::Auto)
        .child(
            text("Plane")
                .px(px(6.))
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::muted_foreground),
        )
        .child(plane_chip_btn(w, "xy", "XY"))
        .child(plane_chip_btn(w, "xz", "XZ"))
        .child(plane_chip_btn(w, "yz", "YZ"));
    view()
        .absolute()
        .left(px(12.))
        .top(px(10.))
        .z_index(25)
        .pointer_events(PointerEvents::BoxNone)
        .child(pane(w, "focus:sketch:plane_chip", chip))
}

/// Sleek single-row `0px` Swiss Sketch toolbar positioned cleanly above the bottom Agent Bar in
/// Focus Mode, plus the blank-canvas top-left Plane chip.
pub(in crate::shell_nsh) fn sketch_toolbar(w: Window) -> View {
    let overflow_open = signal(false);
    let overflow_popover = use_popover_parts(
        PopoverPartsConfig::new(
            "cadio.focus:sketch:overflow",
            "More sketch modifiers",
            move || overflow_open.try_get().unwrap_or(false),
            move |next| {
                if next {
                    let allowed = w.read(|s| {
                        let vp_w = s.session().view().viewport().width;
                        let narrow = vp_w > 0.0 && vp_w < NARROW_OVERFLOW_BREAKPOINT;
                        narrow && !conflicting_overlay_open(s)
                    });
                    if !allowed {
                        let _ = overflow_open.try_set(false);
                        return Err("sketch overflow menu unavailable".to_owned());
                    }
                    w.workbench_event(|s| {
                        if s.status == "ui.escape" {
                            s.status.clear();
                        }
                        Ok(())
                    });
                }
                if overflow_open.try_set(next) {
                    Ok(())
                } else {
                    Err("sketch overflow signal disposed".to_owned())
                }
            },
        )
        .close_on_escape(true)
        .close_on_outside_click(true)
        .disabled_fn(move || {
            w.read(|s| {
                let vp_w = s.session().view().viewport().width;
                let narrow = vp_w > 0.0 && vp_w < NARROW_OVERFLOW_BREAKPOINT;
                !narrow || conflicting_overlay_open(s)
            })
        }),
    );

    effect(move || {
        w.changed.get();
        let should_close = w.read(|s| {
            let vp_w = s.session().view().viewport().width;
            let narrow = vp_w > 0.0 && vp_w < NARROW_OVERFLOW_BREAKPOINT;
            !narrow || conflicting_overlay_open(s) || s.status == "ui.escape"
        });
        if should_close && overflow_open.get_untracked() {
            let _ = overflow_open.try_set(false);
        }
    });

    let bar_state = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.sketch_draft()?;
            let vp_w = s.session().view().viewport().width.round();
            let narrow = vp_w > 0.0 && vp_w < NARROW_OVERFLOW_BREAKPOINT;
            let compact = vp_w > 0.0 && vp_w < COMPACT_OVERFLOW_BREAKPOINT;
            Some(FocusSketchBarState {
                narrow,
                compact,
                dark: s.dark,
            })
        })
    });

    let plane_chip_visible = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.sketch_draft()
                .is_some_and(|d| d.can_switch_plane_unhosted())
        })
    });

    let show_overflow = computed(move || {
        w.changed.get();
        bar_state.get().is_some_and(|s| s.narrow)
            && !w.read(conflicting_overlay_open)
            && overflow_open.get()
    });
    let backdrop_popover = overflow_popover.clone();
    let card_popover = overflow_popover.clone();
    let trigger_popover = overflow_popover;

    view()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            if !show_overflow.get() {
                return view().pointer_events(PointerEvents::None);
            }
            pane(
                w,
                "focus:sketch:overflow_backdrop",
                backdrop_popover.bind_backdrop(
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
        }))
        .child(dynamic(move || {
            if plane_chip_visible.get() {
                blank_canvas_plane_chip(w)
            } else {
                view().pointer_events(PointerEvents::None)
            }
        }))
        .child(dynamic(move || {
            if !show_overflow.get() {
                return view().pointer_events(PointerEvents::None);
            }
            let (vp_w, vp_h, compact) = w.read(|s| {
                let vp = s.session().view().viewport();
                let w_px = vp.width.round();
                (
                    w_px,
                    vp.height.round(),
                    w_px > 0.0 && w_px < COMPACT_OVERFLOW_BREAKPOINT,
                )
            });
            overflow_popover_menu(w, card_popover.clone(), overflow_open, vp_w, vp_h, compact)
        }))
        .child(
            view()
                .absolute()
                .left(px(0.))
                .right(px(0.))
                .bottom(px(58.))
                .z_index(28)
                .flex()
                .flex_col()
                .items_center()
                .pointer_events(PointerEvents::BoxNone)
                .child(dynamic(move || {
                    let Some(s) = bar_state.get() else {
                        return view().pointer_events(PointerEvents::None);
                    };
                    let mut bar = view()
                        .test_id("focus:sketch_bar")
                        .flex()
                        .flex_row()
                        .items_center()
                        .h(px(30.))
                        .p(px(2.))
                        .gap(px(2.))
                        .rounded(ely_nsh_base::tokens::radius::NONE)
                        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
                        .border_color(crate::theme::nsh::border)
                        .bg(crate::theme::nsh::card)
                        .pointer_events(PointerEvents::Auto)
                        // Draw tools
                        .child(reactive_bar_btn(
                            w,
                            "focus:sketch:line",
                            "Line",
                            false,
                            "sketch.tool",
                            |wb| wb.sketch_draft().is_some_and(|d| d.active_tool() == "line"),
                            |wb| wb.sketch_open().then(|| json!({"tool": "line"})),
                        ))
                        .child(reactive_bar_btn(
                            w,
                            "focus:sketch:rect",
                            "Rect",
                            false,
                            "sketch.tool",
                            |wb| wb.sketch_draft().is_some_and(|d| d.active_tool() == "rect"),
                            |wb| wb.sketch_open().then(|| json!({"tool": "rect"})),
                        ));
                    if !s.narrow {
                        bar = bar.child(reactive_bar_btn(
                            w,
                            "focus:sketch:tool:center_rect",
                            "C-Rect",
                            false,
                            "sketch.tool",
                            |wb| {
                                wb.sketch_draft()
                                    .is_some_and(|d| d.active_tool() == "center_rect")
                            },
                            |wb| wb.sketch_open().then(|| json!({"tool": "center_rect"})),
                        ));
                    }
                    bar = bar.child(reactive_bar_btn(
                        w,
                        "focus:sketch:circle",
                        "Circle",
                        false,
                        "sketch.tool",
                        |wb| {
                            wb.sketch_draft()
                                .is_some_and(|d| d.active_tool() == "circle")
                        },
                        |wb| wb.sketch_open().then(|| json!({"tool": "circle"})),
                    ));
                    if !s.compact {
                        bar = bar
                            .child(reactive_bar_btn(
                                w,
                                "focus:sketch:arc",
                                "Arc",
                                false,
                                "sketch.arc",
                                |wb| wb.sketch_draft().is_some_and(|d| d.active_tool() == "arc"),
                                |wb| wb.sketch_open().then(|| json!({})),
                            ))
                            .child(reactive_bar_btn(
                                w,
                                "focus:sketch:tool:slot",
                                "Slot",
                                false,
                                "sketch.tool",
                                |wb| wb.sketch_draft().is_some_and(|d| d.active_tool() == "slot"),
                                |wb| wb.sketch_open().then(|| json!({"tool": "slot"})),
                            ))
                            .child(v_divider())
                            // Modify tools
                            .child(reactive_bar_btn(
                                w,
                                "focus:sketch:offset",
                                "Offset",
                                false,
                                "sketch.offset",
                                |_| false,
                                |wb| {
                                    let d = wb.sketch_draft()?;
                                    let ctx = d.context();
                                    (ctx.can_finish && !d.sizing_rectangle())
                                        .then(|| json!({"distance": ctx.offset}))
                                },
                            ))
                            .child(reactive_bar_btn(
                                w,
                                "focus:sketch:tool:trim",
                                "Trim",
                                false,
                                "sketch.tool",
                                |wb| wb.sketch_draft().is_some_and(|d| d.active_tool() == "trim"),
                                |wb| {
                                    wb.sketch_draft().and_then(|d| {
                                        let (tool, _, has_geo) = d.drawing_state();
                                        (has_geo || tool == "trim").then(|| json!({"tool": "trim"}))
                                    })
                                },
                            ))
                            .child(reactive_bar_btn(
                                w,
                                "focus:sketch:tool:mirror",
                                "Mirror",
                                false,
                                "sketch.tool",
                                |wb| {
                                    wb.sketch_draft()
                                        .is_some_and(|d| d.active_tool() == "mirror")
                                },
                                |wb| {
                                    wb.sketch_draft().and_then(|d| {
                                        let (tool, _, has_geo) = d.drawing_state();
                                        (has_geo || tool == "mirror")
                                            .then(|| json!({"tool": "mirror"}))
                                    })
                                },
                            ));
                    }
                    bar = bar
                        .child(v_divider())
                        // Auto-constrain always accessible inline (hold Alt while sketching to suppress)
                        .child(
                            reactive_bar_btn(
                                w,
                                "focus:sketch:constraint",
                                "Auto",
                                false,
                                "system.press",
                                Workbench::auto_constraints_enabled,
                                |wb| {
                                    wb.sketch_open()
                                        .then(|| json!({"name": "focus:sketch:constraint"}))
                                },
                            )
                            .tooltip(super::controls::tooltip_text(
                                w.colors(),
                                "Auto-constrain · hold Alt to suppress".to_owned(),
                            )),
                        );

                    if s.narrow {
                        bar = bar.child(overflow_trigger_btn(
                            w,
                            trigger_popover.clone(),
                            overflow_open,
                        ));
                    } else {
                        bar = bar
                            .child(reactive_bar_btn(
                                w,
                                "focus:sketch:construction",
                                "Constr",
                                false,
                                "sketch.construction",
                                |wb| wb.sketch_draft().is_some_and(|d| d.drawing_state().1),
                                |wb| wb.sketch_open().then(|| json!({})),
                            ))
                            .child(reactive_bar_btn(
                                w,
                                "focus:sketch:snap",
                                "Snap",
                                false,
                                "sketch.toggle_snap",
                                |wb| wb.sketch_grid_snap,
                                |wb| wb.sketch_open().then(|| json!({})),
                            ))
                            .child(reactive_bar_btn(
                                w,
                                "focus:sketch:project_picked",
                                "Project",
                                false,
                                "sketch.project_picked",
                                |_| false,
                                |wb| {
                                    (wb.sketch_open()
                                        && !wb.session().view().selection().picks().is_empty())
                                    .then(|| json!({}))
                                },
                            ));
                    }

                    bar = bar
                        .child(v_divider())
                        .child(reactive_bar_btn(
                            w,
                            "focus:sketch:undo_point",
                            "Undo",
                            false,
                            "sketch.undo_point",
                            |_| false,
                            |wb| {
                                wb.sketch_draft()
                                    .is_some_and(|d| d.undo_depth() > 0)
                                    .then(|| json!({}))
                            },
                        ))
                        .child(v_divider());
                    if !s.narrow {
                        bar = bar.child(sketch_depth_control(w, false)).child(v_divider());
                    }
                    bar = bar.child(finish_bar_btn(w)).child(reactive_bar_btn(
                        w,
                        "focus:sketch:cancel",
                        "Cancel",
                        false,
                        "sketch.cancel",
                        |_| false,
                        |wb| wb.sketch_open().then(|| json!({})),
                    ));

                    pane(w, "focus:sketch_bar", bar)
                })),
        )
}
