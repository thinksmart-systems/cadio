//! Compact floating `0px` Swiss Sketch toolbar for Focus Mode with progressive `More ▾` popover.
//!
//! Keeps the resting floating bar compact above the bottom Command Bar:
//! `[ Rect | Circle | Line | Arc | Auto | More ▾ | Finish | Cancel ]`,
//! while `More ▾` opens an upward-anchored Swiss popover exposing full Pro Sketch parity
//! (drawing tools, modifiers, plane switcher, extrude depth input, and explicit constraints).

use super::controls::{Window, named, pane};
use super::state::{SketchContext, Workbench};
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

#[derive(Clone, PartialEq)]
struct FocusSketchBarState {
    tool: String,
    auto: bool,
    can_close: bool,
    buf: String,
}

#[derive(Clone, PartialEq)]
struct FocusSketchMoreState {
    depth: f64,
    unit: &'static str,
    selected: usize,
    dof_label: String,
    vp_w: f32,
    vp_h: f32,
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

const CONSTRAINT_GRID: &[(&str, &str)] = &[
    ("h", "Horizontal"),
    ("v", "Vertical"),
    ("dist", "Distance"),
    ("parallel", "Parallel"),
    ("perpendicular", "Perpendicular"),
    ("eq", "Equal"),
    ("tangent", "Tangent"),
    ("concentric", "Concentric"),
    ("radius", "Radius"),
    ("fixed", "Fix Start"),
    ("angle", "Angle"),
];

fn format_depth(depth: f64) -> String {
    if (depth - depth.round()).abs() < 1e-6 {
        format!("{:.0}", depth.round())
    } else {
        let raw = format!("{depth:.2}");
        raw.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

fn angle_constraint_params(ctx: &SketchContext) -> Option<Value> {
    if ctx.selected != 2 {
        return None;
    }
    let has_two_lines = ctx
        .choices
        .iter()
        .any(|(k, _)| matches!(*k, "parallel" | "perpendicular" | "eq"))
        && !ctx
            .choices
            .iter()
            .any(|(k, _)| matches!(*k, "concentric" | "tangent"));
    if !has_two_lines {
        return None;
    }
    if ctx
        .applied
        .iter()
        .any(|(_, label, _)| label.starts_with("Angle "))
    {
        return None;
    }
    let raw = ctx
        .facts
        .iter()
        .find(|(k, _)| k == "Angle")
        .map(|(_, v)| v.trim().trim_end_matches('°'))?;
    let degrees = raw.parse::<f64>().ok()?;
    (degrees.is_finite() && (0.0..=180.0).contains(&degrees))
        .then(|| json!({"kind": "angle", "value": degrees}))
}

fn constraint_params_for(ctx: &SketchContext, key: &str) -> Option<Value> {
    if key == "angle" {
        return angle_constraint_params(ctx);
    }
    ctx.choices
        .iter()
        .find(|(choice_key, _)| *choice_key == key)
        .map(|(_, params)| params.clone())
}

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
        .px(px(9.))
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

/// Stable reactive Swiss chip button inside the `More ▾` popover.
/// Reads live `Workbench` state on action & disabled checks so multi-step `ui.sdk_act`
/// batches observe updated state immediately without waiting for a dynamic re-mount.
#[allow(clippy::too_many_arguments)]
fn reactive_popover_chip(
    w: Window,
    key: String,
    label: &'static str,
    command: &'static str,
    fixed_size: Option<(f32, f32)>,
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
    let mut chip = view()
        .test_id(&key)
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .px(px(6.))
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .border(px(1.))
        .border_color(move || {
            if active_sig.get() {
                crate::theme::nsh::accent()
            } else {
                crate::theme::nsh::border()
            }
        })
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
        .opacity(move || if enabled_sig.get() { 1.0_f32 } else { 0.45_f32 })
        .cursor(Cursor::Pointer)
        .child(
            text(label)
                .truncate()
                .min_w_0()
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if active_sig.get() {
                        crate::theme::nsh::accent_ink()
                    } else if enabled_sig.get() {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::dim()
                    }
                }),
        );
    chip = if let Some((width, height)) = fixed_size {
        chip.w(px(width)).h(px(height)).flex_shrink_0()
    } else {
        chip.flex_1().min_w_0().h(px(24.))
    };
    named(
        w,
        key,
        Some(command.to_owned()),
        None,
        parts.bind_trigger(chip),
    )
}

fn more_trigger_btn(w: Window, popover: PopoverParts, open: Signal<bool>) -> View {
    let t = w.colors();
    let body = view()
        .test_id("focus:sketch:more")
        .h(px(26.))
        .px(px(9.))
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
            text("More ▾")
                .text_size(px(t.text_ui))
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
        "focus:sketch:more".to_owned(),
        None,
        None,
        popover.bind_trigger(body),
    )
}

