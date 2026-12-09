//! Bottom status bar showing unit, source, revision, agent status, filter, and outcome.

use gpui_kit::component::Sizable as _;
use gpui_kit::{FontWeight, IntoElement, div, prelude::*, px};
use serde_json::json;

use crate::handles::{named, named_command};
use crate::session::Source;
use crate::session::rebuild::RebuildPhase;
use crate::theme::Tokens;

use super::{CadioIcon, Outcome, Shell, icon};

impl Shell {
    /// What the status bar says about the channel, or nothing when it is closed and quiet.
    fn agent_status_line(&self) -> Option<String> {
        let state = self.agent_state();
        // A command that is running is named while it runs, not only recorded after it.
        if let Some(running) = state.current.as_deref() {
            return Some(format!("agent · {running}"));
        }
        if state.journal.is_empty() {
            // The channel always says what it is, including that it is closed.
            return Some(if state.listening {
                "agent: listening".to_owned()
            } else {
                "agent: closed".to_owned()
            });
        }
        let last = state.journal.first()?;
        let verdict = if last.ok {
            format!("{:.1} ms", last.elapsed_ms)
        } else {
            last.kind.clone().unwrap_or_else(|| "refused".to_owned())
        };
        Some(format!("agent · {verdict} · {}", state.calls))
    }

    /// Cycle what a pointer may pick: both, then faces only, then edges only.
    fn cycle_filter(&mut self, cx: &mut Context<Self>) {
        let next = match self.session.view().selection().filter() {
            cadio_viewer::PickFilter::Both => "faces",
            cadio_viewer::PickFilter::Faces => "edges",
            cadio_viewer::PickFilter::Edges => "both",
        };
        let _ = self.call("select.filter", json!({ "filter": next }), cx);
        cx.notify();
    }

    /// What is picked, in the words the filter uses.
    fn selection_label(&self) -> String {
        let selection = self.session.view().selection();
        let filter = match selection.filter() {
            cadio_viewer::PickFilter::Faces => "faces",
            cadio_viewer::PickFilter::Edges => "edges",
            cadio_viewer::PickFilter::Both => "faces+edges",
        };
        match selection.picks().len() {
            0 => format!("{filter} · nothing selected"),
            count => format!("{filter} · {count} selected"),
        }
    }

