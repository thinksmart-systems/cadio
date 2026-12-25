//! Focus-mode progressive disclosures: collapsed-by-default floating `Parts` & `History`
//! Swiss instrument cards and top-center `Section` / `Explode` slider popovers.

use std::collections::{BTreeMap, BTreeSet};

use nsh_core::{PointerEvents, element::input, prelude::*};
use nsh_ui_sdk::{
    ButtonPartsConfig, InputPartsConfig, PopoverPartsConfig, RangePartsConfig, use_button_parts,
    use_input_parts, use_number_field_parts, use_popover_parts,
};
use serde_json::json;

use super::controls::{Window, named, pane};
use super::focus::focus_icon;
use super::state::Workbench;

/// Floating `Parts` and `History` card width in Focus mode (points).
pub(super) const PANEL_WIDTH: f32 = 260.0;

#[derive(Clone, Debug, PartialEq)]
struct FocusPartRow {
    id: String,
    title: String,
    group_key: Option<String>,
    selected: bool,
    hidden: bool,
    isolated: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct FocusHistoryStep {
    raw_idx: usize,
    id: String,
    title: String,
    selected: bool,
    rolled_back: bool,
    is_head: bool,
}

fn clean_name(raw: &str, fallback_id: &str) -> String {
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
    let referenced_definitions: BTreeSet<String> = features
        .iter()
        .filter(|f| !f.suppressed)
        .filter_map(|f| f.occurrence().map(|occ| occ.definition))
        .collect();
    let mut rows: Vec<FocusPartRow> = features
        .iter()
        .filter(|f| {
            f.geometry
                && f.datum.is_none()
                && !f.suppressed
                && !(f.hidden && referenced_definitions.contains(f.id.as_str()))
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
            FocusPartRow {
                id: f.id.clone(),
                title: clean_name(&f.name, &f.id),
                group_key,
                selected,
                hidden: f.hidden,
                isolated: isolated.as_deref() == Some(f.id.as_str()),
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

fn collect_history(wb: &Workbench) -> (usize, usize, Vec<FocusHistoryStep>) {
    let doc = wb.session();
    let rollback = doc.rollback();
    let total = doc.features().len();
    let picked = doc.view().selection().picks();
    let steps = doc
        .features()
        .iter()
        .enumerate()
        .filter(|(_, f)| !(f.suppressed && f.id.contains("__")))
        .map(|(raw_idx, f)| {
            let selected = picked
                .iter()
                .any(|pick| pick.entity == cadio_viewer::EntityId::new(&f.id));
            FocusHistoryStep {
                raw_idx,
                id: f.id.clone(),
                title: clean_name(&f.name, &f.id),
                selected,
                rolled_back: raw_idx >= rollback,
                is_head: raw_idx + 1 == rollback,
            }
        })
        .collect();
    (rollback, total, steps)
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
    let popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.focus:parts_card",
        "Parts",
        move || w.read(Workbench::focus_parts_open),
        move |next| {
            w.workbench_event(|s| {
                s.workspace.focus_parts = next;
                Ok(())
            });
        },
    ));
    let search_input = use_input_parts(InputPartsConfig::search(
        "cadio.focus:parts:filter",
        "Filter parts",
        move || filter_query.get_untracked(),
        move |val| {
            filter_query.set(val.to_owned());
            Ok(())
        },
    ));
    let snapshot = computed(move || {
        w.changed.get();
        w.read(|s| {
            let max_h = (s.session().view().viewport().height * 0.65).clamp(240.0, 560.0);
            let (rows, isolated) = collect_parts(s);
            (rows, isolated, max_h)
        })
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
                    text(move || {
                        let (rows, _, _) = snapshot.get();
                        let q = filter_query.get().trim().to_ascii_lowercase();
                        let total = rows.len();
                        let matched = if q.is_empty() {
                            total
                        } else {
                            rows.iter().filter(|r| part_matches_query(r, &q)).count()
                        };
                        format_parts_count(matched, total, !q.is_empty())
                    })
                    .test_id("focus:parts:count")
                    .font_family("monospace")
                    .tabular_nums()
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(close_btn),
        );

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
        .max_h(move || px((snapshot.get().2 - 68.0).max(160.0)))
        .min_h(px(0.))
        .child(dynamic(move || {
            let (rows, isolated, _) = snapshot.get();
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
                list = list.child(part_row_view(w, r, grouped));
            }
            list
        }));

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
            .child(filter_bar)
            .child(list_body),
    ));

    view()
        .absolute()
        .right(px(12.))
        .top(px(10.))
        .w(px(PANEL_WIDTH))
        .max_h(move || px(snapshot.get().2))
        .pointer_events(PointerEvents::Auto)
        .child(card)
}

fn part_row_view(w: Window, row: FocusPartRow, indented: bool) -> View {
    let t = w.colors();
    let FocusPartRow {
        id,
        title,
        selected,
        hidden,
        isolated,
        ..
    } = row;
    let select_name = format!("focus:parts:row:{id}");
    let select_params = json!({"entity": id, "additive": false});
    let select_run_params = select_params.clone();
    let select_parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{select_name}"),
        title.clone(),
        move || w.run("select.entity", select_run_params.clone()),
    ));
    let select_btn = named(
        w,
        select_name,
        Some("select.entity".into()),
        Some(select_params),
        select_parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .flex_1()
                .min_w_0()
                .h_full()
                .pl(px(if indented { 16. } else { 8. }))
                .pr(px(4.))
                .cursor(Cursor::Pointer)
                .child(
                    text(title)
                        .truncate()
                        .min_w_0()
                        .text_size(px(t.text_caption))
                        .font_weight(if selected {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(move || {
                            if hidden {
                                crate::theme::nsh::muted_foreground()
                            } else if selected {
                                crate::theme::nsh::accent_ink()
                            } else {
                                crate::theme::nsh::foreground()
                            }
                        }),
                ),
        ),
    );

    let vis_name = format!("focus:parts:vis:{id}");
    let vis_params = json!({"id": id, "hidden": !hidden});
    let vis_run_params = vis_params.clone();
    let vis_label = if hidden { "Show part" } else { "Hide part" };
    let vis_parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{vis_name}"),
        vis_label,
        move || w.run("doc.set_hidden", vis_run_params.clone()),
    ));
    let vis_icon = if hidden {
        crate::icons::FocusIcon::EyeOff
    } else {
        crate::icons::FocusIcon::Eye
    };
    let vis_btn = named(
        w,
        vis_name,
        Some("doc.set_hidden".into()),
        Some(vis_params),
        vis_parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(22.))
                .h(px(22.))
                .flex_shrink_0()
                .cursor(Cursor::Pointer)
                .opacity(if hidden { 0.9_f32 } else { 0.55_f32 })
                .hover(|v| v.opacity(1.0_f32).bg(crate::theme::nsh::secondary))
                .child(focus_icon(
                    vis_icon,
                    if hidden { t.muted } else { t.dim },
                    12.,
                )),
        ),
    );

    let iso_name = format!("focus:parts:iso:{id}");
    let (iso_cmd, iso_params, iso_label) = if isolated {
        ("ui.unisolate", json!({}), "Unisolate part")
    } else {
        ("ui.isolate", json!({"id": id}), "Isolate part")
    };
    let iso_run_params = iso_params.clone();
    let iso_parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{iso_name}"),
        iso_label,
        move || w.run(iso_cmd, iso_run_params.clone()),
    ));
    let iso_btn = named(
        w,
        iso_name,
        Some(iso_cmd.into()),
        Some(iso_params),
        iso_parts.bind_trigger(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(22.))
                .h(px(22.))
                .flex_shrink_0()
                .cursor(Cursor::Pointer)
                .bg(move || {
                    if isolated {
                        crate::theme::nsh::accent_soft()
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                })
                .opacity(if isolated { 1.0_f32 } else { 0.55_f32 })
                .hover(move |v| {
                    if isolated {
                        v.opacity(1.0_f32).bg(crate::theme::nsh::accent_soft)
                    } else {
                        v.opacity(1.0_f32).bg(crate::theme::nsh::secondary)
                    }
                })
                .child(focus_icon(
                    crate::icons::FocusIcon::Isolate,
                    if isolated { t.accent_ink } else { t.dim },
                    12.,
                )),
        ),
    );

    view()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(26.))
        .pr(px(4.))
        .border_l(px(2.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .style_when(selected, |v| {
            v.border_l(px(2.))
                .border_color(crate::theme::nsh::accent)
                .bg(crate::theme::nsh::accent_soft)
        })
        .hover(move |v| {
            if selected {
                v.bg(crate::theme::nsh::accent_soft)
            } else {
                v.bg(crate::theme::nsh::secondary)
            }
        })
        .child(select_btn)
        .child(vis_btn)
        .child(iso_btn)
}

/// Top-right floating `260px` Swiss `History` card in Focus mode.
pub(super) fn history_card(w: Window) -> View {
    let popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.focus:history_card",
        "History",
        move || w.read(Workbench::focus_history_open),
        move |next| {
            w.workbench_event(|s| {
                s.workspace.focus_history = next;
                Ok(())
            });
        },
    ));
    let snapshot = computed(move || {
        w.changed.get();
        w.read(|s| {
            let max_h = (s.session().view().viewport().height * 0.65).clamp(240.0, 560.0);
            let (rollback, total, steps) = collect_history(s);
            (rollback, total, steps, max_h)
        })
    });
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
                    text(move || {
                        let (rb, total, _, _) = snapshot.get();
                        format!("{rb}/{total}")
                    })
                    .font_family("monospace")
                    .tabular_nums()
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(close_btn),
        );

    let list_body = scroll()
        .max_h(move || px((snapshot.get().3 - 40.0).max(160.0)))
        .min_h(px(0.))
        .child(dynamic(move || {
            let (rollback, total, steps, _) = snapshot.get();
            let mut list = view().flex().flex_col();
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

            let vdiv = || view().w(px(1.)).h(px(12.)).bg(crate::theme::nsh::border);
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
        }));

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
            .child(list_body),
    ));

    view()
        .absolute()
        .right(px(12.))
        .top(px(10.))
        .w(px(PANEL_WIDTH))
        .max_h(move || px(snapshot.get().3))
        .pointer_events(PointerEvents::Auto)
        .child(card)
}

