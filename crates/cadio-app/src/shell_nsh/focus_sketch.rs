//! Compact floating `0px` Swiss Sketch toolbar for Focus Mode.
//!
//! Displayed above the bottom Command Bar when entering Sketch mode on a face
//! (via `Sketch [S]` on the Adaptive Rail or pressing `S`), with zero Pro-chrome clutter.

use super::controls::{Window, named, pane};
use nsh_core::{PointerEvents, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::{Value, json};

fn sketch_btn(
    w: Window,
    key: &'static str,
    label: &'static str,
    active: bool,
    primary: bool,
    command: &'static str,
    params: Value,
) -> View {
    let t = w.colors();
    let run_params = params.clone();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{key}"),
        label,
        move || w.run(command, run_params.clone()),
    ));
    let item = view()
        .test_id(key)
        .h(px(26.))
        .px(px(10.))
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
            } else if active {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            if primary {
                v.bg(crate::theme::nsh::accent())
            } else if active {
                v.bg(crate::theme::nsh::accent_soft())
            } else {
                v.bg(crate::theme::nsh::secondary())
            }
        })
        .child(
            text(label)
                .text_size(px(t.text_ui))
                .font_weight(if primary || active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(move || {
                    if primary {
                        crate::theme::nsh::accent_foreground()
                    } else if active {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    named(
        w,
        key.to_owned(),
        Some(command.to_owned()),
        Some(params),
        parts.bind_trigger(item),
    )
}

/// Compact floating `0px` Swiss Sketch toolbar (`Rect`, `Circle`, `Line`, `Constraint`, `Finish Sketch`)
/// positioned cleanly above the bottom Command Bar in Focus Mode.
pub(in crate::shell_nsh) fn sketch_toolbar(w: Window) -> View {
    let state = computed(move || {
        w.changed.get();
        w.read(|s| {
            let draft = s.sketch_draft()?;
            let (tool, _, has_geometry) = draft.drawing_state();
            let auto = s.auto_constraints_enabled();
            let buf = s.sketch_buffer().trim().to_owned();
            let can_close = has_geometry || !buf.is_empty();
            Some((tool, auto, can_close, buf))
        })
    });

    view()
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .bottom(px(58.))
        .flex()
        .flex_col()
        .items_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            let Some((tool, auto, can_close, buf)) = state.get() else {
                return view().pointer_events(PointerEvents::None);
            };
            let finish_cmd = if !buf.is_empty() {
                ("sketch.input", json!({"value": buf}))
            } else if can_close {
                ("sketch.close", json!({}))
            } else {
                ("sketch.cancel", json!({}))
            };
            let bar = view()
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
                .child(sketch_btn(
                    w,
                    "focus:sketch:rect",
                    "Rect",
                    tool == "rect",
                    false,
                    "sketch.tool",
                    json!({"tool": "rect"}),
                ))
                .child(sketch_btn(
                    w,
                    "focus:sketch:circle",
                    "Circle",
                    tool == "circle",
                    false,
                    "sketch.tool",
                    json!({"tool": "circle"}),
                ))
                .child(sketch_btn(
                    w,
                    "focus:sketch:line",
                    "Line",
                    tool == "line",
                    false,
                    "sketch.tool",
                    json!({"tool": "line"}),
                ))
                .child(
                    view()
                        .w(px(1.))
                        .h(px(16.))
                        .mx(px(2.))
                        .bg(crate::theme::nsh::border),
                )
                .child(sketch_btn(
                    w,
                    "focus:sketch:constraint",
                    "Constraint",
                    auto,
                    false,
                    "system.press",
                    json!({"name": "focus:sketch:constraint"}),
                ))
                .child(
                    view()
                        .w(px(1.))
                        .h(px(16.))
                        .mx(px(2.))
                        .bg(crate::theme::nsh::border),
                )
                .child(sketch_btn(
                    w,
                    "focus:sketch:cancel",
                    "×",
                    false,
                    false,
                    "sketch.cancel",
                    json!({}),
                ))
                .child(sketch_btn(
                    w,
                    "focus:sketch:finish",
                    "Finish Sketch",
                    false,
                    true,
                    finish_cmd.0,
                    finish_cmd.1,
                ));
            pane(w, "focus:sketch_bar", bar)
        }))
}
