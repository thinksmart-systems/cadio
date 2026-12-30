//! Focus-mode progressive disclosures: collapsed-by-default floating `Parts` & `History`
//! Swiss instrument cards and top-center `Section` / `Explode` slider popovers.

use std::collections::{BTreeMap, BTreeSet};

use nsh_core::{PointerEvents, element::input, prelude::*};
use nsh_ui_sdk::{
    ButtonPartsConfig, InputPartsConfig, PopoverPartsConfig, RangePartsConfig, use_button_parts,
    use_input_parts, use_popover_parts, use_slider_parts,
};
use serde_json::json;

use super::controls::{Window, named, pane};
use super::focus::focus_icon;
use super::focus_panels_tabs::{
    collect_history, history_agent_body, history_diff_body, history_step_row, history_tab_strip,
    parts_bom_body, parts_check_body, parts_tab_strip,
};
use super::focus_parts_actions::{
    FocusPartRow, part_row_view, row_actions_backdrop, row_actions_popover,
};
use super::state::{FocusHistoryTab, FocusPartsTab, Workbench};

/// Floating `Parts` and `History` card width in Focus mode (points).
pub(super) const PANEL_WIDTH: f32 = 280.0;
/// Expanded width for `History` when showing `Diff` or `Agent` tabs (points).
const HISTORY_WIDE_WIDTH: f32 = 330.0;

pub(super) fn clean_name(raw: &str, fallback_id: &str) -> String {
    let base = raw
        .split(" difference ")
        .next()
        .and_then(|s| s.split(" union ").next())
        .and_then(|s| s.split(" intersect ").next())
        .unwrap_or(raw)
        .trim();
    let cleaned = if let Some((prefix, tail)) = base.rsplit_once('/') {
        let tail = tail.split("__").next().unwrap_or(tail);
        if tail.is_empty() || tail == "body" || tail.ends_with("_body") {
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

fn has_instance_suffix(title: &str) -> bool {
    title
        .rsplit_once('#')
        .is_some_and(|(_, tail)| !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()))
}

fn part_matches_query(row: &FocusPartRow, q: &str) -> bool {
    q.is_empty()
        || row.title.to_ascii_lowercase().contains(q)
        || row.id.to_ascii_lowercase().contains(q)
        || row
            .group_key
            .as_ref()
            .is_some_and(|g| g.to_ascii_lowercase().contains(q))
}

fn format_parts_count(matched: usize, total: usize, filtered: bool) -> String {
    if filtered {
        format!("{matched} / {total}")
    } else {
        format!("{total}")
    }
}

fn collect_parts(wb: &Workbench) -> (Vec<FocusPartRow>, Option<String>) {
    let doc = wb.session();
    let picked = doc.view().selection().picks();
    let isolated = doc.view().isolated().map(str::to_owned);
    let features = doc.computed_features();
    let definitions: BTreeMap<&str, &str> = features
        .iter()
        .map(|f| (f.id.as_str(), f.name.as_str()))
        .collect();
    let referenced_definitions: BTreeSet<String> = doc
        .features()
        .iter()
        .filter_map(|f| f.occurrence().map(|occ| occ.definition))
        .collect();
    let mut consumed_boolean_operands: BTreeSet<String> = BTreeSet::new();
    let mut depended_on_ids: BTreeSet<String> = BTreeSet::new();
    for f in features {
        let Some(recipe) = &f.recipe else {
            continue;
        };
        if matches!(
            recipe.command.as_str(),
            cadio_model::commands::BOOLEAN | cadio_model::commands::CUT
        ) {
            for key in ["a", "b", "target", "tool"] {
                if let Some(operand) = recipe.params[key].as_str()
                    && operand != f.id
                {
                    consumed_boolean_operands.insert(operand.to_owned());
                    depended_on_ids.insert(operand.to_owned());
                }
            }
            if let Some(tools) = recipe.params["tools"].as_array() {
                for operand in tools
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .filter(|id| *id != f.id)
                {
                    consumed_boolean_operands.insert(operand.to_owned());
                    depended_on_ids.insert(operand.to_owned());
                }
            }
        } else if recipe.command == cadio_model::commands::SHELL
            && let Some(target) = recipe.params["id"].as_str()
            && target != f.id
        {
            depended_on_ids.insert(target.to_owned());
        }
        if let Some(projections) = recipe.params["projections"].as_array() {
            for entity in projections
                .iter()
                .filter_map(|p| p["entity"].as_str())
                .filter(|id| *id != f.id)
            {
                depended_on_ids.insert(entity.to_owned());
            }
        }
    }
    let mut rows: Vec<FocusPartRow> = features
        .iter()
        .filter(|f| {
            f.geometry
                && f.datum.is_none()
                && !(f.suppressed && f.id.contains("__"))
                && !(f.suppressed && consumed_boolean_operands.contains(f.id.as_str()))
                && !((f.hidden || f.suppressed) && referenced_definitions.contains(f.id.as_str()))
        })
        .map(|f| {
            let group_key = f.occurrence().map(|occ| {
                let raw_def = definitions
                    .get(occ.definition.as_str())
                    .copied()
                    .unwrap_or(&occ.definition);
                clean_name(raw_def, &occ.definition)
            });
            let selected = picked
                .iter()
                .any(|pick| pick.entity == cadio_viewer::EntityId::new(&f.id));
            let has_mate = doc
                .mates()
                .iter()
                .any(|m| m.parent.entity == f.id || m.child.entity == f.id);
            let can_edit_sketch = doc.sketch_edit_data(&f.id).is_ok();
            let can_zoom = !f.suppressed && f.body.is_some();
            let can_suppress = true;
            let can_delete = !has_mate
                && !referenced_definitions.contains(f.id.as_str())
                && !depended_on_ids.contains(f.id.as_str());
            FocusPartRow {
                id: f.id.clone(),
                title: clean_name(&f.name, &f.id),
                group_key,
                selected,
                hidden: f.hidden,
                suppressed: f.suppressed,
                isolated: isolated.as_deref() == Some(f.id.as_str()),
                can_edit_sketch,
                can_zoom,
                can_suppress,
                can_delete,
            }
        })
        .collect();

    let mut group_totals: BTreeMap<String, usize> = BTreeMap::new();
    for r in &rows {
        if let Some(g) = &r.group_key {
            *group_totals.entry(g.clone()).or_insert(0) += 1;
        }
    }
    let mut group_ordinals: BTreeMap<String, usize> = BTreeMap::new();
    for r in &mut rows {
        if let Some(g) = &r.group_key
            && group_totals.get(g).copied().unwrap_or(0) > 1
        {
            let ord = group_ordinals.entry(g.clone()).or_insert(0);
            *ord += 1;
            if !has_instance_suffix(&r.title) {
                r.title = format!("{} #{ord}", r.title);
            }
        }
    }
    (rows, isolated)
}

fn top_bar_toggle(
    w: Window,
    name: &'static str,
    label: &'static str,
    is_open: fn(&Workbench) -> bool,
) -> View {
    let t = w.colors();
    let open = computed(move || {
        w.changed.get();
        w.read(is_open)
    });
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label,
        move || {
            w.workbench_event(|s| {
                s.workspace_action(name);
                Ok(())
            });
            Ok(())
        },
    ));
    let body = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .h(px(26.))
        .px(px(9.))
        .flex_shrink_0()
        .cursor(Cursor::Pointer)
        .bg(move || {
            if open.get() {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            if open.get() {
                v.bg(crate::theme::nsh::accent_soft)
            } else {
                v.bg(crate::theme::nsh::secondary)
            }
        })
        .child(
            view().pointer_events(PointerEvents::None).child(
                text(label)
                    .text_size(px(t.text_caption))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || {
                        if open.get() {
                            crate::theme::nsh::accent_ink()
                        } else {
                            crate::theme::nsh::foreground()
                        }
                    }),
            ),
        );
    named(
        w,
        name.into(),
        Some("system.press".into()),
        Some(json!({"name": name})),
        parts.bind_trigger(body),
    )
}

