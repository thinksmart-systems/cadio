//! Pure-viewport Focus Mode `Display ▾` trigger and anchored Swiss floating popover.
//!
//! Keeps local open state in a component-scoped `Signal<bool>` paired with `use_popover_parts`
//! (`close_on_escape(true)` and `close_on_outside_click(true)`) so viewport display controls stay
//! isolated from `Workbench` shell state while still honoring SDK semantics, Escape dismissal,
//! outside-click dismissal, and theme/overlay lifecycle transitions.

use crate::session::DisplayStyle;
use cadio_viewer::{NamedView, PickFilter, Projection};
use nsh_core::{PointerEvents, element::KeyOptions, keymap::When, prelude::*};
use nsh_ui_sdk::{
    ButtonPartsConfig, PopoverParts, PopoverPartsConfig, use_button_parts, use_popover_parts,
};
use serde_json::{Value, json};

use super::controls::{Window, named, pane, tooltip_text};
use super::state::Workbench;

const POPOVER_WIDTH: f32 = 236.0;
const POPOVER_ESTIMATED_HEIGHT: f32 = 344.0;

#[derive(Clone, PartialEq)]
struct DisplaySnapshot {
    dark: bool,
    display: DisplayStyle,
    right_active: bool,
    grid: bool,
    projection: Projection,
    marquee: bool,
    filter: PickFilter,
    vp_w: f32,
    vp_h: f32,
    bar_w: f32,
    section_bar_visible: bool,
}

fn can_open_display_popover(wb: &Workbench) -> bool {
    wb.focus_mode()
        && !wb.start
        && !wb.sketch_open()
        && !wb.drawing().is_open()
        && !wb.quit_dialog
        && wb.closing_tab().is_none()
}

fn conflicting_overlay_open(wb: &Workbench) -> bool {
    !can_open_display_popover(wb)
        || wb.switcher
        || wb.picker
        || wb.palette
        || wb.share_open
        || wb.ribbon_menu.is_some()
        || wb.menu.is_some()
        || wb.focus_create_open()
        || wb.focus_parts_open()
        || wb.focus_history_open()
        || wb.focus_parameters_open()
        || wb.panels().explode
        || wb.panels().measure
        || wb.agent_bar_expanded()
        || wb.pin_mode()
        || wb.active_pin_target().is_some()
        || wb.task.is_some()
        || wb.typed.active().is_some()
        || wb.session().pending().is_some()
        || wb.mate_preview.is_some()
        || wb.review().pending.is_some()
}

fn cadio_icon(icon: crate::icons::CadioIcon, color: crate::theme::Rgba, size: f32) -> View {
    let markup = icon
        .svg()
        .replace("currentColor", &crate::theme::rgba_hex(color));
    view()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .pointer_events(PointerEvents::None)
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(&markup))
                .w_full()
                .h_full(),
        )
}

/// Register the `cadio.hud:display_popover` controller and lifecycle auto-close effect.
pub(super) fn use_display_popover(w: Window, open: Signal<bool>) -> PopoverParts {
    let section_at_open = signal(false);
    effect(move || {
        w.changed.get();
        if open.get_untracked() {
            let section_on_open = section_at_open.get_untracked();
            let should_close = w.read(|s| {
                let section_now =
                    s.session().view().section().enabled && !s.print_preview().enabled();
                let section_toggled_while_open = section_now && !section_on_open;
                conflicting_overlay_open(s) || section_toggled_while_open || s.status == "ui.escape"
            });
            if should_close {
                let _ = open.try_set(false);
            }
        }
    });

    use_popover_parts(
        PopoverPartsConfig::new(
            "cadio.hud:display_popover",
            "Display",
            move || open.try_get().unwrap_or(false),
            move |next| {
                if next {
                    if !w.read(can_open_display_popover) {
                        let _ = open.try_set(false);
                        return Err("display popover unavailable".to_owned());
                    }
                    let sec_active = w.read(|s| {
                        s.session().view().section().enabled && !s.print_preview().enabled()
                    });
                    let _ = section_at_open.try_set(sec_active);
                    w.workbench_event(|s| {
                        s.close_focus_popovers();
                        s.close_explode_popover();
                        s.dismiss_focus_task_card();
                        s.menu = None;
                        if s.agent_bar_expanded() {
                            s.toggle_agent_bar();
                        }
                        if s.pin_mode() {
                            s.set_pin_mode(false);
                        }
                        if s.status == "ui.escape" {
                            s.status.clear();
                        }
                        Ok(())
                    });
                }
                if open.try_set(next) {
                    Ok(())
                } else {
                    Err("display popover signal disposed".to_owned())
                }
            },
        )
        .close_on_escape(true)
        .close_on_outside_click(true)
        .disabled_fn(move || !w.read(can_open_display_popover)),
    )
}

