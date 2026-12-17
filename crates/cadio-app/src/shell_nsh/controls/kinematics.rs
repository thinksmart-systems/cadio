//! Read-only assembly playback and waypoint scrubbing. The timer exists only while playing.
use super::*;

fn control(w: Window, op: &str, label: impl Into<String>) -> View {
    let name = format!("inspector:sweep:{op}");
    button(w, name.clone(), label, "system.press", json!({"name":name}))
}

pub(super) fn panel(w: Window) -> impl IntoElement {
    let info = computed(move || {
        w.changed.get();
        w.read(Workbench::sweep_view)
    });
    let available = computed(move || info.get().is_some());
    let active = computed(move || info.get().is_some_and(|s| s.count > 0));
    let playing = computed(move || info.get().is_some_and(|s| s.playing));
    dynamic(move || {
        if !available.get() {
            return view();
        }
        let t = w.colors();
        col()
            .gap(px(4.))
            .pt(px(4.))
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(dynamic(move || {
                let Some(s) = info.get() else { return view() };
                pane(
                    w,
                    "inspector:sweep",
                    row()
                        .h(px(28.))
                        .gap(px(4.))
                        .px(px(6.))
                        .bg(crate::theme::nsh::card)
                        .rounded(px(t.radius_control))
                        .child(
                            text("KINEMATIC SWEEP")
                                .flex_1()
                                .truncate()
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(crate::theme::nsh::muted_foreground),
                        )
                        .child(control(w, "target", s.target).h(px(18.)).px(px(4.)))
                        .child(
                            control(w, "preset", format!("{} axis", s.axis))
                                .h(px(18.))
                                .px(px(4.)),
                        )
                        .child(
                            control(w, "run", "Sweep")
                                .h(px(18.))
                                .px(px(5.))
                                .border(px(1.))
                                .border_color(crate::theme::nsh::accent)
                                .bg(crate::theme::nsh::accent_soft),
                        ),
                )
            }))
            .child(dynamic(move || {
                if !active.get() {
                    return view();
                }
                let seek = move |x: f32| {
                    w.workbench_event(|wb| {
                        if let (Some(h), Some(s)) =
                            (wb.handles.get("inspector:sweep:scrubber"), wb.sweep_view())
                            && h.width > 0.
                            && s.count > 0
                        {
                            wb.sweep_seek(
                                ((x / h.width).clamp(0., 1.) * (s.count - 1) as f32).round()
                                    as usize,
                            );
                        }
                        Ok(())
                    })
                };
                let slider = pane(
                    w,
                    "inspector:sweep:scrubber",
                    view()
                        .w_full()
                        .h(px(t.control_height))
                        .bg(crate::theme::nsh::secondary)
                        .justify_center()
                        .child(
                            text(move || {
                                info.get()
                                    .map(|v| format!("Waypoint {} / {}", v.index + 1, v.count))
                                    .unwrap_or_default()
                            })
                            .text_color(crate::theme::nsh::foreground),
                        )
                        .on_press_down(move |e: &PressEvent| seek(e.position.x.0))
                        .on_mouse_move(move |e: &MouseEvent| {
                            if e.pressed_button == Some(MouseButton::Left) {
                                seek(e.position.x.0)
                            }
                        }),
                );
                col()
                    .child(slider)
                    .child(
                        row()
                            .child(control(w, "prev", "‹"))
                            .child(dynamic(move || {
                                control(w, "play", if playing.get() { "Pause" } else { "Play" })
                            }))
                            .child(control(w, "next", "›"))
                            .child(control(w, "close", "Close")),
                    )
                    .child(pane(
                        w,
                        "inspector:sweep:clearance",
                        view().child(
                            text(move || {
                                info.get()
                                    .map(|s| {
                                        format!(
                                            "Clearance {}   DOF {}   residual {:.4}",
                                            s.clearance
                                                .map(|v| format!("{v:.3}"))
                                                .unwrap_or_else(|| "—".into()),
                                            s.dof,
                                            s.residual
                                        )
                                    })
                                    .unwrap_or_default()
                            })
                            .text_color(crate::theme::nsh::dim),
                        ),
                    ))
                    .child(pane(
                        w,
                        "inspector:sweep:clash_badge",
                        view().child(
                            text(move || {
                                info.get()
                                    .map(|s| format!("Interfering pairs: {}", s.collisions))
                                    .unwrap_or_default()
                            })
                            .text_color(crate::theme::nsh::foreground),
                        ),
                    ))
            }))
            .child(dynamic(move || {
                if playing.get() {
                    nsh_core::element::set_interval(
                        std::time::Duration::from_millis(250),
                        move || {
                            w.workbench_event(|s| {
                                s.sweep_tick();
                                Ok(())
                            })
                        },
                    );
                }
                view()
            }))
    })
}
