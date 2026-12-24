//! A small hit target follows each 3D handle. The full rotation tube also receives hits in the viewport.
use super::{
    controls::{Window, pane},
    state::Workbench,
    viewport::tag_input::{TagInputSpec, inline_tag_input},
};
use crate::manipulator as m;
use cadio_viewer::Point2;
use nsh_core::prelude::*;
use serde_json::json;

pub(super) fn paint(mut p: Painter, s: &Workbench) -> Painter {
    let t = crate::theme::tokens(s.dark);
    let view = s.session().view();
    let vp = view.viewport();
    let cam = view.camera();
    let mut handles = s.projected_gizmos();
    handles.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    for h in handles {
        if h.handle.is_bore() {
            continue;
        }
        let drag = s
            .gizmo()
            .drag
            .as_ref()
            .filter(|d| d.handle.name == h.handle.name);
        let focused = drag.is_some() || s.gizmo().hover.as_ref() == Some(&h.handle.name);
        let base = h.handle.color.resolve(&t);
        let c = if focused {
            m::lift_color(base, t.on_accent, 0.25)
        } else {
            base
        };
        p = p
            .begin_path()
            .stroke_color(nsh_core::Rgba {
                r: c.r,
                g: c.g,
                b: c.b,
                a: c.a,
            })
            .line_width(if focused { 3.5 } else { 2.5 });
        if h.handle.is_rotate {
            let Some(wpp) = m::world_per_px_at(cam, vp, h.handle.origin) else {
                continue;
            };
            let (u, v) = m::ring_basis(h.handle.axis);
            let tip_at = |angle: f32| {
                cam.project(
                    h.handle.origin
                        + (u * angle.cos() + v * angle.sin()) * (m::RING_RADIUS_PX * wpp),
                    vp,
                )
                .map(|p| p.screen)
            };
            if let Some(d) = drag
                && let Some(start) = d.start_rad
                && let Some(center) = cam.project(h.handle.origin, vp)
            {
                let delta = (d.current_value - d.start_value).to_radians();
                let count = (delta.abs() * 18.).ceil().clamp(2., 144.) as usize;
                p = p
                    .begin_path()
                    .fill_color(nsh_core::Rgba {
                        r: c.r,
                        g: c.g,
                        b: c.b,
                        a: 0.3,
                    })
                    .move_to(center.screen.x, center.screen.y);
                for i in 0..=count {
                    if let Some(q) = tip_at(start + delta * i as f32 / count as f32) {
                        p = p.line_to(q.x, q.y);
                    }
                }
                p = p.close_path().fill().begin_path();
            }
            let mut start = true;
            for i in 0..=64 {
                if let Some(a) = tip_at(std::f32::consts::TAU * i as f32 / 64.) {
                    p = if start {
                        p.move_to(a.x, a.y)
                    } else {
                        p.line_to(a.x, a.y)
                    };
                    start = false;
                } else {
                    start = true;
                }
            }
        } else {
            let tip = h.tip;
            let d = h.screen_dir;
            p = p
                .move_to(h.start.x, h.start.y)
                .line_to(tip.x, tip.y)
                .line_to(tip.x - 9. * d.x + 4. * d.y, tip.y - 9. * d.y - 4. * d.x)
                .move_to(tip.x, tip.y)
                .line_to(tip.x - 9. * d.x - 4. * d.y, tip.y - 9. * d.y + 4. * d.x);
        }
        p = p.stroke();
    }
    p
}

