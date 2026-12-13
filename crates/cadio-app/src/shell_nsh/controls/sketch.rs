//! Direct sketch tools share their handles and command arguments with the CAD agent.
use super::*;
pub(super) fn bar(w: Window) -> View {
    let t = w.colors();
    let mut tools = row().h(px(t.row_height.max(t.control_height))).gap(px(4.));
    for (tool, label) in [
        ("line", "Line"),
        ("rect", "Rectangle"),
        ("center_rect", "Center rect"),
        ("slot", "Slot"),
        ("circle", "Circle"),
        ("trim", "Trim"),
        ("mirror", "Mirror"),
    ] {
        tools = tools.child(button(
            w,
            format!("sketch:tool:{tool}"),
            label,
            "sketch.tool",
            json!({"tool":tool}),
        ));
    }
    for (handle, label, cmd) in [
        ("arc", "Arc", "sketch.arc"),
        ("construction", "Construction", "sketch.construction"),
        ("snap", "Grid snap", "sketch.toggle_snap"),
        ("project_edges", "Project all", "sketch.project_edges"),
        ("project_ref", "Project 3D", "sketch.project_reference"),
        ("project_pick", "Project pick", "sketch.project_picked"),
    ] {
        tools = tools.child(button(w, format!("sketch:{handle}"), label, cmd, json!({})));
    }
    let offset = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.sketch_buffer()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && n.abs() > 1e-6)
                .unwrap_or(1.)
        })
    });
    tools = tools.child(dynamic(move || {
        let d = offset.get();
        button(
            w,
            "sketch:offset",
            format!("Offset {d}"),
            "sketch.offset",
            json!({"distance":d}),
        )
    }));
    let enabled = computed(move || {
        w.changed.get();
        w.read(Workbench::auto_constraints_enabled)
    });
    tools = tools.child(dynamic(move || {
        local(
            w,
            "sketch:auto_constrain".into(),
            if enabled.get() { "Auto on" } else { "Auto off" },
        )
    }));
    let ctx = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.sketch_draft()
                .map(|d| d.input_context())
                .unwrap_or_default()
        })
    });
    let depth = computed(move || {
        w.changed.get();
        w.read(|s| s.sketch_draft().map(|d| d.depth()).unwrap_or(10.))
    });
    tools = tools.child(dynamic(move || {
        let d = depth.get();
        let presets = [5., 10., 20., 40.];
        let next = presets
            .iter()
            .position(|x| (x - d).abs() < 1e-6)
            .map(|i| presets[(i + 1) % 4])
            .unwrap_or(5.);
        button(
            w,
            "sketch:depth",
            format!("Depth {d}"),
            "sketch.set_depth",
            json!({"depth":next}),
        )
    }));
    let value = dynamic(move || {
        let (index, _) = ctx.get();
        let input = input()
            .test_id("sketch:typed:input")
            .w(px(146.))
            .h(px(t.control_height))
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
            .placeholder(if index.is_some() {
                "Distance or =expression"
            } else {
                "x, y or =expression"
            })
            .bg(color!(t, chip))
            .text_color(color!(t, ink))
            .on_submit(move |v: &str| {
                let _ = w.run("sketch.input", json!({"value":v}));
            });
        if index.is_some() {
            input.auto_focus(true)
        } else {
            input
        }
    });
    let mut actions = row()
        .h(px(t.row_height.max(t.control_height)))
        .gap(px(4.))
        .child(
            text(move || {
                w.changed.get();
                w.read(|s| {
                    s.sketch_draft()
                        .map(|d| d.context().title)
                        .unwrap_or_default()
                })
            })
            .text_color(color!(t, ink)),
        )
        .child(pane(w, "sketch:typed", view().child(value)));
    for plane in ["xy", "xz", "yz"] {
        actions = actions.child(button(
            w,
            format!("sketch:plane:{plane}"),
            plane.to_uppercase(),
            "sketch.plane",
            json!({"plane":plane}),
        ));
    }
    for (handle, label, cmd) in [
        ("undo", "Undo point", "sketch.undo_point"),
        ("close", "Finish", "sketch.close"),
        ("cancel", "Cancel", "sketch.cancel"),
    ] {
        actions = actions.child(button(w, format!("sketch:{handle}"), label, cmd, json!({})));
    }
    actions = actions.child(
        text(move || {
            w.changed.get();
            w.read(|s| {
                s.sketch_draft()
                    .map(|d| {
                        d.context()
                            .facts
                            .into_iter()
                            .map(|(key, value)| format!("{key} {value}"))
                            .collect::<Vec<_>>()
                            .join(" · ")
                    })
                    .unwrap_or_default()
            })
        })
        .text_color(color!(t, muted))
        .text_size(px(t.text_ui)),
    );
    let choices = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.sketch_draft()
                .map(|d| d.constraint_actions())
                .unwrap_or_default()
        })
    });
    let constraints = dynamic(move || {
        let choices = choices.get();
        let mut r = row()
            .gap(px(4.))
            .h(px(t.row_height.max(t.control_height)))
            .child(text("Constrain").text_color(color!(t, ink)));
        for (key, label) in [
            ("h", "Horizontal"),
            ("v", "Vertical"),
            ("dist", "Distance"),
            ("radius", "Radius"),
            ("eq", "Equal"),
            ("parallel", "Parallel"),
            ("perpendicular", "Perpendicular"),
            ("fixed", "Fixed"),
            ("concentric", "Concentric"),
            ("tangent", "Tangent"),
        ] {
            let name = format!("sketch:constrain:{key}");
            if let Some((_, params)) = choices.iter().find(|(k, _)| *k == key) {
                r = r.child(button(w, name, label, "sketch.constrain", params.clone()));
            } else {
                r = r.child(pane(
                    w,
                    name,
                    view().h(px(t.control_height)).px(px(8.)).child(
                        text(label)
                            .text_size(px(t.text_ui))
                            .text_color(color!(t, muted)),
                    ),
                ));
            }
        }
        r
    });
    let readout = pane(
        w,
        "sketch:readout",
        row().child(
            text(move || {
                w.changed.get();
                w.read(|s| s.sketch_draft().map(|d| d.readout()).unwrap_or_default())
            })
            .text_color(color!(t, muted)),
        ),
    );
    actions = actions.child(readout);
    let status = row().gap(px(5.));
    let mut status = status;
    for (name, field) in [
        ("sketch:snap_preview", "snap"),
        ("sketch:dof", "dof"),
        ("sketch:constraint_state", "state"),
        ("sketch:constraint_status", "status"),
    ] {
        status = status.child(telemetry(w, name, field));
    }
    actions = actions.child(status);

    pane(
        w,
        "sketch:bar",
        col()
            .w_full()
            .flex_shrink_0()
            .bg(color!(t, card_header))
            .child(
                scroll()
                    .horizontal()
                    .w_full()
                    .h(px(t.row_height.max(t.control_height)))
                    .child(tools),
            )
            .child(
                scroll()
                    .horizontal()
                    .w_full()
                    .h(px(t.row_height.max(t.control_height)))
                    .child(actions),
            )
            .child(
                scroll()
                    .horizontal()
                    .w_full()
                    .h(px(t.row_height.max(t.control_height)))
                    .child(constraints),
            ),
    )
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
                .bg(color!(t, chip))
                .child(text(label).text_color(color!(t, chip_ink))),
        ),
    )
}
pub(super) fn overlay(w: Window) -> View {
    let badges = computed(move || {
        w.changed.get();
        w.read(|s| {
            let v = s.session().view();
            s.sketch_draft()
                .map(|d| d.badges(v.camera(), v.viewport()))
                .unwrap_or_default()
        })
    });
    let dimension = computed(move || {
        w.changed.get();
        w.read(|s| {
            let v = s.session().view();
            s.sketch_draft()
                .and_then(|d| d.dimension_label(v.camera(), v.viewport()))
        })
    });
    view()
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .w_full()
        .h_full()
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(dynamic(move || {
            let mut layer = view()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .w_full()
                .h_full()
                .pointer_events(nsh_core::PointerEvents::BoxNone);
            if let Some(([x, y], label)) = dimension.get() {
                let t = w.colors();
                layer = layer.child(
                    pane(
                        w,
                        "sketch:dim",
                        row().child(text(label).text_color(color!(t, accent))),
                    )
                    .absolute()
                    .left(px(x + 10.))
                    .top(px(y - 18.))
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
    w.changed.get();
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
    let mut p = Painter::new()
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
            .text_color(color!(t, muted))
            .text_size(px(t.text_ui)),
        ),
    )
}
pub(super) fn inspection(w: Window) -> View {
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
        let mut info = col();
        for (name, field) in [
            ("inspector:sketch:status", "status"),
            ("inspector:sketch:dof", "dof"),
            ("inspector:sketch:state", "state"),
        ] {
            info = info.child(telemetry(w, name, field));
        }
        info = info.child(dynamic(move || {
            let report = conflicts.get();
            if report.is_empty() {
                return view();
            }
            let t = w.colors();
            pane(
                w,
                "inspector:sketch:conflicts",
                col().child(
                    text(report)
                        .text_color(color!(t, warning))
                        .text_size(px(t.text_ui)),
                ),
            )
        }));
        pane(w, "inspector:sketch", info)
    }))
}
