//! The document status strip keeps engineering context available below the timeline.
use super::*;

#[derive(Clone, PartialEq)]
struct StatusSnapshot {
    unit: &'static str,
    source: crate::session::Source,
    rev: u64,
    undo: usize,
    listening: bool,
    agent: String,
    filter: cadio_viewer::PickFilter,
    picks: usize,
    sketch: Option<usize>,
    projection: cadio_viewer::Projection,
    narrow: bool,
    focus_compact: bool,
    focus_ultra_narrow: bool,
    focus_mode: bool,
    focus_summary: String,
}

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
            let focus_summary = if s.focus_mode() {
                if let Some(ctx) = super::super::agent_bar::collect_selection_context(d) {
                    let count = selection.picks().len();
                    let noun = match ctx.pick_kind {
                        cadio_viewer::PickKind::Face => {
                            if count == 1 {
                                "face"
                            } else {
                                "faces"
                            }
                        }
                        cadio_viewer::PickKind::Edge => {
                            if count == 1 {
                                "edge"
                            } else {
                                "edges"
                            }
                        }
                        cadio_viewer::PickKind::Entity => {
                            if count == 1 {
                                "body"
                            } else {
                                "bodies"
                            }
                        }
                    };
                    match ctx.source_location {
                        Some(loc) => format!("{count} {noun} selected · {loc}"),
                        None => format!("{count} {noun} selected"),
                    }
                } else if let Some(first) = super::super::focus::primary_focus_parameter(d) {
                    format!("{} {}", first.name, first.format_value(first.value))
                } else {
                    display_document_name(d)
                }
            } else {
                String::new()
            };
            StatusSnapshot {
                unit: d.unit().as_str(),
                source: d.source(),
                rev: d.revision(),
                undo: s
                    .sketch_draft()
                    .map_or_else(|| d.undo_depth(), |draft| draft.undo_depth()),
                listening: agent.listening,
                agent: agent_label,
                filter: selection.filter(),
                picks: selection.picks().len(),
                sketch: s.sketch_draft().map(|d| d.selection_count()),
                projection: d.view().camera().projection(),
                narrow: s.window_width < 970.,
                focus_compact: (1.0..560.).contains(&s.window_width),
                focus_ultra_narrow: (1.0..420.).contains(&s.window_width),
                focus_mode: s.focus_mode(),
                focus_summary,
            }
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
                let StatusSnapshot {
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
                    focus_compact,
                    focus_ultra_narrow,
                    focus_mode,
                    focus_summary,
                } = status.get();
                let dot = |ink: fn() -> nsh_core::element::AdaptiveColor| {
                    view().size(px(6.)).rounded_full().bg(ink)
                };
                let separated = || {
                    view()
                        .w(px(1.))
                        .h(px(12.))
                        .flex_shrink_0()
                        .bg(crate::theme::nsh::border)
                };
                let label = |value: String| {
                    text(value)
                        .tabular_nums()
                        .text_color(crate::theme::nsh::dim)
                        .text_size(px(t.text_caption))
                };
                let field = || row().h(px(18.)).px(px(4.)).gap(px(4.));
                let status_action = |name: &'static str,
                                     caption: String,
                                     command: &'static str,
                                     params: Value,
                                     tip: String| {
                    let run_params = params.clone();
                    let parts = use_button_parts(ButtonPartsConfig::new(
                        format!("cadio.{name}"),
                        caption.clone(),
                        move || w.run(command, run_params.clone()),
                    ));
                    named(
                        w,
                        name.to_owned(),
                        Some(command.to_owned()),
                        Some(params),
                        parts.bind_trigger(
                            row()
                                .h(px(18.))
                                .px(px(6.))
                                .gap(px(4.))
                                .flex_shrink_0()
                                .rounded(ely_nsh_base::tokens::radius::NONE)
                                .bg(AdaptiveColor::TRANSPARENT)
                                .hover(|v| v.bg(crate::theme::nsh::secondary))
                                .active(|v| v.bg(crate::theme::nsh::pressed))
                                .cursor(Cursor::Pointer)
                                .tooltip(tooltip_text(t, tip))
                                .child(label(caption)),
                        ),
                    )
                };
                let projection_label = match projection {
                    cadio_viewer::Projection::Orthographic => "Orthographic",
                    cadio_viewer::Projection::Perspective => "Perspective",
                };
                let projection_tip = format!(
                    "Toggle Orthographic / Perspective  {}",
                    super::super::shortcuts::label("p")
                );
                let unit_tip = format!("Document unit ({unit}) · chosen when creating a document");
                if focus_mode {
                    use cadio_viewer::PickFilter::*;
                    let (filter_label, next_filter) = match filter {
                        Both => ("Faces+Edges", "faces"),
                        Faces => ("Faces", "edges"),
                        Edges => ("Edges", "both"),
                    };
                    let focus_projection_label = match (projection, focus_compact) {
                        (cadio_viewer::Projection::Orthographic, true) => "Ortho",
                        (cadio_viewer::Projection::Perspective, true) => "Persp",
                        _ => projection_label,
                    };
                    let telemetry = if focus_summary.trim().is_empty() {
                        "Ready".to_owned()
                    } else {
                        focus_summary
                    };
                    let focus_field = || row().h(px(18.)).px(px(6.)).gap(px(4.));
                    return row()
                        .gap(px(2.))
                        .flex_1()
                        .min_w_0()
                        .child(
                            field().min_w_0().overflow_hidden().child(
                                text(telemetry)
                                    .truncate()
                                    .min_w_0()
                                    .font_family("monospace")
                                    .tabular_nums()
                                    .text_color(crate::theme::nsh::dim)
                                    .text_size(px(t.text_caption)),
                            ),
                        )
                        .child(view().flex_1().min_w_0())
                        .child(status_action(
                            "status:filter",
                            filter_label.to_owned(),
                            "select.filter",
                            json!({"filter": next_filter}),
                            "Selection filter · click to cycle".to_owned(),
                        ))
                        .child(separated())
                        .child(status_action(
                            "status:projection",
                            focus_projection_label.to_owned(),
                            "view.projection",
                            json!({}),
                            projection_tip,
                        ))
                        .child(separated())
                        .child(pane(
                            w,
                            "status:unit",
                            focus_field()
                                .flex_shrink_0()
                                .tooltip(tooltip_text(t, unit_tip))
                                .child(label(unit.into())),
                        ))
                        .child(separated().style_when(move || focus_ultra_narrow, |v| v.hidden()))
                        .child(
                            pane(
                                w,
                                "status:revision",
                                focus_field()
                                    .flex_shrink_0()
                                    .child(label(format!("Rev {rev}"))),
                            )
                            .style_when(move || focus_ultra_narrow, |v| v.hidden()),
                        );
                }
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
                        status_action(
                            "status:projection",
                            projection_label.to_owned(),
                            "view.projection",
                            json!({}),
                            projection_tip,
                        )
                        .style_when(move || narrow, |v| v.hidden()),
                    )
                    .child(separated().style_when(move || narrow, |v| v.hidden()))
                    .child(pane(
                        w,
                        "status:unit",
                        field()
                            .flex_shrink_0()
                            .tooltip(tooltip_text(t, unit_tip))
                            .child(label(unit.into())),
                    ))
                    .child(separated())
                    .child(pane(
                        w,
                        "status:revision",
                        field().flex_shrink_0().child(label(format!("Rev {rev}"))),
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
            .child(dynamic(move || {
                let snap = status.get();
                if snap.focus_mode {
                    return view().hidden();
                }
                let mode = match snap.source {
                    crate::session::Source::Empty => "Empty",
                    crate::session::Source::Kernel => "B-Rep",
                    crate::session::Source::Fixture => "Fixture",
                    crate::session::Source::Mixed => "Mixed",
                };
                row()
                    .gap(px(t.gap))
                    .child(view().w(px(1.)).h(px(12.)).bg(crate::theme::nsh::border))
                    .child(pane(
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
                    ))
            })),
    )
}

