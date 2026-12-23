//! The native feature tree and the document's grouped bill of materials.
use super::*;
use crate::icons::{CadioIcon, ribbon_tile_icon};
use nsh_ui_sdk::{
    TablePartsConfig, TableRowMeta, TreeNode, TreeParts, TreePartsConfig, use_table_parts,
    use_tree_parts,
};

pub(super) fn panel(w: Window) -> View {
    provide_agent_scope(AgentScope::section("browser"));
    let tree_expanded = signal(vec!["bodies".to_string()]);
    let tree_selected = signal(None::<String>);
    sync_tree_selection(w, tree_selected);
    let tree_state = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.sketch_open(),
                s.panels().motor,
                s.session().revision(),
                s.bore_selected(),
            )
        })
    });
    let t = w.colors();
    let rows = computed(move || {
        w.command_context.get();
        w.read(|s| (chrome::display_document_name(s.session()), feature_rows(s)))
    });
    let item_count = ui::count_chip(t, move || {
        w.command_context.get();
        match w.read(custom_features::logical_item_count) {
            1 => "1 item".to_owned(),
            count => format!("{count} items"),
        }
    });
    col()
        .h_full()
        .bg(crate::theme::nsh::card)
        .child(ui::panel_header(w, "Model", None, Some(item_count)))
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.))
                .px(px(t.card_padding))
                .child(dynamic(move || {
                    let (document, rows) = rows.get();
                    tree_state.get();
                    let tree = tree_parts(&document, &rows, tree_expanded, tree_selected);
                    let show_bodies = tree_expanded.get().iter().any(|k| k == "bodies");
                    let tree_label = |s| {
                        text(s)
                            .truncate()
                            .text_size(px(t.text_body))
                            .text_color(crate::theme::nsh::foreground)
                    };
                    let mut list = col()
                        .w_full()
                        .min_w(px(0.))
                        .gap(px(2.))
                        .child(
                            row()
                                .gap(px(6.))
                                .h(px(24.))
                                .child(ribbon::glyph(
                                    &t,
                                    crate::icons::CadioIcon::FolderOpen,
                                    true,
                                    14.,
                                ))
                                .child(tree_label(document)),
                        )
                        .child(pane(
                            w,
                            "tree:bodies",
                            row()
                                .gap(px(5.))
                                .px(px(10.))
                                .h(px(22.))
                                .child(ribbon::glyph(
                                    &t,
                                    crate::icons::CadioIcon::DisplayLayers,
                                    false,
                                    12.,
                                ))
                                .child(tree_label("Bodies".into())),
                        ));
                    if rows.is_empty() && !w.read(Workbench::sketch_open) {
                        list = list.child(
                            text("Start a document or open an example")
                                .text_color(crate::theme::nsh::muted_foreground),
                        );
                        for example in crate::gallery::GALLERY_EXAMPLES {
                            let path = crate::gallery::resolve_gallery_path(example.file);
                            if std::path::Path::new(&path).is_file() {
                                list = list.child(button(
                                    w,
                                    format!("start:gallery:{}", example.slug),
                                    example.title,
                                    "ui.open_tab",
                                    json!({"path":path}),
                                ));
                            }
                        }
                    }
                    if show_bodies {
                        list = list.child(custom_features::tree_entries(w, rows, tree_expanded));
                    }
                    tree.bind_root(
                        list.child(custom_features::insert_panel(w))
                            .child(inspection::tree(w))
                            .child(document_metadata::tree_mates(w))
                            .child(catalog::panel(w, "tree")),
                        "Feature browser",
                    )
                })),
        )
}

pub(super) fn sync_tree_selection(w: Window, tree_selected: Signal<Option<String>>) {
    effect(move || {
        if let Some(id) = tree_selected.get()
            && id != "bodies"
            && w.read(|s| {
                !s.session()
                    .selected_feature_ids()
                    .iter()
                    .any(|sel| sel == &id)
            })
        {
            let _ = w.run("select.entity", json!({"entity": id, "additive": false}));
        }
    });
}

