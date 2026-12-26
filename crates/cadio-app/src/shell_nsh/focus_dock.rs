//! On-demand Swiss right drawers and top-bar `Inspect ▾` popover for Focus Mode.
//!
//! Idle Focus Mode remains 100% full-bleed canvas with zero persistent right-dock chrome.
//! When the user (or an agent via `⌘K` / typed commands / `Inspect ▾` / `Open design…`)
//! opens `Code`, `Compare & Diff`, `Agent Journal`, `Design`, `2D Drawing`, `BOM`, or
//! `Inspector`, this module mounts a crisp `0px`-radius Swiss drawer with hairline borders,
//! single-row title + `×` close button, `Escape` dismissal, and mutual exclusion with
//! Focus floating cards and popovers.

use nsh_core::{PointerEvents, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, PopoverPartsConfig, use_button_parts, use_popover_parts};
use serde_json::{Value, json};

use super::controls::{Window, named, pane};
use super::state::Workbench;

/// Active right-hand on-demand drawer in Focus Mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell_nsh) enum FocusDrawer {
    Code,
    Diff,
    Agent,
    Design,
    DrawingInspector,
    Bom,
    Inspector,
}

impl FocusDrawer {
    pub(in crate::shell_nsh) const fn title(self) -> &'static str {
        match self {
            Self::Code => "Code",
            Self::Diff => "Compare & Diff",
            Self::Agent => "Agent Journal",
            Self::Design => "Design",
            Self::DrawingInspector => "Drawing Inspector",
            Self::Bom => "BOM",
            Self::Inspector => "Inspector",
        }
    }

    pub(in crate::shell_nsh) const fn key(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Diff => "diff",
            Self::Agent => "agent",
            Self::Design => "design",
            Self::DrawingInspector => "drawing",
            Self::Bom => "bom",
            Self::Inspector => "inspector",
        }
    }

    /// Whether the embedded panel already draws a `1px` left hairline border.
    const fn body_has_left_border(self) -> bool {
        matches!(self, Self::Diff | Self::Agent)
    }

    /// Whether the embedded panel already draws its own internal `panel_header`.
    const fn body_has_own_header(self) -> bool {
        matches!(
            self,
            Self::Code | Self::Diff | Self::Agent | Self::Design | Self::DrawingInspector
        )
    }
}

/// Clamp any requested Focus right-drawer width (default or manually dragged) so narrow windows
/// always preserve viewport room.
pub(in crate::shell_nsh) fn clamp_width(requested: f32, window_width: f32) -> f32 {
    let max_for_window = (window_width * 0.6).max(220.);
    requested.min(max_for_window).round()
}

/// Default width (in logical points) for each Focus Mode right drawer.
pub(in crate::shell_nsh) fn default_width(drawer: FocusDrawer, window_width: f32) -> f32 {
    let outer = match drawer {
        FocusDrawer::Code => (window_width * 0.34).clamp(380., 560.),
        FocusDrawer::Diff => (window_width * 0.25).clamp(320., 400.),
        FocusDrawer::Agent => (window_width * 0.22).clamp(280., 360.),
        FocusDrawer::Design => 360.,
        FocusDrawer::DrawingInspector => (window_width * 0.21).clamp(270., 330.),
        FocusDrawer::Bom => (window_width * 0.22).clamp(270., 340.),
        FocusDrawer::Inspector => (window_width * 0.23).clamp(280., 350.),
    };
    clamp_width(outer, window_width)
}

