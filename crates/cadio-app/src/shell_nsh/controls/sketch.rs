//! Direct sketch tools share their handles and command arguments with the CAD agent.
use super::*;
use crate::shell_nsh::state::{SketchContext, SketchPhase};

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

fn feedback(w: Window) -> View {
    let t = w.colors();
    let readout_text = computed(move || {
        w.changed.get();
        w.read(|s| s.sketch_draft().map(|d| d.readout()).unwrap_or_default())
    });
    let readout = pane(
        w,
        "sketch:readout",
        row()
            .h(px(22.))
            .px(move || {
                if readout_text.get().is_empty() {
                    px(0.)
                } else {
                    px(6.)
                }
            })
            .bg(move || {
                if readout_text.get().is_empty() {
                    AdaptiveColor::TRANSPARENT
                } else {
                    crate::theme::nsh::card()
                }
            })
            .border(move || {
                if readout_text.get().is_empty() {
                    px(0.)
                } else {
                    px(1.)
                }
            })
            .border_color(crate::theme::nsh::border)
            .child(
                text(move || readout_text.get())
                    .font_family("monospace")
                    .tabular_nums()
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::dim),
            ),
    );

    let has_status = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.sketch_draft().is_some_and(|d| {
                !d.telemetry("snap").is_empty()
                    || !d.telemetry("status").is_empty()
                    || !d.telemetry("dof").is_empty()
            })
        })
    });
    let status = pane(
        w,
        "sketch:constraint_state",
        row()
            .h(px(22.))
            .gap(px(6.))
            .px(move || if has_status.get() { px(6.) } else { px(0.) })
            .bg(move || {
                if has_status.get() {
                    crate::theme::nsh::card()
                } else {
                    AdaptiveColor::TRANSPARENT
                }
            })
            .border(move || if has_status.get() { px(1.) } else { px(0.) })
            .border_color(crate::theme::nsh::border)
            .child(telemetry(w, "sketch:snap_preview", "snap"))
            .child(telemetry(w, "sketch:constraint_status", "status"))
            .child(telemetry(w, "sketch:dof", "dof")),
    );

    row()
        .absolute()
        .left(px(12.))
        .top(px(44.))
        .right(px(110.))
        .overflow_hidden()
        .gap(px(6.))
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
    let live_cues = computed(move || {
        w.changed.get();
        w.read(|s| {
            let Some(d) = s.sketch_draft() else {
                return Vec::new();
            };
            w.camera_rev.get();
            let v = s.session().view();
            d.live_cue_badges(v.camera(), v.viewport())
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
            let dims = dimension.get().unwrap_or_default();
            for (i, ([x, y], label)) in dims.iter().enumerate() {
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
                            text(label.clone())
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
            let mut placed_cues: Vec<[f32; 2]> = Vec::new();
            for (idx, cue) in live_cues.get().into_iter().enumerate() {
                let t = w.colors();
                let commits = cue.commits;
                let cue_x = cue.x + 8.;
                let mut cue_y = cue.y - 22.;
                // Keep live constraint glyph badges (`H`, `V`, `⊥`, `∥`, ...) cleanly clear of
                // inline dimension labels (`sketch:dim`) and any simultaneous cue badge.
                for ([dim_x, dim_y], _) in &dims {
                    if cue_x + 22. > dim_x - 74.
                        && cue_x < dim_x + 74.
                        && cue_y + 18. > dim_y - 12.
                        && cue_y < dim_y + 12.
                    {
                        cue_y = dim_y - 32.;
                    }
                }
                for &[px_x, px_y] in &placed_cues {
                    if (cue_x - px_x).abs() < 26. && (cue_y - px_y).abs() < 20. {
                        cue_y = px_y - 22.;
                    }
                }
                placed_cues.push([cue_x, cue_y]);
                let pill = view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .h(px(18.))
                    .px(px(5.))
                    .rounded(ely_nsh_base::tokens::radius::NONE)
                    .bg(if commits {
                        crate::theme::nsh::accent_soft
                    } else {
                        crate::theme::nsh::card
                    })
                    .border(px(1.))
                    .border_color(if commits {
                        crate::theme::nsh::accent
                    } else {
                        crate::theme::nsh::border
                    })
                    .pointer_events(nsh_core::PointerEvents::None)
                    .child(
                        text(cue.glyph)
                            .font_family("monospace")
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(t.text_micro))
                            .text_color(if commits {
                                crate::theme::nsh::accent_ink
                            } else {
                                crate::theme::nsh::dim
                            }),
                    );
                layer = layer.child(
                    pane(w, format!("sketch:live_cue:{idx}"), pill)
                        .absolute()
                        .left(px(cue_x))
                        .top(px(cue_y))
                        .pointer_events(nsh_core::PointerEvents::None),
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
    for guide in hud.guides {
        use crate::shell_nsh::state::HudGuide;
        match guide {
            HudGuide::Line {
                from,
                to,
                secondary,
            } => {
                p = p
                    .begin_path()
                    .line_width(if secondary { 1. } else { 1.25 })
                    .line_dash(&[px(4.), px(3.)])
                    .stroke_color(if secondary {
                        color!(t, dim)
                    } else {
                        color!(t, ok)
                    })
                    .move_to(from[0], from[1])
                    .line_to(to[0], to[1])
                    .stroke()
                    .line_dash(&[]);
            }
            HudGuide::ReferenceSegment { from, to } => {
                p = p
                    .begin_path()
                    .line_width(2.)
                    .stroke_color(color!(t, ok))
                    .move_to(from[0], from[1])
                    .line_to(to[0], to[1])
                    .stroke();
            }
            HudGuide::PerpendicularCorner {
                corner: _,
                leg_a,
                leg_b,
                tip,
            } => {
                p = p
                    .begin_path()
                    .line_width(1.25)
                    .stroke_color(color!(t, ok))
                    .move_to(leg_a[0], leg_a[1])
                    .line_to(tip[0], tip[1])
                    .line_to(leg_b[0], leg_b[1])
                    .stroke();
            }
            HudGuide::MidpointMarker { pos: [x, y] } => {
                p = p
                    .begin_path()
                    .line_width(1.5)
                    .stroke_color(color!(t, ok))
                    .move_to(x, y - 5.5)
                    .line_to(x + 5.0, y + 4.0)
                    .line_to(x - 5.0, y + 4.0)
                    .close_path()
                    .stroke();
            }
            HudGuide::CoincidentMarker { pos: [x, y] } => {
                p = p
                    .begin_path()
                    .line_width(1.5)
                    .stroke_color(color!(t, ok))
                    .arc(x, y, 6.5, 0., std::f32::consts::TAU)
                    .stroke()
                    .begin_path()
                    .fill_color(color!(t, ok))
                    .arc(x, y, 2.5, 0., std::f32::consts::TAU)
                    .fill();
            }
            HudGuide::ConcentricMarker {
                center: [x, y],
                radius_px,
            } => {
                p = p
                    .begin_path()
                    .line_width(1.25)
                    .stroke_color(color!(t, ok))
                    .arc(x, y, 4.0, 0., std::f32::consts::TAU)
                    .stroke()
                    .begin_path()
                    .arc(x, y, 8.0, 0., std::f32::consts::TAU)
                    .stroke()
                    .begin_path()
                    .move_to(x - 10., y)
                    .line_to(x + 10., y)
                    .move_to(x, y - 10.)
                    .line_to(x, y + 10.)
                    .stroke();
                if let Some(r) = radius_px
                    && r.is_finite()
                    && r > 2.0
                {
                    p = p
                        .begin_path()
                        .line_width(1.25)
                        .line_dash(&[px(4.), px(3.)])
                        .stroke_color(color!(t, ok))
                        .arc(x, y, r, 0., std::f32::consts::TAU)
                        .stroke()
                        .line_dash(&[]);
                }
            }
        }
    }
    if let Some([x, y]) = hud.cursor
        && hud.snapped
    {
        p = p
            .stroke_color(color!(t, ok))
            .line_width(1.25)
            .begin_path()
            .arc(x, y, 6., 0., std::f32::consts::TAU)
            .stroke();
    }
    p
}

fn telemetry(w: Window, name: &'static str, field: &'static str) -> View {
    let t = w.colors();
    let val = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.sketch_draft()
                .map(|d| d.telemetry(field))
                .unwrap_or_default()
        })
    });
    let mut chip = row();
    if field == "snap" {
        chip = chip
            .px(move || if val.get().is_empty() { px(0.) } else { px(4.) })
            .h(px(16.))
            .bg(move || {
                if val.get().is_empty() {
                    AdaptiveColor::TRANSPARENT
                } else {
                    crate::theme::nsh::accent_soft()
                }
            });
    }
    pane(
        w,
        name,
        chip.child(
            text(move || val.get())
                .font_family("monospace")
                .tabular_nums()
                .text_color(move || {
                    let s = val.get();
                    match field {
                        "snap" if !s.is_empty() => crate::theme::nsh::accent_ink(),
                        "status" if s == "Fully constrained" => crate::theme::nsh::ok(),
                        "status" if s == "Inconsistent" || s == "Over-constrained" => {
                            crate::theme::nsh::warning()
                        }
                        "dof" if s == "DOF 0" => crate::theme::nsh::ok(),
                        _ => crate::theme::nsh::muted_foreground(),
                    }
                })
                .text_size(px(t.text_micro)),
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