/// Top-right quiet borderless Title Case `Parts` toggle in Focus mode.
pub(super) fn parts_toggle(w: Window) -> View {
    top_bar_toggle(w, "workspace:parts", "Parts", Workbench::focus_parts_open)
}

/// Top-right quiet borderless Title Case `History` toggle in Focus mode.
pub(super) fn history_toggle(w: Window) -> View {
    top_bar_toggle(
        w,
        "workspace:history_panel",
        "History",
        Workbench::focus_history_open,
    )
}

fn card_close_button(w: Window, name: &'static str, label: &'static str) -> View {
    let t = w.colors();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label,
        move || {
            w.workbench_event(|s| {
                s.workspace_action(name);
                Ok(())
            });
            Ok(())
        },
    ));
    named(
        w,
        name.into(),
        Some("system.press".into()),
        Some(json!({"name": name})),
        parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(20.))
                .h(px(20.))
                .flex_shrink_0()
                .cursor(Cursor::Pointer)
                .hover(|v| v.bg(crate::theme::nsh::secondary))
                .child(focus_icon(crate::icons::FocusIcon::Close, t.dim, 13.)),
        ),
    )
}

/// Top-right floating `260px` Swiss `Parts` card in Focus mode.
pub(super) fn parts_card(w: Window) -> View {
    let filter_query = signal(String::new());
    let active_menu_id: Signal<Option<String>> = signal(None);
    let popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.focus:parts_card",
        "Parts",
        move || w.read(Workbench::focus_parts_open),
        move |next| {
            if !next {
                active_menu_id.set(None);
                w.workbench_event(|s| {
                    if s.workspace.focus_parts {
                        s.workspace_action("focus:parts:close");
                    }
                    Ok(())
                });
            } else {
                w.workbench_event(|s| {
                    s.workspace.focus_parts = true;
                    Ok(())
                });
            }
        },
    ));
    let actions_popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.focus:parts:actions",
        "Part actions",
        move || active_menu_id.get().is_some(),
        move |next| {
            if !next {
                active_menu_id.set(None);
            }
        },
    ));
    let search_input = use_input_parts(InputPartsConfig::search(
        "cadio.focus:parts:filter",
        "Filter parts",
        move || filter_query.get_untracked(),
        move |val| {
            filter_query.set(val.to_owned());
            if active_menu_id.get_untracked().is_some() {
                let _ = active_menu_id.try_set(None);
            }
            Ok(())
        },
    ));
    let snapshot = computed(move || {
        w.changed.get();
        w.read(|s| {
            let vp = s.session().view().viewport();
            let safe_h = if vp.height > 0.0 {
                (vp.height - 84.0).max(160.0)
            } else {
                560.0
            };
            let max_h = (vp.height * 0.65).clamp(240.0, 560.0).min(safe_h);
            let (rows, isolated) = collect_parts(s);
            (rows, isolated, max_h, vp.width.round())
        })
    });
    let active_tab = computed(move || {
        w.changed.get();
        w.read(Workbench::focus_parts_tab)
    });
    let max_h = computed(move || snapshot.get().2);
    effect(move || {
        w.changed.get();
        let tab = active_tab.get();
        let q = filter_query.get().trim().to_ascii_lowercase();
        let (rows, _, _, _) = snapshot.get();
        let Some(target_id) = active_menu_id.get_untracked() else {
            return;
        };
        let blocked = tab != FocusPartsTab::Parts
            || w.read(super::focus_parts_actions::conflicting_parts_overlay_open);
        let visible = rows
            .iter()
            .any(|r| r.id == target_id && part_matches_query(r, &q));
        if blocked || !visible {
            let _ = active_menu_id.try_set(None);
        }
    });
    let t = w.colors();
    let close_btn = card_close_button(w, "focus:parts:close", "Close parts");
    let header = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .px(px(12.))
        .py(px(8.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(
            text("Parts")
                .text_size(px(t.text_body))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(crate::theme::nsh::foreground),
        )
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(
                    text(move || match active_tab.get() {
                        FocusPartsTab::Parts => {
                            let (rows, _, _, _) = snapshot.get();
                            let q = filter_query.get().trim().to_ascii_lowercase();
                            let total = rows.len();
                            let matched = if q.is_empty() {
                                total
                            } else {
                                rows.iter().filter(|r| part_matches_query(r, &q)).count()
                            };
                            format_parts_count(matched, total, !q.is_empty())
                        }
                        FocusPartsTab::Bom => {
                            w.command_context.get();
                            w.read(|s| format!("{}", s.session().bom().len()))
                        }
                        FocusPartsTab::Check => {
                            let (rows, _, _, _) = snapshot.get();
                            format!("{}", rows.len())
                        }
                    })
                    .test_id("focus:parts:count")
                    .font_family("monospace")
                    .tabular_nums()
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(close_btn),
        );

    let tabs = dynamic(move || {
        parts_tab_strip(w, active_tab.get(), move |next| {
            if next != FocusPartsTab::Parts {
                let _ = active_menu_id.try_set(None);
            }
        })
    });

    let tab_body = dynamic(move || match active_tab.get() {
        FocusPartsTab::Parts => {
            let filter_change = search_input.clone();
            let filter_bar = view()
                .w_full()
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    search_input
                        .bind_input(
                            input()
                                .test_id("focus:parts:filter")
                                .value(move || filter_query.get())
                                .placeholder("Filter parts…")
                                .w_full()
                                .h(px(26.))
                                .px(px(10.))
                                .bg(crate::theme::nsh::card)
                                .text_color(crate::theme::nsh::foreground),
                        )
                        .on_change(move |v: &str| {
                            let _ = filter_change.set_value(v);
                        }),
                );
            let list_body = scroll()
                .max_h(move || px((snapshot.get().2 - 96.0).max(160.0)))
                .min_h(px(0.))
                .child(dynamic(move || {
                    let (rows, isolated, _, _) = snapshot.get();
                    let q = filter_query.get().trim().to_ascii_lowercase();
                    let mut list = view().flex().flex_col();

                    if isolated.is_some() {
                        let show_all_parts = use_button_parts(ButtonPartsConfig::new(
                            "cadio.focus:parts:unisolate",
                            "Show All",
                            move || w.run("ui.unisolate", json!({})),
                        ));
                        let show_all_btn = named(
                            w,
                            "focus:parts:unisolate".into(),
                            Some("ui.unisolate".into()),
                            Some(json!({})),
                            show_all_parts.bind_trigger(
                                view()
                                    .px(px(6.))
                                    .py(px(2.))
                                    .cursor(Cursor::Pointer)
                                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                                    .child(
                                        text("Show All")
                                            .text_size(px(t.text_micro))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(crate::theme::nsh::accent_ink),
                                    ),
                            ),
                        );
                        list = list.child(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px(px(10.))
                                .h(px(24.))
                                .bg(crate::theme::nsh::accent_soft)
                                .border_b(px(1.))
                                .border_color(crate::theme::nsh::border)
                                .child(
                                    text("Isolated")
                                        .text_size(px(t.text_micro))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(crate::theme::nsh::accent_ink),
                                )
                                .child(show_all_btn),
                        );
                    }

                    let filtered: Vec<FocusPartRow> = rows
                        .into_iter()
                        .filter(|r| part_matches_query(r, &q))
                        .collect();

                    if filtered.is_empty() {
                        let empty_msg = if q.is_empty() {
                            "No parts in this document."
                        } else {
                            "No matching parts."
                        };
                        return list.child(
                            view().px(px(12.)).py(px(10.)).child(
                                text(empty_msg)
                                    .text_size(px(t.text_caption))
                                    .text_color(crate::theme::nsh::dim),
                            ),
                        );
                    }

                    let mut group_counts: BTreeMap<String, usize> = BTreeMap::new();
                    for r in &filtered {
                        if let Some(g) = &r.group_key {
                            *group_counts.entry(g.clone()).or_insert(0) += 1;
                        }
                    }

                    let mut current_group: Option<String> = None;
                    for r in filtered {
                        let grouped = r
                            .group_key
                            .as_ref()
                            .is_some_and(|g| group_counts.get(g).copied().unwrap_or(0) > 1);
                        if grouped && current_group.as_deref() != r.group_key.as_deref() {
                            if let Some(g) = &r.group_key {
                                let count = group_counts.get(g).copied().unwrap_or(1);
                                list = list.child(
                                    view()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .px(px(10.))
                                        .h(px(22.))
                                        .bg(crate::theme::nsh::muted)
                                        .border_b(px(1.))
                                        .border_color(crate::theme::nsh::border)
                                        .child(
                                            text(g.clone())
                                                .truncate()
                                                .min_w_0()
                                                .text_size(px(t.text_micro))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(crate::theme::nsh::muted_foreground),
                                        )
                                        .child(
                                            text(format!("×{count}"))
                                                .font_family("monospace")
                                                .tabular_nums()
                                                .text_size(px(t.text_micro))
                                                .text_color(crate::theme::nsh::muted_foreground),
                                        ),
                                );
                            }
                            current_group = r.group_key.clone();
                        } else if !grouped {
                            current_group = None;
                        }
                        list = list.child(part_row_view(w, r, grouped, active_menu_id));
                    }
                    list
                }));
            view()
                .flex()
                .flex_col()
                .w_full()
                .min_w_0()
                .child(filter_bar)
                .child(list_body)
        }
        FocusPartsTab::Bom => parts_bom_body(w, max_h),
        FocusPartsTab::Check => parts_check_body(w, max_h),
    });

    let card = popover.bind_content(pane(
        w,
        "focus:parts_card",
        view()
            .flex()
            .flex_col()
            .w_full()
            .bg(crate::theme::nsh::card)
            .border(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(header)
            .child(tabs)
            .child(tab_body),
    ));

    let backdrop = row_actions_backdrop(w, actions_popover.clone(), active_menu_id);
    let actions_menu = row_actions_popover(w, actions_popover, snapshot, active_menu_id);

    view()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .right(px(0.))
        .bottom(px(0.))
        .pointer_events(PointerEvents::BoxNone)
        .child(backdrop)
        .child(
            view()
                .absolute()
                .right(px(12.))
                .top(px(10.))
                .w(px(PANEL_WIDTH))
                .max_h(move || px(snapshot.get().2))
                .pointer_events(PointerEvents::Auto)
                .child(card),
        )
        .child(actions_menu)
}

/// Top-right floating Swiss `History` card in Focus mode (`Timeline | Diff | Agent`).
pub(super) fn history_card(w: Window) -> View {
    let popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.focus:history_card",
        "History",
        move || w.read(Workbench::focus_history_open),
        move |next| {
            if !next {
                w.workbench_event(|s| {
                    if s.workspace.focus_history {
                        s.workspace_action("focus:history:close");
                    }
                    Ok(())
                });
            } else {
                w.workbench_event(|s| {
                    s.workspace.focus_history = true;
                    Ok(())
                });
            }
        },
    ));
    let snapshot = computed(move || {
        w.changed.get();
        w.read(|s| {
            let vp_h = s.session().view().viewport().height;
            let safe_h = if vp_h > 0.0 {
                (vp_h - 84.0).max(160.0)
            } else {
                560.0
            };
            let max_h = (vp_h * 0.65).clamp(240.0, 560.0).min(safe_h);
            let (rollback, total, steps) = collect_history(s);
            let can_undo = s.control_available("edit.undo", None);
            let can_redo = s.control_available("doc.redo", None);
            (rollback, total, steps, max_h, can_undo, can_redo)
        })
    });
    let active_tab = computed(move || {
        w.changed.get();
        w.read(Workbench::focus_history_tab)
    });
    let max_h = computed(move || snapshot.get().3);
    let t = w.colors();
    let close_btn = card_close_button(w, "focus:history:close", "Close history");
    let header = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .px(px(12.))
        .py(px(8.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(
            text("History")
                .text_size(px(t.text_body))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(crate::theme::nsh::foreground),
        )
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(
                    text(move || match active_tab.get() {
                        FocusHistoryTab::Timeline => {
                            let (rb, total, _, _, _, _) = snapshot.get();
                            format!("{rb}/{total}")
                        }
                        FocusHistoryTab::Diff => {
                            w.changed.get();
                            w.read(|s| {
                                if s.review().pending.is_some() {
                                    "Pending".into()
                                } else {
                                    "Compare".into()
                                }
                            })
                        }
                        FocusHistoryTab::Agent => {
                            w.changed.get();
                            w.read(|s| {
                                if s.agent.listening {
                                    "Connected".into()
                                } else {
                                    "Offline".into()
                                }
                            })
                        }
                    })
                    .font_family("monospace")
                    .tabular_nums()
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(close_btn),
        );

    let tabs = dynamic(move || history_tab_strip(w, active_tab.get()));

    let tab_body = dynamic(move || match active_tab.get() {
        FocusHistoryTab::Timeline => view().flex().flex_col().w_full().min_w_0().child(
            scroll()
                .max_h(move || px((snapshot.get().3 - 68.0).max(160.0)))
                .min_h(px(0.))
                .child(dynamic(move || {
                    let (rollback, total, steps, _, can_undo, can_redo) = snapshot.get();
                    let mut list = view().flex().flex_col();
                    let vdiv = || view().w(px(1.)).h(px(12.)).bg(crate::theme::nsh::border);
                    let history_cmd_btn =
                        |name: &'static str,
                         label: &'static str,
                         cmd: &'static str,
                         enabled: bool| {
                            let parts = use_button_parts(
                                ButtonPartsConfig::new(format!("cadio.{name}"), label, move || {
                                    if !enabled {
                                        return Err("action unavailable".into());
                                    }
                                    w.run(cmd, json!({}))
                                })
                                .disabled_fn(move || !enabled),
                            );
                            named(
                                w,
                                name.into(),
                                Some(cmd.into()),
                                Some(json!({})),
                                parts.bind_trigger(
                                    view()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .flex_1()
                                        .h(px(24.))
                                        .opacity(if enabled { 1.0_f32 } else { 0.45_f32 })
                                        .cursor(if enabled {
                                            Cursor::Pointer
                                        } else {
                                            Cursor::Default
                                        })
                                        .hover(move |v| {
                                            if enabled {
                                                v.bg(crate::theme::nsh::secondary)
                                            } else {
                                                v
                                            }
                                        })
                                        .child(
                                            text(label)
                                                .text_size(px(t.text_micro))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(move || {
                                                    if enabled {
                                                        crate::theme::nsh::foreground()
                                                    } else {
                                                        crate::theme::nsh::dim()
                                                    }
                                                }),
                                        ),
                                ),
                            )
                        };
                    list = list.child(
                        view()
                            .flex()
                            .flex_row()
                            .items_center()
                            .w_full()
                            .h(px(24.))
                            .bg(crate::theme::nsh::card)
                            .border_b(px(1.))
                            .border_color(crate::theme::nsh::border)
                            .child(history_cmd_btn(
                                "focus:history:undo",
                                "Undo",
                                "edit.undo",
                                can_undo,
                            ))
                            .child(vdiv())
                            .child(history_cmd_btn(
                                "focus:history:redo",
                                "Redo",
                                "doc.redo",
                                can_redo,
                            )),
                    );
                    if steps.is_empty() {
                        return list.child(
                            view().px(px(12.)).py(px(10.)).child(
                                text("No feature history yet.")
                                    .text_size(px(t.text_caption))
                                    .text_color(crate::theme::nsh::dim),
                            ),
                        );
                    }

                    let transport_btn =
                        |name: &'static str, label: &'static str, target: usize, enabled: bool| {
                            let params = json!({"index": target});
                            let run_params = params.clone();
                            let parts = use_button_parts(
                                ButtonPartsConfig::new(format!("cadio.{name}"), label, move || {
                                    if !enabled {
                                        return Err("at boundary".into());
                                    }
                                    w.run("doc.rollback", run_params.clone())
                                })
                                .disabled_fn(move || !enabled),
                            );
                            named(
                                w,
                                name.into(),
                                Some("doc.rollback".into()),
                                Some(params),
                                parts.bind_trigger(
                                    view()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .flex_1()
                                        .h(px(24.))
                                        .opacity(if enabled { 1.0_f32 } else { 0.45_f32 })
                                        .cursor(if enabled {
                                            Cursor::Pointer
                                        } else {
                                            Cursor::Default
                                        })
                                        .hover(move |v| {
                                            if enabled {
                                                v.bg(crate::theme::nsh::secondary)
                                            } else {
                                                v
                                            }
                                        })
                                        .child(
                                            text(label)
                                                .text_size(px(t.text_micro))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(crate::theme::nsh::dim),
                                        ),
                                ),
                            )
                        };

                    list = list.child(
                        view()
                            .flex()
                            .flex_row()
                            .items_center()
                            .w_full()
                            .h(px(24.))
                            .bg(crate::theme::nsh::muted)
                            .border_b(px(1.))
                            .border_color(crate::theme::nsh::border)
                            .child(transport_btn(
                                "focus:history:start",
                                "Start",
                                0,
                                rollback > 0,
                            ))
                            .child(vdiv())
                            .child(transport_btn(
                                "focus:history:step_back",
                                "Step Back",
                                rollback.saturating_sub(1),
                                rollback > 0,
                            ))
                            .child(vdiv())
                            .child(transport_btn(
                                "focus:history:latest",
                                "Latest",
                                total,
                                rollback < total,
                            )),
                    );

                    for (display_idx, step) in steps.into_iter().enumerate() {
                        list = list.child(history_step_row(w, display_idx, step));
                    }
                    list
                })),
        ),
        FocusHistoryTab::Diff => history_diff_body(w, max_h),
        FocusHistoryTab::Agent => history_agent_body(w, max_h),
    });

    let card = popover.bind_content(pane(
        w,
        "focus:history_card",
        view()
            .flex()
            .flex_col()
            .w_full()
            .bg(crate::theme::nsh::card)
            .border(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(header)
            .child(tabs)
            .child(tab_body),
    ));

    view()
        .absolute()
        .right(px(12.))
        .top(px(10.))
        .w(move || {
            px(match active_tab.get() {
                FocusHistoryTab::Timeline => PANEL_WIDTH,
                FocusHistoryTab::Diff | FocusHistoryTab::Agent => HISTORY_WIDE_WIDTH,
            })
        })
        .max_h(move || px(snapshot.get().3))
        .pointer_events(PointerEvents::Auto)
        .child(card)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HudPopoverMode {
    Section,
    Explode,
}

fn section_slider_bounds(
    session: &crate::session::Session,
    section: crate::session::SectionPlane,
) -> (f64, f64, f64) {
    let offset = f64::from(section.offset);
    let (mut min, mut max) = match session.scene_bounds() {
        Some(bounds) => {
            let (lo, hi) = match section.axis {
                crate::session::SectionAxis::X => {
                    (f64::from(bounds.min.x), f64::from(bounds.max.x))
                }
                crate::session::SectionAxis::Y => {
                    (f64::from(bounds.min.y), f64::from(bounds.max.y))
                }
                crate::session::SectionAxis::Z => {
                    (f64::from(bounds.min.z), f64::from(bounds.max.z))
                }
            };
            if lo.is_finite() && hi.is_finite() {
                let pad = ((hi - lo).abs() * 0.05).max(1.0);
                (lo.min(hi) - pad, lo.max(hi) + pad)
            } else {
                (-50.0, 50.0)
            }
        }
        None => (-50.0, 50.0),
    };
    if offset.is_finite() {
        min = min.min(offset);
        max = max.max(offset);
    }
    if (max - min).abs() < 1e-3 {
        min -= 10.0;
        max += 10.0;
    }
    let span = max - min;
    let step = if span <= 10.0 {
        0.1
    } else if span <= 200.0 {
        0.5
    } else {
        1.0
    };
    (min, max, step)
}

/// Compact floating `0px` Swiss slider popover anchored directly below the Focus top-center bar
/// for `Section` and `Explode` without shifting layout.
pub(super) fn hud_inspection_popover(w: Window) -> View {
    let mode = computed(move || {
        w.changed.get();
        w.read(|s| {
            if !s.focus_mode() {
                return None;
            }
            if s.panels().explode {
                Some(HudPopoverMode::Explode)
            } else if s.session().view().section().enabled && !s.print_preview().enabled() {
                Some(HudPopoverMode::Section)
            } else {
                None
            }
        })
    });
    let section_popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.focus:section_popover",
        "Section plane",
        move || {
            w.read(|s| {
                s.focus_mode()
                    && s.session().view().section().enabled
                    && !s.print_preview().enabled()
                    && !s.panels().explode
            })
        },
        move |next| {
            if !next {
                let _ = w.run("view.section", json!({"enabled": false}));
            }
        },
    ));
    let explode_popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.focus:explode_popover",
        "Explode factor",
        move || w.read(|s| s.focus_mode() && s.panels().explode),
        move |next| {
            if !next {
                let _ = w.run("view.explode", json!({"open": false}));
            }
        },
    ));

    view()
        .absolute()
        .top(px(30.))
        .left(px(0.))
        .right(px(0.))
        .flex()
        .flex_row()
        .justify_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || match mode.get() {
            Some(HudPopoverMode::Explode) => {
                let card = explode_popover_card(w);
                view()
                    .pointer_events(PointerEvents::Auto)
                    .child(explode_popover.bind_content(card))
            }
            Some(HudPopoverMode::Section) => {
                let card = section_popover_card(w);
                view()
                    .pointer_events(PointerEvents::Auto)
                    .child(section_popover.bind_content(card))
            }
            None => view().pointer_events(PointerEvents::None),
        }))
}

