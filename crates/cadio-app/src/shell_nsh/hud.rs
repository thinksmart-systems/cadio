//! The orientation cube uses the viewport camera basis and the same named-view commands as the ribbon.
use super::controls::{Window, context as actions, named, pane};
use cadio_viewer::{NamedView, Vec3};
use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::json;

const AXES: [Vec3; 3] = [
    Vec3::new(1., 0., 0.),
    Vec3::new(0., 1., 0.),
    Vec3::new(0., 0., 1.),
];

pub(super) fn compass(w: Window) -> View {
    let dark = computed(move || {
        w.changed.get();
        w.read(|s| s.dark)
    });
    let z_up = computed(move || {
        w.changed.get();
        w.read(|s| s.session().view().camera().z_up())
    });
    let hide_compass = computed(move || {
        w.changed.get();
        w.read(super::state::Workbench::sketch_open)
    });
    let display_open = signal(false);
    let display_popover = super::hud_display::use_display_popover(w, display_open);
    let body_popover = display_popover.clone();
    view()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(dynamic(move || {
            dark.get();
            z_up.get();
            compass_body(w, hide_compass.get(), display_open, body_popover.clone())
        }))
        .child(super::focus::sketch_toolbar(w))
}

fn compass_body(
    w: Window,
    hide_compass: bool,
    display_open: Signal<bool>,
    display_popover: nsh_ui_sdk::PopoverParts,
) -> View {
    let camera = computed(move || {
        w.changed.get();
        w.camera_rev.get();
        w.read(|wb| *wb.session().view().camera())
    });
    let t = w.colors();
    let hud_dark = crate::theme::tokens(true);
    let compass_pane = (!hide_compass).then(|| {
        let project = move |p: Vec3, radius: f32| {
            let (_, right, up) = camera.get().basis();
            [44. + radius * p.dot(right), 38. - radius * p.dot(up)]
        };
        let drawing = canvas(move || {
            let (forward, _, _) = camera.get().basis();
            let mut p = Painter::new();
            let corners: [Vec3; 8] = std::array::from_fn(|i| {
                Vec3::new(
                    if i & 1 == 0 { -1. } else { 1. },
                    if i & 2 == 0 { -1. } else { 1. },
                    if i & 4 == 0 { -1. } else { 1. },
                )
            });
            let faces = [
                ([1, 3, 7, 5], AXES[0]),
                ([0, 4, 6, 2], AXES[0] * -1.),
                ([2, 6, 7, 3], AXES[1]),
                ([0, 1, 5, 4], AXES[1] * -1.),
                ([4, 5, 7, 6], AXES[2]),
                ([0, 2, 3, 1], AXES[2] * -1.),
            ];
            for front in [false, true] {
                if front {
                    for (indices, normal) in faces {
                        if normal.dot(forward) >= 0. {
                            continue;
                        }
                        let [[x, y], [u, v], [a, b], [c, d]] =
                            indices.map(|idx| project(corners[idx], 13.5));
                        p = p
                            .begin_path()
                            .fill_color(color!(hud_dark, chip))
                            .global_alpha(0.38)
                            .move_to(x, y)
                            .line_to(u, v)
                            .line_to(a, b)
                            .line_to(c, d)
                            .close_path()
                            .fill()
                            .global_alpha(1.);
                    }
                }
                p = p
                    .begin_path()
                    .line_width(if front { 1.25 } else { 0.85 })
                    .stroke_color(if front {
                        color!(hud_dark, dim)
                    } else {
                        color!(hud_dark, rule)
                    });
                for (i, corner) in corners.iter().enumerate() {
                    for (axis, _) in AXES.iter().enumerate() {
                        let bit = 1 << axis;
                        if i & bit != 0 {
                            continue;
                        }
                        let visible = AXES.iter().enumerate().any(|(face, n)| {
                            face != axis
                                && n.dot(forward) * if i & (1 << face) == 0 { -1. } else { 1. } < 0.
                        });
                        if visible != front {
                            continue;
                        }
                        let [x, y] = project(*corner, 13.5);
                        let [u, v] = project(corners[i | bit], 13.5);
                        p = p.move_to(x, y).line_to(u, v);
                    }
                }
                p = p.stroke();
            }
            for (i, ink) in [color!(t, axis_x), color!(t, axis_y), color!(t, axis_z)]
                .into_iter()
                .enumerate()
            {
                let axis = AXES[i];
                let [x, y] = project(axis, 24.);
                p = p
                    .begin_path()
                    .stroke_color(if axis.dot(forward) > 0.05 {
                        color!(hud_dark, muted)
                    } else {
                        ink
                    })
                    .line_width(1.5)
                    .move_to(44., 38.)
                    .line_to(x, y)
                    .stroke();
            }
            p
        })
        .w_full()
        .h_full()
        .pointer_events(nsh_core::PointerEvents::None);
        let z_up = w.read(|s| s.session().view().camera().z_up());
        let mut cube = view()
            .relative()
            .w_full()
            .h(px(76.))
            .cursor(Cursor::Pointer)
            .on_press(move |e: &PressEvent| {
                let click = [e.position.x.0, e.position.y.0];
                let (forward, right, up) = camera.get().basis();
                let proj = |p: Vec3| [44. + 13.5 * p.dot(right), 38. - 13.5 * p.dot(up)];
                let corners: [Vec3; 8] = std::array::from_fn(|i| {
                    Vec3::new(
                        if i & 1 == 0 { -1. } else { 1. },
                        if i & 2 == 0 { -1. } else { 1. },
                        if i & 4 == 0 { -1. } else { 1. },
                    )
                });
                let faces: [([usize; 4], Vec3, &'static str); 6] = [
                    ([1, 3, 7, 5], AXES[0], "right"),
                    ([0, 4, 6, 2], AXES[0] * -1., "left"),
                    ([2, 6, 7, 3], AXES[1], if z_up { "back" } else { "top" }),
                    (
                        [0, 1, 5, 4],
                        AXES[1] * -1.,
                        if z_up { "front" } else { "bottom" },
                    ),
                    ([4, 5, 7, 6], AXES[2], if z_up { "top" } else { "front" }),
                    (
                        [0, 2, 3, 1],
                        AXES[2] * -1.,
                        if z_up { "bottom" } else { "back" },
                    ),
                ];
                let point_in_quad = |pt: [f32; 2], q: [[f32; 2]; 4]| -> bool {
                    let mut pos = 0;
                    let mut neg = 0;
                    for k in 0..4 {
                        let a = q[k];
                        let b = q[(k + 1) % 4];
                        let cross = (b[0] - a[0]) * (pt[1] - a[1]) - (b[1] - a[1]) * (pt[0] - a[0]);
                        if cross > 0.0 {
                            pos += 1;
                        } else if cross < 0.0 {
                            neg += 1;
                        }
                    }
                    pos == 0 || neg == 0
                };
                let mut best: Option<(f32, &'static str)> = None;
                for (indices, normal, view_name) in faces {
                    let facing = normal.dot(forward);
                    if facing >= -0.05 {
                        continue;
                    }
                    let quad = indices.map(|idx| proj(corners[idx]));
                    if point_in_quad(click, quad) && best.is_none_or(|(b, _)| facing < b) {
                        best = Some((facing, view_name));
                    }
                }
                if let Some((_, view_name)) = best {
                    match view_name {
                        "front" | "right" | "top" => {
                            let _ = w.run("view.named", json!({"name": view_name}));
                        }
                        "left" => {
                            w.viewport_event(|s| {
                                s.session_mut()
                                    .view_mut()
                                    .camera_mut()
                                    .set_orbit(-std::f32::consts::FRAC_PI_2, 0.0);
                                Ok(())
                            });
                        }
                        "back" => {
                            w.viewport_event(|s| {
                                s.session_mut()
                                    .view_mut()
                                    .camera_mut()
                                    .set_orbit(std::f32::consts::PI, 0.0);
                                Ok(())
                            });
                        }
                        "bottom" => {
                            w.viewport_event(|s| {
                                s.session_mut()
                                    .view_mut()
                                    .camera_mut()
                                    .set_orbit(0.0, -std::f32::consts::FRAC_PI_2 + 1.0e-3);
                                Ok(())
                            });
                        }
                        _ => {}
                    }
                }
            })
            .child(
                drawing
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .w(px(88.))
                    .h(px(76.)),
            );
        let light_ink = color!(crate::theme::tokens(false), card);
        for (i, (label, view_name, ink)) in [
            ("X", "right", color!(t, axis_x)),
            ("Y", if z_up { "front" } else { "top" }, color!(t, axis_y)),
            ("Z", if z_up { "top" } else { "front" }, color!(t, axis_z)),
        ]
        .into_iter()
        .enumerate()
        {
            let axis = AXES[i];
            let btn_name = format!("compass:{}", label.to_ascii_lowercase());
            let params = json!({"name": view_name});
            let run_params = params.clone();
            let parts = use_button_parts(ButtonPartsConfig::new(
                format!("cadio.{btn_name}"),
                label,
                move || w.run("view.named", run_params.clone()),
            ));
            let pill = view()
                .absolute()
                .left(move || px(project(axis, 24.)[0] - 8.))
                .top(move || px(project(axis, 24.)[1] - 8.))
                .w(px(15.))
                .h(px(15.))
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor(Cursor::Pointer)
                .bg(move || {
                    if axis.dot(camera.get().basis().0) > 0.05 {
                        color!(t, chip)
                    } else {
                        ink
                    }
                })
                .child(
                    text(label)
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            if axis.dot(camera.get().basis().0) > 0.05 {
                                color!(t, ink)
                            } else {
                                light_ink
                            }
                        }),
                );
            cube = cube.child(named(
                w,
                btn_name,
                Some("view.named".into()),
                Some(params),
                parts.bind_trigger(pill),
            ));
        }
        view()
            .absolute()
            .left(px(12.))
            .top(px(12.))
            .w(px(88.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(cube)
    });
    let strip = {
        let mut bar = view()
            .flex()
            .flex_row()
            .items_center()
            .h(px(26.))
            .border(px(1.))
            .border_color(crate::theme::nsh::border)
            .bg(crate::theme::nsh::card)
            .overflow_hidden();
        let views: [(&str, &str, crate::icons::FocusIcon, Option<NamedView>); 4] = [
            (
                "Iso",
                "iso",
                crate::icons::FocusIcon::Cube,
                Some(NamedView::Iso),
            ),
            (
                "Top",
                "top",
                crate::icons::FocusIcon::ViewTop,
                Some(NamedView::Top),
            ),
            (
                "Front",
                "front",
                crate::icons::FocusIcon::ViewFront,
                Some(NamedView::Front),
            ),
            ("Fit", "fit", crate::icons::FocusIcon::ViewFit, None),
        ];
        for (idx, (label, name, icon, named_view)) in views.into_iter().enumerate() {
            if idx > 0 {
                bar = bar.child(view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border));
            }
            let (cmd, params, btn_name) = match named_view {
                Some(_) => (
                    "view.named",
                    json!({"name": name}),
                    format!("compass:{name}"),
                ),
                None => ("view.fit", json!({}), "compass:fit".to_owned()),
            };
            let run_params = params.clone();
            let parts = use_button_parts(ButtonPartsConfig::new(
                format!("cadio.{btn_name}"),
                label,
                move || w.run(cmd, run_params.clone()),
            ));
            let active = move || {
                named_view.is_some_and(|v| {
                    let c = camera.get();
                    let mut target = c;
                    target.set_named_view(v);
                    (target.yaw() - c.yaw()).cos() > 0.9999
                        && (target.pitch() - c.pitch()).abs() < 0.01
                })
            };
            let btn = named(
                w,
                btn_name,
                Some(cmd.into()),
                Some(params),
                parts.bind_trigger(
                    view()
                        .relative()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(5.))
                        .h_full()
                        .px(px(9.))
                        .flex_shrink_0()
                        .cursor(Cursor::Pointer)
                        .bg(move || {
                            if active() {
                                crate::theme::nsh::accent_soft()
                            } else {
                                AdaptiveColor::TRANSPARENT
                            }
                        })
                        .hover(move |v| {
                            if active() {
                                v.bg(crate::theme::nsh::accent_soft)
                            } else {
                                v.bg(crate::theme::nsh::secondary)
                            }
                        })
                        .child(super::focus::focus_icon(icon, t.dim, 13.))
                        .child(
                            text(label)
                                .text_size(px(t.text_caption))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    if active() {
                                        crate::theme::nsh::accent_ink()
                                    } else {
                                        crate::theme::nsh::dim()
                                    }
                                }),
                        ),
                ),
            );
            bar = bar.child(btn);
        }
        // Compact 5-icon Viewport Inspection & Display Micro-Bar separated by a 1px hairline.
        let inspect = computed(move || {
            w.changed.get();
            w.read(|s| {
                let v = s.session().view();
                (
                    v.render_mode() == cadio_viewer::RenderMode::StudioRt,
                    v.section().enabled && !s.print_preview().enabled(),
                    s.panels().explode || v.explode() > 0.,
                    s.panels().measure,
                )
            })
        });
        bar = bar.child(view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border));
        let micro_items: [(&str, &str, crate::icons::FocusIcon, &str, usize); 4] = [
            (
                "focus:view:rt",
                "Studio RT",
                crate::icons::FocusIcon::Aperture,
                "view.render_mode",
                0,
            ),
            (
                "focus:view:section",
                "Section",
                crate::icons::FocusIcon::SectionCutaway,
                "view.section",
                1,
            ),
            (
                "focus:view:explode",
                "Explode",
                crate::icons::FocusIcon::Explode,
                "view.explode",
                2,
            ),
            (
                "focus:view:measure",
                "Measure",
                crate::icons::FocusIcon::Ruler,
                "ui.toggle_measure",
                3,
            ),
        ];
        for (idx, (btn_name, label, icon, cmd, slot)) in micro_items.into_iter().enumerate() {
            if idx > 0 {
                bar = bar.child(view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border));
            }
            let parts = use_button_parts(ButtonPartsConfig::new(
                format!("cadio.{btn_name}"),
                label,
                move || {
                    let _ = display_open.try_set(false);
                    if cmd == "view.section" {
                        w.workbench_event(|s| {
                            s.close_explode_popover();
                            Ok(())
                        });
                    }
                    w.run(cmd, json!({}))
                },
            ));
            let active = move || {
                let (rt, sec, exp, meas) = inspect.get();
                match slot {
                    0 => rt,
                    1 => sec,
                    2 => exp,
                    _ => meas,
                }
            };
            let btn = named(
                w,
                btn_name.to_owned(),
                Some(cmd.into()),
                Some(json!({})),
                parts.bind_trigger(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .w(px(26.))
                        .h_full()
                        .flex_shrink_0()
                        .cursor(Cursor::Pointer)
                        .tooltip(super::controls::tooltip_text(t, label.to_owned()))
                        .bg(move || {
                            if active() {
                                crate::theme::nsh::accent_soft()
                            } else {
                                AdaptiveColor::TRANSPARENT
                            }
                        })
                        .hover(move |v| {
                            if active() {
                                v.bg(crate::theme::nsh::accent_soft)
                            } else {
                                v.bg(crate::theme::nsh::secondary)
                            }
                        })
                        .child(dynamic(move || {
                            let ink = if active() { t.accent_ink } else { t.dim };
                            super::focus::focus_icon(icon, ink, 13.)
                        })),
                ),
            );
            bar = bar.child(btn);
        }
        bar = bar
            .child(view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border))
            .child(super::hud_display::trigger(
                w,
                display_open,
                display_popover.clone(),
            ));
        bar
    };
    let compact = computed(move || {
        w.changed.get();
        w.read(|s| (1.0..580.).contains(&s.session().view().viewport().width))
    });
    let zoom = {
        let mut stack = view()
            .absolute()
            .right(px(12.))
            .bottom(px(14.))
            .flex()
            .flex_col()
            .bg(crate::theme::nsh::card)
            .border(px(1.))
            .border_color(crate::theme::nsh::border);
        let items = [
            (
                "nav:zoom_in",
                "Zoom in",
                crate::icons::FocusIcon::ZoomPlus,
                "view.zoom",
                json!({"factor": 0.8}),
            ),
            (
                "nav:zoom_out",
                "Zoom out",
                crate::icons::FocusIcon::ZoomMinus,
                "view.zoom",
                json!({"factor": 1.25}),
            ),
            (
                "nav:fit",
                "Zoom fit",
                crate::icons::FocusIcon::ViewFit,
                "view.fit",
                json!({}),
            ),
        ];
        for (idx, (name, label, icon, id, params)) in items.into_iter().enumerate() {
            if idx > 0 {
                stack = stack.child(view().w_full().h(px(1.)).bg(crate::theme::nsh::border));
            }
            let run_params = params.clone();
            let parts = use_button_parts(ButtonPartsConfig::new(
                format!("cadio.{name}"),
                label,
                move || w.run(id, run_params.clone()),
            ));
            let btn = named(
                w,
                name.into(),
                Some(id.into()),
                Some(params),
                parts.bind_trigger(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .w(px(26.))
                        .h(px(26.))
                        .flex_shrink_0()
                        .cursor(Cursor::Pointer)
                        .hover(|v| v.bg(crate::theme::nsh::secondary))
                        .child(super::focus::focus_icon(icon, t.dim, 13.)),
                ),
            );
            stack = stack.child(btn);
        }
        stack
    };
    let mut overlay = view()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .pointer_events(nsh_core::PointerEvents::BoxNone);
    if let Some(compass_pane) = compass_pane {
        overlay = overlay.child(pane(w, "viewport:compass", compass_pane));
    }
    let top_bar = view()
        .relative()
        .flex()
        .flex_col()
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(pane(w, "viewport:views", strip))
        .child(super::hud_display::popover_card(
            w,
            display_open,
            display_popover.clone(),
            compact,
        ));
    overlay
        .child(super::hud_display::backdrop_overlay(
            w,
            display_open,
            display_popover,
        ))
        .child(
            view()
                .absolute()
                .top(move || px(if compact.get() { 98. } else { 10. }))
                .left(px(0.))
                .right(px(0.))
                .z_index(25)
                .flex()
                .flex_col()
                .items_center()
                .pointer_events(nsh_core::PointerEvents::BoxNone)
                .child(top_bar)
                .child(super::focus_panels::hud_inspection_popover(w)),
        )
        .child(zoom.bottom(move || px(if compact.get() { 62. } else { 14. })))
        .child(nav(w))
}

