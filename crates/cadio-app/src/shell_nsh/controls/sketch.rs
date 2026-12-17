//! Direct sketch tools share their handles and command arguments with the CAD agent.
use super::*;
use crate::shell_nsh::state::{SketchContext, SketchPhase};
fn finish(w: Window, extrude: bool) -> View {
    let name = "sketch:close";
    let value = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.sketch_buffer().trim().to_owned(),
                s.sketch_draft().is_some_and(|d| d.entering_depth()),
                s.sketch_draft().is_some_and(|d| d.sizing_rectangle()),
            )
        })
    });
    view().child(dynamic(move || {
        let (v, depth, sizing) = value.get();
        let commit = if v.is_empty() {
            button(
                w,
                name,
                if depth || extrude {
                    "Extrude"
                } else {
                    "Finish"
                },
                "sketch.close",
                json!({}),
            )
        } else {
            button(
                w,
                name,
                if depth {
                    "Extrude"
                } else if sizing {
                    "Extrude…"
                } else {
                    "Apply input"
                },
                "sketch.input",
                json!({"value":v}),
            )
        };
        commit
            .bg(crate::theme::nsh::foreground)
            .hover(move |v| v.bg(crate::theme::nsh::dim))
            .h(px(25.))
            .w(px(90.))
            .justify_center()
    }))
}
pub(super) fn bar(w: Window, inspector: Memo<bool>) -> View {
    let layout = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.window_width < 1180.,
                s.window_width < 780.,
                !s.session().view().selection().picks().is_empty(),
            )
        })
    });
    let active = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.sketch_draft().map(|d| d.drawing_state()),
                s.sketch_grid_snap,
                s.auto_constraints_enabled(),
            )
        })
    });
    let tools = dynamic(move || {
        let (compact, small, picked) = layout.get();
        let (state, snap, auto) = active.get();
        let Some((tool, construction, geometry)) = state else {
            return view();
        };
        let mut r = row().gap(px(2.));
        for (key, label) in [
            ("line", "Line"),
            ("rect", "Rectangle"),
            ("center_rect", "Center rect"),
            ("circle", "Circle"),
            ("arc", "Arc"),
            ("slot", "Slot"),
            ("trim", "Trim"),
            ("mirror", "Mirror"),
            ("construction", "Construction"),
            ("snap", "Snap"),
            ("project_pick", "Project pick"),
        ] {
            if (small && matches!(key, "trim" | "mirror")) || (key == "project_pick" && !picked) {
                continue;
            }
            let (id, on) = match key {
                "arc" => ("sketch.arc", tool == "arc"),
                "construction" => ("sketch.construction", construction),
                "snap" => ("sketch.toggle_snap", snap),
                "project_pick" => ("sketch.project_picked", false),
                _ => ("sketch.tool", tool == key),
            };
            let (name, p) = if id == "sketch.tool" {
                (format!("sketch:tool:{key}"), json!({"tool":key}))
            } else {
                (format!("sketch:{key}"), json!({}))
            };
            if matches!(key, "construction" | "trim") {
                r = r.child(divider(w));
            }
            let mut b = command_button(w, name, label, id, p, compact)
                .h(px(25.))
                .bg(move || {
                    if on {
                        crate::theme::nsh::accent_soft()
                    } else {
                        crate::theme::nsh::card()
                    }
                });
            if compact {
                b = b.w(px(26.))
            } else {
                b = b.px(px(6.))
            }
            if !geometry && matches!(key, "trim" | "mirror") && !on {
                b = b.opacity(0.65);
            }
            r = r.child(b);
        }
        r.child(
            local(
                w,
                "sketch:auto_constrain".into(),
                if auto { "Auto on" } else { "Auto off" },
            )
            .h(px(25.))
            .bg(move || {
                if auto {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::card()
                }
            }),
        )
    });
    let editable = can_type(w);
    let field = dynamic(move || {
        if inspector.get() || !editable.get() {
            return view();
        }
        pane(
            w,
            "sketch:typed",
            numeric_field(w, false).w(px(if layout.get().1 { 96. } else { 146. })),
        )
    });
    pane(
        w,
        "sketch:bar",
        row().flex_1().min_w_0().child(pane(
            w,
            "sketch:commands",
            row()
                .flex_1()
                .min_w_0()
                .h(px(29.))
                .child(tools)
                .child(view().flex_1())
                .child(field),
        )),
    )
}