fn swiss_slider(
    w: Window,
    name: &'static str,
    label: &'static str,
    state: Memo<(f64, f64, f64, f64)>,
    on_commit: impl Fn(f64) -> Result<(), String> + Clone + Send + Sync + 'static,
) -> View {
    let (_, init_min, init_max, init_step) = state.get_untracked();
    let preview_cb = on_commit.clone();
    let commit_cb = on_commit;
    let parts = use_slider_parts(
        RangePartsConfig::new(
            format!("cadio.{name}"),
            label,
            move || {
                let (value, min, max, _) = state.get();
                value.clamp(min, max)
            },
            |_| Ok(()),
        )
        .bounds(init_min, init_max, init_step)
        .bounds_fn(move || {
            let (_, min, max, step) = state.get();
            (min, max, step)
        })
        .on_preview(preview_cb)
        .on_commit_change(move |_, next| commit_cb(next)),
    )
    .with_test_id(format!("{name}:track"));
    let thumb_size = 8.0_f32;
    let parts_fill = parts.clone();
    let parts_thumb = parts.clone();
    let thumb = parts.bind_thumb(
        view()
            .test_id(&format!("{name}:thumb"))
            .absolute()
            .top(px(5.))
            .left(move || {
                let width = parts_thumb.track_extent() as f32;
                px((width - thumb_size).max(0.0) * parts_thumb.fraction() as f32)
            })
            .w(px(thumb_size))
            .h(px(thumb_size))
            .cursor(Cursor::Pointer)
            .bg(crate::theme::nsh::accent),
    );
    let track = parts.bind_track(
        view()
            .test_id(&format!("{name}:track"))
            .relative()
            .w_full()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .cursor(Cursor::Pointer)
            .child(
                view()
                    .w_full()
                    .h(px(2.))
                    .bg(crate::theme::nsh::border)
                    .relative()
                    .pointer_events(PointerEvents::None)
                    .child(
                        view()
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .bottom(px(0.))
                            .w(move || percentage(parts_fill.fraction() as f32))
                            .pointer_events(PointerEvents::None)
                            .bg(crate::theme::nsh::foreground),
                    ),
            )
            .child(thumb),
    );

    named(
        w,
        name.into(),
        None,
        None,
        view().w(px(120.)).h(px(18.)).child(track),
    )
}

