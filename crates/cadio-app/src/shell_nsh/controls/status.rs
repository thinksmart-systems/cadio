//! The document status strip keeps engineering context available below the timeline.
use super::*;

pub(super) fn strip(
    w: Window,
    is_dark: Memo<bool>,
    message: Memo<String>,
    updater: impl IntoElement,
) -> View {
    let status = computed(move || {
        w.changed.get();
        w.read(|s| {
            let d = s.session();
            let agent = &s.agent;
            let agent_label = if let Some(command) = &agent.current {
                format!("agent · {command}")
            } else if let Some(last) = agent
                .journal
                .first()
                .filter(|e| !e.ok || s.failed_plans.contains_key(&e.sequence))
            {
                format!("Agent · {}", last.kind.as_deref().unwrap_or("Check task"))
            } else if agent.listening {
                "Agent".into()
            } else {
                "Agent offline".into()
            };
            let selection = d.view().selection();
            (
                d.unit().as_str(),
                d.source(),
                d.revision(),
                s.sketch_draft()
                    .map_or_else(|| d.undo_depth(), |draft| draft.undo_depth()),
                agent.listening,
                agent_label,
                selection.filter(),
                selection.picks().len(),
                s.sketch_draft().map(|d| d.selection_count()),
                d.view().camera().projection(),
                s.window_width < 970.,
            )
        })
    });
    let t = w.colors();
    pane(
        w,
        "status:bar",
        row()
            .h(px(crate::theme::NATIVE_STATUS_BAR))
            .w_full()
            .flex_shrink_0()
            .px(px(8.))
            .gap(px(t.gap))
            .overflow_hidden()
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border)
            .bg(crate::theme::nsh::card)
            .child(dynamic(move || {
                is_dark.get();
                let t = w.colors();
                let (
                    unit,
                    source,
                    rev,
                    undo,
                    listening,
                    agent,
                    filter,
                    picks,
                    sketch,
                    projection,
                    narrow,
                ) = status.get();
                let dot = |ink: fn() -> nsh_core::element::AdaptiveColor| {
                    view().size(px(6.)).rounded_full().bg(ink)
                };
                let separated = || view().w(px(1.)).h(px(12.)).bg(crate::theme::nsh::border);
                let label = |value: String| {
                    text(value)
                        .tabular_nums()
                        .text_color(crate::theme::nsh::dim)
                        .text_size(px(t.text_caption))
                };
                use cadio_viewer::PickFilter::*;
                let (mode, next) = match filter {
                    Both => ("faces+edges", "faces"),
                    Faces => ("faces", "edges"),
                    Edges => ("edges", "both"),
                };
                let select = if narrow {
                    mode.to_owned()
                } else if picks == 0 {
                    format!("{mode} · nothing selected")
                } else {
                    format!("{mode} · {picks} selected")
                };
                let source_ink: fn() -> nsh_core::element::AdaptiveColor = match source {
                    crate::session::Source::Empty => crate::theme::nsh::muted_foreground,
                    crate::session::Source::Kernel => crate::theme::nsh::ok,
                    _ => crate::theme::nsh::warning,
                };
                let field = || row().h(px(18.)).px(px(4.)).gap(px(4.));
                row()
                    .gap(px(t.gap))
                    .flex_1()
                    .min_w_0()
                    .child(pane(
                        w,
                        "status:source",
                        field()
                            .child(dot(source_ink))
                            .child(label(source.label().into())),
                    ))
                    .child(separated())
                    .child(if let Some(count) = sketch {
                        if count == 0 {
                            field().child(label("Sketch".into()))
                        } else {
                            button(
                                w,
                                "status:sketch",
                                format!("{count} selected"),
                                "sketch.select_segment",
                                json!({"clear":true}),
                            )
                            .h(px(18.))
                            .bg(crate::theme::nsh::card)
                            .tooltip(tooltip_text(t, "Clear sketch selection".into()))
                        }
                    } else {
                        button(
                            w,
                            "status:filter",
                            select,
                            "select.filter",
                            json!({"filter":next}),
                        )
                        .h(px(18.))
                        .bg(crate::theme::nsh::card)
                    })
                    .child(pane(
                        w,
                        "status:agent",
                        field()
                            .child(dot(if listening {
                                crate::theme::nsh::ok
                            } else {
                                crate::theme::nsh::muted_foreground
                            }))
                            .child(label(agent)),
                    ))
                    .child(view().flex_1().min_w_0())
                    .child(
                        view()
                            .child(label(match projection {
                                cadio_viewer::Projection::Orthographic => "Orthographic".into(),
                                cadio_viewer::Projection::Perspective => "Perspective".into(),
                            }))
                            .style_when(move || narrow, |v| v.hidden()),
                    )
                    .child(separated().style_when(move || narrow, |v| v.hidden()))
                    .child(pane(w, "status:unit", field().child(label(unit.into()))))
                    .child(separated())
                    .child(pane(
                        w,
                        "status:revision",
                        field().child(label(format!("Rev {rev}"))),
                    ))
                    .child(separated())
                    .child(pane(
                        w,
                        "status:undo",
                        field().child(label(if sketch.is_some() {
                            format!("Sketch undo {undo}")
                        } else {
                            format!("Undo {undo}")
                        })),
                    ))
            }))
            .child(updater)
            .child(pane(
                w,
                "status:message",
                view().max_w(px(280.)).min_w_0().child(
                    text(move || {
                        let m = message.get();
                        if m == "ready"
                            || m == "system.press"
                            || (m.contains('.') && !m.contains(' '))
                        {
                            String::new()
                        } else {
                            m
                        }
                    })
                    .truncate()
                    .min_w_0()
                    .text_color(crate::theme::nsh::dim)
                    .text_size(px(t.text_caption)),
                ),
            ))
            .child(view().w(px(1.)).h(px(12.)).bg(crate::theme::nsh::border))
            .child(dynamic(move || {
                let mode = match status.get().1 {
                    crate::session::Source::Empty => "Empty",
                    crate::session::Source::Kernel => "B-Rep",
                    crate::session::Source::Fixture => "Fixture",
                    crate::session::Source::Mixed => "Mixed",
                };
                pane(
                    w,
                    "status:mode",
                    row()
                        .h(px(18.))
                        .px(px(6.))
                        .rounded(px(t.radius_chip))
                        .bg(crate::theme::nsh::secondary)
                        .child(
                            text(mode)
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::secondary_foreground),
                        ),
                )
            })),
    )
}
