//! Cadio unified industrial UI primitives.
//!
//! Adopts the information hierarchy and visual clarity of orthographic industrial
//! interfaces (semantic status badges with live pulse, clear primary/accent/tonal/quiet
//! action hierarchy, structured numeric steppers) rendered strictly in Cadio's own
//! design language: 0 px sharp corners, hairline structural dividers, 24 px desktop density,
//! Title Case sans-serif action labels, and monospace reserved for badges and readouts.

use super::*;
use crate::session::params::ParamRow;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(in super::super) enum BadgeVariant {
    #[default]
    Ink,
    Accent,
    Outline,
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(in super::super) enum ButtonVariant {
    Primary,
    Accent,
    #[default]
    Outline,
    Quiet,
}

fn button_colors(variant: ButtonVariant) -> (AdaptiveColor, AdaptiveColor) {
    match variant {
        ButtonVariant::Primary => (
            crate::theme::nsh::foreground(),
            crate::theme::nsh::background(),
        ),
        ButtonVariant::Accent => (
            crate::theme::nsh::accent(),
            crate::theme::nsh::accent_foreground(),
        ),
        ButtonVariant::Outline => (
            crate::theme::nsh::secondary(),
            crate::theme::nsh::foreground(),
        ),
        ButtonVariant::Quiet => (AdaptiveColor::TRANSPARENT, crate::theme::nsh::dim()),
    }
}

fn button_hover_bg(variant: ButtonVariant) -> AdaptiveColor {
    match variant {
        ButtonVariant::Primary => crate::theme::nsh::foreground(),
        ButtonVariant::Accent => crate::theme::nsh::pressed(),
        ButtonVariant::Outline => crate::theme::nsh::pressed(),
        ButtonVariant::Quiet => crate::theme::nsh::secondary(),
    }
}

/// Formats a finite floating-point readout to at most 3 decimal places with
/// trailing zeros trimmed (and `-0` normalized to `0`).
pub(in super::super) fn format_trimmed_number(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    let rounded = (value * 1_000.0).round() / 1_000.0;
    let normalized = if rounded == 0.0 { 0.0 } else { rounded };
    let formatted = format!("{normalized:.3}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Crisp 0 px sharp-corner semantic status badge with tonal surface fill.
/// `Live` includes a pulsing vermilion status dot (respecting `reduce_motion()`).
pub(in super::super) fn status_badge(
    w: Window,
    label: impl Into<SharedString>,
    variant: BadgeVariant,
) -> View {
    let t = w.colors();
    let label = label.into();
    let (bg, fg) = match variant {
        BadgeVariant::Ink => (
            crate::theme::nsh::foreground(),
            crate::theme::nsh::background(),
        ),
        BadgeVariant::Accent => (
            crate::theme::nsh::accent(),
            crate::theme::nsh::accent_foreground(),
        ),
        BadgeVariant::Outline | BadgeVariant::Live => (
            crate::theme::nsh::secondary(),
            crate::theme::nsh::secondary_foreground(),
        ),
    };
    let mut chip = row()
        .flex_shrink_0()
        .gap(px(4.))
        .h(px(18.))
        .px(px(6.))
        .rounded(px(t.radius_chip))
        .bg(bg);
    if variant == BadgeVariant::Live {
        let pulse = animated_value(1.0);
        effect(move || {
            if !reduce_motion() {
                pulse.keyframes(
                    [Keyframe::new(1.0), Keyframe::new(0.25), Keyframe::new(1.0)],
                    KeyframeTiming::new(1400.0).infinite(),
                );
            } else {
                pulse.set(1.0);
            }
        });
        chip = chip.child(
            view()
                .w(px(5.))
                .h(px(5.))
                .rounded(px(9999.))
                .bg(crate::theme::nsh::accent)
                .bind_opacity(&pulse),
        );
    }
    chip.child(
        text(label)
            .font_family("monospace")
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(t.text_micro))
            .uppercase()
            .text_color(fg),
    )
}

/// Unified 32 px sidebar panel header with 1 px bottom hairline border,
/// semibold title, optional badge, and optional trailing actions.
pub(in super::super) fn panel_header(
    w: Window,
    title: impl Into<SharedString>,
    badge: Option<View>,
    trailing: Option<View>,
) -> View {
    let t = w.colors();
    let mut bar = row()
        .flex_shrink_0()
        .w_full()
        .h(px(32.))
        .px(px(10.))
        .gap(px(8.))
        .bg(crate::theme::nsh::card)
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(
            text(title.into())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(t.text_ui))
                .text_color(crate::theme::nsh::foreground),
        );
    if let Some(badge) = badge {
        bar = bar.child(badge);
    }
    bar = bar.child(view().flex_1());
    if let Some(trailing) = trailing {
        bar = bar.child(trailing);
    }
    bar
}

/// Returns whether a non-icon command button should receive standard Cadio tonal button chrome.
pub(super) fn is_standard_text_button(name: &str, special_prefix: bool) -> bool {
    !(special_prefix
        || name.starts_with("tool:")
        || name.starts_with("source:mode:")
        || name.starts_with("compass:")
        || name.starts_with("start:")
        || name == "dimension:try"
        || name == "bore:source")
}

/// Applies Cadio borderless tonal button styling to a standard text command button.
pub(super) fn style_standard_text_button(
    t: crate::theme::Tokens,
    body: View,
    allowed: Memo<bool>,
) -> View {
    body.h(px(t.control_height + 1.))
        .bg(crate::theme::nsh::secondary)
        .hover(move |v| v.bg(crate::theme::nsh::pressed))
        .opacity(move || if allowed.get() { 1_f32 } else { 0.42_f32 })
}

/// Monospace count pill for panel headers (e.g. Model item count).
pub(super) fn count_chip(t: crate::theme::Tokens, label: impl Fn() -> String + 'static) -> View {
    view().child(
        text(label)
            .font_family("monospace")
            .text_size(px(t.text_micro))
            .text_color(crate::theme::nsh::secondary_foreground)
            .px(px(6.))
            .py(px(2.))
            .rounded(px(t.radius_chip))
            .bg(crate::theme::nsh::secondary),
    )
}

/// Reactive 0 px sharp-corner, borderless 24 px desktop-density button
/// wired directly to `nsh-ui-sdk` `use_button_parts`.
pub(in super::super) fn reactive_button(
    w: Window,
    control_id: impl Into<String>,
    label: impl Into<String>,
    variant: impl Fn() -> ButtonVariant + Copy + Send + Sync + 'static,
    disabled: impl Fn() -> bool + Copy + Send + Sync + 'static,
    on_press: impl Fn() -> Result<(), String> + Send + Sync + 'static,
) -> View {
    let t = w.colors();
    let label = label.into();
    let parts = use_button_parts(
        ButtonPartsConfig::new(control_id, label.clone(), on_press).disabled_fn(disabled),
    );
    let body = row()
        .flex_shrink_0()
        .justify_center()
        .h(px(t.control_height + 1.))
        .px(px(8.))
        .rounded(px(t.radius_control))
        .bg(move || button_colors(variant()).0)
        .opacity(move || if disabled() { 0.42_f32 } else { 1_f32 })
        .hover(move |s| s.bg(button_hover_bg(variant())))
        .child(
            text(label)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(t.text_ui))
                .text_color(move || button_colors(variant()).1),
        );
    parts.bind_trigger_with_presence(body)
}

