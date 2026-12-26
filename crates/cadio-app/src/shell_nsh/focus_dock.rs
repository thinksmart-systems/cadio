//! On-demand Swiss right drawers (`Code`, `Design`) and quiet top-bar `Code` trigger for Focus Mode.
//!
//! Idle Focus Mode remains 100% full-bleed canvas with zero persistent right-dock chrome.
//! `Code` mounts shell-free (a single 34px header rendered inside `source::panel` with no outer
//! double header), and `Design` reuses its own single 32px header with a clean trailing `×` close
//! button (`focus:dock:close`), `Escape` dismissal, and mutual exclusion with Focus floating cards
//! and popovers.

use nsh_core::{PointerEvents, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::json;

use super::controls::{Window, named, pane};

/// Active right-hand on-demand drawer in Focus Mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell_nsh) enum FocusDrawer {
    Code,
    Design,
}

impl FocusDrawer {
    pub(in crate::shell_nsh) const fn key(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Design => "design",
        }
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
        FocusDrawer::Design => 360.,
    };
    clamp_width(outer, window_width)
}

/// Top-right quiet Title Case `Code` toggle on the Focus Mode top bar (`cadio.focus:code_trigger`),
/// matching `Parts` / `History` / `Parameters` pixel-for-pixel and toggling `ui.toggle_text` (`⌘E`).
pub(super) fn code_toggle(w: Window) -> View {
    let t = w.colors();
    let open = computed(move || {
        w.changed.get();
        w.read(|s| s.active_focus_drawer() == Some(FocusDrawer::Code))
    });
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:code_trigger",
        "Code",
        move || w.run("ui.toggle_text", json!({})),
    ));
    let hint = format!("Code  {}", super::shortcuts::label("ctrl-e"));
    let body = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .h(px(26.))
        .px(px(9.))
        .flex_shrink_0()
        .cursor(Cursor::Pointer)
        .tooltip(super::controls::tooltip_text(t, hint))
        .bg(move || {
            if open.get() {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            v.bg(move || {
                if open.get() {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        })
        .child(
            view().pointer_events(PointerEvents::None).child(
                text("Code")
                    .text_size(px(t.text_caption))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || {
                        if open.get() {
                            crate::theme::nsh::accent_ink()
                        } else {
                            crate::theme::nsh::foreground()
                        }
                    }),
            ),
        );
    named(
        w,
        "focus:code_trigger".to_owned(),
        Some("ui.toggle_text".to_owned()),
        Some(json!({})),
        parts.bind_trigger(body),
    )
}

/// Shared crisp `20×20` `×` close button (`focus:dock:close`) embedded directly inside shell-free
/// Focus right drawers so there is never an outer double header.
pub(super) fn close_button(w: Window) -> View {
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
    named(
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
    )
}

/// Renders the active shell-free Swiss Focus Mode right-hand drawer (`0px` corners, hairline left
/// border, zero outer double header).
pub(super) fn drawer(
    w: Window,
    active: FocusDrawer,
    width: impl Fn() -> f32 + Copy + 'static,
) -> View {
    let body = match active {
        // `source::panel(w)` renders a single 34px Swiss header including `close_button(w)`.
        FocusDrawer::Code => super::source::panel(w),
        // `design::panel(w)` already renders its own single 32px header; overlay `×` flush-right
        // inside that header so there is zero double header.
        FocusDrawer::Design => view()
            .relative()
            .w_full()
            .h_full()
            .overflow_hidden()
            .child(super::design::panel(w).w_full())
            .child(
                view()
                    .absolute()
                    .top(px(6.))
                    .right(px(8.))
                    .z_index(2)
                    .child(close_button(w)),
            ),
    };

    let shell = view()
        .flex()
        .flex_col()
        .w_full()
        .h_full()
        .overflow_hidden()
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .bg(crate::theme::nsh::card)
        .border_l(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(body);

    pane(
        w,
        "focus:dock",
        view()
            .w(move || px(width()))
            .h_full()
            .flex_shrink_0()
            .child(pane(w, format!("focus:dock:{}", active.key()), shell)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_widths_stay_within_clean_swiss_bounds() {
        for drawer in [FocusDrawer::Code, FocusDrawer::Design] {
            let w = default_width(drawer, 1440.0);
            assert!(
                (360.0..=560.0).contains(&w),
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
}