fn popover_micro_button(
    w: Window,
    name: &'static str,
    label: &'static str,
    command: &'static str,
    params: serde_json::Value,
    active: impl Fn() -> bool + Copy + Send + Sync + 'static,
) -> View {
    let t = w.colors();
    let run_params = params.clone();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label,
        move || w.run(command, run_params.clone()),
    ));
    named(
        w,
        name.into(),
        Some(command.into()),
        Some(params),
        parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .h(px(22.))
                .px(px(7.))
                .cursor(Cursor::Pointer)
                .bg(move || {
                    if active() {
                        crate::theme::nsh::accent_soft()
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                })
                .hover(move |v| {
                    if active() {
                        v.bg(crate::theme::nsh::accent_soft)
                    } else {
                        v.bg(crate::theme::nsh::secondary)
                    }
                })
                .child(
                    text(label)
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if active() {
                                crate::theme::nsh::accent_ink()
                            } else {
                                crate::theme::nsh::dim()
                            }
                        }),
                ),
        ),
    )
}

fn section_popover_card(w: Window) -> View {
    let t = w.colors();
    let section_state = computed(move || {
        w.changed.get();
        w.read(|s| s.session().view().section())
    });
    let slider_state = computed(move || {
        w.changed.get();
        w.read(|s| {
            let sec = s.session().view().section();
            let (min, max, step) = section_slider_bounds(s.session(), sec);
            (f64::from(sec.offset), min, max, step)
        })
    });
    let vdiv = || view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border);
    let mut bar = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .h(px(28.))
        .px(px(6.))
        .bg(crate::theme::nsh::card)
        .border(px(1.))
        .border_color(crate::theme::nsh::border);
    for (axis, name, label) in [
        ("x", "focus:section:axis:x", "X"),
        ("y", "focus:section:axis:y", "Y"),
        ("z", "focus:section:axis:z", "Z"),
    ] {
        bar = bar.child(popover_micro_button(
            w,
            name,
            label,
            "view.section",
            json!({"axis": axis}),
            move || section_state.get().axis.as_str() == axis,
        ));
    }
    let slider = swiss_slider(
        w,
        "focus:section:slider",
        "Section offset",
        slider_state,
        move |val| w.run("view.section", json!({"offset": val})),
    );
    let flip_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:section:flip",
        "Flip",
        move || {
            let flipped = w.read(|s| s.session().view().section().flip);
            w.run("view.section", json!({"flip": !flipped}))
        },
    ));
    let flip_btn = named(
        w,
        "focus:section:flip".into(),
        Some("view.section".into()),
        Some(json!({})),
        flip_parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .h(px(22.))
                .px(px(7.))
                .cursor(Cursor::Pointer)
                .bg(move || {
                    if section_state.get().flip {
                        crate::theme::nsh::accent_soft()
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                })
                .hover(move |v| {
                    if section_state.get().flip {
                        v.bg(crate::theme::nsh::accent_soft)
                    } else {
                        v.bg(crate::theme::nsh::secondary)
                    }
                })
                .child(
                    text("Flip")
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            if section_state.get().flip {
                                crate::theme::nsh::accent_ink()
                            } else {
                                crate::theme::nsh::dim()
                            }
                        }),
                ),
        ),
    );
    let close_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:section:close",
        "Close section",
        move || w.run("view.section", json!({"enabled": false})),
    ));
    let close_btn = named(
        w,
        "focus:section:close".into(),
        Some("view.section".into()),
        Some(json!({"enabled": false})),
        close_parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(20.))
                .h(px(20.))
                .cursor(Cursor::Pointer)
                .hover(|v| v.bg(crate::theme::nsh::secondary))
                .child(focus_icon(crate::icons::FocusIcon::Close, t.dim, 12.)),
        ),
    );
    bar = bar
        .child(vdiv())
        .child(slider)
        .child(
            text(move || format!("{:+.1}", section_state.get().offset))
                .font_family("monospace")
                .tabular_nums()
                .w(px(38.))
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::foreground),
        )
        .child(vdiv())
        .child(flip_btn)
        .child(close_btn);
    pane(w, "focus:section_popover", bar)
}

