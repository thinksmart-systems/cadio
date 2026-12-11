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
            } else if let Some(last) = agent.journal.first() {
                let outcome = if last.ok {
                    format!("{:.1} ms", last.elapsed_ms)
                } else {
                    last.kind.as_deref().unwrap_or("refused").to_owned()
                };
                format!("agent · {outcome} · {}", agent.calls)
            } else if agent.listening {
                "agent: listening".into()
            } else {
                "agent: closed".into()
            };
            let selection = d.view().selection();
            (
                d.unit().as_str(),
                d.source(),
                d.revision(),
                d.undo_depth(),
                agent.listening,
                agent_label,
                selection.filter(),
                selection.picks().len(),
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
            .border_color(move || color!(crate::theme::tokens(is_dark.get()), card_border))
            .bg(move || color!(crate::theme::tokens(is_dark.get()), status))
            .child(dynamic(move || {
                is_dark.get();
                let t = w.colors();
                let (unit, source, rev, undo, listening, agent, filter, picks) = status.get();
                let dot = |ink| view().size(px(6.)).rounded_full().bg(ink);
                let separated = || view().w(px(1.)).h(px(12.)).bg(color!(t, rule));
                let label = |value: String| {
                    text(value)
                        .text_color(color!(t, dim))
                        .text_size(px(t.text_caption))
                };
                use cadio_viewer::PickFilter::*;
                let (mode, next) = match filter {
                    Both => ("faces+edges", "faces"),
                    Faces => ("faces", "edges"),
                    Edges => ("edges", "both"),
                };
                let select = if picks == 0 {
                    format!("{mode} · nothing selected")
                } else {
                    format!("{mode} · {picks} selected")
                };
                let source_ink = match source {
                    crate::session::Source::Empty => color!(t, muted),
                    crate::session::Source::Kernel => color!(t, ok),
                    _ => color!(t, warning),
                };
                let field = || row().h(px(18.)).px(px(4.)).gap(px(4.));
                row()
                    .gap(px(t.gap))
                    .flex_shrink_0()
                    .child(pane(
                        w,
                        "status:unit",
                        field()
                            .px(px(5.))
                            .rounded(px(t.radius_chip))
                            .bg(color!(t, chip))
                            .child(ribbon::glyph(
                                &t,
                                crate::icons::CadioIcon::Measure,
                                false,
                                12.,
                            ))
                            .child(label(unit.into())),
                    ))
                    .child(separated())
                    .child(pane(
                        w,
                        "status:source",
                        field()
                            .child(dot(source_ink))
                            .child(label(source.label().into())),
                    ))
                    .child(separated())
                    .child(pane(
                        w,
                        "status:revision",
                        field().child(label(format!("r{rev}"))),
                    ))
                    .child(separated())
                    .child(pane(
                        w,
                        "status:agent",
                        field()
                            .child(dot(if listening {
                                color!(t, ok)
                            } else {
                                color!(t, muted)
                            }))
                            .child(label(agent)),
                    ))
                    .child(separated())
                    .child(pane(
                        w,
                        "status:revision",
                        view().child(label(format!("r{rev}"))),
                    ))
                    .child(pane(
                        w,
                        "status:undo",
                        field()
                            .child(ribbon::glyph(&t, crate::icons::CadioIcon::Undo, false, 12.))
                            .child(label(undo.to_string())),
                    ))
                    .child(separated())
                    .child(
                        button(
                            w,
                            "status:filter",
                            select,
                            "select.filter",
                            json!({"filter":next}),
                        )
                        .h(px(18.))
                        .border(px(1.))
                        .border_color(color!(t, rule)),
                    )
            }))
            .child(updater)
            .child(view().flex_1().min_w_0())
            .child(pane(
                w,
                "status:message",
                view().max_w(px(280.)).min_w_0().child(
                    text(move || message.get())
                        .truncate()
                        .min_w_0()
                        .text_color(move || color!(crate::theme::tokens(is_dark.get()), dim))
                        .text_size(px(t.text_caption)),
                ),
            ))
            .child(
                view()
                    .w(px(1.))
                    .h(px(12.))
                    .bg(move || color!(crate::theme::tokens(is_dark.get()), rule)),
            )
            .child(dynamic(move || {
                let t = crate::theme::tokens(is_dark.get());
                let mode = match status.get().1 {
                    crate::session::Source::Empty => "empty",
                    crate::session::Source::Kernel => "invariant-only",
                    crate::session::Source::Fixture => "fixture",
                    crate::session::Source::Mixed => "mixed",
                };
                pane(
                    w,
                    "status:mode",
                    row()
                        .h(px(18.))
                        .px(px(5.))
                        .rounded(px(t.radius_chip))
                        .bg(color!(t, chip))
                        .child(
                            text(mode)
                                .text_size(px(t.text_caption))
                                .text_color(color!(t, chip_ink)),
                        ),
                )
            })),
    )
}
