//! Keep anchors in a single row. Only the full command catalogue scrolls.
use super::*;
use crate::workspace::Mode;

pub(super) fn tools(w: Window, active: RibbonTab) -> impl IntoElement {
    let model = computed(move || {
        w.changed.get();
        w.read(|s| {
            let d = s.session();
            let assembly = d.features().iter().any(|f| f.occurrence().is_some());
            (
                s.mode(),
                s.window_width < 1280.,
                s.window_width < 940.,
                d.features().is_empty(),
                assembly,
                if assembly {
                    d.selected_feature_ids()
                } else {
                    vec![]
                },
                d.view().isolated().is_some(),
                s.imported_workspace(),
            )
        })
    });
    row().flex_1().min_w_0().h(px(29.)).child(dynamic(move || {
        let (mode, short, small, empty, assembly, ids, isolated, imported) = model.get();
        let t = w.colors();
        let mut bar = row().items_center().gap(px(2.));
        let divider = || {
            view()
                .w(px(1.))
                .h(px(15.))
                .mx(px(if small { 1. } else { 4. }))
                .bg(crate::theme::nsh::border)
        };
        let tool =
            |name: &'static str, label: &'static str, id: &'static str, p: Value, icon: bool| {
                let selected = computed(move || {
                    w.changed.get();
                    w.read(|s| match name {
                        "tool:select" => {
                            !s.panels().measure
                                && !s.panels().marquee
                                && s.task.is_none()
                                && s.typed.active().is_none()
                        }
                        "tool:box" => s.panels().marquee,
                        "tool:explode" => s.panels().explode || current(s, id, ""),
                        _ => current(s, id, ""),
                    })
                });
                let b = command_button(w, name, label, id, p, icon)
                    .h(px(25.))
                    .justify_center()
                    .bg(move || {
                        if selected.get() {
                            crate::theme::nsh::accent_soft()
                        } else {
                            crate::theme::nsh::card()
                        }
                    })
                    .hover(move |v| {
                        v.bg(move || {
                            if selected.get() {
                                crate::theme::nsh::accent_soft()
                            } else {
                                crate::theme::nsh::secondary()
                            }
                        })
                    });
                if icon {
                    b.w(px(27.)).px(px(0.))
                } else {
                    b.px(px(7.))
                        .min_w(px(if name == "tool:select" { 73. } else { 0. }))
                }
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
                    small,
                )
            }
            RibbonTab::Inspect => {
                bar = commands(
                    bar,
                    &[
                        "ui.toggle_measure",
                        "ui.toggle_bom",
                        "ui.toggle_diff",
                        "ui.toggle_text",
                        "ui.toggle_agent",
                    ],
                    small,
                );
                if imported {
                    bar = bar.child(tool(
                        "tool:explode",
                        "Explode",
                        "view.explode",
                        json!({}),
                        small,
                    ));
                }
            }
            RibbonTab::Model => {
                match mode {
                    Mode::Code => bar = bar.child(super::super::super::source::modes(w)),
                    Mode::Review => bar = bar.child(super::super::super::journal::filters(w)),
                    Mode::Model => {
                        bar = bar.child(tool(
                            "tool:select",
                            "Select",
                            "system.press",
                            json!({"name":"tool:select"}),
                            small,
                        ))
                    }
                }
                if mode == Mode::Model && !assembly {
                    bar = commands(bar, &["sketch.begin", "doc.create_body"], small);
                    bar = if empty {
                        bar.child(tool(
                            "tool:import",
                            "Import STEP",
                            "ui.picker",
                            json!({}),
                            small,
                        ))
                    } else {
                        commands(bar, &["doc.cut_hole"], small)
                    };
                } else if mode != Mode::Model {
                    bar = commands(bar.child(divider()), &["view.fit", "ui.toggle_diff"], small);
                }
                bar = commands(bar, &["ui.toggle_measure"], small);
                if mode == Mode::Model && assembly {
                    let action = if isolated {
                        tool(
                            "tool:show_all",
                            "Show all",
                            "ui.unisolate",
                            json!({}),
                            small,
                        )
                    } else {
                        let target = match ids.as_slice() {
                            [id] => json!({"id":id}),
                            _ => json!({}),
                        };
                        let b = tool("tool:isolate", "Isolate", "ui.isolate", target, small);
                        if ids.len() == 1 {
                            b
                        } else {
                            b.opacity(0.5)
                                .tooltip(tooltip_text(t, "Select one body to isolate".into()))
                        }
                    };
                    bar = bar.child(if small { action } else { action.w(px(78.)) });
                }
                bar = bar
                    .child(
                        button(w, "tool:palette", "···", "ui.palette", json!({}))
                            .px(px(0.))
                            .w(px(29.))
                            .h(px(25.))
                            .justify_center()
                            .bg(crate::theme::nsh::card)
                            .tooltip(tooltip_text(t, "Find a command".into())),
                    )
                    .child(divider())
                    .child(tool(
                        "tool:box",
                        "Box select",
                        "select.box_mode",
                        json!({}),
                        short,
                    ))
                    .child(tool(
                        "tool:section",
                        "Section",
                        "view.section",
                        json!({}),
                        short,
                    ))
                    .child(tool(
                        "tool:style",
                        "Display style",
                        "view.style_next",
                        json!({}),
                        true,
                    ));
                if assembly || imported {
                    bar = bar.child(tool(
                        "tool:explode",
                        "Explode",
                        "view.explode",
                        json!({}),
                        short,
                    ));
                    if mode == Mode::Model {
                        bar = commands(bar, &["ui.toggle_bom"], short);
                    }
                } else if mode == Mode::Model {
                    bar = commands(bar.child(divider()), &["doc.create_cylinder"], short);
                    if !empty {
                        bar = commands(bar, &["doc.fillet", "doc.boolean"], short).child(
                            menu_button(w, RibbonMenu::Boolean, "toolbar:dropdown:boolean", "▾")
                                .h(px(25.)),
                        );
                    }
                }
                if !empty && mode == Mode::Model {
                    bar = commands(bar, &["ui.drawing_view"], short);
                }
            }
            _ => {}
        }
        bar
    }))
}