fn divider(_w: Window) -> View {
    view()
        .w(px(1.))
        .h(px(15.))
        .mx(px(4.))
        .bg(crate::theme::nsh::border)
        .flex_shrink_0()
}

fn can_type(w: Window) -> Memo<bool> {
    computed(move || {
        w.changed.get();
        w.read(|s| s.sketch_draft().is_some_and(|d| d.accepts_input()))
    })
}

// One draft buffer and one live editor, even when tiling or switching workspaces.
fn numeric_field(w: Window, panel: bool) -> View {
    let t = w.colors();
    let depth = computed(move || {
        w.changed.get();
        w.read(|s| s.sketch_draft().is_some_and(|d| d.entering_depth()))
    });
    let edge = computed(move || {
        w.changed.get();
        w.read(|s| s.sketch_draft().is_some_and(|d| d.selection_count() == 1))
    });
    let ctx = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.sketch_draft()
                .map(|d| d.input_context())
                .unwrap_or_default()
        })
    });
    view().child(dynamic(move || {
        let (index, _) = ctx.get();
        let input = input()
            .test_id(if panel {
                "profile:typed:input"
            } else {
                "sketch:typed:input"
            })
            .w_full()
            .h(px(if panel { 29. } else { t.control_height }))
            .px(px(if panel { 6. } else { 0. }))
            .text_size(px(t.text_ui))
            .value(move || {
                w.changed.get();
                w.read(|s| s.sketch_buffer().to_owned())
            })
            .select_text_on_focus(index.is_some())
            .on_change(move |v: &str| {
                w.workbench_event(|s| {
                    s.set_sketch_buffer(v);
                    Ok(())
                });
            })
            .placeholder(if depth.get() {
                "Depth"
            } else if index.is_some() || edge.get() {
                "Value or =expression"
            } else {
                "x, y  /  W × H  /  =expr"
            })
            .bg(crate::theme::nsh::secondary)
            .border(px(if panel { 1. } else { 0. }))
            .border_color(crate::theme::nsh::accent)
            .text_color(crate::theme::nsh::foreground)
            .on_submit(move |v: &str| {
                let _ = w.run("sketch.input", json!({"value":v}));
            });
        if index.is_some() {
            input.auto_focus(true)
        } else {
            input
        }
    }))
}

fn constraint(w: Window, scope: &str, key: &str, params: Value, compact: bool) -> View {
    let label = match key {
        "h" => "Horizontal",
        "v" => "Vertical",
        "dist" => "Distance",
        "fixed" => "Fix start",
        "parallel" => "Parallel",
        "perpendicular" => "Perpendicular",
        "eq" => "Equal",
        "radius" => "Radius",
        "concentric" => "Concentric",
        "tangent" => "Tangent",
        _ => return view(),
    };
    let b = command_button(
        w,
        format!("{scope}:constrain:{key}"),
        label,
        "sketch.constrain",
        params,
        compact,
    )
    .h(px(25.));
    if compact { b.w(px(28.)) } else { b.px(px(6.)) }
}