pub(super) fn overlay(w: Window) -> View {
    let key = computed(move || {
        w.changed.get();
        w.read(|s| {
            let v = s.session().view();
            (
                s.active_tab_id(),
                s.session().scene_key(),
                s.session().revision(),
                s.task_generation(),
                s.gizmo_generation(),
                s.review().generation,
                s.gizmo().mode,
                s.sketch_open(),
                s.picker,
                s.drawing().is_open(),
                v.selection().picks().to_vec(),
            )
        })
    });
    let handles = computed(move || {
        key.get();
        w.read(Workbench::current_handles)
    });
    let camera = computed(move || {
        w.changed.get();
        w.camera_rev.get();
        w.read(|s| {
            let v = s.session().view();
            (*v.camera(), v.viewport())
        })
    });
    let projects = computed(move || {
        let (cam, vp) = camera.get();
        handles
            .get()
            .into_iter()
            .filter_map(|h| m::project_handle(h, &cam, vp))
            .collect::<Vec<_>>()
    });
    let preview = computed(move || {
        key.get();
        w.read(|s| s.review().rollback_preview.as_ref().and_then(|p| p.bore))
    });
    // The endpoints stay fixed across appearance changes. Invalidate the ink separately.
    let dark = computed(move || {
        w.changed.get();
        w.read(|s| s.dark)
    });
    let leader = computed(move || {
        let (cam, vp) = camera.get();
        let a = if let Some(bore) = preview.get() {
            cam.project(bore.origin, vp)?.screen
        } else {
            projects
                .get()
                .into_iter()
                .find(|h| h.handle.is_bore())?
                .start
        };
        let end = Point2::new(
            (a.x + (vp.width * 0.21).min(142.)).clamp(42., (vp.width - 68.).max(42.)),
            (a.y - 65.).clamp(64., (vp.height - 24.).max(64.)),
        );
        Some((a, end))
    });
    let names = computed(move || {
        projects
            .get()
            .into_iter()
            .map(|p| (p.handle.is_bore(), p.handle.name))
            .collect::<Vec<_>>()
    });
    let active_badge = computed(move || {
        w.changed.get();
        w.read(|s| {
            let g = s.gizmo();
            if g.inline.is_some() {
                None
            } else {
                g.drag
                    .as_ref()
                    .map(|d| d.handle.name.clone())
                    .or_else(|| g.hover.clone())
            }
        })
    });
    let floating = dynamic(move || {
        let mut content = view()
            .absolute()
            .left(px(0.))
            .top(px(0.))
            .w_full()
            .h_full()
            .pointer_events(nsh_core::PointerEvents::BoxNone);
        for (bore, name) in names.get() {
            // Store only the stable semantic name so a drag can cross layout updates.
            let saved = stored(name.clone());
            let screen = computed(move || {
                if bore && let Some((_, end)) = leader.get() {
                    return end;
                }
                projects
                    .get()
                    .into_iter()
                    .find(|p| saved.with(|n| n == &p.handle.name))
                    .map(|p| p.tip)
                    .unwrap_or(Point2::new(-1000., -1000.))
            });
            let loc = signal(None::<([f32; 2], Point2)>);
            let t = w.colors();
            let badge = dynamic(move || {
                if bore {
                    let Some(h) = projects.get().into_iter().find(|h| h.handle.is_bore()) else {
                        return view();
                    };
                    let diameter = w.read(|s| {
                        s.gizmo()
                            .drag
                            .as_ref()
                            .filter(|d| d.handle.is_bore())
                            .map_or(h.handle.row.value, |d| d.current_value)
                    }) * 2.;
                    return view()
                        .w_full()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(color!(t, accent))
                        .pointer_events(nsh_core::PointerEvents::None)
                        .child(
                            text(format!("Ø{diameter:.2} ↔"))
                                .font_family("monospace")
                                .text_size(px(t.text_ui))
                                .text_color(color!(t, on_accent)),
                        );
                }
                if !saved.with(|name| active_badge.get().as_ref() == Some(name)) {
                    let Some(projected) = projects
                        .get()
                        .into_iter()
                        .find(|p| saved.with(|name| name == &p.handle.name))
                    else {
                        return view();
                    };
                    if projected.handle.triad {
                        return view();
                    }
                    let border = projected.handle.color.resolve(&t);
                    let label = projected.handle.label;
                    let width = (label.chars().count() as f32 * t.text_micro * 0.6 + 8.).ceil();
                    return view()
                        .absolute()
                        .left(px(19.))
                        .top(px(13.))
                        .w(px(width))
                        .h(px(15.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .border(px(1.))
                        .border_color(nsh_core::Rgba {
                            r: border.r,
                            g: border.g,
                            b: border.b,
                            a: border.a,
                        })
                        .rounded(px(t.radius_chip))
                        .bg(color!(t, status))
                        .pointer_events(nsh_core::PointerEvents::None)
                        .child(
                            text(label)
                                .truncate()
                                .text_size(px(t.text_micro))
                                .text_color(color!(t, ink)),
                        );
                }
                pane(
                    w,
                    "gizmo:badge",
                    view()
                        .absolute()
                        .left(px(15.))
                        .top(px(-3.))
                        .w(px(140.))
                        .px(px(5.))
                        .rounded(px(t.radius_chip))
                        .bg(color!(t, card))
                        .child(
                            text(move || {
                                w.changed.get();
                                w.read(|s| {
                                    let values = projects.get();
                                    let Some(item) =
                                        values.iter().find(|p| saved.with(|n| n == &p.handle.name))
                                    else {
                                        return String::new();
                                    };
                                    let handle = &item.handle;
                                    let drag = s
                                        .gizmo()
                                        .drag
                                        .as_ref()
                                        .filter(|d| d.handle.name == handle.name);
                                    let value = m::clean_zero(
                                        drag.map_or(handle.row.value, |d| d.current_value),
                                    );
                                    let suffix = if handle.is_rotate {
                                        "°"
                                    } else {
                                        s.session().unit().as_str()
                                    };
                                    if let Some(d) = drag {
                                        format!(
                                            "{} {value:.2}{suffix} ({:+.2})",
                                            handle.label,
                                            m::clean_zero(value - d.start_value)
                                        )
                                    } else {
                                        format!("{} {value:.2}{suffix}", handle.label)
                                    }
                                })
                            })
                            .text_size(px(t.text_micro))
                            .text_color(color!(t, ink)),
                        ),
                )
            });
            let hit = view()
                .absolute()
                .left(move || px(screen.get().x - if bore { 37.5 } else { 10. }))
                .top(move || px(screen.get().y - if bore { 13. } else { 10. }))
                .w(px(if bore { 75. } else { 20. }))
                .h(px(if bore { 26. } else { 20. }))
                .accessible(true)
                .role(nsh_core::AccessibilityRole::Button)
                .label(name.clone())
                .claim_touches(TouchClaim::on_start())
                .on_responder_grant(move |e: &ResponderEvent| {
                    let tip = screen.get_untracked();
                    loc.set(Some(([e.page.x.0, e.page.y.0], tip)));
                    w.workbench_event(|s| s.begin_gizmo(&saved.with(|s| s.clone()), tip));
                })
                .on_responder_move(move |e: &ResponderEvent| {
                    if let Some((base, tip)) = loc.get_untracked() {
                        let at =
                            Point2::new(tip.x + e.page.x.0 - base[0], tip.y + e.page.y.0 - base[1]);
                        w.workbench_event(|s| s.move_gizmo(at, e.modifiers.shift));
                    }
                })
                .on_responder_release(move |_: &ResponderEvent| {
                    if loc.get_untracked().is_some() {
                        w.workbench_event(Workbench::end_gizmo);
                    }
                    loc.set(None);
                })
                .on_responder_terminate(move |_: &ResponderEvent| {
                    w.workbench_event(|s| {
                        s.cancel_gizmo();
                        Ok(())
                    });
                    loc.set(None);
                })
                .on_mouse_enter(move |_: &MouseEvent| {
                    w.workbench_event(|s| {
                        s.hover_gizmo(Some(saved.with(|s| s.clone())));
                        Ok(())
                    })
                })
                .on_mouse_leave(move |_: &MouseEvent| {
                    w.workbench_event(|s| {
                        s.hover_gizmo(None);
                        Ok(())
                    })
                });
            content = content.child(pane(w, name, hit.child(badge)));
        }
        content
    });
    let active = computed(move || {
        w.changed.get();
        w.read(|s| s.gizmo().inline.as_ref().map(|p| p.0.clone()))
    });
    let editor = dynamic(move || {
        let Some(name) = active.get() else {
            return view();
        };
        let t = w.colors();
        let target = stored(name.clone());
        let value = w.read(|s| {
            s.gizmo()
                .inline
                .as_ref()
                .map(|p| p.1.clone())
                .unwrap_or_default()
        });
        let (pos, width, height, min, max, step, initial_value) = w.read(|s| {
            let is_bore = target.with(|n| n == "gizmo:radius");
            let pos = if is_bore && let Some((_, end)) = leader.get() {
                Point2::new(end.x - 37.5, end.y - 13.)
            } else {
                let tip = projects
                    .get()
                    .into_iter()
                    .find(|p| p.handle.name == target.with(|s| s.clone()))
                    .map(|p| p.tip)
                    .unwrap_or(Point2::new(50., 50.));
                Point2::new(tip.x + 12., tip.y - 12.)
            };
            let (min, max, init) = s
                .current_handles()
                .into_iter()
                .find(|h| target.with(|n| n == &h.name))
                .map(|h| {
                    let scale = f64::from(h.input_scale());
                    (
                        f64::from(h.row.min) * scale,
                        f64::from(h.row.max) * scale,
                        f64::from(h.row.value) * scale,
                    )
                })
                .unwrap_or((-500.0, 500.0, value.trim().parse::<f64>().unwrap_or(0.0)));
            (
                pos,
                if is_bore { 82. } else { 96. },
                if is_bore { 26. } else { 24. },
                min,
                max,
                0.5,
                init,
            )
        });
        pane(
            w,
            "gizmo:inline_input",
            inline_tag_input(
                TagInputSpec {
                    sdk_id: "cadio.gizmo:leader_tag".into(),
                    label: "Gizmo dimension".into(),
                    test_id: "gizmo:numeric_value",
                    pos,
                    width,
                    height,
                    text_size: t.text_ui,
                    initial_value,
                    initial_text: value,
                    min,
                    max,
                    step,
                },
                move |v| {
                    w.workbench_event(|s| {
                        s.type_gizmo(v);
                        Ok(())
                    });
                },
                move |val| {
                    let scaled = w.read(|s| target.with(|n| s.inline_gizmo_value(n, val)));
                    w.run(
                        "ui.gizmo_set",
                        json!({"handle": target.with(|s| s.clone()), "value": scaled}),
                    )
                },
            ),
        )
    });
    view()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .w_full()
        .h_full()
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(
            canvas(move || {
                let p = Painter::new();
                if let Some((a, b)) = leader.get() {
                    let t = crate::theme::tokens(dark.get());
                    p.begin_path()
                        .line_width(1.25)
                        .stroke_color(color!(t, ink))
                        .move_to(a.x, a.y)
                        .line_to(b.x - 55., b.y)
                        .line_to(b.x, b.y)
                        .stroke()
                        .begin_path()
                        .arc(a.x, a.y, 3.8, 0., std::f32::consts::TAU)
                        .fill_color(color!(t, accent))
                        .fill()
                        .stroke()
                } else {
                    p
                }
            })
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w_full()
            .h_full()
            .pointer_events(nsh_core::PointerEvents::None),
        )
        .child(dynamic(move || {
            let Some(bore) = preview.get() else {
                return view();
            };
            let Some((_, end)) = leader.get() else {
                return view();
            };
            let t = w.colors();
            pane(
                w,
                "review:bore",
                view()
                    .absolute()
                    .left(px(end.x - 31.))
                    .top(px(end.y - 13.))
                    .w(px(62.))
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(color!(t, accent))
                    .pointer_events(nsh_core::PointerEvents::None)
                    .child(
                        text(format!("Ø{:.2}", bore.diameter))
                            .font_family("monospace")
                            .text_size(px(t.text_ui))
                            .text_color(color!(t, on_accent)),
                    ),
            )
        }))
        .child(floating)
        .child(editor)
}
