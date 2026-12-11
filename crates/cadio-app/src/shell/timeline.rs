//! Bottom feature-history timeline strip and rollback controls.

use gpui_kit::component::Sizable as _;
use gpui_kit::{FontWeight, IntoElement, div, prelude::*, px};
use serde_json::json;

use crate::handles::{named, named_command};
use crate::theme::Tokens;

use super::{CadioIcon, Shell, feature_glyph, icon};

impl Shell {
    /// The history strip: what the document is built from, in the order it was
    /// built, with the rollback bar sitting where it is.
    ///
    /// A chip is a control that rolls the model back to that feature; the end
    /// marker rolls it forward again. Everything else on the strip is state.
    pub(super) fn history(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let transport = |name: &'static str,
                         glyph: CadioIcon,
                         command: &'static str,
                         cx: &mut Context<Self>| {
            named_command(
                name,
                command,
                json!({}),
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(t.control_height))
                    .rounded(px(t.radius_control))
                    .id(name)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| this.run_command(command, cx)))
                    .child(icon(glyph).xsmall().text_color(t.dim)),
            )
        };

        let rollback_to =
            |name: &'static str, glyph: CadioIcon, index: usize, cx: &mut Context<Self>| {
                named_command(
                    name,
                    "doc.rollback",
                    json!({ "index": index }),
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(t.control_height))
                        .rounded(px(t.radius_control))
                        .id(name)
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.call("doc.rollback", json!({ "index": index }), cx);
                            cx.notify();
                        }))
                        .child(icon(glyph).xsmall().text_color(t.dim)),
                )
            };

        let features = self.session.features();
        let total = features.len();
        let computed = self.session.rollback();
        let selection = self.session.view().selection();
        let pending = self.session.pending();

        let mut strip = div()
            .id("history-strip")
            .flex()
            .items_center()
            .gap_1()
            .flex_1()
            .min_w_0()
            .overflow_x_scroll();

        let rollback_bar = |height: f32| {
            div()
                .flex()
                .flex_col()
                .items_center()
                .flex_none()
                .h(px(height))
                .child(div().w(px(6.)).h(px(4.)).rounded_full().bg(t.accent))
                .child(div().flex_1().w(px(2.)).rounded_full().bg(t.accent))
        };

        if total == 0 {
            strip = strip.child(
                div()
                    .text_size(px(t.text_body))
                    .text_color(t.muted)
                    .child("No features yet — Add body builds the first one"),
            );
        }

        for (index, feature) in features.iter().enumerate() {
            let id = feature.id.clone();
            let picked = selection
                .picks()
                .iter()
                .any(|pick| pick.entity.to_string() == feature.id);
            let preselected = selection
                .preselect()
                .is_some_and(|pick| pick.entity.to_string() == feature.id);
            let rolled_back = index >= computed;
            let (background, ink, border) = if rolled_back {
                (t.card, t.muted, t.rule)
            } else if picked {
                (t.accent_soft, t.accent_ink, t.accent)
            } else if preselected {
                (t.hover, t.ink, t.rule)
            } else {
                (t.card, t.chip_ink, t.rule)
            };
            // Pressing a chip keeps everything up to it: the model as it was
            // when that feature was the last one built. Double-clicking opens
            // `sketch.edit` for `doc.create_profile` or focuses editable params.
            let keep = index + 1;
            let click_id = feature.id.clone();
            strip = strip.child(named_command(
                format!("history:{}", feature.id),
                "doc.rollback",
                json!({ "index": keep }),
                div()
                    .id(format!("history-{}", feature.id))
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_none()
                    .h(px(t.history_chip_height))
                    .min_w(px(t.history_chip_min))
                    .max_w(px(t.history_chip_max))
                    .px_2()
                    .rounded(px(t.radius_control))
                    .bg(background)
                    .border_1()
                    .border_color(border)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.pressed))
                    .on_click(
                        cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                            if let Some(prev_rb) = this.take_double_click_rollback(&click_id, event)
                            {
                                if prev_rb != this.session.rollback() {
                                    let _ =
                                        this.call("doc.rollback", json!({ "index": prev_rb }), cx);
                                }
                                this.activate_feature_edit(&click_id, window, cx);
                            } else {
                                let _ = this.call("doc.rollback", json!({ "index": keep }), cx);
                            }
                            cx.notify();
                        }),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.preselect_row(&id, *hovered, cx);
                    }))
                    .child(icon(feature_glyph(feature)).xsmall().text_color(ink))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(t.text_caption))
                            .text_color(ink)
                            .child(feature.name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(t.text_micro))
                            .text_color(if picked { t.accent_ink } else { t.muted })
                            .child(feature.id.clone()),
                    ),
            ));
            if keep == computed {
                strip = strip.child(rollback_bar(t.history_chip_height));
            }
        }

        if total == 0 && computed == 0 {
            strip = strip.child(rollback_bar(t.history_chip_height));
        }

        // The feature being built is not in the document yet, so it is drawn as
        // a chip that only says so: no pointer, nothing to press.
        if let Some(pending) = pending {
            strip = strip.child(named(
                "history:pending",
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_none()
                    .h(px(t.history_chip_height))
                    .min_w(px(t.history_chip_min))
                    .px_2()
                    .rounded(px(t.radius_control))
                    .bg(t.accent_soft)
                    .border_1()
                    .border_color(t.accent)
                    .child(
                        icon(CadioIcon::DraftStart)
                            .xsmall()
                            .text_color(t.accent_ink),
                    )
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px(t.text_caption))
                            .text_color(t.accent_ink)
                            .child({
                                let size = pending
                                    .params
                                    .get("above")
                                    .or_else(|| pending.params.get("height"))
                                    .and_then(|value| value.as_f64())
                                    .unwrap_or(0.0);
                                format!("Building · {size:.2}")
                            }),
                    ),
            ));
        }

        // Rolled back: the rest of the history is still there, one press away.
        if computed < total {
            strip = strip.child(named_command(
                "history:end",
                "doc.rollback",
                json!({ "index": total }),
                div()
                    .id("history-end")
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_none()
                    .h(px(t.history_chip_height))
                    .px_2()
                    .rounded(px(t.radius_control))
                    .border_1()
                    .border_color(t.rule)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call("doc.rollback", json!({ "index": total }), cx);
                        cx.notify();
                    }))
                    .child(icon(CadioIcon::ChevronsRight).xsmall().text_color(t.muted))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px(t.text_caption))
                            .text_color(t.muted)
                            .child(format!("{} rolled back", total - computed)),
                    ),
            ));
        }

        named(
            "history",
            div()
                .flex()
                .items_center()
                .gap_2()
                .h(px(t.history_height))
                .px_2()
                .bg(t.status)
                .border_t_1()
                .border_color(t.rule)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.muted)
                                .child("HISTORY"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .p(px(1.))
                                .rounded(px(t.radius_control))
                                .bg(t.card)
                                .border_1()
                                .border_color(t.rule)
                                .child(rollback_to("history:start", CadioIcon::ChevronsLeft, 0, cx))
                                .child(transport(
                                    "history:back",
                                    CadioIcon::ChevronLeft,
                                    "doc.undo",
                                    cx,
                                ))
                                .child(div().w(px(1.)).h(px(12.)).mx(px(1.)).bg(t.rule))
                                .child(transport(
                                    "history:forward",
                                    CadioIcon::ChevronRight,
                                    "doc.redo",
                                    cx,
                                ))
                                .child(rollback_to(
                                    "history:finish",
                                    CadioIcon::ChevronsRight,
                                    total,
                                    cx,
                                )),
                        ),
                )
                .child(strip)
                .child(
                    div()
                        .flex_none()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(t.radius_chip))
                        .bg(t.chip)
                        .text_size(px(t.text_micro))
                        .text_color(t.chip_ink)
                        .child(if total == 0 {
                            "0".to_owned()
                        } else {
                            format!("{computed}/{total}")
                        }),
                ),
        )
    }
}