#[cfg(test)]
mod tests {
    use crate::shell_nsh::focus::{primary_focus_parameter, source_sync_label};
    use crate::shell_nsh::state::Workbench;
    use serde_json::json;

    #[test]
    fn primary_focus_parameter_ignores_internal_consts_and_survives_set_hidden() {
        let source = r#"use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const crank_deg: f64 = 120.0;

const CRANK_THROW: f64 = 13.0;

pub fn arm() -> Part {
    Part::new("arm").box_("body", CRANK_THROW.mm(), 4.0.mm(), 2.0.mm(), 2.0.mm())
}
"#;
        let mut wb = Workbench::new();
        wb.call("doc.apply_rust_dsl", json!({"source": source}))
            .expect("apply dsl");
        wb.session_mut()
            .set_path(Some("/work/examples/radial_5_aircraft_engine.rs".into()));
        assert_eq!(
            source_sync_label(wb.session()).as_deref(),
            Some("radial_5_aircraft_engine.rs")
        );

        let before = primary_focus_parameter(wb.session()).expect("declared crank_deg");
        assert_eq!(before.name, "crank_deg");
        assert_eq!(before.format_value(before.value), "120.0°");

        let body_id = wb.session().features()[0].id.clone();
        wb.call("doc.set_hidden", json!({"id": body_id, "hidden": true}))
            .expect("hide feature");
        let after = primary_focus_parameter(wb.session()).expect("crank_deg survives hide");
        assert_eq!(after.name, "crank_deg");
        assert_eq!(after.format_value(after.value), "120.0°");

        // Even when a document has raw non-`#[param]` parameters with no `declared_params`,
        // `primary_focus_parameter` must never fall back to them.
        let mut raw = Workbench::new();
        raw.call(
            "doc.set_parameter",
            json!({"name": "CRANK_THROW", "expr": "13.0"}),
        )
        .expect("set raw param");
        assert!(primary_focus_parameter(raw.session()).is_none());
    }
}
