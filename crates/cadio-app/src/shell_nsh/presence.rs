//! Cadio-specific `nsh-ui-sdk` Agent Presence renderer with strict viewport clamping
//! and uniform Signal Vermilion (`theme::nsh::accent` + `theme::nsh::accent_foreground`) contrast.

use nsh_core::prelude::*;
use nsh_ui_agent::AgentPresencePhase;
use nsh_ui_sdk::{
    AgentCursorBounds, AgentCursorState, AgentPresenceOverlay, AgentPresenceStore,
    format_cursor_caption,
};

use super::Shared;

const EDGE_MARGIN_PX: f32 = 8.0;
const RETICLE_SIZE_PX: f32 = 12.0;
const BADGE_GAP_PX: f32 = 4.0;
const BADGE_PAD_X_PX: f32 = 6.0;
const BADGE_HEIGHT_PX: f32 = 22.0;
const CHAR_WIDTH_PX: f32 = 6.8;
const MAX_BADGE_WIDTH_PX: f32 = 320.0;
const MIN_LABEL_WIDTH_PX: f32 = 48.0;
const DEFAULT_WINDOW_WIDTH_PX: f32 = 1440.0;
const DEFAULT_WINDOW_HEIGHT_PX: f32 = 900.0;

const UNTARGETED_BOTTOM_INSET_PX: f32 = 12.0;
const UNTARGETED_STACKED_BOTTOM_INSET_PX: f32 = 50.0;
const UNTARGETED_RIGHT_INSET_PX: f32 = 52.0;
const UNTARGETED_MAX_WIDTH_PX: f32 = 280.0;
const UNTARGETED_MIN_RAIL_WIDTH_PX: f32 = 120.0;
const UNTARGETED_HEIGHT_PX: f32 = 28.0;
/// Bottom offset of `agent_bar::overlay` above the viewport bottom plus clearance gap.
const COMMAND_BAR_BOTTOM_PX: f32 = 14.0;
const COMMAND_BAR_GAP_PX: f32 = 8.0;
/// Fallback half-width of the centered bottom Command Bar + Pin cluster plus gap.
const COMMAND_BAR_HALF_EXTENT_PX: f32 = 258.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct UntargetedPillPlacement {
    pub right_offset: f32,
    pub bottom_offset: f32,
    pub max_width: f32,
}