/// Local non-command button with Cadio sharp-corner styling and `nsh-ui-sdk` control ID.
pub(in super::super) fn action_button(
    w: Window,
    control_id: impl Into<String>,
    label: impl Into<String>,
    variant: ButtonVariant,
    on_press: impl Fn() -> Result<(), String> + Send + Sync + 'static,
) -> View {
    reactive_button(w, control_id, label, move || variant, || false, on_press)
}

/// Reactive sharp-corner tab trigger surface ready to pass to `TabsParts::bind_trigger`.
pub(in super::super) fn tab_trigger_view(
    w: Window,
    label: impl Into<String>,
    selected: impl Fn() -> bool + Copy + Send + Sync + 'static,
) -> View {
    let t = w.colors();
    let variant = move || {
        if selected() {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Quiet
        }
    };
    row()
        .flex_shrink_0()
        .justify_center()
        .h(px(t.control_height + 1.))
        .px(px(8.))
        .rounded(px(t.radius_control))
        .bg(move || button_colors(variant()).0)
        .hover(move |s| s.bg(button_hover_bg(variant())))
        .child(
            text(label.into())
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(t.text_ui))
                .text_color(move || button_colors(variant()).1),
        )
}

/// Command-backed button with Cadio sharp-corner styling, command availability, and handle tracking.
pub(in super::super) fn command_button(
    w: Window,
    name: impl Into<String>,
    label: impl Into<String>,
    command: &str,
    params: Value,
    variant: ButtonVariant,
) -> View {
    let name = name.into();
    let label = label.into();
    let id = command.to_owned();
    let allowed = computed({
        let id = id.clone();
        let params = params.clone();
        move || {
            w.command_context.get();
            w.read(|s| s.control_available(&id, Some(&params)))
        }
    });
    let btn = reactive_button(
        w,
        format!("cadio.{name}"),
        label,
        move || variant,
        move || !allowed.get(),
        {
            let id = id.clone();
            let params = params.clone();
            move || {
                if !allowed.get_untracked() {
                    return Err("command is unavailable".into());
                }
                w.run(&id, params.clone())
            }
        },
    );
    named(w, name, Some(id), Some(params), btn)
}

