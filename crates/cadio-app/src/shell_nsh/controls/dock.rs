//! Right-dock slot resolution and lightweight context switcher.
//! Patch Review, Compare, and Agent Journal all live in the right dock so the
//! bottom of the workbench never stacks multiple drawers above the status bar.

use ely_nsh_base::{ButtonVariant, Size};
use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Closed,
    Source,
    Diff,
    Review,
    Design,
    Properties,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct DockInputs {
    pub(super) side_open: bool,
    pub(super) diff_open: bool,
    pub(super) agent_open: bool,
    pub(super) drawing_open: bool,
    pub(super) task_open: bool,
    pub(super) source_side: bool,
    pub(super) design_open: bool,
    pub(super) override_tab: Option<Side>,
}

/// Pure right-dock resolution so active panel selection is deterministic and testable.
pub(super) fn resolve_side(input: DockInputs) -> Side {
    if !(input.side_open || input.diff_open || input.agent_open) {
        return Side::Closed;
    }
    let prop_focus = input.drawing_open || input.task_open;
    match input.override_tab {
        Some(Side::Diff) if input.diff_open => return Side::Diff,
        Some(Side::Source) if input.source_side && !prop_focus => return Side::Source,
        Some(Side::Review) if input.agent_open => return Side::Review,
        Some(Side::Design) if input.design_open && !prop_focus => return Side::Design,
        Some(Side::Properties) if input.diff_open || input.agent_open => return Side::Properties,
        _ => {}
    }
    if prop_focus {
        return Side::Properties;
    }
    if input.diff_open {
        Side::Diff
    } else if input.source_side {
        Side::Source
    } else if input.agent_open {
        Side::Review
    } else if input.design_open {
        Side::Design
    } else {
        Side::Properties
    }
}

pub(super) fn default_width(side: Side, window_width: f32, review_mode: bool) -> f32 {
    let outer = match side {
        Side::Diff => (window_width * 0.24).clamp(320., 380.),
        Side::Review => (window_width * 0.20).clamp(270., 330.),
        Side::Design => return 540.,
        Side::Source => (window_width * 0.34).clamp(365., 570.),
        _ => {
            if review_mode {
                (window_width * 0.20).clamp(270., 330.)
            } else {
                (window_width * 0.17).clamp(235., 282.)
            }
        }
    };
    outer.round() - 1.
}

pub(super) fn install_auto_focus(
    diff_state: Memo<(bool, bool, u64)>,
    agent_open: Memo<bool>,
    source_side: Memo<bool>,
    design_open: Memo<bool>,
    prop_focus: Memo<bool>,
    dock_override: Signal<Option<Side>>,
) {
    let prev = std::cell::Cell::new((false, 0u64, false, false, false));
    effect(move || {
        let (d_open, _, d_gen) = diff_state.get();
        let a_open = agent_open.get();
        let s_open = source_side.get();
        let des_open = design_open.get();
        let p_focus = prop_focus.get();
        let (was_d, was_gen, was_a, was_s, was_p) =
            prev.replace((d_open, d_gen, a_open, s_open, p_focus));
        if p_focus && !was_p {
            dock_override.set(None);
        } else if d_open && (!was_d || d_gen != was_gen) {
            dock_override.set(Some(Side::Diff));
        } else if s_open && !was_s && !p_focus {
            dock_override.set(Some(Side::Source));
        } else if a_open && !was_a {
            dock_override.set(Some(Side::Review));
        } else if (!d_open && !a_open)
            || (matches!(dock_override.get_untracked(), Some(Side::Diff)) && !d_open)
            || (matches!(dock_override.get_untracked(), Some(Side::Source)) && (!s_open || p_focus))
            || (matches!(dock_override.get_untracked(), Some(Side::Review)) && !a_open)
            || (matches!(dock_override.get_untracked(), Some(Side::Design))
                && (!des_open || p_focus))
        {
            dock_override.set(None);
        }
    });
}

