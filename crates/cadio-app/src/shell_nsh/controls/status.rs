//! The document status strip keeps engineering context available below the timeline.
use super::*;

#[derive(Clone, PartialEq)]
struct StatusSnapshot {
    unit: &'static str,
    rev: u64,
    filter: cadio_viewer::PickFilter,
    projection: cadio_viewer::Projection,
    focus_compact: bool,
    focus_ultra_narrow: bool,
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
            let selection = d.view().selection();
            let focus_summary =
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
                };
            StatusSnapshot {
                unit: d.unit().as_str(),
                rev: d.revision(),
                filter: selection.filter(),
                projection: d.view().camera().projection(),
                focus_compact: (1.0..560.).contains(&s.window_width),
                focus_ultra_narrow: (1.0..420.).contains(&s.window_width),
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
                    rev,
                    filter,
                    projection,
                    focus_compact,
                    focus_ultra_narrow,
                    focus_summary,
                } = status.get();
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
                row()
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
                    )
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
            )),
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
