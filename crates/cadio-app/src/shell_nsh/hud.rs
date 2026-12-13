//! The orientation cube uses the viewport camera basis and the same named-view commands as the ribbon.
use super::controls::{Window, button, context as actions, local_button, metrics, pane, sketch};
use cadio_viewer::{NamedView, Vec3};
use nsh_core::prelude::*;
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
            compass_body(w)
        }))
}

fn compass_body(w: Window) -> View {
    let camera = computed(move || {
        w.changed.get();
        w.read(|wb| *wb.session().view().camera())
    });
    let t = w.colors();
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
                        .fill_color(color!(t, chip))
                        .global_alpha(0.30)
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
                .line_width(if front { 1.25 } else { 0.9 })
                .stroke_color(if front {
                    color!(t, dim)
                } else {
                    color!(t, rule)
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
                    color!(t, muted)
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
    let mut cube = view()
        .relative()
        .w_full()
        .h(px(76.))
        .rounded(px(t.radius_card))
        .border(px(1.))
        .border_color(color!(t, card_border))
        .bg(color!(t, card))
        .child(
            drawing
                .absolute()
                .top(px(-1.))
                .left(px(-1.))
                .w(px(88.))
                .h(px(76.)),
        );
    let z_up = w.read(|s| s.session().view().camera().z_up());
    for (i, (label, view, ink)) in [
        ("X", "right", color!(t, axis_x)),
        ("Y", if z_up { "front" } else { "top" }, color!(t, axis_y)),
        ("Z", if z_up { "top" } else { "front" }, color!(t, axis_z)),
    ]
    .into_iter()
    .enumerate()
    {
        let axis = AXES[i];
        cube = cube.child(
            button(
                w,
                format!("compass:{}", label.to_ascii_lowercase()),
                label,
                "view.named",
                json!({"name":view}),
            )
            .absolute()
            .left(move || px(project(axis, 24.)[0] - 8.))
            .top(move || px(project(axis, 24.)[1] - 8.))
            .w(px(14.))
            .h(px(14.))
            .px(px(0.))
            .justify_center()
            .rounded(px(7.))
            .bg(move || {
                if axis.dot(camera.get().basis().0) > 0.05 {
                    color!(t, chip)
                } else {
                    ink
                }
            }),
        );
    }
    let mut strip = view()
        .flex()
        .flex_row()
        .w(px(204.))
        .p(px(2.))
        .rounded(px(t.radius_card))
        .border(px(1.))
        .border_color(color!(t, rule))
        .bg(color!(t, card));
    for (label, name, v) in [
        ("Iso", "iso", NamedView::Iso),
        ("Top", "top", NamedView::Top),
        ("Front", "front", NamedView::Front),
        ("Right", "right", NamedView::Right),
    ] {
        strip = strip.child(
            button(
                w,
                format!("compass:{name}"),
                label,
                "view.named",
                json!({"name":name}),
            )
            .flex_1()
            .px(px(0.))
            .h(px(25.))
            .justify_center()
            .bg(move || {
                let c = camera.get();
                let mut target = c;
                target.set_named_view(v);
                if (target.yaw() - c.yaw()).cos() > 0.9999
                    && (target.pitch() - c.pitch()).abs() < 0.01
                {
                    color!(t, accent_soft)
                } else {
                    color!(t, card)
                }
            }),
        );
    }
    let compact = computed(move || {
        w.changed.get();
        w.read(|s| (1.0..430.).contains(&s.session().view().viewport().width))
    });
    let mut zoom = view()
        .absolute()
        .right(px(10.))
        .bottom(px(14.))
        .flex()
        .flex_col()
        .p(px(2.))
        .bg(color!(t, card))
        .border(px(1.))
        .border_color(color!(t, rule));
    for (name, label, id, params) in [
        ("nav:zoom_in", "+", "view.zoom", json!({"factor":0.8})),
        ("nav:zoom_out", "−", "view.zoom", json!({"factor":1.25})),
        ("nav:fit", "Fit", "view.fit", json!({})),
    ] {
        zoom = zoom.child(
            button(w, name, label, id, params)
                .w(px(29.))
                .h(px(25.))
                .px(px(0.))
                .justify_center()
                .bg(color!(t, card)),
        );
    }
    view()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(pane(
            w,
            "viewport:compass",
            view()
                .absolute()
                .right(px(12.))
                .top(px(t.gap))
                .w(px(88.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(cube),
        ))
        .child(
            view()
                .absolute()
                .top(move || px(if compact.get() { 98. } else { 10. }))
                .left(px(0.))
                .right(px(0.))
                .flex()
                .flex_col()
                .items_center()
                .pointer_events(nsh_core::PointerEvents::BoxNone)
                .child(pane(w, "viewport:views", strip)),
        )
        .child(zoom.bottom(move || px(if compact.get() { 62. } else { 14. })))
        .child(nav(w))
}

fn view_number(
    w: Window,
    name: &'static str,
    command: &'static str,
    key: &'static str,
    value: f64,
) -> impl IntoElement {
    let t = w.colors();
    nsh_core::element::input()
        .test_id(name)
        .w(px(56.))
        .h(px(23.))
        .bg(color!(t, chip))
        .text_color(color!(t, ink))
        .value(move || format!("{value:.2}"))
        .on_submit(move |v: &str| {
            if let Ok(n) = v.parse::<f64>()
                && n.is_finite()
            {
                let _ = w.run(command, json!({(key):n}));
            }
        })
}

/// The original navigation strip stays centered under the model. The wrapper is transparent to
/// hit testing except at its controls, so it leaves the viewport available for CAD input.
fn nav(w: Window) -> View {
    let more = signal(false);
    let suggestions = computed(move || {
        w.changed.get();
        w.read(actions::suggestions)
    });
    let context = computed(move || {
        w.changed.get();
        w.read(|s| {
            let centres = if s.panels().measure && s.imported_workspace() {
                metrics::centroid_distance(s)
                    .map(|d| format!("Centre distance · {d:.2} {}", s.session().unit().as_str()))
            } else {
                None
            };
            (centres, s.session().view().viewport().width)
        })
    });
    let states = computed(move || {
        w.changed.get();
        w.read(|s| {
            let v = s.session().view();
            (
                v.camera().projection(),
                v.section(),
                s.panels().measure,
                v.grid(),
                s.panels().marquee,
                s.gizmo().mode,
                s.panels().explode,
                v.explode(),
                s.previewed_task(),
                s.mode() == crate::workspace::Mode::Model
                    && s.task.is_none()
                    && s.typed.active().is_none()
                    && s.bore_selected()
                    && s.projected_gizmos().iter().any(|g| g.handle.is_bore()),
            )
        })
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
        let (projection, section, measure, grid, marquee, gizmo, explode, factor, preview, bore) =
            states.get();
        if preview.is_some() {
            let back = local_button(w, "context:return_current", "Current model", move || {
                w.workbench_event(|s| {
                    s.end_task_preview();
                    Ok(())
                });
            })
            .h(px(25.))
            .items_center()
            .bg(color!(t, card))
            .hover(move |v| v.bg(color!(t, hover)));
            return view()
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
                        .bg(color!(t, ink))
                        .child(
                            text("Before · Read only")
                                .text_size(px(t.text_caption))
                                .text_color(color!(t, card)),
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
                        .border_color(color!(t, rule))
                        .bg(color!(t, card))
                        .child(back),
                ));
        }
        let ortho = projection == cadio_viewer::Projection::Orthographic;
        let active = |control: View, on| {
            control.bg(if on {
                color!(t, accent_soft)
            } else {
                color!(t, card)
            })
        };
        let mut column = view()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .pointer_events(nsh_core::PointerEvents::BoxNone);
        if section.enabled {
            let mut tools = view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .p(px(4.))
                .rounded(px(t.radius_card))
                .border(px(1.))
                .border_color(color!(t, card_border))
                .bg(color!(t, card));
            for axis in ["x", "y", "z"] {
                tools = tools.child(active(
                    button(
                        w,
                        format!("section:axis:{axis}"),
                        axis.to_uppercase(),
                        "view.section",
                        json!({"axis":axis}),
                    ),
                    section.axis.as_str() == axis,
                ));
            }
            tools = tools
                .child(button(
                    w,
                    "section:minus",
                    "−",
                    "view.section",
                    json!({"offset":section.offset-1.}),
                ))
                .child(view_number(
                    w,
                    "section:offset",
                    "view.section",
                    "offset",
                    f64::from(section.offset),
                ))
                .child(button(
                    w,
                    "section:plus",
                    "+",
                    "view.section",
                    json!({"offset":section.offset+1.}),
                ))
                .child(button(
                    w,
                    "section:flip",
                    "Flip",
                    "view.section",
                    json!({"flip":!section.flip}),
                ))
                .child(button(
                    w,
                    "section:close",
                    "Done",
                    "view.section",
                    json!({"enabled":false}),
                ));
            column = column.child(pane(w, "viewport:section", tools));
        }
        if explode {
            let steps = view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .p(px(4.))
                .rounded(px(t.radius_card))
                .border(px(1.))
                .border_color(color!(t, card_border))
                .bg(color!(t, card))
                .child(view_number(
                    w,
                    "explode:factor",
                    "view.explode",
                    "factor",
                    f64::from(factor),
                ))
                .child(
                    text("%")
                        .text_size(px(t.text_caption))
                        .text_color(color!(t, ink))
                        .px(px(4.)),
                )
                .child(button(
                    w,
                    "explode:minus",
                    "−",
                    "view.explode",
                    json!({"factor":(factor-5.).max(0.)}),
                ))
                .child(button(
                    w,
                    "explode:plus",
                    "+",
                    "view.explode",
                    json!({"factor":(factor+5.).min(100.)}),
                ))
                .child(button(
                    w,
                    "explode:reset",
                    "Reset",
                    "view.explode",
                    json!({"factor":0.}),
                ))
                .child(button(
                    w,
                    "explode:close",
                    "Done",
                    "view.explode",
                    json!({"open":false}),
                ));
            column = column.child(pane(w, "viewport:explode", steps));
        }
        let mut strip = view()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .p(px(4.))
            .rounded(px(t.radius_card))
            .border(px(1.))
            .border_color(color!(t, card_border))
            .bg(color!(t, card))
            .child(active(
                button(
                    w,
                    "nav:projection",
                    if ortho { "Ortho" } else { "Persp" },
                    "view.projection",
                    json!({}),
                )
                .w(px(40.))
                .px(px(6.))
                .justify_center(),
                ortho,
            ));
        for (name, label, id, on) in [
            ("normal_to", "Normal to", "view.normal_to", false),
            ("section", "Section", "view.section", section.enabled),
            ("measure", "Measure", "ui.toggle_measure", measure),
            ("grid", "Grid", "view.toggle_grid", grid),
            ("box_select", "Box select", "select.box_mode", marquee),
            (
                "gizmo",
                "Gizmo",
                "ui.gizmo_mode",
                matches!(
                    gizmo,
                    crate::manipulator::GizmoMode::Move | crate::manipulator::GizmoMode::Rotate
                ),
            ),
            ("explode", "Explode", "view.explode", explode || factor > 0.),
        ] {
            strip = strip.child(active(
                button(w, format!("nav:{name}"), label, id, json!({})),
                on,
            ));
        }
        if bore && !measure && !marquee && !section.enabled && !explode {
            strip = view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .p(px(2.))
                .w(px(192.))
                .h(px(31.))
                .justify_center()
                .border(px(1.))
                .border_color(color!(t, rule))
                .bg(color!(t, card))
                .child(
                    super::controls::local_button(w, "context:edit_bore", "Edit bore", move || {
                        w.workbench_event(|s| {
                            if let Some(h) = s
                                .projected_gizmos()
                                .into_iter()
                                .find(|g| g.handle.is_bore())
                            {
                                s.begin_gizmo(&h.handle.name, h.start)?;
                                s.end_gizmo()?;
                            }
                            Ok(())
                        })
                    })
                    .bg(color!(t, card))
                    .h(px(25.))
                    .w(px(80.))
                    .justify_center(),
                )
                .child(
                    button(
                        w,
                        "context:source",
                        "Source",
                        "ui.source_mode",
                        json!({"mode":"rust"}),
                    )
                    .w(px(72.))
                    .h(px(25.))
                    .bg(color!(t, card))
                    .justify_center(),
                )
                .child(
                    button(w, "nav:measure", "Measure", "ui.toggle_measure", json!({}))
                        .h(px(25.))
                        .w(px(26.))
                        .bg(color!(t, card)),
                );
        }
        let (centres, width) = context.get();
        if let Some(c) = w.sketch_context.get() {
            if more.get() {
                column = column.child(pane(w, "viewport:navigation", strip));
            }
            strip = sketch::context_bar(w, c, width, more);
        } else if !bore
            && !measure
            && !marquee
            && !section.enabled
            && !explode
            && let Some(model) = suggestions.get()
        {
            if more.get() {
                column = column.child(pane(w, "viewport:navigation", strip));
            }
            strip = actions::bar(w, model, width, more);
        } else if width >= 260.
            && !marquee
            && !section.enabled
            && !explode
            && let Some(label) = centres
        {
            if more.get() {
                column = column.child(pane(w, "viewport:navigation", strip));
            }
            strip = view()
                .flex()
                .flex_row()
                .items_center()
                .p(px(2.))
                .h(px(31.))
                .w(px(242.))
                .border(px(1.))
                .border_color(color!(t, rule))
                .bg(color!(t, card))
                .child(
                    text(label)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .px(px(4.))
                        .text_size(px(t.text_caption))
                        .text_color(color!(t, ink)),
                )
                .child(
                    local_button(w, "context:navigation", "⋯", move || {
                        more.set(!more.get_untracked())
                    })
                    .bg(color!(t, card)),
                );
            strip = strip.child(
                button(
                    w,
                    "context:close_measure",
                    "×",
                    "ui.toggle_measure",
                    json!({}),
                )
                .tooltip(super::controls::tooltip_text(t, "Close measurement".into()))
                .bg(color!(t, card)),
            );
        }
        column.child(pane(w, "viewport:nav", strip))
    }))
}