fn history_step_row(w: Window, display_idx: usize, step: FocusHistoryStep) -> View {
    let t = w.colors();
    let FocusHistoryStep {
        raw_idx,
        title,
        selected,
        rolled_back,
        is_head,
        ..
    } = step;
    let target_rollback = raw_idx + 1;
    let name = format!("focus:history:step:{raw_idx}");
    let params = json!({"index": target_rollback});
    let run_params = params.clone();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        title.clone(),
        move || w.run("doc.rollback", run_params.clone()),
    ));
    let active = is_head || (selected && !rolled_back);
    let mut row = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .w_full()
        .h(px(26.))
        .px(px(10.))
        .border_l(px(2.))
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .cursor(Cursor::Pointer)
        .opacity(if rolled_back { 0.48_f32 } else { 1.0_f32 })
        .style_when(active, |v| {
            v.border_l(px(2.))
                .border_color(crate::theme::nsh::accent)
                .bg(crate::theme::nsh::accent_soft)
        })
        .hover(move |v| {
            if active {
                v.bg(crate::theme::nsh::accent_soft)
            } else {
                v.bg(crate::theme::nsh::secondary)
            }
        })
        .child(
            text(format!("{:02}", display_idx + 1))
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        )
        .child(
            text(title)
                .truncate()
                .flex_1()
                .min_w_0()
                .text_size(px(t.text_caption))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(move || {
                    if rolled_back {
                        crate::theme::nsh::muted_foreground()
                    } else if active {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    if rolled_back {
        row = row.child(
            text("Rolled back")
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    }
    named(
        w,
        name,
        Some("doc.rollback".into()),
        Some(params),
        parts.bind_trigger(row),
    )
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
    let track_bounds = signal((0.0_f32, 120.0_f32));
    let draft = signal(None::<f64>);
    let current = move || {
        let (value, min, max, _) = state.get();
        draft.get().unwrap_or(value).clamp(min, max)
    };
    let fraction = move || {
        let (_, min, max, _) = state.get();
        let span = (max - min).max(1e-6);
        ((current() - min) / span).clamp(0.0, 1.0) as f32
    };
    let snap = move |frac: f64| -> f64 {
        let (_, min, max, step) = state.get_untracked();
        let span = (max - min).max(1e-6);
        let raw = min + span * frac.clamp(0.0, 1.0);
        if step > 0.0 {
            (min + ((raw - min) / step).round() * step).clamp(min, max)
        } else {
            raw.clamp(min, max)
        }
    };

    let (_, init_min, init_max, init_step) = state.get_untracked();
    let parts = use_number_field_parts(
        RangePartsConfig::new(format!("cadio.{name}"), label, current, on_commit.clone())
            .bounds(init_min, init_max, init_step),
    );
    let thumb_size = 8.0_f32;
    let on_grant = on_commit.clone();
    let on_move = on_commit;
    let track = view()
        .relative()
        .w(px(120.))
        .h(px(18.))
        .flex()
        .flex_row()
        .items_center()
        .cursor(Cursor::Pointer)
        .on_layout(move |b: &Bounds<Points>| {
            if b.size.width.0 > 1.0 {
                track_bounds.set((b.origin.x.0, b.size.width.0));
            }
        })
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |e: &ResponderEvent| {
            let (_, width) = track_bounds.get_untracked();
            let next = snap(f64::from((e.location.x.0 / width.max(1.0)).clamp(0.0, 1.0)));
            draft.set(Some(next));
            let _ = on_grant(next);
        })
        .on_responder_move(move |e: &ResponderEvent| {
            let (origin_x, width) = track_bounds.get_untracked();
            let frac = f64::from(((e.page.x.0 - origin_x) / width.max(1.0)).clamp(0.0, 1.0));
            let next = snap(frac);
            draft.set(Some(next));
            let _ = on_move(next);
        })
        .on_responder_release(move |_: &ResponderEvent| {
            draft.set(None);
        })
        .on_responder_terminate(move |_: &ResponderEvent| {
            draft.set(None);
        })
        .child(
            view()
                .w_full()
                .h(px(2.))
                .bg(crate::theme::nsh::border)
                .relative()
                .child(
                    view()
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .bottom(px(0.))
                        .w(move || percentage(fraction()))
                        .pointer_events(PointerEvents::None)
                        .bg(crate::theme::nsh::foreground),
                ),
        )
        .child(
            view()
                .absolute()
                .top(px(5.))
                .left(move || {
                    let (_, width) = track_bounds.get();
                    px((width - thumb_size).max(0.0) * fraction())
                })
                .w(px(thumb_size))
                .h(px(thumb_size))
                .pointer_events(PointerEvents::None)
                .bg(crate::theme::nsh::accent),
        );

    named(w, name.into(), None, None, parts.bind_input(track))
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
