//! Distinguish the local size of a shared definition from world-space origins.
use super::*;

fn number(v: f64) -> String {
    let s = format!("{v:.2}");
    s.strip_suffix(".00").unwrap_or(&s).to_owned()
}

pub(super) fn summary(w: Window, d: &Session) -> View {
    let t = w.colors();
    let occurrences = d
        .computed_features()
        .iter()
        .filter(|f| !f.suppressed && f.occurrence().is_some());
    let mut definitions = occurrences
        .clone()
        .filter_map(|f| f.occurrence().map(|o| o.definition));
    let definition = definitions.next();
    let assembly = definition.is_some();
    let shared = definition.filter(|id| definitions.all(|other| other == *id));
    let mut group = col()
        .gap(px(1.))
        .child(
            text("IMPORTED B-REP")
                .font_family("monospace")
                .text_size(px(t.text_caption))
                .text_color(color!(t, dim))
                .mt(px(7.))
                .px(px(5.)),
        )
        .child(
            text(if assembly {
                "STEP assembly"
            } else {
                "STEP part"
            })
            .font_weight(FontWeight::SEMIBOLD)
            .mt(px(5.))
            .text_size(px(type_scale::TITLE))
            .text_color(color!(t, ink))
            .px(px(5.)),
        )
        .child(
            text(if shared.is_some() && occurrences.clone().count() > 1 {
                "Shared solid · no feature history"
            } else {
                "Original feature history unavailable"
            })
            .text_color(color!(t, dim))
            .text_size(px(t.text_body))
            .px(px(5.))
            .mt(px(10.))
            .mb(px(10.)),
        );
    let (name, bounds) = if let Some(id) = shared {
        (
            "Part bounds",
            d.scene()
                .iter()
                .find(|e| e.id.to_string() == id)
                .and_then(|e| e.bounds()),
        )
    } else {
        ("Scene bounds", d.scene_bounds())
    };
    if let Some(b) = bounds {
        let size = b.max - b.min;
        let extents = [size.x, size.y, size.z]
            .map(|x| number(f64::from(x)))
            .join(" × ");
        group = group.child(pair(w, name, format!("{extents} {}", d.unit().as_str())));
    }
    let selected = d.selected_feature_ids();
    for f in occurrences.filter(|f| selected.contains(&f.id)).take(2) {
        let p = f.placement;
        group = group.child(pair(
            w,
            &format!("Origin · {}", f.id),
            [p.x, p.y, p.z].map(number).join(", "),
        ));
    }
    group
}

pub(super) fn actions(w: Window, d: &Session, measuring: bool) -> View {
    let t = w.colors();
    let isolated = d.view().isolated().is_some();
    let mut placed = d
        .computed_features()
        .iter()
        .filter(|f| !f.hidden && !f.suppressed && f.occurrence().is_some());
    let mut actions = col().px(px(5.)).mt(px(20.)).mb(px(6.));
    if !isolated && let (Some(a), Some(b), None) = (placed.next(), placed.next(), placed.next()) {
        let ids = [a.id.clone(), b.id.clone()];
        let label = "Measure both";
        actions = actions.child(
            action(
                w,
                "inspect:pair",
                label,
                row()
                    .w(px(126.))
                    .h(px(25.))
                    .bg(color!(t, ink))
                    .justify_center()
                    .gap(px(6.))
                    .child(ribbon::glyph(
                        &crate::theme::Tokens { ink: t.card, ..t },
                        CadioIcon::Measure,
                        false,
                        15.,
                    ))
                    .child(
                        text(label)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(t.text_body))
                            .text_color(color!(t, card)),
                    ),
                move || {
                    for (index, id) in ids.iter().enumerate() {
                        if w.run("select.entity", json!({"entity":id,"additive":index!=0}))
                            .is_err()
                        {
                            return;
                        }
                    }
                    if !measuring {
                        let _ = w.run("ui.toggle_measure", json!({}));
                    }
                },
            )
            .hover(move |v| v.bg(color!(t, dim))),
        );
    }
    let isolate = if isolated {
        button(w, "inspect:restore", "Show all", "ui.unisolate", json!({}))
    } else {
        let ids = d.selected_feature_ids();
        let target = match ids.as_slice() {
            [id] => json!({"id":id}),
            _ => json!({}),
        };
        button(
            w,
            "inspect:isolate",
            "Isolate selection",
            "ui.isolate",
            target,
        )
        .opacity(if ids.len() == 1 { 1. } else { 0.5 })
        .tooltip(tooltip_text(t, "Select one body to isolate".into()))
    };
    actions.child(isolate.h(px(25.)).bg(color!(t, card)))
}
