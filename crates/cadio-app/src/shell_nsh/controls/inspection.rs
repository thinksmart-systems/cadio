//! Present the active operation before general document controls.
use super::*;
use crate::{session::Session, theme::type_scale};

use crate::icons::CadioIcon;
mod step;
pub(super) fn press(w: Window, name: &'static str, label: &str, body: View) -> View {
    let t = w.colors();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label.to_owned(),
        move || w.run("system.press", json!({"name":name})),
    ));
    named(
        w,
        name.into(),
        Some("system.press".into()),
        Some(json!({"name":name})),
        parts.bind_trigger(
            body.hover(move |v| v.bg(color!(t, hover)))
                .tooltip(tooltip_text(t, label.into())),
        ),
    )
}

pub(super) fn section(w: Window, title: &str, meta: &str, open: bool) -> View {
    let t = w.colors();
    row()
        .h(px(25.))
        .mx(px(-t.card_padding))
        .pl(px(9.))
        .pr(px(10.))
        .gap(px(6.))
        .bg(color!(t, card_header))
        .border_t(px(1.))
        .border_b(px(1.))
        .border_color(color!(t, rule))
        .child(ribbon::glyph(
            &t,
            if open {
                CadioIcon::ChevronDown
            } else {
                CadioIcon::ChevronRight
            },
            false,
            11.,
        ))
        .child(
            text(title.to_owned())
                .flex_1()
                .text_size(px(t.text_body))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color!(t, ink)),
        )
        .child(
            text(meta.to_owned())
                .font_family("monospace")
                .text_size(px(t.text_caption))
                .text_color(color!(t, dim)),
        )
}

fn heading(w: Window, title: &str, detail: &str) -> View {
    let t = w.colors();
    row()
        .w_full()
        .h(px(t.row_height))
        .px(px(5.))
        .bg(color!(t, card))
        .border_t(px(1.))
        .border_color(color!(t, rule))
        .child(
            text(title.to_owned())
                .flex_1()
                .text_size(px(t.text_body))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color!(t, ink)),
        )
        .child(
            text(detail.to_owned())
                .text_size(px(t.text_caption))
                .text_color(color!(t, dim)),
        )
}

pub(super) fn pair(w: Window, label: &str, value: String) -> View {
    let t = w.colors();
    row()
        .px(px(5.))
        .h(px(t.row_height - 2.))
        .child(
            text(label.to_owned())
                .text_size(px(t.text_body))
                .text_color(color!(t, dim))
                .flex_1(),
        )
        .child(
            text(value)
                .font_family("monospace")
                .text_size(px(t.text_caption))
                .text_color(color!(t, ink)),
        )
}

pub(super) fn inspect_step(s: &Workbench) -> bool {
    s.imported_workspace()
        && (s.panels().measure
            || s.session().computed_features().iter().all(|f| {
                f.recipe.as_ref().is_some_and(|r| {
                    matches!(
                        r.command.as_str(),
                        "doc.import_step" | "doc.import_assembly" | "doc.occurrence"
                    )
                })
            }))
}

pub(super) fn panel(w: Window) -> impl IntoElement {
    let identity = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.panels().measure,
                s.sketch_open(),
                s.task.is_some() || s.typed.active().is_some(),
                s.session().pending().is_some(),
                s.session().view().isolated().is_some(),
                s.face_count(),
                s.reports().clash(s.session()),
            )
        })
    });
    dynamic(move || {
        w.command_context.get();
        let (measure, sketch, task, pending, _, _, clash) = identity.get();
        let t = w.colors();
        let mut group = col().gap(px(1.));
        if task || pending || sketch {
            return group;
        }
        w.read(|s| {
            let d = s.session();
            let unit = d.unit().as_str();
            let imported = inspect_step(s);
            if imported {
                group = step::summary(w, d);
                if let Some(hit) = clash {
                    group = group.child(pair(
                        w,
                        "Interference",
                        if hit { "Detected" } else { "None" }.into(),
                    ));
                }
            }
            if measure {
                let m = d.measure_selection();
                let (label, value) = metrics::centroid_distance(s).map_or_else(
                    || (m.primary_label.to_string(), m.formatted.to_string()),
                    |distance| ("Centre distance".into(), format!("{distance:.2} {unit}")),
                );
                group = group
                    .child(
                        heading(w, "Measure", "")
                            .mx(px(4.))
                            .px(px(0.))
                            .mt(px(10.))
                            .pt(px(3.))
                            .h(px(29.)),
                    )
                    .child(
                        text(label)
                            .px(px(5.))
                            .text_color(color!(t, dim))
                            .text_size(px(t.text_body)),
                    )
                    .child(
                        text(value)
                            .px(px(4.))
                            .mt(px(8.))
                            .letter_spacing(px(-1.))
                            .text_size(px(type_scale::DIMENSION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color!(t, ink)),
                    );
            }
            if imported {
                return group.child(step::actions(w, d));
            }
            group
        })
    })
}