pub(super) fn place_untargeted_pill(
    viewport_width: f32,
    drawer_width: f32,
    command_bar_size: [f32; 2],
) -> UntargetedPillPlacement {
    let win_w = if viewport_width.is_finite() && viewport_width > 0.0 {
        viewport_width
    } else {
        DEFAULT_WINDOW_WIDTH_PX
    };
    let drawer = if drawer_width.is_finite() && drawer_width > 0.0 {
        drawer_width
    } else {
        0.0
    };
    let bar_half_extent = if command_bar_size[0].is_finite() && command_bar_size[0] > 0.0 {
        (command_bar_size[0] * 0.5 + COMMAND_BAR_GAP_PX).max(COMMAND_BAR_HALF_EXTENT_PX)
    } else {
        COMMAND_BAR_HALF_EXTENT_PX
    };
    let stacked_bottom = if command_bar_size[1].is_finite() && command_bar_size[1] > 0.0 {
        (COMMAND_BAR_BOTTOM_PX + command_bar_size[1] + COMMAND_BAR_GAP_PX)
            .max(UNTARGETED_STACKED_BOTTOM_INSET_PX)
    } else {
        UNTARGETED_STACKED_BOTTOM_INSET_PX
    };
    let canvas_w = (win_w - drawer).max(0.0);
    let right_offset = UNTARGETED_RIGHT_INSET_PX + drawer;
    let available = (canvas_w - UNTARGETED_RIGHT_INSET_PX - EDGE_MARGIN_PX * 2.0).max(0.0);
    let rail_space = (canvas_w - UNTARGETED_RIGHT_INSET_PX) - (canvas_w * 0.5 + bar_half_extent);
    if rail_space >= UNTARGETED_MIN_RAIL_WIDTH_PX {
        UntargetedPillPlacement {
            right_offset,
            bottom_offset: UNTARGETED_BOTTOM_INSET_PX,
            max_width: rail_space.min(available).min(UNTARGETED_MAX_WIDTH_PX),
        }
    } else {
        UntargetedPillPlacement {
            right_offset,
            bottom_offset: stacked_bottom,
            max_width: available
                .min(UNTARGETED_MAX_WIDTH_PX)
                .max(UNTARGETED_MIN_RAIL_WIDTH_PX.min(available)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum HorizontalAnchor {
    Left(f32),
    Right(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct BadgePlacement {
    pub horizontal: HorizontalAnchor,
    pub y: f32,
    pub flipped_left: bool,
    pub max_label_width: f32,
}

fn estimated_badge_width(caption: &str, viewport_width: f32) -> f32 {
    let chrome = RETICLE_SIZE_PX + BADGE_GAP_PX;
    let max_total = (viewport_width - EDGE_MARGIN_PX * 2.0)
        .clamp(chrome + MIN_LABEL_WIDTH_PX, MAX_BADGE_WIDTH_PX);
    let max_label = (max_total - chrome).max(MIN_LABEL_WIDTH_PX);
    let raw_label = (caption.chars().count() as f32 * CHAR_WIDTH_PX + BADGE_PAD_X_PX * 2.0).ceil();
    chrome + raw_label.clamp(MIN_LABEL_WIDTH_PX, max_label)
}

/// Resolve fallback window dimensions before the overlay's first `on_layout` pass,
/// falling back to `1440×900` only when the workbench/viewport size is unset (`<= 0`).
pub(super) fn fallback_viewport(window_width: f32, viewport_w: f32, viewport_h: f32) -> [f32; 2] {
    let w = if window_width.is_finite() && window_width > 0.0 {
        window_width
    } else if viewport_w.is_finite() && viewport_w > 0.0 {
        viewport_w
    } else {
        DEFAULT_WINDOW_WIDTH_PX
    };
    let h = if viewport_h.is_finite() && viewport_h > 0.0 {
        viewport_h + crate::theme::APP_BAR_HEIGHT + crate::theme::NATIVE_STATUS_BAR
    } else {
        DEFAULT_WINDOW_HEIGHT_PX
    };
    [w, h]
}

/// Clamp a targeted `Agent · ...` callout badge strictly inside `[8px, viewport - 8px]`,
/// anchoring by its right edge (`.right(inset)`) when flipped left near the right window edge
/// and clamping `max_label_width` to the true remaining distance to the opposite window margin
/// so actual rendered glyph metrics can never clip off-screen.
pub(super) fn place_targeted_badge(
    bounds: AgentCursorBounds,
    caption: &str,
    viewport: [f32; 2],
) -> BadgePlacement {
    let win_w = if viewport[0].is_finite() && viewport[0] > 0.0 {
        viewport[0]
    } else {
        DEFAULT_WINDOW_WIDTH_PX
    };
    let win_h = if viewport[1].is_finite() && viewport[1] > 0.0 {
        viewport[1]
    } else {
        DEFAULT_WINDOW_HEIGHT_PX
    };
    let chrome = RETICLE_SIZE_PX + BADGE_GAP_PX;
    let max_cap_label = (MAX_BADGE_WIDTH_PX - chrome).max(MIN_LABEL_WIDTH_PX);
    let est_badge_w = estimated_badge_width(caption, win_w);
    let max_y = (win_h - BADGE_HEIGHT_PX - EDGE_MARGIN_PX).max(EDGE_MARGIN_PX);

    let right_x = (bounds.x + bounds.width - 4.0).max(EDGE_MARGIN_PX);
    let (horizontal, flipped_left, max_label_width) =
        if right_x + est_badge_w <= win_w - EDGE_MARGIN_PX {
            let remaining = (win_w - right_x - EDGE_MARGIN_PX - chrome).max(0.0);
            (
                HorizontalAnchor::Left(right_x),
                false,
                remaining.min(max_cap_label),
            )
        } else {
            let max_right_inset =
                (win_w - EDGE_MARGIN_PX - chrome - MIN_LABEL_WIDTH_PX).max(EDGE_MARGIN_PX);
            let right_inset = (win_w - (bounds.x + 4.0)).clamp(EDGE_MARGIN_PX, max_right_inset);
            let remaining = (win_w - right_inset - EDGE_MARGIN_PX - chrome).max(0.0);
            (
                HorizontalAnchor::Right(right_inset),
                true,
                remaining.min(max_cap_label),
            )
        };

    let below_y = bounds.y + bounds.height - 4.0;
    let y = if below_y + BADGE_HEIGHT_PX <= win_h - EDGE_MARGIN_PX {
        below_y.max(EDGE_MARGIN_PX)
    } else {
        let above_y = bounds.y - BADGE_HEIGHT_PX - 4.0;
        above_y.clamp(EDGE_MARGIN_PX, max_y)
    };

    BadgePlacement {
        horizontal,
        y,
        flipped_left,
        max_label_width,
    }
}

fn reticle_marker(ink: fn() -> AdaptiveColor) -> View {
    view()
        .w(px(RETICLE_SIZE_PX))
        .h(px(RETICLE_SIZE_PX))
        .flex_shrink_0()
        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(ink)
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .pointer_events(nsh_core::PointerEvents::None)
        .focusable(false)
        .child(
            view()
                .absolute()
                .left(px(5.0))
                .top(px(1.0))
                .w(px(1.0))
                .h(px(10.0))
                .bg(ink)
                .pointer_events(nsh_core::PointerEvents::None)
                .focusable(false),
        )
        .child(
            view()
                .absolute()
                .left(px(1.0))
                .top(px(5.0))
                .w(px(10.0))
                .h(px(1.0))
                .bg(ink)
                .pointer_events(nsh_core::PointerEvents::None)
                .focusable(false),
        )
}

fn render_cursor(
    cursor: &AgentCursorState,
    viewport: [f32; 2],
    fallback_right_inset: f32,
    command_bar_size: [f32; 2],
    text_size: f32,
) -> View {
    let opacity = match cursor.phase {
        AgentPresencePhase::Acting => 1.0,
        AgentPresencePhase::Hovering => 0.9,
        AgentPresencePhase::Settled => 0.72,
        AgentPresencePhase::Idle => 0.0,
    };
    let caption = format_cursor_caption(cursor);

    if let Some(bounds) = cursor.bounds {
        let pad = 2.0_f32;
        let ring_x = (bounds.x - pad).max(0.0);
        let ring_y = (bounds.y - pad).max(0.0);
        let ring_w = (bounds.width + pad * 2.0).max(1.0);
        let ring_h = (bounds.height + pad * 2.0).max(1.0);
        let placed = place_targeted_badge(bounds, &caption, viewport);

        let label_pill = view()
            .bg(crate::theme::nsh::accent)
            .rounded(ely_nsh_base::tokens::radius::NONE)
            .px(px(BADGE_PAD_X_PX))
            .py(px(2.0))
            .max_w(px(placed.max_label_width))
            .overflow_hidden()
            .pointer_events(nsh_core::PointerEvents::None)
            .focusable(false)
            .child(
                text(caption)
                    .truncate()
                    .min_w_0()
                    .text_size(px(text_size))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(crate::theme::nsh::accent_foreground)
                    .pointer_events(nsh_core::PointerEvents::None),
            );

        let marker = reticle_marker(crate::theme::nsh::accent);
        let mut badge = view()
            .test_id("agent:presence_badge")
            .absolute()
            .top(px(placed.y))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(BADGE_GAP_PX))
            .opacity(opacity)
            .pointer_events(nsh_core::PointerEvents::None)
            .focusable(false);
        badge = match placed.horizontal {
            HorizontalAnchor::Left(x) => badge.left(px(x)),
            HorizontalAnchor::Right(r) => badge.right(px(r)),
        };
        badge = if placed.flipped_left {
            badge.child(label_pill).child(marker)
        } else {
            badge.child(marker).child(label_pill)
        };

        return view()
            .absolute()
            .inset_0()
            .pointer_events(nsh_core::PointerEvents::None)
            .focusable(false)
            .child(
                view()
                    .absolute()
                    .left(px(ring_x))
                    .top(px(ring_y))
                    .w(px(ring_w))
                    .h(px(ring_h))
                    .border(ely_nsh_base::tokens::stroke::HAIRLINE)
                    .border_color(crate::theme::nsh::accent)
                    .bg(crate::theme::nsh::accent().opacity(0.08))
                    .rounded(ely_nsh_base::tokens::radius::NONE)
                    .opacity(opacity)
                    .pointer_events(nsh_core::PointerEvents::None)
                    .focusable(false),
            )
            .child(badge);
    }

    let placed = place_untargeted_pill(viewport[0], fallback_right_inset, command_bar_size);
    view()
        .absolute()
        .inset_0()
        .pointer_events(nsh_core::PointerEvents::None)
        .focusable(false)
        .child(
            view()
                .test_id("agent:presence_pill")
                .absolute()
                .right(px(placed.right_offset))
                .bottom(px(crate::theme::NATIVE_STATUS_BAR + placed.bottom_offset))
                .h(px(UNTARGETED_HEIGHT_PX))
                .max_w(px(placed.max_width))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .bg(crate::theme::nsh::card)
                .border(ely_nsh_base::tokens::stroke::HAIRLINE)
                .border_color(crate::theme::nsh::border)
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .px(px(8.0))
                .opacity(opacity)
                .pointer_events(nsh_core::PointerEvents::None)
                .focusable(false)
                .child(reticle_marker(crate::theme::nsh::accent))
                .child(
                    text(caption)
                        .truncate()
                        .min_w_0()
                        .text_size(px(text_size))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(crate::theme::nsh::foreground)
                        .pointer_events(nsh_core::PointerEvents::None),
                ),
        )
}

/// Mount the full-window click-through Agent Presence overlay with viewport-clamped
/// `Agent · ...` callout badges and uniform Cadio Signal Vermilion contrast.
pub(super) fn overlay(
    state: Shared,
    changed: Signal<u64>,
    presence: AgentPresenceStore,
    focus_dock_width: Signal<Option<f32>>,
    command_bar_size: Signal<[f32; 2]>,
) -> View {
    let overlay_size = signal([0.0_f32; 2]);
    let presence_right_state = state.clone();
    let presence_right = computed(move || {
        changed.get();
        let custom_width = focus_dock_width.get();
        let wb = presence_right_state.borrow();
        let Some(drawer) = wb.active_focus_drawer() else {
            return 0.0;
        };
        let win_w = if wb.window_width.is_finite() && wb.window_width > 0.0 {
            wb.window_width
        } else {
            DEFAULT_WINDOW_WIDTH_PX
        };
        custom_width
            .map(|w| super::focus_dock::clamp_width(w, win_w))
            .unwrap_or_else(|| super::focus_dock::default_width(drawer, win_w))
    });
    let fallback_state = state;
    view()
        .absolute()
        .inset_0()
        .pointer_events(nsh_core::PointerEvents::None)
        .focusable(false)
        .on_layout(move |b: &Bounds<Points>| {
            let next = [b.size.width.0, b.size.height.0];
            if next[0] > 0.0 && next[1] > 0.0 && overlay_size.get_untracked() != next {
                overlay_size.set(next);
            }
        })
        .child(
            AgentPresenceOverlay::new(presence)
                .style(crate::theme::nsh::agent_cursor_style())
                .render_cursor(move |cursor| {
                    let measured = overlay_size.get();
                    let (viewport, text_size) = {
                        let wb = fallback_state.borrow();
                        let vp = if measured[0] > 0.0 && measured[1] > 0.0 {
                            measured
                        } else {
                            let v = wb.session().view().viewport();
                            fallback_viewport(wb.window_width, v.width, v.height)
                        };
                        (vp, crate::theme::tokens(wb.dark).text_caption)
                    };
                    render_cursor(
                        cursor,
                        viewport,
                        presence_right.get(),
                        command_bar_size.get(),
                        text_size,
                    )
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targeted_badge_flips_left_with_right_anchor_and_exact_remaining_label_budget() {
        let viewport = [1440.0, 900.0];
        let chrome = RETICLE_SIZE_PX + BADGE_GAP_PX;
        // Far-right Theme toggle button (`x = 1404..1432, y = 5..31`).
        let theme_btn = AgentCursorBounds {
            x: 1404.0,
            y: 5.0,
            width: 28.0,
            height: 26.0,
        };
        let placed = place_targeted_badge(theme_btn, "Agent · press Theme", viewport);
        assert!(
            placed.flipped_left,
            "far-right control must flip badge left"
        );
        let HorizontalAnchor::Right(right_inset) = placed.horizontal else {
            panic!("flipped badge must anchor by right inset: {placed:?}");
        };
        assert!(right_inset >= EDGE_MARGIN_PX);
        let right_edge = viewport[0] - right_inset;
        assert!(right_edge <= viewport[0] - EDGE_MARGIN_PX + 0.01);
        let max_left_edge = right_edge - chrome - placed.max_label_width;
        assert!(
            max_left_edge >= EDGE_MARGIN_PX - 0.01,
            "max_label_width must never let wide glyphs overflow left edge: {placed:?}"
        );
        assert!(placed.y >= EDGE_MARGIN_PX);

        // Right-panel Parts visibility eye icon (`x = 1378..1400, y = 210..232`) with wide CJK text.
        let parts_eye = AgentCursorBounds {
            x: 1378.0,
            y: 210.0,
            width: 22.0,
            height: 22.0,
        };
        let placed_eye =
            place_targeted_badge(parts_eye, "Agent · 隐藏零件 crankcase_half #1", viewport);
        let HorizontalAnchor::Right(eye_inset) = placed_eye.horizontal else {
            panic!("Parts eye badge must anchor by right inset: {placed_eye:?}");
        };
        assert!(placed_eye.flipped_left);
        assert!(eye_inset >= EDGE_MARGIN_PX);
        assert!(
            viewport[0] - eye_inset - chrome - placed_eye.max_label_width >= EDGE_MARGIN_PX - 0.01
        );

        // Narrow window (`360px`) with a right-edge control clamps max_label_width tightly inside margins.
        let narrow = [360.0, 600.0];
        let narrow_btn = AgentCursorBounds {
            x: 320.0,
            y: 20.0,
            width: 30.0,
            height: 24.0,
        };
        let placed_narrow = place_targeted_badge(
            narrow_btn,
            "Agent · press Very Long Wide Label Caption That Must Truncate",
            narrow,
        );
        let HorizontalAnchor::Right(narrow_inset) = placed_narrow.horizontal else {
            panic!("narrow right-edge control must anchor by right inset: {placed_narrow:?}");
        };
        assert!(narrow_inset >= EDGE_MARGIN_PX);
        assert!(
            narrow[0] - narrow_inset - chrome - placed_narrow.max_label_width
                >= EDGE_MARGIN_PX - 0.01
        );
    }

    #[test]
    fn targeted_badge_unflipped_bounds_label_budget_and_flips_above_bottom() {
        let viewport = [1440.0, 900.0];
        let chrome = RETICLE_SIZE_PX + BADGE_GAP_PX;
        let mid_btn = AgentCursorBounds {
            x: 420.0,
            y: 120.0,
            width: 64.0,
            height: 26.0,
        };
        let placed = place_targeted_badge(mid_btn, "Agent · press Iso", viewport);
        assert!(!placed.flipped_left);
        let HorizontalAnchor::Left(x) = placed.horizontal else {
            panic!("unflipped badge must anchor by left x: {placed:?}");
        };
        assert!((x - (mid_btn.x + mid_btn.width - 4.0)).abs() < 0.01);
        assert!(x + chrome + placed.max_label_width <= viewport[0] - EDGE_MARGIN_PX + 0.01);

        // Unflipped button near the right edge whose short caption still fits keeps max_label_width
        // bounded to the remaining right-edge space.
        let near_right = AgentCursorBounds {
            x: 1180.0,
            y: 120.0,
            width: 40.0,
            height: 26.0,
        };
        let placed_near = place_targeted_badge(near_right, "Agent · Iso", viewport);
        assert!(!placed_near.flipped_left);
        let HorizontalAnchor::Left(nx) = placed_near.horizontal else {
            panic!("expected left anchor: {placed_near:?}");
        };
        assert!(
            nx + chrome + placed_near.max_label_width <= viewport[0] - EDGE_MARGIN_PX + 0.01,
            "unflipped max_label_width must not exceed right margin: {placed_near:?}"
        );

        // Bottom-right button near status bar flips above target cleanly.
        let bottom_btn = AgentCursorBounds {
            x: 1396.0,
            y: 860.0,
            width: 26.0,
            height: 26.0,
        };
        let placed_bottom = place_targeted_badge(bottom_btn, "Agent · press Zoom fit", viewport);
        assert!(placed_bottom.flipped_left);
        assert!(
            placed_bottom.y + BADGE_HEIGHT_PX <= viewport[1] - EDGE_MARGIN_PX + 0.5,
            "bottom-edge badge must stay above window bottom: {placed_bottom:?}"
        );
    }

    #[test]
    fn fallback_viewport_respects_smaller_windows_and_defaults_only_when_unset() {
        let small = fallback_viewport(1200.0, 1200.0, 740.0);
        assert_eq!(small[0], 1200.0);
        assert_eq!(
            small[1],
            740.0 + crate::theme::APP_BAR_HEIGHT + crate::theme::NATIVE_STATUS_BAR
        );
        assert_eq!(fallback_viewport(0.0, 0.0, 0.0), [1440.0, 900.0]);
    }

    #[test]
    fn untargeted_pill_grounds_beside_zoom_stack_and_dodges_command_bar_and_drawer() {
        let resting = [420.0, 28.0];
        let wide = place_untargeted_pill(1440.0, 0.0, resting);
        assert_eq!(wide.right_offset, UNTARGETED_RIGHT_INSET_PX);
        assert_eq!(wide.bottom_offset, UNTARGETED_BOTTOM_INSET_PX);
        assert_eq!(wide.max_width, UNTARGETED_MAX_WIDTH_PX);

        // With a 480px Code drawer open on 1440px, canvas is 960px:
        // pill stays grounded on bottom rail and clamps width strictly right of the command bar.
        let with_code = place_untargeted_pill(1440.0, 480.0, resting);
        assert_eq!(with_code.right_offset, UNTARGETED_RIGHT_INSET_PX + 480.0);
        assert_eq!(with_code.bottom_offset, UNTARGETED_BOTTOM_INSET_PX);
        let pill_left = 1440.0 - with_code.right_offset - with_code.max_width;
        assert!(
            pill_left >= 960.0 * 0.5 + COMMAND_BAR_HALF_EXTENT_PX - 0.01,
            "grounded pill must not overlap centered command bar: {with_code:?}"
        );

        // On an 800px window with an expanded composer (500x124px), the pill lifts cleanly
        // above the actual expanded command bar height rather than assuming 50px.
        let expanded = [500.0, 124.0];
        let narrow = place_untargeted_pill(800.0, 0.0, expanded);
        assert_eq!(narrow.right_offset, UNTARGETED_RIGHT_INSET_PX);
        assert!(
            narrow.bottom_offset >= COMMAND_BAR_BOTTOM_PX + expanded[1] + COMMAND_BAR_GAP_PX - 0.01,
            "stacked pill must clear expanded command bar height: {narrow:?}"
        );
        assert!(
            narrow.right_offset + narrow.max_width + EDGE_MARGIN_PX <= 800.0 + 0.01,
            "stacked pill must stay inside left viewport margin: {narrow:?}"
        );

        // When a user widens the Code drawer to 640px on a 1440px window, canvas is 800px:
        // pill clears the widened drawer (right_offset = 692) and lifts above the command bar.
        let widened_code = place_untargeted_pill(1440.0, 640.0, resting);
        assert_eq!(widened_code.right_offset, UNTARGETED_RIGHT_INSET_PX + 640.0);
        assert_eq!(
            widened_code.bottom_offset,
            UNTARGETED_STACKED_BOTTOM_INSET_PX
        );
        assert!(
            1440.0 - widened_code.right_offset <= 1440.0 - 640.0 - UNTARGETED_RIGHT_INSET_PX + 0.01,
            "pill right edge must stay left of the widened drawer + zoom stack: {widened_code:?}"
        );
    }
}