fn explode_popover_card(w: Window) -> View {
    let t = w.colors();
    let slider_state = computed(move || {
        w.changed.get();
        let factor = w.read(|s| f64::from(s.session().view().explode()));
        (factor, 0.0, 100.0, 1.0)
    });
    let vdiv = || view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border);
    let slider = swiss_slider(
        w,
        "focus:explode:slider",
        "Explode factor",
        slider_state,
        move |val| w.run("view.explode", json!({"factor": val})),
    );
    let close_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:explode:close",
        "Close explode",
        move || w.run("view.explode", json!({"open": false})),
    ));
    let close_btn = named(
        w,
        "focus:explode:close".into(),
        Some("view.explode".into()),
        Some(json!({"open": false})),
        close_parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(20.))
                .h(px(20.))
                .cursor(Cursor::Pointer)
                .hover(|v| v.bg(crate::theme::nsh::secondary))
                .child(focus_icon(crate::icons::FocusIcon::Close, t.dim, 12.)),
        ),
    );
    let bar = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(8.))
        .bg(crate::theme::nsh::card)
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(
            text("Explode")
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::muted_foreground),
        )
        .child(slider)
        .child(
            text(move || format!("{:.0}%", slider_state.get().0))
                .font_family("monospace")
                .tabular_nums()
                .w(px(30.))
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::foreground),
        )
        .child(vdiv())
        .child(popover_micro_button(
            w,
            "focus:explode:reset",
            "Reset",
            "view.explode",
            json!({"factor": 0.0}),
            || false,
        ))
        .child(close_btn);
    pane(w, "focus:explode_popover", bar)
}

#[cfg(test)]
#[path = "focus_panels_tests.rs"]
mod tests;
