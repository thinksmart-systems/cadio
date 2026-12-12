//! Keep anchors in a single row. Only the full command catalogue scrolls.
use super::*;
use crate::workspace::Mode;

pub(super) fn tools(w: Window, active: RibbonTab) -> impl IntoElement {
    let icon = w.read(|s| s.window_width < 1280.);
    let t = w.colors();
    let mut bar = row()
        .flex_1()
        .min_w_0()
        .h(px(29.))
        .items_center()
        .gap(px(2.));
    let tool = |name: &'static str, label: &'static str, id: &'static str, p: Value| {
        command_button(w, name, label, id, p, icon)
    };
    let commands = |mut bar: View, ids: &[&'static str], icon: bool| {
        for &id in ids {
            let item = if id == "ui.drawing_view" {
                RibbonItem::Trigger(id)
            } else {
                RibbonItem::Command(id)
            };
            if let Some(b) = tile(w, item, if icon { Tier::Icon } else { Tier::Compact }) {
                let width = match id {
                    "sketch.begin" => 76.,
                    "doc.create_body" => 81.,
                    "doc.cut_hole" => 64.,
                    "ui.toggle_measure" => 86.,
                    _ => 0.,
                };
                bar = bar.child(if icon {
                    b
                } else {
                    b.min_w(px(width)).justify_center()
                });
            }
        }

        bar
    };
    match active {
        RibbonTab::Model => match w.read(Workbench::mode) {
            Mode::Model => {
                bar = bar.child(tool(
                    "tool:select",
                    "Select",
                    "system.press",
                    json!({"name":"tool:select"}),
                ));
                bar = commands(
                    bar,
                    &[
                        "sketch.begin",
                        "doc.create_body",
                        "doc.create_cylinder",
                        "doc.cut_hole",
                        "ui.toggle_measure",
                        "view.fit",
                    ],
                    icon,
                );
            }
            Mode::Code => bar = bar.child(super::super::super::source::modes(w)),
            Mode::Review => bar = bar.child(super::super::super::journal::filters(w)),
        },
        RibbonTab::View => {
            bar = commands(
                bar,
                &[
                    "view.fit",
                    "view.projection",
                    "view.toggle_grid",
                    "view.section",
                    "view.normal_to",
                    "ui.drawing_view",
                ],
                icon,
            )
        }
        RibbonTab::Inspect => bar = commands(bar, &["ui.toggle_measure", "ui.toggle_bom"], icon),
        _ => {}
    }
    bar.child(view().flex_1())
        .child(button(w, "tool:palette", "···", "ui.palette", json!({})).bg(color!(t, card)))
}
