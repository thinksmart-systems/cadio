//! Compact, non-intrusive desktop Kinematic Motion Timeline bar/popover.
//!
//! Lets the user select any numeric document parameter or scalar assembly mate, scrub across a
//! configurable `start..end` range, play/pause/loop on a timer tick, and optionally inspect a
//! live clash badge.

use cadio_model::MateKind;
use nsh_core::prelude::*;
use serde_json::json;

use super::controls::{Window, pane};

const DEFAULT_STEPS: f64 = 180.0;
const TICK_MS: u64 = 16;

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

fn param_unit(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with("_deg")
        || lower.ends_with("deg")
        || lower.ends_with("_angle")
        || lower.ends_with("angle")
    {
        "°"
    } else {
        ""
    }
}

fn is_screaming_constant(name: &str) -> bool {
    let mut has_alpha = false;
    for ch in name.chars() {
        if ch.is_ascii_alphabetic() {
            has_alpha = true;
            if ch.is_ascii_lowercase() {
                return false;
            }
        }
    }
    has_alpha
}

/// Collect parameter names transitively referenced by `session.bindings()`, returning
/// `(all_bound_params, mate_bound_params)`.
fn bound_parameter_sets(
    session: &crate::session::Session,
) -> (
    std::collections::BTreeSet<String>,
    std::collections::BTreeSet<String>,
) {
    use cadio_model::commands::{MATE, SET_MATE_VALUE};
    let params = session.parameters();
    let mate_records: std::collections::BTreeSet<&str> = session
        .program()
        .iter()
        .filter(|r| matches!(r.command.as_str(), MATE | SET_MATE_VALUE))
        .map(|r| r.id.as_str())
        .collect();

    let mut all_bound = std::collections::BTreeSet::new();
    let mut mate_bound = std::collections::BTreeSet::new();

    let expand = |seed: Vec<&str>, out: &mut std::collections::BTreeSet<String>| {
        let mut queue = seed;
        while let Some(expr) = queue.pop() {
            if let Ok(idents) = cadio_model::referenced_identifiers(expr) {
                for ident in idents {
                    if let Some(param_expr) = params.get(&ident)
                        && out.insert(ident)
                    {
                        queue.push(param_expr.as_str());
                    }
                }
            }
        }
    };

    let all_seeds: Vec<&str> = session.bindings().values().map(String::as_str).collect();
    expand(all_seeds, &mut all_bound);

    let mate_seeds: Vec<&str> = session
        .bindings()
        .iter()
        .filter_map(|(target, expr)| {
            let (record_id, _) = cadio_model::parse_binding_target(target)?;
            mate_records.contains(record_id).then_some(expr.as_str())
        })
        .collect();
    expand(mate_seeds, &mut mate_bound);

    (all_bound, mate_bound)
}