/// Compact `Display ▾` trigger button appended to the right end of the top-center Focus micro-bar.
pub(super) fn trigger(w: Window, open: Signal<bool>, popover: PopoverParts) -> View {
    let t = w.colors();
    let toggle_popover = popover.clone();
    let parts = use_button_parts(
        ButtonPartsConfig::new("cadio.hud:display_trigger", "Display", move || {
            toggle_popover.toggle()
        })
        .disabled_fn(move || !w.read(can_open_display_popover)),
    );
    let icon_state = computed(move || {
        w.changed.get();
        (open.get(), w.read(|s| s.dark))
    });
    named(
        w,
        "hud:display_trigger".to_owned(),
        None,
        None,
        parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .h_full()
                .px(px(8.))
                .flex_shrink_0()
                .cursor(Cursor::Pointer)
                .tooltip(tooltip_text(
                    t,
                    "Viewport shading, camera & selection".to_owned(),
                ))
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
                .active(|v| v.bg(crate::theme::nsh::pressed))
                .child(dynamic(move || {
                    let (is_open, dark) = icon_state.get();
                    let colors = crate::theme::tokens(dark);
                    let ink = if is_open {
                        colors.accent_ink
                    } else {
                        colors.dim
                    };
                    cadio_icon(crate::icons::CadioIcon::DisplayLayers, ink, 13.)
                }))
                .child(
                    text("Display")
                        .text_size(px(t.text_caption))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if open.get() {
                                crate::theme::nsh::accent_ink()
                            } else {
                                crate::theme::nsh::dim()
                            }
                        }),
                )
                .child(dynamic(move || {
                    let (is_open, dark) = icon_state.get();
                    let colors = crate::theme::tokens(dark);
                    let ink = if is_open {
                        colors.accent_ink
                    } else {
                        colors.dim
                    };
                    super::focus::focus_icon(crate::icons::FocusIcon::ChevronDown, ink, 10.)
                })),
        ),
    )
}

fn section_header(t: crate::theme::Tokens, label: &'static str) -> View {
    view().px(px(10.)).pt(px(6.)).pb(px(3.)).child(
        text(label)
            .text_size(px(t.text_micro))
            .font_weight(FontWeight::MEDIUM)
            .text_color(crate::theme::nsh::muted_foreground),
    )
}

fn hairline() -> View {
    view()
        .w_full()
        .h(px(1.))
        .my(px(3.))
        .bg(crate::theme::nsh::border)
}

struct DisplayRowSpec {
    name: &'static str,
    label: &'static str,
    icon: crate::icons::CadioIcon,
    command: &'static str,
    params: Value,
    active: bool,
    badge: Option<&'static str>,
}

fn display_row(w: Window, t: crate::theme::Tokens, spec: DisplayRowSpec) -> View {
    let run_params = spec.params.clone();
    let command = spec.command;
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{}", spec.name),
        spec.label,
        move || w.run(command, run_params.clone()),
    ));
    let active = spec.active;
    let ink = if active { t.accent_ink } else { t.dim };
    let mut item = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .w_full()
        .h(px(24.))
        .px(px(10.))
        .cursor(Cursor::Pointer)
        .bg(move || {
            if active {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            if active {
                v.bg(crate::theme::nsh::accent_soft)
            } else {
                v.bg(crate::theme::nsh::secondary)
            }
        })
        .active(|v| v.bg(crate::theme::nsh::pressed))
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .min_w_0()
                .child(cadio_icon(spec.icon, ink, 13.))
                .child(
                    text(spec.label)
                        .truncate()
                        .min_w_0()
                        .text_size(px(t.text_caption))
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
                ),
        );
    if let Some(badge) = spec.badge {
        item = item.child(
            text(badge)
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(t.text_micro))
                .text_color(move || {
                    if active {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::muted_foreground()
                    }
                }),
        );
    } else if active {
        item = item.child(cadio_icon(
            crate::icons::CadioIcon::Commit,
            t.accent_ink,
            12.,
        ));
    }
    named(
        w,
        spec.name.to_owned(),
        Some(spec.command.to_owned()),
        Some(spec.params),
        parts.bind_trigger(item),
    )
}