/// Rollback preview return banner. The wrapper is transparent to hit testing except at its
/// controls, so it leaves the viewport available for CAD input.
fn nav(w: Window) -> View {
    let preview = computed(move || {
        w.changed.get();
        w.read(|s| s.previewed_task())
    });
    let t = w.colors();
    let wrapper = view()
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .bottom(px(14.))
        .flex()
        .flex_col()
        .items_center()
        .pointer_events(nsh_core::PointerEvents::BoxNone);
    wrapper.child(dynamic(move || {
        if preview.get().is_none() {
            return view().pointer_events(nsh_core::PointerEvents::None);
        }
        let back = actions::command(w, "context:return_current", "Current model")
            .w_full()
            .h(px(25.))
            .items_center()
            .bg(crate::theme::nsh::card)
            .hover(move |v| v.bg(crate::theme::nsh::secondary));
        view()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(35.))
            .pointer_events(nsh_core::PointerEvents::BoxNone)
            .child(
                view()
                    .h(px(29.))
                    .px(px(11.))
                    .justify_center()
                    .bg(crate::theme::nsh::foreground)
                    .child(
                        text("Before · Read only")
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::card),
                    ),
            )
            .child(pane(
                w,
                "viewport:nav",
                view()
                    .w(px(118.))
                    .h(px(31.))
                    .p(px(2.))
                    .border(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .bg(crate::theme::nsh::card)
                    .child(back),
            ))
    }))
}