/// Sharp-corner 1 px hairline numeric stepper field for task parameters.
pub(super) fn task_number_field(
    w: Window,
    key: String,
    label: String,
    integer: bool,
    row_spec: ParamRow,
) -> View {
    let t = w.colors();
    let field = key.clone();
    let value = computed(move || {
        w.changed.get();
        w.read(|s| {
            let raw = s
                .task
                .as_ref()
                .map_or_else(String::new, |task| task.input_value(&field));
            match raw.trim().parse::<f64>() {
                Ok(v) if v.is_finite() => format!("{v}"),
                _ => raw,
            }
        })
    });
    let unit = if integer {
        String::new()
    } else {
        w.read(|s| s.session().unit().as_str().to_owned())
    };
    let step = if integer { 1.0_f64 } else { 0.5_f64 };
    let min = row_spec.min as f64;
    let max = row_spec.max as f64;
    let fallback = row_spec.value as f64;

    let step_btn = |suffix: &'static str, glyph: &'static str, delta: f64| {
        let key_step = key.clone();
        let parts = use_button_parts(ButtonPartsConfig::new(
            format!("cadio.task:step:{key}:{suffix}"),
            glyph,
            move || {
                let current = w.read(|s| {
                    s.task
                        .as_ref()
                        .and_then(|task| task.params.get(&key_step))
                        .and_then(Value::as_f64)
                        .unwrap_or(fallback)
                });
                let next = (current + delta).clamp(min, max);
                let next = if integer { next.round() } else { next };
                w.run("ui.task_param", json!({"key": key_step, "value": next}))
            },
        ));
        let el = row()
            .flex_shrink_0()
            .justify_center()
            .w(px(22.))
            .h(px(t.control_height))
            .bg(crate::theme::nsh::card)
            .hover(|s| s.bg(crate::theme::nsh::secondary))
            .child(
                text(glyph)
                    .font_family("monospace")
                    .text_size(px(t.text_ui))
                    .text_color(crate::theme::nsh::foreground),
            );
        parts.bind_trigger_with_presence(el)
    };

    let key_get = key.clone();
    let key_change = key.clone();
    let input_parts = use_input_parts(InputPartsConfig::new(
        format!("cadio.task:field:{key}"),
        label.clone(),
        move || {
            w.read(|s| {
                let raw = s
                    .task
                    .as_ref()
                    .map_or_else(String::new, |task| task.input_value(&key_get));
                match raw.trim().parse::<f64>() {
                    Ok(v) if v.is_finite() => format!("{v}"),
                    _ => raw,
                }
            })
        },
        move |v| w.run("ui.task_param", json!({"key": key_change, "value": v})),
    ));
    let mut field_box = row()
        .w_full()
        .h(px(t.control_height + 2.))
        .rounded(px(t.radius_control))
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .bg(crate::theme::nsh::card)
        .child(
            step_btn("dec", "−", -step)
                .border_r(px(1.))
                .border_color(crate::theme::nsh::border),
        )
        .child(
            input_parts.bind_text_input(
                input()
                    .test_id(&format!("task:field:{key}"))
                    .value(move || value.get())
                    .flex_1()
                    .min_w(px(0.))
                    .h(px(t.control_height))
                    .px(px(6.))
                    .font_family("monospace")
                    .text_size(px(t.text_ui))
                    .text_color(crate::theme::nsh::foreground)
                    .bg(crate::theme::nsh::card),
            ),
        );
    if !unit.is_empty() {
        field_box = field_box.child(
            text(unit)
                .flex_shrink_0()
                .px(px(5.))
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::dim),
        );
    }
    field_box = field_box.child(
        step_btn("inc", "+", step)
            .border_l(px(1.))
            .border_color(crate::theme::nsh::border),
    );

    col()
        .w_full()
        .gap(px(3.))
        .child(
            text(label)
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        )
        .child(field_box)
}