/// Top-right quiet Title Case `Inspect ▾` trigger on the Focus Mode top bar.
pub(super) fn inspect_toggle(w: Window) -> View {
    let t = w.colors();
    let active = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.focus_inspect_popover_open(),
                s.active_focus_drawer().is_some() || s.drawing().is_open(),
                s.dark,
            )
        })
    });
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:inspect_trigger",
        "Inspect",
        move || {
            w.workbench_event(|s| {
                s.workspace_action("focus:inspect_trigger");
                Ok(())
            });
            Ok(())
        },
    ));
    let body = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .h(px(26.))
        .px(px(9.))
        .gap(px(4.))
        .flex_shrink_0()
        .cursor(Cursor::Pointer)
        .bg(move || {
            let (pop, drawer, _) = active.get();
            if pop || drawer {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            v.bg(move || {
                let (pop, drawer, _) = active.get();
                if pop || drawer {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        })
        .child(
            view().pointer_events(PointerEvents::None).child(
                text("Inspect")
                    .text_size(px(t.text_caption))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || {
                        let (pop, drawer, _) = active.get();
                        if pop || drawer {
                            crate::theme::nsh::accent_ink()
                        } else {
                            crate::theme::nsh::foreground()
                        }
                    }),
            ),
        )
        .child(dynamic(move || {
            let (pop, drawer, dark) = active.get();
            let colors = crate::theme::tokens(dark);
            let ink = if pop || drawer {
                colors.accent_ink
            } else {
                colors.muted
            };
            super::focus::focus_icon(crate::icons::FocusIcon::ChevronDown, ink, 11.)
        }));
    named(
        w,
        "focus:inspect_trigger".to_owned(),
        Some("system.press".to_owned()),
        Some(json!({"name": "focus:inspect_trigger"})),
        parts.bind_trigger(body),
    )
}

#[derive(Clone)]
struct InspectItem {
    key: &'static str,
    title: &'static str,
    subtitle: Option<&'static str>,
    accessible_label: &'static str,
    shortcut: String,
    active: bool,
    divider_before: bool,
    action: InspectAction,
}

#[derive(Clone)]
enum InspectAction {
    Command(&'static str),
    Workspace(&'static str),
}

fn inspect_items(wb: &Workbench) -> Vec<InspectItem> {
    let active = wb.active_focus_drawer();
    let drawing_open = wb.drawing().is_open();
    let design_loaded = wb.session().design().is_some();
    let mut items = vec![
        InspectItem {
            key: "code",
            title: "Code",
            subtitle: None,
            accessible_label: "Code",
            shortcut: super::shortcuts::label("ctrl-e"),
            active: active == Some(FocusDrawer::Code),
            divider_before: false,
            action: InspectAction::Command("ui.toggle_text"),
        },
        InspectItem {
            key: "bom",
            title: "BOM",
            subtitle: None,
            accessible_label: "BOM",
            shortcut: String::new(),
            active: active == Some(FocusDrawer::Bom),
            divider_before: false,
            action: InspectAction::Command("ui.toggle_bom"),
        },
        InspectItem {
            key: "inspector",
            title: "Inspector",
            subtitle: Some("Materials · Mates · Mass"),
            accessible_label: "Inspector (Materials · Mates · Mass)",
            shortcut: String::new(),
            active: active == Some(FocusDrawer::Inspector),
            divider_before: false,
            action: InspectAction::Workspace("workspace:focus_inspector"),
        },
        InspectItem {
            key: "drawing",
            title: "2D Drawing",
            subtitle: None,
            accessible_label: "2D Drawing",
            shortcut: String::new(),
            active: drawing_open,
            divider_before: false,
            action: InspectAction::Command("ui.drawing_view"),
        },
    ];
    if drawing_open {
        items.push(InspectItem {
            key: "drawing_inspector",
            title: "Drawing Inspector",
            subtitle: None,
            accessible_label: "Drawing Inspector",
            shortcut: String::new(),
            active: active == Some(FocusDrawer::DrawingInspector),
            divider_before: false,
            action: InspectAction::Workspace("workspace:focus_drawing_inspector"),
        });
    }
    if design_loaded {
        items.push(InspectItem {
            key: "design",
            title: "Design",
            subtitle: None,
            accessible_label: "Design",
            shortcut: String::new(),
            active: active == Some(FocusDrawer::Design),
            divider_before: false,
            action: InspectAction::Workspace("workspace:focus_design"),
        });
    }
    items.push(InspectItem {
        key: "diff",
        title: "Compare & Diff",
        subtitle: None,
        accessible_label: "Compare & Diff",
        shortcut: String::new(),
        active: active == Some(FocusDrawer::Diff),
        divider_before: true,
        action: InspectAction::Command("ui.toggle_diff"),
    });
    items.push(InspectItem {
        key: "agent",
        title: "Agent Journal",
        subtitle: None,
        accessible_label: "Agent Journal",
        shortcut: String::new(),
        active: active == Some(FocusDrawer::Agent),
        divider_before: false,
        action: InspectAction::Command("ui.toggle_agent"),
    });
    items
}

fn inspect_row(w: Window, item: InspectItem) -> View {
    let t = w.colors();
    let handle_name = format!("focus:inspect:{}", item.key);
    let active = item.active;
    let action_for_cb = item.action.clone();
    let (named_cmd, named_params): (Option<String>, Option<Value>) = match &item.action {
        InspectAction::Command(cmd) => (Some((*cmd).to_owned()), Some(json!({}))),
        InspectAction::Workspace(ws_name) => (
            Some("system.press".to_owned()),
            Some(json!({"name": *ws_name})),
        ),
    };
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{handle_name}"),
        item.accessible_label,
        move || {
            w.workbench_event(|s| {
                s.set_focus_inspect_popover(false);
                Ok(())
            });
            match &action_for_cb {
                InspectAction::Command(cmd) => w.run(cmd, json!({})),
                InspectAction::Workspace(ws_name) => {
                    w.workbench_event(|s| {
                        s.workspace_action(ws_name);
                        Ok(())
                    });
                    Ok(())
                }
            }
        },
    ));

    let check = view()
        .w(px(14.))
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .child(
            text(if active { "✓" } else { "" })
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(crate::theme::nsh::accent_ink),
        );

    let mut label_col = view()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(1.))
        .child(
            text(item.title)
                .truncate()
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if active {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    if let Some(sub) = item.subtitle {
        label_col = label_col.child(
            text(sub)
                .truncate()
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    }

    let mut row = view()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .min_h(px(if item.subtitle.is_some() { 36. } else { 28. }))
        .px(px(10.))
        .py(px(4.))
        .gap(px(8.))
        .cursor(Cursor::Pointer)
        .bg(move || {
            if active {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            if active {
                v.bg(crate::theme::nsh::accent_soft)
            } else {
                v.bg(crate::theme::nsh::secondary)
            }
        })
        .active(|v| v.bg(crate::theme::nsh::pressed))
        .child(check)
        .child(label_col);

    if !item.shortcut.is_empty() {
        row = row.child(
            text(item.shortcut)
                .flex_shrink_0()
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    }

    named(
        w,
        handle_name,
        named_cmd,
        named_params,
        parts.bind_trigger(row),
    )
}

/// Anchored Swiss floating `Inspect ▾` popover overlay (`cadio.focus:inspect_popover`).
pub(super) fn inspect_popover_overlay(w: Window) -> impl IntoElement {
    let state = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.focus_inspect_popover_open(),
                s.active_focus_drawer(),
                s.drawing().is_open(),
                s.session().design().is_some(),
                s.dark,
            )
        })
    });
    // Ensure a stale flag never survives a blocking modal (dirty-close confirmation or quit alert).
    effect(move || {
        w.changed.get();
        if w.read(|s| s.has_stale_focus_inspect_popover()) {
            w.workbench_event(|s| {
                s.set_focus_inspect_popover(false);
                Ok(())
            });
        }
    });
    let popover = use_popover_parts(
        PopoverPartsConfig::new(
            "cadio.focus:inspect_popover",
            "Inspect",
            move || w.read(Workbench::focus_inspect_popover_open),
            move |next| {
                w.workbench_event(|s| {
                    s.set_focus_inspect_popover(next);
                    Ok(())
                });
            },
        )
        .disabled_fn(move || !w.read(Workbench::can_open_focus_inspect)),
    );
    dynamic(move || {
        let (is_open, _, _, _, _) = state.get();
        if !is_open {
            return view().hidden();
        }
        let t = w.colors();
        let popover_w = 248.0_f32;
        let (x, y, max_h) = w.read(|s| {
            let win_w = s.window_width;
            let vp_h = s.session().view().viewport().height;
            let max_h = if vp_h > 0.0 {
                (vp_h - 12.0).max(120.0)
            } else {
                600.0
            };
            let (x, y) = s
                .handles
                .get("focus:inspect_trigger")
                .map(|h| {
                    let right_aligned = (h.x + h.width - popover_w).max(8.0);
                    let clamped_x = right_aligned.min((win_w - popover_w - 8.0).max(8.0));
                    (
                        clamped_x,
                        (h.y + h.height + 4.0).max(t.app_bar_height + 4.0),
                    )
                })
                .unwrap_or(((win_w - popover_w - 12.0).max(8.0), t.app_bar_height + 4.0));
            (x, y, max_h)
        });

        let items = w.read(inspect_items);
        let mut rows = view().w_full().flex().flex_col();
        for item in items {
            if item.divider_before {
                rows = rows.child(
                    view()
                        .w_full()
                        .h(px(1.))
                        .my(px(3.))
                        .bg(crate::theme::nsh::border),
                );
            }
            rows = rows.child(inspect_row(w, item));
        }
        let body = if max_h < 256.0 {
            view()
                .w_full()
                .h(px((max_h - 8.0).max(96.0)))
                .overflow_hidden()
                .child(scroll().w_full().h_full().min_h(px(0.)).child(rows))
        } else {
            rows
        };
        let menu = view()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(popover_w))
            .max_h(px(max_h))
            .overflow_hidden()
            .py(px(3.))
            .flex()
            .flex_col()
            .rounded(ely_nsh_base::tokens::radius::NONE)
            .bg(crate::theme::nsh::card)
            .border(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(body);

        let card = popover.bind_content(menu);
        view()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w_full()
            .h_full()
            .z_index(33)
            .child(pane(
                w,
                "focus:inspect_backdrop",
                popover.bind_backdrop(view().absolute().w_full().h_full()),
            ))
            .child(pane(w, "focus:inspect_popover", card))
    })
}

/// Renders the active Swiss Focus Mode right-hand drawer (`0px` corners, hairline border,
/// crisp title + `×` close button) hosting the requested Pro panel on demand.
pub(super) fn drawer(
    w: Window,
    active: FocusDrawer,
    width: impl Fn() -> f32 + Copy + 'static,
) -> View {
    let t = w.colors();
    let close_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:dock:close",
        "Close drawer",
        move || {
            w.workbench_event(|s| {
                s.workspace_action("focus:dock:close");
                Ok(())
            });
            Ok(())
        },
    ));
    let close_btn = named(
        w,
        "focus:dock:close".to_owned(),
        Some("system.press".to_owned()),
        Some(json!({"name": "focus:dock:close"})),
        close_parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(20.))
                .h(px(20.))
                .flex_shrink_0()
                .cursor(Cursor::Pointer)
                .hover(|v| v.bg(crate::theme::nsh::secondary))
                .child(super::focus::focus_icon(
                    crate::icons::FocusIcon::Close,
                    t.dim,
                    13.,
                )),
        ),
    );

    let header_bg: fn() -> AdaptiveColor = if active.body_has_own_header() {
        crate::theme::nsh::muted
    } else {
        crate::theme::nsh::card
    };
    let mut header = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(32.))
        .px(px(12.))
        .gap(px(8.))
        .flex_shrink_0()
        .bg(header_bg)
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(
            text(active.title())
                .truncate()
                .text_size(px(t.text_body))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(crate::theme::nsh::foreground),
        )
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .flex_shrink_0()
                .child(
                    text("Esc")
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(close_btn),
        );
    if active.body_has_left_border() {
        header = header
            .border_l(px(1.))
            .border_color(crate::theme::nsh::border);
    }

    let content = match active {
        FocusDrawer::Code => super::source::panel(w),
        FocusDrawer::Diff => super::review::side_panel(w),
        FocusDrawer::Agent => view()
            .w_full()
            .h_full()
            .bg(crate::theme::nsh::card)
            .child(super::journal::panel(w)),
        FocusDrawer::Design => super::design::panel(w),
        FocusDrawer::DrawingInspector => super::controls::drawing_inspector_panel(w),
        FocusDrawer::Bom => view().w_full().h_full().bg(crate::theme::nsh::card).child(
            scroll()
                .w_full()
                .h_full()
                .min_h(px(0.))
                .p(px(12.))
                .child(super::controls::bom_panel(w)),
        ),
        FocusDrawer::Inspector => pane(
            w,
            "panel:properties",
            view().w_full().h_full().child(pane(
                w,
                "properties",
                super::controls::properties(w).w_full(),
            )),
        ),
    };

    let mut shell = view()
        .flex()
        .flex_col()
        .w_full()
        .h_full()
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .bg(crate::theme::nsh::card);
    if !active.body_has_left_border() {
        shell = shell
            .border_l(px(1.))
            .border_color(crate::theme::nsh::border);
    }

    pane(
        w,
        "focus:dock",
        view()
            .w(move || px(width()))
            .h_full()
            .flex_shrink_0()
            .child(pane(
                w,
                format!("focus:dock:{}", active.key()),
                shell.child(header).child(
                    view()
                        .w_full()
                        .flex_1()
                        .min_h(px(0.))
                        .overflow_hidden()
                        .child(content),
                ),
            )),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_widths_stay_within_clean_swiss_bounds() {
        for drawer in [
            FocusDrawer::Code,
            FocusDrawer::Diff,
            FocusDrawer::Agent,
            FocusDrawer::Design,
            FocusDrawer::DrawingInspector,
            FocusDrawer::Bom,
            FocusDrawer::Inspector,
        ] {
            let w = default_width(drawer, 1440.0);
            assert!(
                (270.0..=560.0).contains(&w),
                "unexpected default width {w} for {drawer:?}"
            );
            let narrow = default_width(drawer, 500.0);
            assert!(
                narrow <= 300.0,
                "narrow window width {narrow} for {drawer:?} must leave room for viewport"
            );
        }
        assert_eq!(default_width(FocusDrawer::Design, 1440.0), 360.0);
        assert_eq!(clamp_width(640.0, 500.0), 300.0);
        assert_eq!(clamp_width(480.0, 1440.0), 480.0);
    }

    #[test]
    fn focus_inspect_popover_clears_stale_flag_when_modal_blocks_it() {
        let mut wb = Workbench::new();
        wb.call("doc.create_body", json!({})).unwrap();
        wb.set_focus_inspect_popover(true);
        assert!(wb.focus_inspect_popover_open());

        wb.quit_dialog = true;
        assert!(!wb.focus_inspect_popover_open());
        assert!(wb.has_stale_focus_inspect_popover());
        wb.set_focus_inspect_popover(true);
        assert!(!wb.has_stale_focus_inspect_popover());
        wb.quit_dialog = false;
        assert!(!wb.focus_inspect_popover_open());
    }
}