fn filter_segment(
    w: Window,
    t: crate::theme::Tokens,
    name: &'static str,
    label: &'static str,
    filter_value: &'static str,
    active: bool,
    fixed_width: Option<f32>,
) -> View {
    let params = json!({"filter": filter_value});
    let run_params = params.clone();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label,
        move || w.run("select.filter", run_params.clone()),
    ));
    let mut cell = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .h(px(22.))
        .px(px(6.))
        .cursor(Cursor::Pointer)
        .bg(move || {
            if active {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            if active {
                v.bg(crate::theme::nsh::accent_soft)
            } else {
                v.bg(crate::theme::nsh::secondary)
            }
        })
        .active(|v| v.bg(crate::theme::nsh::pressed))
        .child(
            text(label)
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
                        crate::theme::nsh::dim()
                    }
                }),
        );
    cell = match fixed_width {
        Some(width) => cell.w(px(width)).flex_shrink_0(),
        None => cell.flex_1(),
    };
    named(
        w,
        name.to_owned(),
        Some("select.filter".to_owned()),
        Some(params),
        parts.bind_trigger(cell),
    )
}

/// Full-viewport transparent backdrop mounted below the top-center bar to dismiss the
/// `Display` popover on outside clicks.
pub(super) fn backdrop_overlay(w: Window, open: Signal<bool>, popover: PopoverParts) -> View {
    view()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .z_index(24)
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            if !open.get() {
                return view().pointer_events(PointerEvents::None);
            }
            pane(
                w,
                "hud:display_backdrop",
                popover.bind_backdrop(
                    view()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .right(px(0.))
                        .bottom(px(0.))
                        .pointer_events(PointerEvents::Auto),
                ),
            )
        }))
}

