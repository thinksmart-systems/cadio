//! Compact, non-intrusive desktop Kinematic Motion Timeline bar/popover.
//!
//! Lets the user select any numeric document parameter or scalar assembly mate, scrub across a
//! configurable `start..end` range, play/pause/loop on a timer tick, and optionally inspect a
//! live clash badge.

use cadio_model::MateKind;
use nsh_core::prelude::*;
use serde_json::json;

use super::controls::{Window, pane};

const DEFAULT_STEPS: f64 = 48.0;
const TICK_MS: u64 = 83;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MotionKind {
    Param,
    Mate,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MotionTarget {
    pub kind: MotionKind,
    pub name: String,
    pub label: String,
    pub unit: &'static str,
    pub value: f64,
    pub default_range: (f64, f64),
}

/// Discover all numeric parameters and scalar assembly mates available to animate.
pub(crate) fn collect_targets(session: &crate::session::Session) -> Vec<MotionTarget> {
    let mut targets = Vec::new();
    let active_cfg_overrides = session
        .active_configuration()
        .and_then(|name| session.configurations().get(name));

    for (name, expr) in session.parameters() {
        if active_cfg_overrides.is_some_and(|cfg| cfg.parameters.contains_key(name)) {
            continue;
        }
        let Ok(value) = expr.trim().parse::<f64>() else {
            continue;
        };
        if !value.is_finite() {
            continue;
        }
        targets.push(MotionTarget {
            kind: MotionKind::Param,
            name: name.clone(),
            label: format!("param: {name}"),
            unit: "",
            value,
            default_range: default_range_for(MotionKind::Param, "", value),
        });
    }

    for mate in session.mates() {
        let (value, unit) = match mate.kind {
            MateKind::Distance { value } => (value, " mm"),
            MateKind::Slider { offset } => (offset, " mm"),
            MateKind::Angle { degrees } => (degrees, "°"),
            MateKind::Revolute { angle } => (angle, "°"),
            _ => continue,
        };
        if !value.is_finite() {
            continue;
        }
        targets.push(MotionTarget {
            kind: MotionKind::Mate,
            name: mate.id.clone(),
            label: format!("mate: {}", mate.id),
            unit,
            value,
            default_range: default_range_for(MotionKind::Mate, unit, value),
        });
    }

    targets
}

pub(crate) fn default_range_for(kind: MotionKind, unit: &str, current: f64) -> (f64, f64) {
    if unit == "°" {
        return (0.0, 360.0);
    }
    match kind {
        MotionKind::Mate => (0.0, (current.abs() * 2.0).max(50.0)),
        MotionKind::Param => {
            if current >= 0.0 {
                (0.0, (current * 2.0).max(100.0))
            } else {
                (current - 50.0, current + 50.0)
            }
        }
    }
}

/// Advance `current` by `delta` within `start..=end`.
/// Returns `(next_value, reached_end_and_should_pause)`.
pub(crate) fn step_motion_value(
    current: f64,
    start: f64,
    end: f64,
    steps: f64,
    direction: f64,
    looping: bool,
) -> (f64, bool) {
    let span = end - start;
    if !span.is_finite() || span.abs() < 1e-9 {
        return (start, !looping);
    }
    let delta = (span / steps.max(1.0)) * direction;
    let next = current + delta;
    let forward = span > 0.0;
    let past_end = if forward { next > end } else { next < end };
    let before_start = if forward { next < start } else { next > start };

    if past_end {
        if looping { (start, false) } else { (end, true) }
    } else if before_start {
        if looping {
            (end, false)
        } else {
            (start, false)
        }
    } else {
        (next, false)
    }
}

fn apply_target_value(
    w: Window,
    target: &MotionTarget,
    value: f64,
    check_clash: bool,
    clash_count: Signal<Option<usize>>,
) {
    let kind = target.kind;
    let name = target.name.clone();
    w.workbench_event(|wb| {
        match kind {
            MotionKind::Param => {
                wb.call(
                    "doc.set_parameter",
                    json!({ "name": name, "expr": format!("{value:.4}") }),
                )?;
            }
            MotionKind::Mate => {
                wb.call(
                    cadio_model::commands::SET_MATE_VALUE,
                    json!({ "id": name, "value": value }),
                )?;
            }
        }
        if check_clash && let Ok(outcome) = wb.call("observe.clash", json!({ "highlight": false }))
        {
            let count = outcome
                .result
                .get("clashes")
                .and_then(|v| v.as_array())
                .map_or(0, Vec::len);
            clash_count.set(Some(count));
        }
        Ok(())
    });
}

fn refresh_clash(w: Window, clash_count: Signal<Option<usize>>) {
    w.workbench_event(|wb| {
        if let Ok(outcome) = wb.call("observe.clash", json!({ "highlight": false })) {
            let count = outcome
                .result
                .get("clashes")
                .and_then(|v| v.as_array())
                .map_or(0, Vec::len);
            clash_count.set(Some(count));
        }
        Ok(())
    });
}

fn chip_button(
    t: crate::theme::Tokens,
    label: impl Into<String>,
    active: bool,
    on_click: impl Fn() + 'static,
) -> View {
    let text_color = if active {
        crate::theme::nsh::accent_ink
    } else {
        crate::theme::nsh::foreground
    };
    let bg = if active {
        crate::theme::nsh::accent_soft
    } else {
        crate::theme::nsh::secondary
    };
    let border = if active {
        crate::theme::nsh::accent
    } else {
        crate::theme::nsh::border
    };
    view()
        .h(px(22.))
        .px(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(t.radius_control))
        .border(px(1.))
        .border_color(border)
        .bg(bg)
        .cursor(Cursor::Pointer)
        .child(
            text(label.into())
                .text_size(px(t.text_caption))
                .text_color(text_color),
        )
        .on_press_down(move |_: &PressEvent| on_click())
}

fn bound_input(
    t: crate::theme::Tokens,
    value: f64,
    target_signal: Signal<f64>,
) -> impl IntoElement {
    nsh_core::element::input()
        .value(format!("{value:.1}"))
        .w(px(50.))
        .h(px(22.))
        .px(px(4.))
        .rounded(px(t.radius_control))
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .bg(crate::theme::nsh::input)
        .text_size(px(t.text_caption))
        .text_color(crate::theme::nsh::foreground)
        .on_submit(move |raw: &str| {
            if let Ok(parsed) = raw.trim().parse::<f64>()
                && parsed.is_finite()
            {
                target_signal.set(parsed);
            }
        })
}

/// Mount the compact bottom-left Motion Timeline toggle chip and popover inside the viewport.
pub(super) fn overlay(w: Window) -> View {
    let open = signal(false);
    let selected_idx = signal(0_usize);
    let range_start = signal(0.0_f64);
    let range_end = signal(100.0_f64);
    let range_key: Signal<Option<(MotionKind, String)>> = signal(None);
    let playing = signal(false);
    let looping = signal(true);
    let clash_enabled = signal(false);
    let clash_count: Signal<Option<usize>> = signal(None);

    let targets = computed(move || {
        w.changed.get();
        w.read(|wb| collect_targets(wb.session()))
    });

    view()
        .absolute()
        .left(px(12.))
        .bottom(px(14.))
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(dynamic(move || {
            let list = targets.get();
            if list.is_empty() {
                if playing.get_untracked() {
                    playing.set(false);
                }
                return view();
            }
            let t = w.colors();
            if !open.get() {
                return pane(
                    w,
                    "motion:toggle",
                    view()
                        .h(px(28.))
                        .px(px(8.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .rounded(px(t.radius_card))
                        .border(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .bg(crate::theme::nsh::card)
                        .cursor(Cursor::Pointer)
                        .child(
                            text("Motion")
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::foreground),
                        )
                        .on_press_down(move |_: &PressEvent| open.set(true)),
                );
            }

            let idx = selected_idx.get().min(list.len() - 1);
            let current_target = list[idx].clone();
            let key = (current_target.kind, current_target.name.clone());
            if range_key.get_untracked().as_ref() != Some(&key) {
                range_key.set(Some(key));
                range_start.set(current_target.default_range.0);
                range_end.set(current_target.default_range.1);
            }

            let start = range_start.get();
            let end = range_end.get();
            let span = end - start;
            let frac = if span.abs() > 1e-9 {
                ((current_target.value - start) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };

            let target_count = list.len();
            let prev_target = move || {
                playing.set(false);
                selected_idx.update(|i| {
                    *i = if *i == 0 { target_count - 1 } else { *i - 1 };
                });
            };
            let next_target = move || {
                playing.set(false);
                selected_idx.update(|i| {
                    *i = (*i + 1) % target_count;
                });
            };

            let scrub_target = current_target.clone();
            let scrub = move |x: f32| {
                let width = w.read(|wb| wb.handles.get("motion:scrubber").map(|h| h.width));
                if let Some(width) = width
                    && width > 0.0
                {
                    let ratio = f64::from((x / width).clamp(0.0, 1.0));
                    let s = range_start.get_untracked();
                    let e = range_end.get_untracked();
                    let val = s + (e - s) * ratio;
                    apply_target_value(
                        w,
                        &scrub_target,
                        val,
                        clash_enabled.get_untracked(),
                        clash_count,
                    );
                }
            };
            let scrub_drag = scrub.clone();

            let scrubber = pane(
                w,
                "motion:scrubber",
                view()
                    .relative()
                    .flex_1()
                    .h(px(22.))
                    .rounded(px(t.radius_control))
                    .border(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .bg(crate::theme::nsh::secondary)
                    .cursor(Cursor::Pointer)
                    .child(
                        view()
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .bottom(px(0.))
                            .w(px((frac * 212.0) as f32))
                            .rounded(px(t.radius_control))
                            .bg(crate::theme::nsh::accent_soft),
                    )
                    .on_press_down(move |e: &PressEvent| scrub(e.position.x.0))
                    .on_mouse_move(move |e: &MouseEvent| {
                        if e.pressed_button == Some(MouseButton::Left) {
                            scrub_drag(e.position.x.0);
                        }
                    }),
            );

            let step_back_target = current_target.clone();
            let step_fwd_target = current_target.clone();
            let is_playing = playing.get();
            let is_looping = looping.get();
            let is_clash = clash_enabled.get();
            let clashes = clash_count.get();

            let mut header = view().flex().flex_row().items_center().gap(px(4.)).child(
                text("MOTION")
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(crate::theme::nsh::muted_foreground),
            );
            if target_count > 1 {
                header = header.child(chip_button(t, "‹", false, prev_target));
            }
            header = header.child(
                text(current_target.label.clone())
                    .flex_1()
                    .truncate()
                    .text_size(px(t.text_caption))
                    .text_color(crate::theme::nsh::foreground),
            );
            if target_count > 1 {
                header = header.child(chip_button(t, "›", false, next_target));
            }
            header = header
                .child(
                    text(format!(
                        "{:.2}{}",
                        current_target.value, current_target.unit
                    ))
                    .text_size(px(t.text_caption))
                    .text_color(crate::theme::nsh::accent_ink),
                )
                .child(chip_button(t, "×", false, move || {
                    playing.set(false);
                    open.set(false);
                }));

            let slider_row = view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(bound_input(t, start, range_start))
                .child(scrubber)
                .child(bound_input(t, end, range_end));

            let mut controls_row = view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(chip_button(t, "‹", false, move || {
                    let (next, _) = step_motion_value(
                        step_back_target.value,
                        range_start.get_untracked(),
                        range_end.get_untracked(),
                        DEFAULT_STEPS,
                        -1.0,
                        looping.get_untracked(),
                    );
                    apply_target_value(
                        w,
                        &step_back_target,
                        next,
                        clash_enabled.get_untracked(),
                        clash_count,
                    );
                }))
                .child(chip_button(
                    t,
                    if is_playing { "Pause" } else { "Play" },
                    is_playing,
                    move || playing.update(|p| *p = !*p),
                ))
                .child(chip_button(t, "›", false, move || {
                    let (next, _) = step_motion_value(
                        step_fwd_target.value,
                        range_start.get_untracked(),
                        range_end.get_untracked(),
                        DEFAULT_STEPS,
                        1.0,
                        looping.get_untracked(),
                    );
                    apply_target_value(
                        w,
                        &step_fwd_target,
                        next,
                        clash_enabled.get_untracked(),
                        clash_count,
                    );
                }))
                .child(chip_button(t, "Loop", is_looping, move || {
                    looping.update(|l| *l = !*l);
                }))
                .child(chip_button(t, "Clash", is_clash, move || {
                    let next = !clash_enabled.get_untracked();
                    clash_enabled.set(next);
                    if next {
                        refresh_clash(w, clash_count);
                    } else {
                        clash_count.set(None);
                    }
                }));

            if is_clash {
                let count = clashes.unwrap_or(0);
                let badge_text = if count == 0 {
                    "Clear".to_owned()
                } else {
                    format!("{count} clash")
                };
                let badge_color = if count == 0 {
                    crate::theme::nsh::ok
                } else {
                    crate::theme::nsh::destructive
                };
                controls_row = controls_row.child(
                    text(badge_text)
                        .px(px(4.))
                        .text_size(px(t.text_caption))
                        .text_color(badge_color),
                );
            }

            pane(
                w,
                "motion:panel",
                view()
                    .w(px(340.))
                    .p(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .rounded(px(t.radius_card))
                    .border(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .bg(crate::theme::nsh::card)
                    .child(header)
                    .child(slider_row)
                    .child(controls_row),
            )
        }))
        .child(dynamic(move || {
            if open.get() && playing.get() {
                nsh_core::element::set_interval(
                    std::time::Duration::from_millis(TICK_MS),
                    move || {
                        let list = w.read(|wb| collect_targets(wb.session()));
                        if list.is_empty() {
                            playing.set(false);
                            return;
                        }
                        let idx = selected_idx.get_untracked().min(list.len() - 1);
                        let target = &list[idx];
                        let (next, should_stop) = step_motion_value(
                            target.value,
                            range_start.get_untracked(),
                            range_end.get_untracked(),
                            DEFAULT_STEPS,
                            1.0,
                            looping.get_untracked(),
                        );
                        apply_target_value(
                            w,
                            target,
                            next,
                            clash_enabled.get_untracked(),
                            clash_count,
                        );
                        if should_stop {
                            playing.set(false);
                        }
                    },
                );
            }
            view()
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_motion_value_advances_loops_and_clamps() {
        let (next, stop) = step_motion_value(0.0, 0.0, 100.0, 10.0, 1.0, true);
        assert!((next - 10.0).abs() < 1e-9);
        assert!(!stop);

        let (wrapped, stop_loop) = step_motion_value(95.0, 0.0, 100.0, 10.0, 1.0, true);
        assert!((wrapped - 0.0).abs() < 1e-9);
        assert!(!stop_loop);

        let (clamped, stop_once) = step_motion_value(95.0, 0.0, 100.0, 10.0, 1.0, false);
        assert!((clamped - 100.0).abs() < 1e-9);
        assert!(stop_once);

        let (rev_wrap, _) = step_motion_value(5.0, 0.0, 100.0, 10.0, -1.0, true);
        assert!((rev_wrap - 100.0).abs() < 1e-9);
    }

    #[test]
    fn default_range_uses_full_circle_for_angles() {
        assert_eq!(default_range_for(MotionKind::Mate, "°", 45.0), (0.0, 360.0));
        assert_eq!(
            default_range_for(MotionKind::Mate, " mm", 10.0),
            (0.0, 50.0)
        );
        assert_eq!(default_range_for(MotionKind::Param, "", 80.0), (0.0, 160.0));
    }
}