pub(in crate::shell_nsh) fn context_bar(w: Window, c: SketchContext, width: f32) -> View {
    use SketchPhase::*;
    let t = w.colors();
    let compact = width < 620.;
    let mut strip = row()
        .h(px(31.))
        .p(px(2.))
        .gap(px(2.))
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .bg(crate::theme::nsh::card);
    let mut title = c.title;
    if c.can_switch_plane {
        title = "Plane".into();
    }

    if c.phase == Depth {
        title = "Depth".into();
    }
    if c.phase == Selection && c.selected > 2 {
        title.push_str(" · select one or two");
    }
    if width >= 520. || c.phase == Conflict || (width >= 405. && c.phase == Selection) {
        let is_conflict = c.phase == Conflict;
        strip = strip.child(
            text(title)
                .max_w(px((width - 380.).clamp(90., 300.)))
                .truncate()
                .min_w_0()
                .px(px(6.))
                .text_size(px(t.text_ui))
                .text_color(move || {
                    if is_conflict {
                        crate::theme::nsh::warning()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    }
    if c.can_switch_plane {
        for plane in ["xy", "xz", "yz"] {
            let selected = w.read(|s| {
                s.sketch_draft()
                    .is_some_and(|d| d.plane_label().eq_ignore_ascii_case(plane))
            });
            strip = strip.child(
                button(
                    w,
                    format!("sketch:plane:{plane}"),
                    plane.to_uppercase(),
                    "sketch.plane",
                    json!({"plane":plane}),
                )
                .px(px(6.))
                .bg(move || {
                    if selected {
                        crate::theme::nsh::accent_soft()
                    } else {
                        crate::theme::nsh::card()
                    }
                }),
            );
        }
    }
    for (key, params) in c.choices {
        strip = strip.child(constraint(w, "sketch", key, params, compact));
    }
    if c.selected > 0 && c.phase == Selection {
        strip = strip.child(
            button(
                w,
                "sketch:clear",
                "Clear",
                "sketch.select_segment",
                json!({"clear":true}),
            )
            .bg(crate::theme::nsh::card),
        );
    }
    if matches!(c.phase, Profile | Depth | Drawing)
        && !c.editing_body
        && let Some(depth) = c.profile_depth
    {
        let next = [5., 10., 20., 40.]
            .into_iter()
            .find(|v| *v > depth)
            .unwrap_or(5.);
        strip = strip.child(
            button(
                w,
                "sketch:depth",
                format!("{depth} mm"),
                "sketch.set_depth",
                json!({"depth":next}),
            )
            .tooltip(tooltip_text(t, format!("Set depth to {next} mm"))),
        );
    }
    if c.phase == Profile && c.profile_depth.is_some() {
        strip = strip.child(button(
            w,
            "sketch:offset",
            format!("Offset {}", c.offset),
            "sketch.offset",
            json!({"distance":c.offset}),
        ));
    }
    if c.can_undo {
        strip = strip.child(
            command_button(
                w,
                "sketch:undo",
                "Undo sketch change",
                "sketch.undo_point",
                json!({}),
                c.phase != Conflict,
            )
            .bg(crate::theme::nsh::card)
            .h(px(25.)),
        );
    }
    strip = strip.child(context::navigation(w));
    if c.phase != Selection {
        strip = strip.child(
            button(w, "sketch:cancel", "Cancel", "sketch.cancel", json!({}))
                .bg(crate::theme::nsh::card),
        );
        if (c.can_finish || c.has_input) && c.phase != Conflict {
            strip = strip.child(finish(w, c.phase == Profile && !c.editing_body));
        }
    }
    strip
}

fn feedback(w: Window) -> View {
    let readout = pane(
        w,
        "sketch:readout",
        row().child(
            text(move || {
                w.changed.get();
                w.read(|s| s.sketch_draft().map(|d| d.readout()).unwrap_or_default())
            })
            .text_color(crate::theme::nsh::muted_foreground),
        ),
    );

    let status = pane(
        w,
        "sketch:constraint_state",
        row()
            .gap(px(5.))
            .child(telemetry(w, "sketch:snap_preview", "snap"))
            .child(telemetry(w, "sketch:constraint_status", "status"))
            .child(telemetry(w, "sketch:dof", "dof")),
    );

    row()
        .absolute()
        .left(px(8.))
        .top(px(49.))
        .right(px(110.))
        .overflow_hidden()
        .gap(px(10.))
        .child(readout)
        .child(status)
        .pointer_events(nsh_core::PointerEvents::None)
}

/// These controls modify draft-only state. Both SDK activation and the existing
/// system.press protocol resolve the same stable name to the same action.
fn local(w: Window, name: String, label: impl Into<String>) -> View {
    let t = w.colors();
    let label = label.into();
    let key = stored(name.clone());
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label.clone(),
        move || {
            w.workbench_event(|s| {
                key.with(|key| {
                    s.sketch_ui_action(key).unwrap_or_else(|| {
                        Err(crate::session::CommandError::Refused(
                            "the sketch control is no longer available".into(),
                        ))
                    })
                })
                .map(|_| ())
            });
            Ok(())
        },
    ));
    let command = Some("system.press".into());
    let params = Some(json!({"name":name}));
    named(
        w,
        name,
        command,
        params,
        parts.bind_trigger(
            row()
                .flex_shrink_0()
                .h(px(t.control_height))
                .px(px(5.))
                .rounded(px(t.radius_control))
                .bg(crate::theme::nsh::secondary)
                .child(
                    text(label)
                        .text_size(px(t.text_ui))
                        .min_w_0()
                        .truncate()
                        .text_color(crate::theme::nsh::secondary_foreground),
                ),
        ),
    )
}
// Use projected endpoints so labels follow camera scale, pan and plane orientation.
// Oblique views keep the combined dimension instead of incorrect horizontal extensions.
fn aligned_rect(points: &[[f32; 2]]) -> Option<[f32; 4]> {
    let [a, b, c, d, e] = points else { return None };
    if a != e
        || (a[1] - b[1]).abs() > 0.1
        || (c[1] - d[1]).abs() > 0.1
        || (a[0] - d[0]).abs() > 0.1
        || (b[0] - c[0]).abs() > 0.1
    {
        return None;
    }
    Some([
        a[0].min(c[0]),
        a[1].min(c[1]),
        a[0].max(c[0]),
        a[1].max(c[1]),
    ])
}

pub(super) fn overlay(w: Window) -> View {
    let active = computed(move || {
        w.changed.get();
        w.read(|s| (s.sketch_open(), s.dark))
    });
    let badges = computed(move || {
        w.changed.get();
        w.read(|s| {
            let Some(d) = s.sketch_draft() else {
                return Vec::new();
            };
            w.camera_rev.get();
            let v = s.session().view();
            d.badges(v.camera(), v.viewport())
        })
    });
    let dimension = computed(move || {
        w.changed.get();
        w.read(|s| {
            let d = s.sketch_draft()?;
            w.camera_rev.get();
            let v = s.session().view();
            if let Some((width, height)) = d.rectangle()
                && let Some([l, top, r, b]) = aligned_rect(&d.hud(v.camera(), v.viewport()).contour)
                && top > 45.
                && r + 85. < v.viewport().width
            {
                return Some(vec![
                    ([(l + r) / 2., top - 34.], format!("{width:.2}")),
                    ([r + 51., (top + b) / 2.], format!("{height:.2}")),
                ]);
            }
            d.dimension_label(v.camera(), v.viewport())
                .map(|label| vec![label])
        })
    });
    view()
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .w_full()
        .h_full()
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(dynamic(
            move || {
                if active.get().0 { feedback(w) } else { view() }
            },
        ))
        .child(dynamic(move || {
            let mut layer = view()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .w_full()
                .h_full()
                .pointer_events(nsh_core::PointerEvents::BoxNone);
            for (i, ([x, y], label)) in dimension.get().unwrap_or_default().into_iter().enumerate()
            {
                let t = w.colors();
                layer = layer.child(
                    pane(
                        w,
                        if i == 0 {
                            "sketch:dim"
                        } else {
                            "sketch:height"
                        },
                        row().child(
                            text(label)
                                .font_family("monospace")
                                .text_size(px(t.text_body))
                                .text_color(crate::theme::nsh::foreground),
                        ),
                    )
                    .absolute()
                    .w(px(144.))
                    .justify_center()
                    .left(px(x - 72.))
                    .top(px(y - 10.))
                    .pointer_events(nsh_core::PointerEvents::None),
                );
            }
            for badge in badges.get() {
                layer = layer.child(
                    local(w, badge.name, badge.label)
                        .absolute()
                        .left(px(badge.x + 4.))
                        .top(px(badge.y + 4.)),
                );
            }
            layer
        }))
}

pub(super) fn paint(w: Window) -> Painter {
    let t = w.colors();
    let hud = w.read(|s| {
        s.sketch_draft()
            .map(|d| {
                let v = s.session().view();
                d.hud(v.camera(), v.viewport())
            })
            .unwrap_or_default()
    });
    let path = |mut p: Painter, points: Vec<[f32; 2]>| {
        for (i, [x, y]) in points.into_iter().enumerate() {
            p = if i == 0 {
                p.move_to(x, y)
            } else {
                p.line_to(x, y)
            }
        }
        p
    };
    let mut p = Painter::new();
    if let [a, b, c, d, _] = hud.contour.as_slice()
        && hud.contour.first() == hud.contour.last()
        && w.read(|s| s.sketch_draft().and_then(|d| d.rectangle()).is_some())
    {
        p = path(p.begin_path(), hud.contour.clone())
            .fill_color(nsh_core::Rgba {
                a: 16. / 255.,
                ..color!(t, accent)
            })
            .fill();
        if let Some([l, top, r, bottom]) = aligned_rect(&hud.contour)
            && top > 45.
            && r + 85. < w.read(|s| s.session().view().viewport().width)
        {
            let (u, v, mid, cx) = (top - 22., r + 22., (top + bottom) / 2., (l + r) / 2.);
            p = p
                .begin_path()
                .stroke_color(color!(t, ink))
                .line_width(1.)
                .move_to(l, top - 6.)
                .line_to(l, u - 6.)
                .move_to(r, top - 6.)
                .line_to(r, u - 6.)
                .move_to(l, u)
                .line_to(r, u)
                .move_to(r + 6., top)
                .line_to(v + 6., top)
                .move_to(r + 6., bottom)
                .line_to(v + 6., bottom)
                .move_to(v, top)
                .line_to(v, bottom)
                .stroke()
                .begin_path()
                .line_dash(&[px(8.), px(4.), px(2.), px(4.)])
                .stroke_color(color!(t, dim))
                .move_to(l - 30., mid)
                .line_to(r + 10., mid)
                .move_to(cx, top - 10.)
                .line_to(cx, bottom + 22.)
                .stroke()
                .line_dash(&[]);
        }
        for [x, y] in [a, b, c, d] {
            p = p
                .begin_path()
                .arc(*x, *y, 3.8, 0., std::f32::consts::TAU)
                .stroke_color(color!(t, ink))
                .fill_color(color!(t, accent))
                .fill()
                .stroke();
        }
    }
    let mut p = p
        .line_width(1.)
        .stroke_color(color!(t, muted))
        .line_dash(&[px(5.), px(4.)])
        .begin_path();
    for pts in hud.reference {
        p = path(p, pts);
    }
    p = p
        .stroke()
        .line_dash(&[])
        .line_width(2.)
        .stroke_color(if hud.snapped {
            color!(t, ok)
        } else {
            color!(t, accent)
        })
        .begin_path();
    p = path(p, hud.contour)
        .stroke()
        .stroke_color(color!(t, warning))
        .line_width(3.)
        .begin_path();
    for pts in hud.selected {
        p = path(p, pts);
    }
    p = p.stroke().line_width(1.).fill_color(color!(t, accent));
    for [x, y] in hud.vertices {
        p = p
            .begin_path()
            .arc(x, y, 2.8, 0., std::f32::consts::TAU)
            .fill();
    }
    if let Some([x, y]) = hud.cursor
        && hud.snapped
    {
        p = p
            .stroke_color(color!(t, ok))
            .begin_path()
            .arc(x, y, 6., 0., std::f32::consts::TAU)
            .stroke();
    }
    p
}

fn telemetry(w: Window, name: &'static str, field: &'static str) -> View {
    let t = w.colors();
    pane(
        w,
        name,
        row().child(
            text(move || {
                w.changed.get();
                w.read(|s| {
                    s.sketch_draft()
                        .map(|d| d.telemetry(field))
                        .unwrap_or_default()
                })
            })
            .text_color(crate::theme::nsh::muted_foreground)
            .text_size(px(t.text_ui)),
        ),
    )
}
fn selection_details(w: Window, c: SketchContext) -> View {
    let t = w.colors();
    let mut group = col().gap(px(4.));
    if matches!(
        c.phase,
        SketchPhase::Selection
            | SketchPhase::Conflict
            | SketchPhase::Profile
            | SketchPhase::Dimension
    ) {
        group = group.child(
            text(c.title)
                .text_color(crate::theme::nsh::foreground)
                .text_size(px(t.text_body))
                .font_weight(FontWeight::SEMIBOLD),
        );
    }
    for (key, value) in c.facts {
        group = group.child(inspection::pair(w, &key, value).px(px(0.)));
    }
    if !c.choices.is_empty() {
        let mut actions = row().gap(px(3.)).flex_wrap();
        for (key, params) in c.choices {
            actions = actions.child(constraint(w, "inspector", key, params, false));
        }
        group = group.child(actions);
    }
    if !c.applied.is_empty() {
        group = group.child(
            text("Applied constraints")
                .mt(px(6.))
                .text_color(crate::theme::nsh::dim)
                .text_size(px(t.text_ui)),
        );
        for (index, label, implicated) in c.applied {
            let locate = local(w, format!("sketch:relation:locate:{index}"), label.clone())
                .flex_1()
                .min_w_0()
                .bg(crate::theme::nsh::card)
                .hover(move |v| v.bg(crate::theme::nsh::secondary))
                .tooltip(tooltip_text(t, format!("Locate · {label}")));
            let remove = local(w, format!("sketch:relation:remove:{index}"), "Remove")
                .tooltip(tooltip_text(t, format!("Remove · {label}")));
            let mut relation = row().gap(px(3.));
            if implicated {
                relation = relation.child(pane(
                    w,
                    format!("inspector:conflict:{index}"),
                    row()
                        .child(
                            text("!")
                                .text_size(px(t.text_body))
                                .text_color(crate::theme::nsh::warning)
                                .font_weight(FontWeight::BOLD),
                        )
                        .tooltip(tooltip_text(t, "Conflicting constraint".into())),
                ));
            }
            group = group.child(relation.child(locate).child(remove));
        }
    }
    group
}

pub(super) fn inspection(w: Window) -> View {
    let context = w.sketch_context;
    let editable = can_type(w);
    let conflicts = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.sketch_draft()
                .map(|d| d.telemetry("conflicts"))
                .unwrap_or_default()
        })
    });
    let open = computed(move || {
        w.changed.get();
        w.read(Workbench::sketch_open)
    });
    view().child(dynamic(move || {
        if !open.get() {
            return view();
        }
        let t = w.colors();
        let mut info = col()
            .px(px(4.))
            .pt(px(17.))
            .gap(px(11.))
            .child(dynamic(move || {
                let report = conflicts.get();
                if !report.is_empty() {
                    return pane(
                        w,
                        "inspector:sketch:conflicts",
                        col().child(
                            text(report)
                                .text_size(px(t.text_ui))
                                .text_color(crate::theme::nsh::warning),
                        ),
                    );
                }
                col().child(
                    text(move || {
                        w.changed.get();
                        w.read(|s| s.sketch_draft().map(|d| d.title()).unwrap_or_default())
                    })
                    .text_color(crate::theme::nsh::dim)
                    .text_size(px(t.text_ui)),
                )
            }))
            .child(dynamic(move || {
                if !editable.get() {
                    return view();
                }
                col()
                    .gap(px(5.))
                    .child(
                        text(move || {
                            w.changed.get();
                            w.read(|s| match s.sketch_draft() {
                                Some(d) if d.entering_depth() => "Depth · mm",
                                Some(d) if d.selection_count() == 1 => "Dimension · mm",
                                Some(d) if d.sizing_rectangle() => "Rectangle · mm",
                                _ => "Input · mm",
                            })
                        })
                        .text_size(px(t.text_ui))
                        .text_color(crate::theme::nsh::foreground),
                    )
                    .child(pane(w, "sketch:typed", numeric_field(w, true).w_full()))
            }))
            .child(dynamic(move || {
                let Some(c) = context.get() else {
                    return view();
                };
                selection_details(w, c)
            }))
            .child(dynamic(move || {
                w.changed.get();
                let Some((a, b, plane, bodies)) = w.read(|s| {
                    let draft = s.sketch_draft()?;
                    if draft.selection_count() > 0
                        || !draft.sizing_rectangle() && !draft.entering_depth()
                    {
                        return None;
                    }
                    let (a, b) = draft.rectangle()?;
                    if a <= 0. || b <= 0. {
                        return None;
                    }
                    let isolated = s.session().view().isolated();
                    let bodies = s
                        .session()
                        .computed_features()
                        .iter()
                        .filter(|f| {
                            !f.suppressed
                                && f.body.is_some()
                                && isolated.map_or(!f.hidden, |id| f.id == id)
                        })
                        .count();
                    Some((a, b, draft.plane_label(), bodies))
                }) else {
                    return view();
                };
                col()
                    .gap(px(1.))
                    .pt(px(10.))
                    .border_t(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(inspection::pair(w, "Plane", plane).px(px(0.)))
                    .child(inspection::pair(w, "Area", format!("{:.2} mm²", a * b)).px(px(0.)))
                    .child(inspection::pair(w, "Visible bodies", bodies.to_string()).px(px(0.)))
            }));
        info = info.child(pane(
            w,
            "inspector:sketch:state",
            row()
                .justify_between()
                .child(telemetry(w, "inspector:sketch:status", "status"))
                .child(telemetry(w, "inspector:sketch:dof", "dof")),
        ));
        pane(w, "inspector:sketch", info)
    }))
}
