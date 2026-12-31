//! Read-only assembly playback, waypoint scrubbing, and live motion-parameter Play/Loop controls.
//! Timers exist only while playing.
use super::*;

fn control(w: Window, op: &str, label: impl Into<String>) -> View {
    let name = format!("inspector:sweep:{op}");
    button(w, name.clone(), label, "system.press", json!({"name":name}))
}

#[derive(Clone, PartialEq)]
struct MotionParamTarget {
    name: String,
    value: f64,
    min: f64,
    max: f64,
    unit: String,
    periodic: bool,
}

fn active_motion_param(wb: &Workbench) -> Option<MotionParamTarget> {
    let session = wb.session();
    let param = session.declared_params().iter().find(|p| {
        !p.is_integer
            && p.range
                .is_some_and(|(lo, hi)| lo.is_finite() && hi.is_finite() && hi > lo)
    })?;
    let (min, max) = param.range?;
    let value = session
        .evaluated_parameters()
        .get(&param.name)
        .copied()
        .unwrap_or(param.value)
        .clamp(min, max);
    let span = max - min;
    let periodic = (span - 360.0).abs() < 1e-3 || (span - 720.0).abs() < 1e-3;
    Some(MotionParamTarget {
        name: param.name.clone(),
        value,
        min,
        max,
        unit: param.unit.clone(),
        periodic,
    })
}

/// Compute the next playback value for a ranged motion parameter (`periodic` wraps smoothly;
/// bounded linear strokes such as coil-over suspension travel ping-pong when `loop_enabled`).
pub(in crate::shell_nsh) fn advance_motion_playback_value(
    current: f64,
    min: f64,
    max: f64,
    periodic: bool,
    loop_enabled: bool,
    direction: &mut f64,
) -> (f64, bool) {
    let span = (max - min).max(1e-6);
    let step = if periodic {
        (span / 120.0).max(1.0)
    } else {
        (span / 48.0).max(0.25)
    };
    if periodic {
        let next = current + step;
        if next >= max {
            if loop_enabled {
                (min + (next - min).rem_euclid(span), true)
            } else {
                (max, false)
            }
        } else {
            (next, true)
        }
    } else {
        let dir = if *direction < 0.0 { -1.0 } else { 1.0 };
        let candidate = current + dir * step;
        if candidate >= max {
            if loop_enabled {
                *direction = -1.0;
                (max, true)
            } else {
                (max, false)
            }
        } else if candidate <= min {
            if loop_enabled {
                *direction = 1.0;
                (min, true)
            } else {
                (min, false)
            }
        } else {
            (candidate, true)
        }
    }
}

fn motion_playback_panel(w: Window) -> impl IntoElement {
    let target = computed(move || {
        w.changed.get();
        w.read(active_motion_param)
    });
    let playing = signal(false);
    let looping = signal(true);
    let direction = signal(1.0_f64);
    let live_value = signal(0.0_f64);

    dynamic(move || {
        let Some(param) = target.get() else {
            if playing.get_untracked() {
                playing.set(false);
            }
            return view();
        };
        if !playing.get_untracked() {
            live_value.set(param.value);
        }
        let t = w.colors();
        let name_play = param.name.clone();
        let param_play = param.clone();
        let play_parts = use_button_parts(ButtonPartsConfig::new(
            "cadio.inspector:motion:play",
            format!("Play or pause {name_play}"),
            move || {
                let next = !playing.get_untracked();
                if next {
                    let current = w
                        .read(active_motion_param)
                        .filter(|p| p.name == param_play.name)
                        .map(|p| p.value)
                        .unwrap_or_else(|| live_value.get_untracked());
                    let start_dir = if !param_play.periodic && current >= param_play.max - 1e-6 {
                        -1.0
                    } else {
                        1.0
                    };
                    direction.set(start_dir);
                    live_value.set(current);
                    playing.set(true);
                } else {
                    playing.set(false);
                    w.notify();
                }
                Ok(())
            },
        ));
        let loop_parts = use_button_parts(ButtonPartsConfig::new(
            "cadio.inspector:motion:loop",
            "Toggle loop playback",
            move || {
                looping.update(|v| *v = !*v);
                Ok(())
            },
        ));
        let param_tick = param.clone();
        col()
            .gap(px(4.))
            .pt(px(4.))
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(pane(
                w,
                "inspector:motion",
                row()
                    .h(px(28.))
                    .gap(px(4.))
                    .px(px(6.))
                    .bg(crate::theme::nsh::card)
                    .rounded(px(t.radius_control))
                    .child(
                        text(move || {
                            let val = live_value.get();
                            if param.unit.is_empty() {
                                format!("{}  {val:.1}", param.name)
                            } else {
                                format!("{}  {val:.1} {}", param.name, param.unit)
                            }
                        })
                        .flex_1()
                        .truncate()
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(crate::theme::nsh::muted_foreground),
                    )
                    .child(
                        play_parts.bind_trigger(
                            row()
                                .h(px(18.))
                                .px(px(6.))
                                .rounded(px(t.radius_control))
                                .bg(crate::theme::nsh::accent_soft)
                                .child(
                                    text(move || if playing.get() { "Pause" } else { "Play" })
                                        .text_size(px(t.text_micro))
                                        .text_color(crate::theme::nsh::foreground),
                                ),
                        ),
                    )
                    .child(
                        loop_parts.bind_trigger(
                            row()
                                .h(px(18.))
                                .px(px(5.))
                                .rounded(px(t.radius_control))
                                .bg(crate::theme::nsh::secondary)
                                .child(
                                    text(move || if looping.get() { "Loop" } else { "Once" })
                                        .text_size(px(t.text_micro))
                                        .text_color(crate::theme::nsh::foreground),
                                ),
                        ),
                    ),
            ))
            .child(dynamic(move || {
                if playing.get() {
                    let param_step = param_tick.clone();
                    nsh_core::element::set_interval(
                        std::time::Duration::from_millis(33),
                        move || {
                            let mut dir = direction.get_untracked();
                            let cur = live_value.get_untracked();
                            let (next, keep_playing) = advance_motion_playback_value(
                                cur,
                                param_step.min,
                                param_step.max,
                                param_step.periodic,
                                looping.get_untracked(),
                                &mut dir,
                            );
                            let name = param_step.name.clone();
                            let mut applied_ok = false;
                            let ok = w.viewport_event(|wb| {
                                let applied = wb
                                    .session_mut()
                                    .try_set_focus_parameter_preview(&name, next)
                                    .map_err(crate::session::CommandError::Refused)?;
                                if applied {
                                    wb.finish_fast_motion_edit(false);
                                    applied_ok = true;
                                    Ok(())
                                } else {
                                    Err(crate::session::CommandError::Refused(format!(
                                        "Live motion playback stopped: `{name}` requires full rebuild"
                                    )))
                                }
                            });
                            if ok && applied_ok {
                                direction.set(dir);
                                live_value.set(next);
                                if !keep_playing {
                                    playing.set(false);
                                    w.notify();
                                }
                            } else {
                                playing.set(false);
                                w.notify();
                            }
                        },
                    );
                }
                view()
            }))
    })
}

pub(super) fn panel(w: Window) -> impl IntoElement {
    let info = computed(move || {
        w.changed.get();
        w.read(Workbench::sweep_view)
    });
    let available = computed(move || info.get().is_some());
    let active = computed(move || info.get().is_some_and(|s| s.count > 0));
    let playing = computed(move || info.get().is_some_and(|s| s.playing));
    col()
        .child(motion_playback_panel(w))
        .child(dynamic(move || {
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
                                    .px(px(6.))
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
        }))
}
