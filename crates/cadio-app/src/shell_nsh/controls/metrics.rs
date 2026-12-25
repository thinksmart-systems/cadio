//! Inspector summary with model metrics, unit-qualified values and source provenance.
use super::*;
use nsh_ui_sdk::{AccordionPartsConfig, use_accordion_parts};

pub(super) fn card(w: Window, compact: bool) -> impl IntoElement {
    let identity = computed(move || {
        let d = w.command_context.get();
        (d.tab, d.revision, d.rollback)
    });
    let report = computed(move || {
        identity.get();
        w.read(|s| {
            let d = s.session();
            let has = |command| {
                d.features()
                    .iter()
                    .any(|f| f.recipe.as_ref().is_some_and(|r| r.command == command))
            };
            crate::session::builtin::report_info(d).map(|report| {
                let (source, heading) = if has("doc.import_assembly") {
                    ("STEP assembly".to_owned(), "PLACED INSTANCES")
                } else if has("doc.import_step") {
                    ("STEP part".to_owned(), "Properties")
                } else {
                    (report.source, "Properties")
                };
                (
                    [report.bodies, report.faces, report.edges, report.vertices],
                    report.volume,
                    report.area,
                    source,
                    heading,
                    d.unit().as_str(),
                    chrome::display_document_name(d),
                    d.features().len(),
                )
            })
        })
    });
    let expanded = computed(move || {
        w.changed.get();
        w.read(|s| !s.metrics_collapsed)
    });
    let accordion = use_accordion_parts(
        AccordionPartsConfig::new(
            "cadio.inspector:metrics",
            "Metrics",
            move || {
                if w.read(|s| !s.metrics_collapsed) {
                    vec!["metrics".to_string()]
                } else {
                    Vec::new()
                }
            },
            move |keys| {
                let want_open = keys.iter().any(|k| k == "metrics");
                let is_open = w.read(|s| !s.metrics_collapsed);
                if want_open != is_open {
                    w.run("ui.metrics_toggle", json!({}))
                } else {
                    Ok(())
                }
            },
        )
        .collapsible(true),
    );
    let t = w.colors();
    dynamic(move || {
        let (counts, volume, area, source, heading, unit, document, features) = match report.get() {
            Ok(metrics) => metrics,
            Err(reason) => return pane(w, "inspector:metrics", data(&t, "Unavailable", reason)),
        };
        let open = expanded.get();
        let label = format!(
            "{} {}",
            counts[0],
            if counts[0] == 1 { "body" } else { "bodies" }
        );
        let section = named(
            w,
            "properties:metrics".into(),
            Some("ui.metrics_toggle".into()),
            Some(json!({})),
            accordion.bind_trigger(
                inspection::section(w, heading, &label, open)
                    .hover(move |v| v.bg(crate::theme::nsh::secondary)),
                "metrics",
                format!("Toggle {heading}"),
            ),
        );
        let reading = |v: f64| {
            if !compact {
                return format!("{v:.3}");
            }
            let mut s = format!("{v:.2}");
            if let Some(mut i) = s.find('.') {
                while i > 3 {
                    i -= 3;
                    s.insert(i, ',');
                }
            }
            s
        };
        let mut group = col()
            .pt(px(if compact { 4. } else { 0. }))
            .gap(px(if compact { 2. } else { 3. }))
            .child(section);
        if open {
            let mut body = col()
                .gap(px(if compact { 2. } else { 3. }))
                .child(data(
                    &t,
                    "Volume",
                    volume.map_or_else(
                        || "Unavailable".into(),
                        |v| format!("{} {unit}³", reading(v)),
                    ),
                ))
                .child(
                    data(
                        &t,
                        "Surface area",
                        area.map_or_else(
                            || "Unavailable".into(),
                            |v| format!("{} {unit}²", reading(v)),
                        ),
                    )
                    .style_when(compact, |v| v.h(px(t.row_height - 3.))),
                )
                .child(
                    row()
                        .mx(px(5.))
                        .pt(px(6.))
                        .border_t(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .child(badge(&t, counts[1], "Faces"))
                        .child(badge(&t, counts[2], "Edges"))
                        .child(badge(&t, counts[3], "Vertices")),
                );
            if !compact {
                body = body
                    .child(data(&t, "Document", document))
                    .child(data(&t, "Source", source))
                    .child(data(&t, "Features", features.to_string()));
            }
            group = group.child(accordion.bind_panel(body, "Metrics details"));
        }
        pane(
            w,
            "inspector:metrics",
            accordion.bind_root(group, "Metrics"),
        )
    })
}

fn badge(t: &crate::theme::Tokens, value: usize, title: &str) -> View {
    col()
        .pl(px(if title == "Faces" { 0. } else { 8. }))
        .justify_center()
        .flex_1()
        .min_w_0()
        .h(px(33.))
        .style_when(title != "Faces", |v| v.border_l(px(1.)))
        .border_color(crate::theme::nsh::border)
        .child(
            text(title.to_owned())
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        )
        .child(
            text(value.to_string())
                .tabular_nums()
                .text_size(px(t.text_ui))
                .text_color(crate::theme::nsh::foreground),
        )
}

fn data(t: &crate::theme::Tokens, key: &str, value: String) -> View {
    row()
        .gap(px(4.))
        .px(px(5.))
        .h(px(t.row_height))
        .child(
            text(key.to_owned())
                .flex_1()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        )
        .child(
            text(value)
                .font_family("monospace")
                .tabular_nums()
                .min_w_0()
                .truncate()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::foreground),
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
                d.feature_volume(f),
                d.feature_area(f),
                d.feature_moments(f),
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
                    .text_color(crate::theme::nsh::dim),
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

/// Exact solid centroids, transformed to assembly coordinates. An unsupported
/// mass integral must never be replaced with a bounding-box centre.
pub(in crate::shell_nsh) fn centroid_distance(d: &Workbench) -> Option<f64> {
    let [a, b] = centres(d)?;
    Some(a.distance(b))
}
pub(super) fn centres(s: &Workbench) -> Option<[cadio_model::Point3; 2]> {
    let d = s.session();
    if s.face_count() > 0
        || d.view()
            .selection()
            .picks()
            .iter()
            .any(|p| p.kind == cadio_viewer::PickKind::Edge)
    {
        return None;
    }
    let ids = d.selected_feature_ids();
    let [a, b] = ids.as_slice() else { return None };
    let center = |id: &str| {
        let f = d.document_feature(id)?;
        f.occurrence()?;
        let ([x, y, z], _) = d.feature_moments(f)?;
        Some(f.placement.apply(cadio_model::Point3::new(x, y, z)))
    };
    Some([center(a)?, center(b)?])
}