/// Renders the compact right-dock tab bar when Patch/Compare or Agent coexists with other panels.
pub(super) fn tab_bar(
    active: Side,
    diff_open: bool,
    patch_pending: bool,
    source_side: bool,
    design_open: bool,
    agent_open: bool,
    dock_override: Signal<Option<Side>>,
) -> View {
    let tab_btn = |id: &'static str, label: &'static str, target: Side| {
        let is_active = active == target;
        let parts = use_button_parts(ButtonPartsConfig::new(
            format!("cadio.dock:tab:{id}"),
            label,
            move || {
                dock_override.set(Some(target));
                Ok(())
            },
        ));
        ely_nsh_base::button()
            .label(label)
            .size(Size::Small)
            .variant(if is_active {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Quiet
            })
            .on_press(move || {
                let _ = parts.press();
            })
    };
    let mut tabs = view()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .w_full()
        .flex_shrink_0()
        .gap(px(4.))
        .px(px(8.))
        .py(px(4.))
        .bg(crate::theme::nsh::muted)
        .border_l(px(1.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border);
    if diff_open {
        let label = if patch_pending { "Patch" } else { "Compare" };
        tabs = tabs.child(tab_btn("diff", label, Side::Diff));
    }
    if source_side {
        tabs = tabs.child(tab_btn("source", "Code", Side::Source));
    }
    if design_open {
        tabs = tabs.child(tab_btn("design", "Design", Side::Design));
    }
    if agent_open {
        tabs = tabs.child(tab_btn("agent", "Agent", Side::Review));
    }
    tabs.child(tab_btn("inspector", "Inspector", Side::Properties))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_only_when_inspector_diff_and_agent_are_all_closed() {
        assert_eq!(resolve_side(DockInputs::default()), Side::Closed);
        assert_eq!(
            resolve_side(DockInputs {
                diff_open: true,
                ..Default::default()
            }),
            Side::Diff
        );
        assert_eq!(
            resolve_side(DockInputs {
                agent_open: true,
                ..Default::default()
            }),
            Side::Review
        );
    }

    #[test]
    fn user_override_switches_between_diff_agent_and_inspector() {
        let base = DockInputs {
            side_open: true,
            diff_open: true,
            agent_open: true,
            ..Default::default()
        };
        assert_eq!(resolve_side(base), Side::Diff);
        assert_eq!(
            resolve_side(DockInputs {
                override_tab: Some(Side::Properties),
                ..base
            }),
            Side::Properties
        );
        assert_eq!(
            resolve_side(DockInputs {
                override_tab: Some(Side::Review),
                ..base
            }),
            Side::Review
        );
    }

    #[test]
    fn stale_override_falls_back_cleanly() {
        assert_eq!(
            resolve_side(DockInputs {
                side_open: true,
                override_tab: Some(Side::Diff),
                ..Default::default()
            }),
            Side::Properties
        );
        // Once auxiliary panels close, a stale Properties override must not block Source/Design.
        assert_eq!(
            resolve_side(DockInputs {
                side_open: true,
                source_side: true,
                override_tab: Some(Side::Properties),
                ..Default::default()
            }),
            Side::Source
        );
        // Entering Code while Diff is open can select Source via override.
        assert_eq!(
            resolve_side(DockInputs {
                side_open: true,
                diff_open: true,
                source_side: true,
                override_tab: Some(Side::Source),
                ..Default::default()
            }),
            Side::Source
        );
        // Design panel stays reachable via override while auxiliary panels are open.
        assert_eq!(
            resolve_side(DockInputs {
                side_open: true,
                diff_open: true,
                agent_open: true,
                design_open: true,
                override_tab: Some(Side::Design),
                ..Default::default()
            }),
            Side::Design
        );
        // Drawing/task mode defaults to Properties but still allows switching to Diff/Agent.
        assert_eq!(
            resolve_side(DockInputs {
                side_open: true,
                drawing_open: true,
                agent_open: true,
                ..Default::default()
            }),
            Side::Properties
        );
        assert_eq!(
            resolve_side(DockInputs {
                side_open: true,
                drawing_open: true,
                agent_open: true,
                override_tab: Some(Side::Review),
                ..Default::default()
            }),
            Side::Review
        );
    }
}
