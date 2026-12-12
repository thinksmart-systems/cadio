//! Inspector summary with model metrics, unit-qualified values and source provenance.
use super::*;

pub(super) fn card(w: Window) -> impl IntoElement {
    let identity = computed(move || {
        let d = w.command_context.get();
        (d.tab, d.revision, d.rollback)
    });
    let report = computed(move || {
        identity.get();
        w.read(|s| {
            let d = s.session();
            let report = crate::session::builtin::report_info(d);
            (
                [report.bodies, report.faces, report.edges],
                report.volume,
                report.area,
                report.source,
                d.unit().as_str(),
                d.name().to_owned(),
                d.features().len(),
            )
        })
    });
    let expanded = computed(move || {
        w.changed.get();
        w.read(|s| !s.metrics_collapsed)
    });
    let t = w.colors();
    dynamic(move || {
        let (counts, volume, area, source, unit, document, features) = report.get();
        let open = expanded.get();
        let section = row()
            .h(px(24.))
            .border_b(px(1.))
            .border_color(color!(t, rule))
            .child(
                text("METRICS")
                    .flex_1()
                    .text_size(px(t.text_caption))
                    .text_color(color!(t, dim)),
            )
            .child(button(
                w,
                "properties:metrics",
                if open { "Hide" } else { "Show" },
                "ui.metrics_toggle",
                json!({}),
            ));
        let mut group = col().gap(px(3.)).child(section);
        if open {
            group = group
                .child(
                    row()
                        .gap(px(4.))
                        .child(badge(&t, counts[0], "Bodies"))
                        .child(badge(&t, counts[1], "Faces"))
                        .child(badge(&t, counts[2], "Edges")),
                )
                .child(data(
                    &t,
                    "Volume",
                    volume.map_or_else(|| "Unavailable".into(), |v| format!("{v:.3} {unit}³")),
                ))
                .child(data(
                    &t,
                    "Area",
                    area.map_or_else(|| "Unavailable".into(), |v| format!("{v:.3} {unit}²")),
                ))
                .child(data(&t, "Document", document))
                .child(data(&t, "Source", source))
                .child(data(&t, "Features", features.to_string()));
        }
        pane(w, "inspector:metrics", group)
    })
}

fn badge(t: &crate::theme::Tokens, value: usize, title: &str) -> View {
    col()
        .items_center()
        .justify_center()
        .flex_1()
        .min_w_0()
        .h(px(33.))
        .border(px(1.))
        .border_color(color!(t, rule))
        .rounded(px(t.radius_control))
        .bg(color!(t, card_header))
        .child(
            text(title.to_owned())
                .text_size(px(t.text_micro))
                .text_color(color!(t, muted)),
        )
        .child(
            text(value.to_string())
                .text_size(px(t.text_ui))
                .text_color(color!(t, ink)),
        )
}

fn data(t: &crate::theme::Tokens, key: &str, value: String) -> View {
    row()
        .gap(px(4.))
        .h(px(t.row_height))
        .child(
            text(key.to_owned())
                .flex_1()
                .text_size(px(t.text_caption))
                .text_color(color!(t, dim)),
        )
        .child(
            text(value)
                .min_w_0()
                .truncate()
                .text_size(px(t.text_caption))
                .text_color(color!(t, ink)),
        )
}

pub(super) fn body_card(w: Window) -> impl IntoElement {
    let details = computed(move || {
        w.command_context.get();
        w.read(|s| {
            let d = s.session();
            let selected = d
                .selected_feature_id()
                .and_then(|id| d.document_feature(id));
            let f =
                selected.or_else(|| d.computed_features().iter().rfind(|f| f.body.is_some()))?;
            Some((
                selected.is_some(),
                f.name.clone(),
                [
                    f.face_count().unwrap_or_default(),
                    f.edge_count().unwrap_or_default(),
                    f.vertex_count().unwrap_or_default(),
                ],
                f.volume(),
                f.area(),
                f.moments(),
                d.unit().as_str(),
            ))
        })
    });
    let t = w.colors();
    dynamic(move || {
        let Some((selected, name, stats, vol, area, moment, unit)) = details.get() else {
            return view();
        };
        let mut group = col()
            .gap(px(3.))
            .child(pane(
                w,
                "report:selected",
                view().h(px(t.row_height)).child(
                    text(format!(
                        "{} · {name}",
                        if selected {
                            "Selected body"
                        } else {
                            "Latest body"
                        }
                    ))
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .text_size(px(t.text_caption))
                    .text_color(color!(t, dim)),
                ),
            ))
            .child(
                row()
                    .gap(px(4.))
                    .child(badge(&t, stats[0], "Faces"))
                    .child(badge(&t, stats[1], "Edges"))
                    .child(badge(&t, stats[2], "Vertices")),
            );
        if let Some(v) = vol {
            group = group.child(data(&t, "Volume", format!("{v:.3} {unit}³")));
        }
        if let Some(a) = area {
            group = group.child(data(&t, "Area", format!("{a:.3} {unit}²")));
        }
        if let Some((centre, inertia)) = moment {
            let fmt = |values: [f64; 3]| values.map(|n| format!("{n:.3}")).join(", ");
            group = group.child(data(&t, "Centre", fmt(centre))).child(data(
                &t,
                "Inertia",
                fmt([inertia[0][0], inertia[1][1], inertia[2][2]]),
            ));
        }
        pane(w, "inspector:body_metrics", group)
    })
}