/// Generic text field for non-numeric task parameters wired to `use_input_parts`.
pub(super) fn task_text_field(w: Window, key: String, label: String) -> View {
    let t = w.colors();
    let field = key.clone();
    let value = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.task
                .as_ref()
                .map_or_else(String::new, |task| task.input_value(&field))
        })
    });
    let key_get = key.clone();
    let key_set = key.clone();
    let input_parts = use_input_parts(InputPartsConfig::new(
        format!("cadio.task:field:{key}"),
        label.clone(),
        move || {
            w.read(|s| {
                s.task
                    .as_ref()
                    .map_or_else(String::new, |task| task.input_value(&key_get))
            })
        },
        move |v| w.run("ui.task_param", json!({"key": key_set, "value": v})),
    ));
    col()
        .w_full()
        .gap(px(3.))
        .child(text(label).text_color(crate::theme::nsh::dim))
        .child(
            input_parts.bind_text_input(
                input()
                    .test_id(&format!("task:field:{key}"))
                    .value(move || value.get())
                    .h(px(t.control_height))
                    .tabular_nums()
                    .text_color(crate::theme::nsh::foreground)
                    .bg(crate::theme::nsh::secondary),
            ),
        )
}

/// Returns `true` when `card` belongs to the active task's modeling command or its
/// commit/parameter validation dispatch (`ui.task_commit` / `ui.task_param`).
fn matches_task_refusal(card: &crate::refusal::RefusalCard, task_command: &str) -> bool {
    card.command == task_command
        || matches!(card.command.as_str(), "ui.task_commit" | "ui.task_param")
}

/// Reserved two-row feedback slot for task validation/refusal hints so errors
/// never shift the Apply / Cancel action row below (Kubai 028 & 022).
pub(super) fn task_feedback_slot(w: Window, command: String) -> View {
    let t = w.colors();
    let feedback = computed(move || {
        w.changed.get();
        w.read(|s| {
            let active = s.task.as_ref().is_some_and(|task| task.command == command);
            if !active {
                return None;
            }
            s.refusal_card()
                .filter(|c| matches_task_refusal(c, &command))
                .map(|c| format!("{} — {}", c.reason, c.recovery_hint()))
        })
    });
    view()
        .h(px(t.row_height * 2.))
        .justify_center()
        .overflow_hidden()
        .child(
            text(move || feedback.get().unwrap_or_default())
                .tabular_nums()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::warning),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_feedback_matches_modeling_and_task_commit_refusals() {
        let card = |command: &str| crate::refusal::RefusalCard {
            command: command.into(),
            params: json!({}),
            reason: "invalid dimension".into(),
            targets: vec![],
            numeric_param: None,
            exclusive_min: None,
        };
        assert!(matches_task_refusal(&card("doc.fillet"), "doc.fillet"));
        assert!(matches_task_refusal(&card("ui.task_commit"), "doc.fillet"));
        assert!(matches_task_refusal(&card("ui.task_param"), "doc.fillet"));
        assert!(!matches_task_refusal(&card("doc.box"), "doc.fillet"));
    }

    #[test]
    fn format_trimmed_number_trims_trailing_zeros_and_clamps_precision() {
        assert_eq!(format_trimmed_number(0.0), "0");
        assert_eq!(format_trimmed_number(-0.0001), "0");
        assert_eq!(format_trimmed_number(1.4), "1.4");
        assert_eq!(format_trimmed_number(0.012766077953152566), "0.013");
        assert_eq!(format_trimmed_number(1.145389870078079), "1.145");
        assert_eq!(format_trimmed_number(0.5997339220468476), "0.6");
        assert_eq!(format_trimmed_number(-2.5), "-2.5");
    }
}