fn more_popover_card(
    w: Window,
    popover: PopoverParts,
    more_open: Signal<bool>,
    more_state: Memo<Option<FocusSketchMoreState>>,
) -> View {
    let t = w.colors();
    let depth_draft: Signal<Option<String>> = signal(None);
    let depth_invalid: Signal<bool> = signal(false);

    // Dismiss only the More popover on Escape while it is open and no higher overlay
    // is active; once unmounted, Escape returns cleanly to Sketch selection/session.
    on_key_with(
        "escape",
        KeyOptions {
            when: When::Always,
            ..Default::default()
        },
        move |_| {
            if !w.read(conflicting_overlay_open) {
                let _ = more_open.try_set(false);
            }
        },
    );

    let depth_parts = use_input_parts(InputPartsConfig::new(
        "cadio.focus:sketch:depth",
        "Extrude depth",
        move || {
            w.changed.get();
            w.read(|s| {
                s.sketch_draft()
                    .map(|d| format_depth(d.depth()))
                    .unwrap_or_default()
            })
        },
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
                depth_draft.set(None);
                depth_invalid.set(false);
            }
            res
        },
    ));
    let depth_submit = depth_parts.clone();
    let depth_field = depth_parts
        .bind_text_input(
            input()
                .test_id("focus:sketch:depth")
                .value(move || {
                    if let Some(draft) = depth_draft.get() {
                        return draft;
                    }
                    more_state
                        .get()
                        .map(|s| format_depth(s.depth))
                        .unwrap_or_default()
                })
                .w(px(58.))
                .h(px(24.))
                .px(px(6.))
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
                .text_color(crate::theme::nsh::foreground),
        )
        .on_change(move |v: &str| {
            depth_draft.set(Some(v.to_owned()));
            depth_invalid.set(false);
        })
        .on_submit(move |v: &str| match depth_submit.set_value(v) {
            Ok(()) => {
                depth_draft.set(None);
                depth_invalid.set(false);
            }
            Err(_) => {
                depth_invalid.set(true);
            }
        });

    let extra_tools = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:tool:center_rect".into(),
            "Center Rect",
            "sketch.tool",
            None,
            |s| {
                s.sketch_draft()
                    .is_some_and(|d| d.active_tool() == "center_rect")
            },
            |s| s.sketch_open().then(|| json!({"tool": "center_rect"})),
        ))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:tool:slot".into(),
            "Slot",
            "sketch.tool",
            None,
            |s| s.sketch_draft().is_some_and(|d| d.active_tool() == "slot"),
            |s| s.sketch_open().then(|| json!({"tool": "slot"})),
        ))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:tool:trim".into(),
            "Trim",
            "sketch.tool",
            None,
            |s| s.sketch_draft().is_some_and(|d| d.active_tool() == "trim"),
            |s| {
                s.sketch_draft().and_then(|d| {
                    let (tool, _, has_geo) = d.drawing_state();
                    (has_geo || tool == "trim").then(|| json!({"tool": "trim"}))
                })
            },
        ))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:tool:mirror".into(),
            "Mirror",
            "sketch.tool",
            None,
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
        ));

    let modifiers_top = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:construction".into(),
            "Construction",
            "sketch.construction",
            None,
            |s| s.sketch_draft().is_some_and(|d| d.drawing_state().1),
            |s| s.sketch_open().then(|| json!({})),
        ))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:snap".into(),
            "Snap",
            "sketch.toggle_snap",
            None,
            |s| s.sketch_grid_snap,
            |s| s.sketch_open().then(|| json!({})),
        ))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:project_picked".into(),
            "Project Picked",
            "sketch.project_picked",
            None,
            |_| false,
            |s| {
                (s.sketch_open() && !s.session().view().selection().picks().is_empty())
                    .then(|| json!({}))
            },
        ));

    let modifiers_bottom = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:offset".into(),
            "Offset",
            "sketch.offset",
            None,
            |_| false,
            |s| {
                let d = s.sketch_draft()?;
                let ctx = d.context();
                (ctx.can_finish && !d.sizing_rectangle()).then(|| json!({"distance": ctx.offset}))
            },
        ))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:undo_point".into(),
            "Undo Point",
            "sketch.undo_point",
            None,
            |_| false,
            |s| {
                s.sketch_draft()
                    .is_some_and(|d| d.undo_depth() > 0)
                    .then(|| json!({}))
            },
        ));

    let tools_and_modifiers = view()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            text("Tools & Modifiers")
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::muted_foreground),
        )
        .child(extra_tools)
        .child(modifiers_top)
        .child(modifiers_bottom);

    let plane_buttons = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:plane:xy".into(),
            "XY",
            "sketch.plane",
            Some((32., 22.)),
            |s| {
                s.sketch_draft()
                    .is_some_and(|d| d.plane_label().eq_ignore_ascii_case("xy"))
            },
            |s| {
                s.sketch_draft()
                    .is_some_and(|d| d.context().can_switch_plane)
                    .then(|| json!({"plane": "xy"}))
            },
        ))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:plane:xz".into(),
            "XZ",
            "sketch.plane",
            Some((32., 22.)),
            |s| {
                s.sketch_draft()
                    .is_some_and(|d| d.plane_label().eq_ignore_ascii_case("xz"))
            },
            |s| {
                s.sketch_draft()
                    .is_some_and(|d| d.context().can_switch_plane)
                    .then(|| json!({"plane": "xz"}))
            },
        ))
        .child(reactive_popover_chip(
            w,
            "focus:sketch:plane:yz".into(),
            "YZ",
            "sketch.plane",
            Some((32., 22.)),
            |s| {
                s.sketch_draft()
                    .is_some_and(|d| d.plane_label().eq_ignore_ascii_case("yz"))
            },
            |s| {
                s.sketch_draft()
                    .is_some_and(|d| d.context().can_switch_plane)
                    .then(|| json!({"plane": "yz"}))
            },
        ));

    let plane_and_depth = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .pt(px(8.))
        .border_t(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(
                    text("Plane")
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(plane_buttons),
        )
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.))
                .child(
                    text("Depth")
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(depth_field)
                .child(
                    text(move || more_state.get().map_or("mm", |s| s.unit))
                        .test_id("focus:sketch:depth_unit")
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                ),
        );

    let constraints_header = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(
                    text("Constraints")
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(
                    text(move || match more_state.get().map(|s| s.selected) {
                        Some(0) | None => "Select 1–2 segments".to_owned(),
                        Some(1) => "1 segment".to_owned(),
                        Some(n) => format!("{n} segments"),
                    })
                    .font_family("monospace")
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::dim),
                ),
        )
        .child(dynamic(move || {
            let Some(s) = more_state.get() else {
                return view();
            };
            if s.selected > 0 {
                reactive_popover_chip(
                    w,
                    "focus:sketch:clear_selection".into(),
                    "Clear",
                    "sketch.select_segment",
                    Some((48., 20.)),
                    |_| false,
                    |wb| {
                        wb.sketch_draft()
                            .is_some_and(|d| d.selection_count() > 0)
                            .then(|| json!({"clear": true}))
                    },
                )
            } else if !s.dof_label.is_empty() {
                view().child(
                    text(s.dof_label)
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                )
            } else {
                view()
            }
        }));

    let mut constraints_section = view()
        .flex()
        .flex_col()
        .gap(px(4.))
        .pt(px(8.))
        .border_t(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(constraints_header);

    for chunk in CONSTRAINT_GRID.chunks(3) {
        let mut r = view().flex().flex_row().items_center().gap(px(4.));
        for &(key, label) in chunk {
            r = r.child(reactive_popover_chip(
                w,
                format!("focus:sketch:constrain:{key}"),
                label,
                "sketch.constrain",
                None,
                |_| false,
                move |wb| {
                    wb.sketch_draft()
                        .and_then(|d| constraint_params_for(&d.context(), key))
                },
            ));
        }
        if chunk.len() < 3 {
            for _ in chunk.len()..3 {
                r = r.child(view().flex_1());
            }
        }
        constraints_section = constraints_section.child(r);
    }

    let card_body = view()
        .p(px(10.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(tools_and_modifiers)
        .child(plane_and_depth)
        .child(constraints_section);

    let card = view()
        .w(move || {
            let vp_w = more_state.get().map_or(1280.0, |s| s.vp_w);
            px(344.0_f32.min((vp_w - 24.0).max(240.0)))
        })
        .max_h(move || {
            let vp_h = more_state.get().map_or(720.0, |s| s.vp_h);
            px((vp_h - 106.0).max(120.0))
        })
        .overflow_hidden()
        .flex()
        .flex_col()
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(crate::theme::nsh::border)
        .bg(crate::theme::nsh::card)
        .pointer_events(PointerEvents::Auto)
        .child(
            scroll()
                .max_h(move || {
                    let vp_h = more_state.get().map_or(720.0, |s| s.vp_h);
                    px((vp_h - 106.0).max(120.0))
                })
                .min_h(px(0.))
                .child(card_body),
        );

    pane(w, "focus:sketch:more_popover", popover.bind_content(card))
}

/// Compact floating `0px` Swiss Sketch toolbar (`Rect`, `Circle`, `Line`, `Arc`, `Auto`,
/// `More ▾`, `Finish`, `Cancel`) positioned cleanly above the bottom Command Bar in Focus Mode.
pub(in crate::shell_nsh) fn sketch_toolbar(w: Window) -> View {
    let more_open = signal(false);
    let more_popover = use_popover_parts(
        PopoverPartsConfig::from_signal("cadio.focus:sketch:more", "More sketch tools", more_open)
            .disabled_fn(move || w.read(conflicting_overlay_open)),
    );

    effect(move || {
        w.changed.get();
        if w.read(conflicting_overlay_open) && more_open.get_untracked() {
            let _ = more_open.try_set(false);
        }
    });

    let can_show_more = computed(move || {
        w.changed.get();
        !w.read(conflicting_overlay_open)
    });

    let bar_state = computed(move || {
        w.changed.get();
        w.read(|s| {
            let draft = s.sketch_draft()?;
            let (tool, _, has_geometry) = draft.drawing_state();
            let auto = s.auto_constraints_enabled();
            let buf = s.sketch_buffer().trim().to_owned();
            let can_close = has_geometry || !buf.is_empty();
            Some(FocusSketchBarState {
                tool,
                auto,
                can_close,
                buf,
            })
        })
    });

    let more_state = computed(move || {
        w.changed.get();
        w.read(|s| {
            let draft = s.sketch_draft()?;
            let vp = s.session().view().viewport();
            Some(FocusSketchMoreState {
                depth: draft.depth(),
                unit: s.session().unit().as_str(),
                selected: draft.selection_count(),
                dof_label: draft.telemetry("dof"),
                vp_w: vp.width.round(),
                vp_h: vp.height.round(),
            })
        })
    });

    let show_popover = computed(move || can_show_more.get() && more_open.get());
    let backdrop_popover = more_popover.clone();
    let card_popover = more_popover.clone();
    let trigger_popover = more_popover;

    view()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            if !show_popover.get() {
                return view().pointer_events(PointerEvents::None);
            }
            pane(
                w,
                "focus:sketch:more_backdrop",
                backdrop_popover.bind_backdrop(
                    view()
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .w_full()
                        .h_full()
                        .pointer_events(PointerEvents::Auto),
                ),
            )
        }))
        .child(
            view()
                .absolute()
                .left(px(0.))
                .right(px(0.))
                .bottom(px(58.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .pointer_events(PointerEvents::BoxNone)
                .child(dynamic(move || {
                    if !show_popover.get() {
                        return view().pointer_events(PointerEvents::None);
                    }
                    more_popover_card(w, card_popover.clone(), more_open, more_state)
                }))
                .child(dynamic(move || {
                    let Some(s) = bar_state.get() else {
                        return view().pointer_events(PointerEvents::None);
                    };
                    let finish_cmd = if !s.buf.is_empty() {
                        ("sketch.input", json!({"value": s.buf}))
                    } else if s.can_close {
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
                            s.tool == "rect",
                            false,
                            "sketch.tool",
                            json!({"tool": "rect"}),
                        ))
                        .child(sketch_btn(
                            w,
                            "focus:sketch:circle",
                            "Circle",
                            s.tool == "circle",
                            false,
                            "sketch.tool",
                            json!({"tool": "circle"}),
                        ))
                        .child(sketch_btn(
                            w,
                            "focus:sketch:line",
                            "Line",
                            s.tool == "line",
                            false,
                            "sketch.tool",
                            json!({"tool": "line"}),
                        ))
                        .child(sketch_btn(
                            w,
                            "focus:sketch:arc",
                            "Arc",
                            s.tool == "arc",
                            false,
                            "sketch.arc",
                            json!({}),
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
                            "Auto",
                            s.auto,
                            false,
                            "system.press",
                            json!({"name": "focus:sketch:constraint"}),
                        ))
                        .child(more_trigger_btn(w, trigger_popover.clone(), more_open))
                        .child(
                            view()
                                .w(px(1.))
                                .h(px(16.))
                                .mx(px(2.))
                                .bg(crate::theme::nsh::border),
                        )
                        .child(sketch_btn(
                            w,
                            "focus:sketch:finish",
                            "Finish",
                            false,
                            true,
                            finish_cmd.0,
                            finish_cmd.1,
                        ))
                        .child(sketch_btn(
                            w,
                            "focus:sketch:cancel",
                            "Cancel",
                            false,
                            false,
                            "sketch.cancel",
                            json!({}),
                        ));
                    pane(w, "focus:sketch_bar", bar)
                })),
        )
}