/// Anchored Swiss floating `Display` popover right-aligned directly underneath `Display ▾`.
pub(super) fn popover_card(
    w: Window,
    open: Signal<bool>,
    popover: PopoverParts,
    compact: Memo<bool>,
) -> View {
    let snapshot = computed(move || {
        w.changed.get();
        w.camera_rev.get();
        w.read(|s| {
            let v = s.session().view();
            let c = v.camera();
            let mut right_cam = *c;
            right_cam.set_named_view(NamedView::Right);
            let right_active = (right_cam.yaw() - c.yaw()).cos() > 0.9999
                && (right_cam.pitch() - c.pitch()).abs() < 0.01;
            let (vp_w, vp_h) = s.handles.get("viewport").map_or_else(
                || (v.viewport().width, v.viewport().height),
                |h| (h.width, h.height),
            );
            let bar_w = s
                .handles
                .get("viewport:views")
                .map_or(415.0, |h| h.width.max(POPOVER_WIDTH));
            let section_bar_visible =
                v.section().enabled && !s.print_preview().enabled() && !s.panels().explode;
            DisplaySnapshot {
                dark: s.dark,
                display: v.display(),
                right_active,
                grid: v.grid(),
                projection: c.projection(),
                marquee: s.panels().marquee,
                filter: v.selection().filter(),
                vp_w,
                vp_h,
                bar_w,
                section_bar_visible,
            }
        })
    });

    view()
        .absolute()
        .top(move || {
            let top = if snapshot.get().section_bar_visible {
                62.0
            } else {
                30.0
            };
            px(top)
        })
        .right(move || {
            let snap = snapshot.get();
            let vp_w = if snap.vp_w > 0.0 { snap.vp_w } else { 1440.0 };
            let bar_right = (vp_w + snap.bar_w) * 0.5;
            let overflow = (bar_right - (vp_w - 8.0)).max(0.0);
            px(overflow)
        })
        .z_index(26)
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            if !open.get() {
                return view().pointer_events(PointerEvents::None);
            }
            let close_popover = popover.clone();
            nsh_core::element::on_key_with(
                "escape",
                KeyOptions {
                    when: When::Always,
                    ..Default::default()
                },
                move |_| {
                    let _ = close_popover.close();
                },
            );
            let snap = snapshot.get();
            let t = crate::theme::tokens(snap.dark);
            let vp_w = if snap.vp_w > 0.0 { snap.vp_w } else { 1440.0 };
            let vp_h = if snap.vp_h > 0.0 { snap.vp_h } else { 800.0 };
            let bar_top = if compact.get() { 98.0 } else { 10.0 };
            let popover_top = if snap.section_bar_visible { 62.0 } else { 30.0 };
            let avail_h = (vp_h - (bar_top + popover_top) - 8.0).max(32.0);
            let popover_w = POPOVER_WIDTH.min((vp_w - 16.0).max(160.0));
            let max_h = avail_h;

            let shading_styles = [
                (
                    "hud:display:style:shaded_edges",
                    "Shaded + Edges",
                    crate::icons::CadioIcon::StyleShadedEdges,
                    "shaded_edges",
                    DisplayStyle::ShadedEdges,
                ),
                (
                    "hud:display:style:shaded",
                    "Shaded",
                    crate::icons::CadioIcon::StyleShaded,
                    "shaded",
                    DisplayStyle::Shaded,
                ),
                (
                    "hud:display:style:wireframe",
                    "Wireframe",
                    crate::icons::CadioIcon::StyleWireframe,
                    "wireframe",
                    DisplayStyle::Wireframe,
                ),
                (
                    "hud:display:style:see_through",
                    "See-Through",
                    crate::icons::CadioIcon::StyleSeeThrough,
                    "see_through",
                    DisplayStyle::SeeThrough,
                ),
            ];

            let mut content = view().flex().flex_col().w_full().pb(px(6.));
            content = content.child(section_header(t, "Shading"));
            for (name, label, icon, style_key, style_enum) in shading_styles {
                content = content.child(display_row(
                    w,
                    t,
                    DisplayRowSpec {
                        name,
                        label,
                        icon,
                        command: "view.style",
                        params: json!({"style": style_key}),
                        active: snap.display == style_enum,
                        badge: None,
                    },
                ));
            }

            let ortho = snap.projection == Projection::Orthographic;
            content = content
                .child(hairline())
                .child(section_header(t, "Camera"))
                .child(display_row(
                    w,
                    t,
                    DisplayRowSpec {
                        name: "hud:display:camera:right",
                        label: "Right",
                        icon: crate::icons::CadioIcon::ViewRight,
                        command: "view.named",
                        params: json!({"name": "right"}),
                        active: snap.right_active,
                        badge: None,
                    },
                ))
                .child(display_row(
                    w,
                    t,
                    DisplayRowSpec {
                        name: "hud:display:camera:normal_to",
                        label: "Normal To",
                        icon: crate::icons::CadioIcon::NormalTo,
                        command: "view.normal_to",
                        params: json!({}),
                        active: false,
                        badge: None,
                    },
                ))
                .child(display_row(
                    w,
                    t,
                    DisplayRowSpec {
                        name: "hud:display:camera:grid",
                        label: "Grid",
                        icon: crate::icons::CadioIcon::ViewGrid,
                        command: "view.toggle_grid",
                        params: json!({}),
                        active: snap.grid,
                        badge: None,
                    },
                ))
                .child(display_row(
                    w,
                    t,
                    DisplayRowSpec {
                        name: "hud:display:camera:projection",
                        label: "Projection",
                        icon: crate::icons::CadioIcon::Projection,
                        command: "view.projection",
                        params: json!({}),
                        active: ortho,
                        badge: Some(if ortho { "Ortho" } else { "Persp" }),
                    },
                ))
                .child(hairline())
                .child(section_header(t, "Selection"))
                .child(display_row(
                    w,
                    t,
                    DisplayRowSpec {
                        name: "hud:display:selection:box_select",
                        label: "Box Select",
                        icon: crate::icons::CadioIcon::BoxSelect,
                        command: "select.box_mode",
                        params: json!({}),
                        active: snap.marquee,
                        badge: None,
                    },
                ))
                .child(
                    view().w_full().px(px(8.)).pt(px(4.)).child(
                        view()
                            .flex()
                            .flex_row()
                            .items_center()
                            .w_full()
                            .h(px(24.))
                            .bg(crate::theme::nsh::muted)
                            .border(px(1.))
                            .border_color(crate::theme::nsh::border)
                            .child(filter_segment(
                                w,
                                t,
                                "hud:display:filter:both",
                                "Faces + Edges",
                                "both",
                                snap.filter == PickFilter::Both,
                                Some(102.0),
                            ))
                            .child(view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border))
                            .child(filter_segment(
                                w,
                                t,
                                "hud:display:filter:faces",
                                "Faces",
                                "faces",
                                snap.filter == PickFilter::Faces,
                                None,
                            ))
                            .child(view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border))
                            .child(filter_segment(
                                w,
                                t,
                                "hud:display:filter:edges",
                                "Edges",
                                "edges",
                                snap.filter == PickFilter::Edges,
                                None,
                            )),
                    ),
                );

            let card_body = if max_h < POPOVER_ESTIMATED_HEIGHT {
                view()
                    .w(px(popover_w))
                    .max_h(px(max_h))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .rounded(ely_nsh_base::tokens::radius::NONE)
                    .bg(crate::theme::nsh::card)
                    .border(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .pointer_events(PointerEvents::Auto)
                    .child(
                        scroll()
                            .max_h(px((max_h - 2.0).max(28.0)))
                            .min_h(px(0.))
                            .child(content),
                    )
            } else {
                view()
                    .w(px(popover_w))
                    .flex()
                    .flex_col()
                    .rounded(ely_nsh_base::tokens::radius::NONE)
                    .bg(crate::theme::nsh::card)
                    .border(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .pointer_events(PointerEvents::Auto)
                    .child(content)
            };

            pane(w, "hud:display_popover", popover.bind_content(card_body))
        }))
}
