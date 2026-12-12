//! The native feature tree and the document's grouped bill of materials.
use super::*;
use crate::icons::{CadioIcon, ribbon_tile_icon};

#[derive(Clone, PartialEq)]
pub(super) struct FeatureRow {
    id: String,
    title: String,
    detail: String,
    icon: CadioIcon,
    status: Option<&'static str>,
    selected: bool,
    sketch: bool,
    hidden: bool,
}

pub(super) fn feature_rows(s: &Workbench) -> Vec<FeatureRow> {
    let doc = s.session();
    let picked = doc.view().selection().picks();
    let definitions: std::collections::BTreeMap<_, _> = doc
        .features()
        .iter()
        .map(|f| (f.id.as_str(), f.name.as_str()))
        .collect();
    doc.features()
        .iter()
        .enumerate()
        .map(|(index, f)| {
            let (icon, mut detail) = match &f.recipe {
                Some(r) => (
                    ribbon_tile_icon(&r.command, &r.params),
                    match r.command.as_str() {
                        "doc.create_profile" => "Sketch",
                        "doc.occurrence" => "Instance",
                        _ => s.registry.get(&r.command).map_or("Feature", |c| c.label),
                    }
                    .to_owned(),
                ),
                None => (CadioIcon::ExtrudeBody, "Fixture geometry".into()),
            };
            if let Some(occ) = f.occurrence() {
                let definition = definitions
                    .get(occ.definition.as_str())
                    .copied()
                    .unwrap_or(&occ.definition);
                detail.push_str(&format!(" · {definition} ×{}", occ.quantity));
            }
            let placement = &f.placement;
            if [placement.x, placement.y, placement.z]
                .iter()
                .any(|d| *d != 0.)
            {
                detail.push_str(&format!(
                    " · ({:.0}, {:.0}, {:.0})",
                    placement.x, placement.y, placement.z
                ));
            }
            for angle in [placement.spin, placement.tilt, placement.roll]
                .into_iter()
                .filter(|d| *d != 0.)
            {
                detail.push_str(&format!(" · {angle:.0}°"));
            }
            let status = if index >= doc.rollback() {
                Some("Rolled back")
            } else if f.suppressed {
                Some("Suppressed")
            } else if f.hidden {
                Some("Hidden")
            } else {
                None
            };
            FeatureRow {
                id: f.id.clone(),
                title: f.name.clone(),
                detail,
                icon,
                status,
                selected: !s.bore_selected()
                    && picked
                        .iter()
                        .any(|pick| pick.entity == cadio_viewer::EntityId::new(&f.id)),
                sketch: f
                    .recipe
                    .as_ref()
                    .is_some_and(|r| r.command == "doc.create_profile"),
                hidden: f.hidden,
            }
        })
        .collect()
}

pub(super) fn feature(w: Window, feature: FeatureRow) -> View {
    let FeatureRow {
        id,
        title,
        detail,
        icon,
        status,
        selected,
        sketch,
        hidden,
    } = feature;
    let context_id = id.clone();
    let t = w.colors();
    let text_ink = if status.is_some() {
        color!(t, muted)
    } else if selected {
        color!(t, accent_ink)
    } else {
        color!(t, ink)
    };
    let title_row = row()
        .flex_1()
        .min_w_0()
        .h(px(t.row_height))
        .gap(px(4.))
        .px(px(4.))
        .rounded(px(t.radius_control))
        .bg(if selected {
            color!(t, accent_soft)
        } else {
            color!(t, card)
        })
        .hover(move |v| v.bg(color!(t, hover)))
        .child(
            view()
                .w(px(2.))
                .h(px(14.))
                .rounded_full()
                .flex_shrink_0()
                .bg(if selected {
                    color!(t, accent)
                } else {
                    color!(t, card)
                }),
        )
        .child(ribbon::glyph(&t, icon, selected, 14.))
        .child(
            text(title.clone())
                .truncate()
                .min_w_0()
                .flex_1()
                .text_size(px(t.text_ui))
                .text_color(text_ink),
        )
        .child(
            text(id.clone())
                .text_size(px(t.text_micro))
                .text_color(color!(t, dim)),
        )
        .tooltip(tooltip_text(t, title.clone()));
    let body = super::super::parameters::feature_button(w, &id, None, title, title_row)
        .on_context_menu(move |_: &nsh_core::ContextMenuEvent| {
            let _ = w.run("ui.tree_menu", json!({"id":context_id}));
        });
    let details = match status {
        Some(status) => format!("{status} · {detail}"),
        None => detail,
    };
    let bore = w.read(|s| {
        s.session()
            .document_feature(&id)
            .and_then(super::super::state::studio::bore_face)
            .is_some()
    });
    let mut group = col()
        .child(
            row().child(body).child(
                button(
                    w,
                    format!("tree:vis:{id}"),
                    if hidden { "Show" } else { "Hide" },
                    "doc.set_hidden",
                    json!({"id":id,"hidden":!hidden}),
                )
                .w(px(20.)),
            ),
        )
        .child(
            button(
                w,
                format!("tree:detail:{id}"),
                details,
                "select.entity",
                json!({"entity":id}),
            )
            .style_when(bore, |v| v.hidden()),
        );
    if selected && sketch {
        group = group.child(button(
            w,
            format!("browser:{id}:edit_sketch"),
            "Edit sketch",
            "sketch.edit",
            json!({"id":id}),
        ));
    }
    group
}

pub(super) fn bill(w: Window) -> View {
    let t = w.colors();
    let open = computed(move || {
        w.changed.get();
        w.read(|s| s.panels().bom)
    });
    // Mass properties are document data. Orbit, hover and moving a divider do not change them.
    let identity = computed(move || {
        let d = w.command_context.get();
        (d.tab, d.revision, d.rollback)
    });
    let rows = computed(move || {
        if open.get() {
            identity.get();
            Some(w.read(|s| s.session().bom()))
        } else {
            None
        }
    });
    view().child(dynamic(move || {
        let Some(rows) = rows.get() else {
            return view();
        };
        let mut list = col().gap(px(2.)).child(
            text("Bill of materials")
                .text_color(color!(t, ink))
                .text_size(px(t.text_body)),
        );
        if rows.is_empty() {
            list = list.child(text("No occurrences yet").text_color(color!(t, muted)));
        }
        for r in rows {
            let volume = r
                .volume
                .map_or_else(|| "Unavailable".into(), |v| format!("{v:.2} {}³", r.unit));
            let label = format!("{} ×{} · {volume}", r.name, r.quantity);
            list = list.child(pane(
                w,
                format!("bom:row:{}", r.definition),
                row().min_h(px(t.row_height)).child(
                    text(label)
                        .text_color(color!(t, ink))
                        .text_size(px(t.text_caption)),
                ),
            ));
        }
        pane(w, "bom", list)
    }))
}