    pub(super) fn status_bar(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let hairline = || div().w(px(1.)).h(px(12.)).bg(t.rule).flex_none();
        let source = self.session.source();
        let source_dot = match source {
            Source::Kernel => t.ok,
            Source::Fixture | Source::Mixed => t.warning,
            Source::Empty => t.muted,
        };
        let agent_listening = self.agent_state().listening;

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.gap))
            .h(px(t.status_bar_height + 8.))
            .px_2()
            .bg(t.status)
            .border_t_1()
            .border_color(t.card_border)
            .overflow_hidden()
            .text_size(px(t.text_caption))
            .text_color(t.dim)
            // The unit is a property of the document, and a number without it is not a
            // dimension. It sits first because it qualifies everything after it.
            .child(
                named(
                    "status:unit",
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .h(px(18.))
                        .px(px(5.))
                        .rounded(px(t.radius_chip))
                        .bg(t.chip)
                        .text_color(t.ink)
                        .font_weight(FontWeight::MEDIUM)
                        .child(icon(CadioIcon::Measure).xsmall().text_color(t.muted))
                        .child(self.session.unit().as_str()),
                )
                .flex_none(),
            )
            .child(hairline())
            .child(
                named(
                    "status:source",
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .h(px(18.))
                        .px_1()
                        .text_color(t.dim)
                        .child(div().size(px(6.)).rounded_full().bg(source_dot))
                        .child(source.label().to_owned()),
                )
                .flex_none(),
            )
            .child(hairline())
            .child(
                named(
                    "status:revision",
                    div()
                        .flex()
                        .items_center()
                        .h(px(18.))
                        .px_1()
                        .text_color(t.muted)
                        .child(format!("r{}", self.session.revision())),
                )
                .flex_none(),
            )
            .children(self.agent_status_line().map(|words| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(t.gap))
                    .flex_none()
                    .child(hairline())
                    .child(
                        named(
                            "status:agent",
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .h(px(18.))
                                .px_1()
                                .text_color(t.muted)
                                .child(div().size(px(5.)).rounded_full().bg(if agent_listening {
                                    t.ok
                                } else {
                                    t.muted
                                }))
                                .child(words),
                        )
                        .flex_none(),
                    )
            }))
            .child(hairline())
            .child(
                named(
                    "status:undo",
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .h(px(18.))
                        .px_1()
                        .text_color(t.muted)
                        .child(icon(CadioIcon::Undo).xsmall().text_color(t.muted))
                        .child(self.session.undo_depth().to_string()),
                )
                .flex_none(),
            )
            .child(hairline())
            .child(
                named(
                    "status:filter",
                    div()
                        .id("selection-filter")
                        .flex()
                        .items_center()
                        .gap_1()
                        .h(px(18.))
                        .px_2()
                        .rounded(px(t.radius_control))
                        .bg(t.chip)
                        .border_1()
                        .border_color(t.rule)
                        .text_color(t.ink)
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_click(cx.listener(|this, _, _, cx| this.cycle_filter(cx)))
                        .child(icon(CadioIcon::SelectPointer).xsmall().text_color(t.muted))
                        .child(self.selection_label()),
                )
                .flex_none(),
            )
            .children(self.sketch.as_ref().map(|sketch| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(t.gap))
                    .flex_none()
                    .child(hairline())
                    .child(
                        named(
                            "status:sketch",
                            div()
                                .flex()
                                .items_center()
                                .h(px(18.))
                                .px_2()
                                .rounded(px(t.radius_chip))
                                .bg(t.accent_soft)
                                .text_color(t.accent_ink)
                                .child(format!(
                                    "Sketch · {} pts · {}",
                                    sketch.points.len(),
                                    sketch.plane_name
                                )),
                        )
                        .flex_none(),
                    )
            }))
            .children(
                self.rebuild_scheduler
                    .is_active()
                    .then(|| self.rebuild_scheduler.progress())
                    .flatten()
                    .map(|progress| {
                        let label = match progress.phase {
                            RebuildPhase::Queued => {
                                format!("Rebuild queued · {}", progress.total)
                            }
                            RebuildPhase::Finalizing => {
                                format!("Rebuild finalizing {}/{}", progress.total, progress.total)
                            }
                            _ => match progress.active_feature.as_deref() {
                                Some(feature) => format!(
                                    "Rebuild {}/{} · {feature}",
                                    progress.completed, progress.total
                                ),
                                None => {
                                    format!("Rebuild {}/{}", progress.completed, progress.total)
                                }
                            },
                        };
                        div()
                            .flex()
                            .items_center()
                            .gap(px(t.gap))
                            .flex_none()
                            .child(hairline())
                            .child(
                                named(
                                    "status:rebuild",
                                    div()
                                        .flex()
                                        .items_center()
                                        .h(px(18.))
                                        .max_w(px(210.))
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .px_2()
                                        .rounded(px(t.radius_chip))
                                        .bg(t.accent_soft)
                                        .text_color(t.accent_ink)
                                        .child(label),
                                )
                                .flex_none(),
                            )
                            .child(
                                named_command(
                                    "status:rebuild_stop",
                                    "ui.rebuild_cancel",
                                    json!({}),
                                    div()
                                        .id("rebuild-stop")
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .h(px(18.))
                                        .px_2()
                                        .rounded(px(t.radius_control))
                                        .bg(t.chip)
                                        .border_1()
                                        .border_color(t.rule)
                                        .text_color(t.ink)
                                        .cursor_pointer()
                                        .hover(|style| style.bg(t.hover))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let _ = this.call("ui.rebuild_cancel", json!({}), cx);
                                            cx.notify();
                                        }))
                                        .child(icon(CadioIcon::Stop).xsmall().text_color(t.axis_x))
                                        .child("Stop"),
                                )
                                .flex_none(),
                            )
                    }),
            )
            .child(div().flex_1().min_w_0())
            .child(
                named(
                    "status:message",
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(match self.last_outcome {
                            Some(Outcome::Refused(_)) => t.warning,
                            _ => t.muted,
                        })
                        .child(
                            self.last_outcome
                                .as_ref()
                                .map(Outcome::text)
                                .unwrap_or("ready")
                                .to_owned(),
                        ),
                )
                .min_w_0()
                .flex_shrink(1.)
                .overflow_hidden(),
            )
            .child(hairline())
            .child(
                named(
                    "status:mode",
                    div()
                        .flex()
                        .items_center()
                        .h(px(18.))
                        .px(px(5.))
                        .rounded(px(t.radius_chip))
                        .bg(t.chip)
                        .text_color(t.chip_ink)
                        .child(match source {
                            Source::Empty => "empty",
                            Source::Kernel => "invariant-only",
                            Source::Fixture => "fixture",
                            Source::Mixed => "mixed",
                        }),
                )
                .flex_none(),
            )
    }
}