pub(super) fn tree_parts(
    document: &str,
    rows: &[FeatureRow],
    expanded: Signal<Vec<String>>,
    selected: Signal<Option<String>>,
) -> TreeParts {
    let mut nodes = Vec::with_capacity(rows.len() + 1);
    nodes.push(TreeNode::new("bodies", "Bodies").has_children(!rows.is_empty()));
    for row in rows {
        nodes.push(TreeNode::new(row.id.clone(), row.title.clone()).parent("bodies"));
    }
    let current_selected = rows.iter().rev().find(|r| r.selected).map(|r| r.id.clone());
    if selected.get_untracked() != current_selected {
        selected.set(current_selected);
    }
    use_tree_parts(TreePartsConfig::from_signals(
        "cadio.browser:tree",
        format!("{document} browser"),
        nodes,
        expanded,
        selected,
    ))
}

#[derive(Clone, PartialEq)]
pub(super) struct FeatureRow {
    pub(super) id: String,
    title: String,
    detail: String,
    icon: CadioIcon,
    status: Option<&'static str>,
    pub(super) selected: bool,
    sketch: bool,
    pub(super) hidden: bool,
    pub(super) internal_operand: bool,
    pub(super) group_key: Option<String>,
}

/// Strip internal boolean recipe suffixes (`a__od difference b__id`) and generic `/body`
/// tails so Model Tree and Bill of Materials rows show clean, readable part names.
pub(super) fn clean_display_name(raw: &str, fallback_id: &str) -> String {
    let base = raw
        .split(" difference ")
        .next()
        .and_then(|s| s.split(" union ").next())
        .and_then(|s| s.split(" intersect ").next())
        .unwrap_or(raw)
        .trim();
    let cleaned = if let Some((prefix, tail)) = base.rsplit_once('/') {
        let tail = tail.split("__").next().unwrap_or(tail);
        if tail.is_empty() || tail == "body" {
            prefix.to_owned()
        } else {
            format!("{prefix}/{tail}")
        }
    } else {
        base.split("__").next().unwrap_or(base).to_owned()
    };
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        fallback_id.to_owned()
    } else {
        cleaned.to_owned()
    }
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
            let group_key = if let Some(occ) = f.occurrence() {
                let raw_def = definitions
                    .get(occ.definition.as_str())
                    .copied()
                    .unwrap_or(&occ.definition);
                let clean_def = clean_display_name(raw_def, &occ.definition);
                detail.push_str(&format!(" · {clean_def} ×{}", occ.quantity));
                Some(clean_def)
            } else {
                None
            };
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
                title: clean_display_name(&f.name, &f.id),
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
                internal_operand: f.suppressed && f.id.contains("__"),
                group_key,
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
        internal_operand: _,
        group_key: _,
    } = feature;
    let context_id = id.clone();
    let t = w.colors();
    let text_ink: fn() -> AdaptiveColor = if status.is_some() {
        crate::theme::nsh::muted_foreground
    } else if selected {
        crate::theme::nsh::accent_ink
    } else {
        crate::theme::nsh::foreground
    };
    let tooltip_label = if id != title {
        format!("{title} ({id})")
    } else {
        title.clone()
    };
    let title_row = row()
        .flex_1()
        .min_w(px(0.))
        .overflow_hidden()
        .h(px(t.row_height))
        .gap(px(4.))
        .px(px(4.))
        .rounded(px(t.radius_control))
        .bg(move || {
            if selected {
                crate::theme::nsh::accent_soft()
            } else {
                crate::theme::nsh::card()
            }
        })
        .hover(move |v| v.bg(crate::theme::nsh::secondary))
        .child(
            view()
                .w(px(2.))
                .h(px(14.))
                .rounded_full()
                .flex_shrink_0()
                .bg(move || {
                    if selected {
                        crate::theme::nsh::accent()
                    } else {
                        crate::theme::nsh::card()
                    }
                }),
        )
        .child(ribbon::glyph(&t, icon, selected, 14.))
        .child(
            text(title.clone())
                .truncate()
                .min_w(px(0.))
                .flex_1()
                .text_size(px(t.text_ui))
                .text_color(text_ink),
        )
        .tooltip(tooltip_text(t, tooltip_label));
    let body = super::super::parameters::feature_button(w, &id, None, title, title_row)
        .flex_1()
        .min_w(px(0.))
        .overflow_hidden()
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
        .w_full()
        .min_w(px(0.))
        .overflow_hidden()
        .child(
            row()
                .w_full()
                .min_w(px(0.))
                .items_center()
                .gap(px(2.))
                .pr(px(4.))
                .child(body)
                .child(
                    button(
                        w,
                        format!("tree:vis:{id}"),
                        if hidden { "Show" } else { "Hide" },
                        "doc.set_hidden",
                        json!({"id":id,"hidden":!hidden}),
                    )
                    .w(px(20.))
                    .flex_shrink_0(),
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
        let row_metas: Vec<TableRowMeta> = rows
            .iter()
            .map(|r| {
                let display_name = clean_display_name(&r.name, &r.definition);
                let volume = r
                    .volume
                    .map_or_else(|| "Unavailable".into(), |v| format!("{v:.2} {}³", r.unit));
                TableRowMeta::new(
                    r.definition.clone(),
                    format!("{display_name} ×{} · {volume}", r.quantity),
                )
            })
            .collect();
        let table = use_table_parts(TablePartsConfig::new(
            "cadio.bom:table",
            "Bill of materials",
            row_metas,
        ));
        let mut list = col()
            .w_full()
            .min_w(px(0.))
            .overflow_hidden()
            .gap(px(2.))
            .child(
                text("Bill of materials")
                    .text_color(crate::theme::nsh::foreground)
                    .text_size(px(t.text_body)),
            );
        if rows.is_empty() {
            list = list
                .child(text("No occurrences yet").text_color(crate::theme::nsh::muted_foreground));
        }
        for r in rows {
            let display_name = clean_display_name(&r.name, &r.definition);
            let volume = r
                .volume
                .map_or_else(|| "Unavailable".into(), |v| format!("{v:.2} {}³", r.unit));
            let metric = format!("×{} · {volume}", r.quantity);
            let label = format!("{display_name} {metric}");
            list = list.child(pane(
                w,
                format!("bom:row:{}", r.definition),
                table.bind_row(
                    row()
                        .w_full()
                        .min_w(px(0.))
                        .min_h(px(t.row_height))
                        .gap(px(6.))
                        .px(px(4.))
                        .overflow_hidden()
                        .items_center()
                        .tooltip(tooltip_text(t, label.clone()))
                        .child(
                            text(display_name)
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_color(crate::theme::nsh::foreground)
                                .text_size(px(t.text_caption)),
                        )
                        .child(
                            text(metric)
                                .flex_shrink_0()
                                .tabular_nums()
                                .text_color(crate::theme::nsh::dim)
                                .text_size(px(t.text_micro)),
                        ),
                    r.definition,
                    label,
                ),
            ));
        }
        pane(w, "bom", table.bind_root(list))
    }))
}

#[cfg(test)]
mod tests {
    use super::clean_display_name;

    #[test]
    fn clean_display_name_strips_boolean_recipes_and_operand_suffixes() {
        assert_eq!(
            clean_display_name(
                "crankcase_half/case_body__od difference crankcase_half/case_body__id",
                "crankcase_half/case_body"
            ),
            "crankcase_half/case_body"
        );
        assert_eq!(
            clean_display_name(
                "flange_washer/body__od difference flange_washer/body__id",
                "flange_washer/body"
            ),
            "flange_washer"
        );
        assert_eq!(
            clean_display_name("flange_bolt/body", "flange_bolt/body"),
            "flange_bolt"
        );
        assert_eq!(clean_display_name("plate", "f1"), "plate");
    }
}
