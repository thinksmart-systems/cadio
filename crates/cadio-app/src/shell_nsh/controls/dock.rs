//! Right-dock slot resolution and lightweight context switcher.
//! Patch Review, Compare, and Agent Journal all live in the right dock so the
//! bottom of the workbench never stacks multiple drawers above the status bar.

use super::{Window, ui};
use nsh_core::prelude::*;
use nsh_ui_sdk::{AgentItem, TabsPartsConfig, use_tabs_parts};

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

pub(super) struct TabBarProps {
    pub(super) active: Side,
    pub(super) diff_open: bool,
    pub(super) patch_pending: bool,
    pub(super) source_side: bool,
    pub(super) design_open: bool,
    pub(super) agent_open: bool,
    pub(super) dock_override: Signal<Option<Side>>,
}

fn side_key(side: Side) -> &'static str {
    match side {
        Side::Diff => "diff",
        Side::Source => "source",
        Side::Design => "design",
        Side::Review => "agent",
        Side::Properties => "inspector",
        Side::Closed => "",
    }
}

fn side_from_key(key: &str) -> Option<Side> {
    match key {
        "diff" => Some(Side::Diff),
        "source" => Some(Side::Source),
        "design" => Some(Side::Design),
        "agent" => Some(Side::Review),
        "inspector" => Some(Side::Properties),
        _ => None,
    }
}

/// Renders the compact right-dock tab bar when Patch/Compare or Agent coexists with other panels.
pub(super) fn tab_bar(w: Window, props: TabBarProps) -> View {
    let dock_override = props.dock_override;
    let active = props.active;
    let mut entries: Vec<(&'static str, &'static str, Side)> = Vec::new();
    if props.diff_open {
        let label = if props.patch_pending {
            "Patch"
        } else {
            "Compare"
        };
        entries.push(("diff", label, Side::Diff));
    }
    if props.source_side {
        entries.push(("source", "Code", Side::Source));
    }
    if props.design_open {
        entries.push(("design", "Design", Side::Design));
    }
    if props.agent_open {
        entries.push(("agent", "Agent", Side::Review));
    }
    entries.push(("inspector", "Inspector", Side::Properties));

    let items = entries
        .iter()
        .map(|(id, label, _)| AgentItem::new(*id, *label))
        .collect();
    let tabs_parts = use_tabs_parts(TabsPartsConfig::new(
        "cadio.dock:tabs",
        "Dock panels",
        items,
        move || {
            let current = dock_override.get_untracked().unwrap_or(active);
            side_key(current).to_owned()
        },
        move |key| {
            let Some(target) = side_from_key(key) else {
                return Err(format!("unknown dock tab `{key}`"));
            };
            dock_override.set(Some(target));
            Ok(())
        },
    ));

    let mut tabs = tabs_parts.bind_list_with_presence(
        view()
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
            .border_color(crate::theme::nsh::border),
    );
    for (id, label, target) in entries {
        let trigger = tabs_parts
            .bind_trigger(
                ui::tab_trigger_view(w, label, move || active == target),
                id,
                label,
            )
            .test_id(&format!("dock:tab:{id}"));
        tabs = tabs.child(trigger);
    }
    tabs
}

/// Renders the Pro-mode right-dock container and active panel slot.
pub(super) fn pro_panel(
    w: Window,
    props: TabBarProps,
    drawing_open: bool,
    task_open: bool,
    width: impl Fn() -> f32 + Copy + 'static,
) -> View {
    let active = props.active;
    let show_tabs = props.diff_open || props.agent_open;
    let mut shell = super::col().w(move || px(width())).h_full().flex_shrink_0();
    if show_tabs {
        shell = shell.child(tab_bar(w, props));
    }
    let content = match active {
        Side::Closed => view(),
        Side::Source => super::super::source::panel(w),
        Side::Diff => super::super::review::side_panel(w),
        Side::Review => view()
            .w_full()
            .h_full()
            .bg(crate::theme::nsh::card)
            .child(super::super::journal::panel(w)),
        Side::Design => super::super::design::panel(w),
        Side::Properties => super::pane(
            w,
            "panel:properties",
            super::pane(
                w,
                "properties",
                if drawing_open && !task_open {
                    super::drawing_inspector_panel(w)
                } else {
                    super::properties(w).w_full()
                },
            ),
        ),
    };
    shell.child(view().w_full().flex_1().min_h(px(0.)).child(content))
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