/// Discover all numeric parameters and scalar assembly mates available to animate.
pub(crate) fn collect_targets(session: &crate::session::Session) -> Vec<MotionTarget> {
    let active_cfg_overrides = session
        .active_configuration()
        .and_then(|name| session.configurations().get(name));
    let (bound_params, mate_bound_params) = bound_parameter_sets(session);

    let mut param_candidates = Vec::new();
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
        let is_bound = bound_params.contains(name);
        let is_mate_bound = mate_bound_params.contains(name);
        param_candidates.push((is_bound, is_mate_bound, name.clone(), value));
    }

    let has_bound = param_candidates.iter().any(|(is_bound, _, _, _)| *is_bound);
    if has_bound {
        param_candidates.retain(|(is_bound, _, _, _)| *is_bound);
    }

    param_candidates.sort_by(|a, b| {
        (!a.1)
            .cmp(&(!b.1))
            .then_with(|| is_screaming_constant(&a.2).cmp(&is_screaming_constant(&b.2)))
            .then_with(|| a.2.to_ascii_lowercase().cmp(&b.2.to_ascii_lowercase()))
            .then_with(|| a.2.cmp(&b.2))
    });

    let mut targets = Vec::new();
    for (_, _, name, value) in param_candidates {
        let unit = param_unit(&name);
        targets.push(MotionTarget {
            kind: MotionKind::Param,
            name: name.clone(),
            label: format!("param: {name}"),
            unit,
            value,
            default_range: default_range_for(MotionKind::Param, unit, value),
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
    save_recovery: bool,
    current_value: Signal<f64>,
    clash_count: Signal<Option<usize>>,
) {
    let kind = target.kind;
    let name = target.name.clone();
    let ok = w.viewport_event(|wb| {
        let fast = match kind {
            MotionKind::Param => {
                let fast = wb
                    .session_mut()
                    .try_set_motion_parameter(&name, value)
                    .map_err(crate::session::CommandError::Refused)?;
                if !fast {
                    wb.call(
                        "doc.set_parameter",
                        json!({ "name": name, "expr": format!("{value:.4}") }),
                    )?;
                }
                fast
            }
            MotionKind::Mate => {
                let fast = wb
                    .session_mut()
                    .try_set_motion_mate_value(&name, value)
                    .map_err(crate::session::CommandError::Refused)?;
                if !fast {
                    wb.call(
                        cadio_model::commands::SET_MATE_VALUE,
                        json!({ "id": name, "value": value }),
                    )?;
                }
                fast
            }
        };
        if fast {
            wb.finish_fast_motion_edit(save_recovery);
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
    if ok {
        current_value.set(value);
    }
}

fn refresh_clash(w: Window, clash_count: Signal<Option<usize>>) {
    w.viewport_event(|wb| {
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
    let value_sync_key: Signal<Option<(u64, MotionKind, String)>> = signal(None);
    let current_value = signal(0.0_f64);
    let active_target: Signal<Option<MotionTarget>> = signal(None);
    let playing = signal(false);
    let looping = signal(true);
    let clash_enabled = signal(false);
    let clash_count: Signal<Option<usize>> = signal(None);
    let tick_busy = std::rc::Rc::new(std::cell::Cell::new(false));

    let targets = computed(move || {
        w.changed.get();
        w.read(|wb| {
            if wb.focus_mode() {
                Vec::new()
            } else {
                collect_targets(wb.session())
            }
        })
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
                active_target.set(None);
                value_sync_key.set(None);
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
            let sync_key = (
                w.changed.get_untracked(),
                current_target.kind,
                current_target.name.clone(),
            );
            if value_sync_key.get_untracked().as_ref() != Some(&sync_key) {
                value_sync_key.set(Some(sync_key));
                current_value.set(current_target.value);
            }
            active_target.set(Some(current_target.clone()));

            let start = range_start.get();
            let end = range_end.get();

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
                        true,
                        current_value,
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
                            .w(move || {
                                let s = range_start.get();
                                let e = range_end.get();
                                let span = e - s;
                                let frac = if span.abs() > 1e-9 {
                                    ((current_value.get() - s) / span).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                px((frac * 212.0) as f32)
                            })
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
            let unit = current_target.unit;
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
                    text(move || format!("{:.2}{unit}", current_value.get()))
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
                        current_value.get_untracked(),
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
                        true,
                        current_value,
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
                        current_value.get_untracked(),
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
                        true,
                        current_value,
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
                let tick_busy = tick_busy.clone();
                // Non-starving frame-paced loop: await a real timer yield AFTER each step
                // completes so the nsh-engine event loop always processes Pause, Close,
                // Orbit, and OS events between frames (unlike `set_interval`, whose next
                // deadline falls into the past whenever a tick exceeds `TICK_MS`).
                nsh_core::element::spawn(async move {
                    let mut last_recovery_save = std::time::Instant::now();
                    let mut pending_recovery = false;
                    while open.get_untracked() && playing.get_untracked() {
                        let frame_start = std::time::Instant::now();
                        let mut should_stop = false;
                        if !tick_busy.replace(true) {
                            struct TickGuard(std::rc::Rc<std::cell::Cell<bool>>);
                            impl Drop for TickGuard {
                                fn drop(&mut self) {
                                    self.0.set(false);
                                }
                            }
                            let _guard = TickGuard(tick_busy.clone());

                            if let Some(target) = active_target.get_untracked() {
                                let (next, stop) = step_motion_value(
                                    current_value.get_untracked(),
                                    range_start.get_untracked(),
                                    range_end.get_untracked(),
                                    DEFAULT_STEPS,
                                    1.0,
                                    looping.get_untracked(),
                                );
                                let save_now = last_recovery_save.elapsed()
                                    >= std::time::Duration::from_secs(2);
                                apply_target_value(
                                    w,
                                    &target,
                                    next,
                                    clash_enabled.get_untracked(),
                                    save_now,
                                    current_value,
                                    clash_count,
                                );
                                if save_now {
                                    last_recovery_save = std::time::Instant::now();
                                    pending_recovery = false;
                                } else {
                                    pending_recovery = true;
                                }
                                should_stop = stop;
                            } else {
                                should_stop = true;
                            }
                        }
                        if should_stop {
                            playing.set(false);
                            break;
                        }
                        let target_period = std::time::Duration::from_millis(TICK_MS);
                        let min_yield = std::time::Duration::from_millis(4);
                        let delay = target_period
                            .saturating_sub(frame_start.elapsed())
                            .max(min_yield);
                        nsh_core::element::timer(delay).await;
                    }
                    if pending_recovery {
                        w.viewport_event(|wb| {
                            wb.save_active_recovery();
                            Ok(())
                        });
                    }
                });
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
        assert_eq!(param_unit("crank_deg"), "°");
        assert_eq!(param_unit("deg"), "°");
        assert_eq!(param_unit("cam_angle"), "°");
        assert_eq!(param_unit("angle"), "°");
        assert_eq!(param_unit("stroke"), "");
    }

    #[test]
    fn collect_targets_prioritizes_bound_crank_deg_over_unbound_uppercase_constants() {
        let registry = crate::session::Registry::new(crate::session::builtin());
        let ui = crate::session::UiSnapshot::default();
        let mut session = crate::session::Session::new();
        let def_a = registry
            .call(
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "above": 10.0 }),
                &mut session,
                &ui,
            )
            .unwrap()
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let def_b = registry
            .call(
                "doc.create_body",
                json!({ "width": 20.0, "height": 6.0, "above": 6.0 }),
                &mut session,
                &ui,
            )
            .unwrap()
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let occ_a = registry
            .call(
                cadio_model::commands::OCCURRENCE,
                json!({ "definition": def_a, "x": 0.0, "y": 0.0, "z": 0.0 }),
                &mut session,
                &ui,
            )
            .unwrap()
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let occ_b = registry
            .call(
                cadio_model::commands::OCCURRENCE,
                json!({ "definition": def_b, "x": 0.0, "y": 0.0, "z": 0.0 }),
                &mut session,
                &ui,
            )
            .unwrap()
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        registry
            .call(
                cadio_model::commands::MATE,
                json!({
                    "id": "crank_rev",
                    "parent": { "entity": occ_a, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "child": { "entity": occ_b, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "kind": { "kind": "revolute", "angle": 0.0 }
                }),
                &mut session,
                &ui,
            )
            .unwrap();
        let mate_record_id = session
            .program()
            .iter()
            .find(|r| r.command == cadio_model::commands::MATE)
            .unwrap()
            .id
            .clone();

        session
            .set_parameter(&registry, "CRANK_THROW", "13.0")
            .unwrap();
        session
            .set_parameter(&registry, "KNUCKLE_RADIUS", "18.0")
            .unwrap();
        session
            .set_parameter(&registry, "crank_deg", "0.0")
            .unwrap();
        session
            .bind_parameter(
                &registry,
                &format!("{mate_record_id}.kind.angle"),
                Some("crank_deg"),
            )
            .unwrap();

        let targets = collect_targets(&session);
        let first = targets.first().expect("at least one motion target");
        assert_eq!(first.kind, MotionKind::Param);
        assert_eq!(first.name, "crank_deg");
        assert_eq!(first.unit, "°");
        assert_eq!(first.default_range, (0.0, 360.0));
        assert!(
            !targets
                .iter()
                .any(|t| t.kind == MotionKind::Param && t.name == "CRANK_THROW"),
            "unbound uppercase constants should be filtered out when bound parameters exist"
        );
    }
}
