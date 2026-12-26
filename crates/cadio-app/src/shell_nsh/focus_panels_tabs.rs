//! Integrated Focus Mode Swiss tabs for `Parts` (`Parts | BOM | Check`) and `History`
//! (`Timeline | Diff | Agent`).
//!
//! Keeps `focus_panels.rs` concise while dissolving the former Pro `Inspector`, `BOM`, `Diff`,
//! and `Agent Journal` drawers into single-home Swiss floating cards with zero double headers,
//! zero pink pills, and zero mixed ALL-CAPS styling.

mod history;
pub(super) use history::{
    collect_history, history_agent_body, history_diff_body, history_step_row,
};

use nsh_core::{PointerEvents, prelude::*};
use nsh_ui_sdk::{
    ButtonPartsConfig, TablePartsConfig, TableRowMeta, use_button_parts, use_table_parts,
};
use serde_json::json;

use super::controls::{Window, named, pane};
use super::focus_panels::clean_name;
use super::state::{FocusHistoryTab, FocusPartsTab};

/// One item in a Swiss hairline segmented underline tab strip.
pub(super) struct SwissTabItem {
    pub handle: &'static str,
    pub label: &'static str,
    pub active: bool,
    pub badge: Option<String>,
}

/// Shared crisp `28px` Swiss underline tab strip used across `Parts`, `History`, and `Parameters`.
pub(super) fn swiss_tab_strip(
    w: Window,
    items: Vec<SwissTabItem>,
    trailing: Option<View>,
    on_select: impl Fn(&'static str) + Copy + Send + Sync + 'static,
) -> View {
    let t = w.colors();
    let mut tabs = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.))
        .flex_1()
        .min_w_0();

    for item in items {
        let handle = item.handle;
        let active = item.active;
        let parts = use_button_parts(ButtonPartsConfig::new(
            format!("cadio.{handle}"),
            item.label,
            move || {
                on_select(handle);
                Ok(())
            },
        ));
        let mut label_row = view()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .pointer_events(PointerEvents::None)
            .child(
                text(item.label)
                    .text_size(px(t.text_caption))
                    .font_weight(if active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(move || {
                        if active {
                            crate::theme::nsh::foreground()
                        } else {
                            crate::theme::nsh::muted_foreground()
                        }
                    }),
            );
        if let Some(badge) = item.badge {
            label_row = label_row.child(
                text(badge)
                    .font_family("monospace")
                    .tabular_nums()
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::muted_foreground),
            );
        }
        let trigger = view()
            .flex()
            .flex_col()
            .justify_between()
            .items_center()
            .h(px(28.))
            .px(px(8.))
            .flex_shrink_0()
            .cursor(Cursor::Pointer)
            .bg(AdaptiveColor::TRANSPARENT)
            .hover(|v| v.bg(crate::theme::nsh::secondary))
            .child(view().h(px(2.)))
            .child(label_row)
            .child(view().w_full().h(px(2.)).bg(move || {
                if active {
                    crate::theme::nsh::accent()
                } else {
                    AdaptiveColor::TRANSPARENT
                }
            }));
        tabs = tabs.child(named(
            w,
            handle.to_owned(),
            Some("system.press".into()),
            Some(json!({"name": handle})),
            parts.bind_trigger(trigger),
        ));
    }

    let mut strip = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(28.))
        .px(px(6.))
        .gap(px(4.))
        .flex_shrink_0()
        .bg(crate::theme::nsh::card)
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(tabs);
    if let Some(trailing) = trailing {
        strip = strip.child(trailing);
    }
    strip
}

/// `Parts | BOM | Check` segmented tab strip inside the Focus `Parts` floating card.
pub(super) fn parts_tab_strip(
    w: Window,
    active: FocusPartsTab,
    on_switch: impl Fn(FocusPartsTab) + Copy + Send + Sync + 'static,
) -> View {
    swiss_tab_strip(
        w,
        vec![
            SwissTabItem {
                handle: "focus:parts:tab:parts",
                label: "Parts",
                active: active == FocusPartsTab::Parts,
                badge: None,
            },
            SwissTabItem {
                handle: "focus:parts:tab:bom",
                label: "BOM",
                active: active == FocusPartsTab::Bom,
                badge: None,
            },
            SwissTabItem {
                handle: "focus:parts:tab:check",
                label: "Check",
                active: active == FocusPartsTab::Check,
                badge: None,
            },
        ],
        None,
        move |handle| {
            let next = match handle {
                "focus:parts:tab:bom" => FocusPartsTab::Bom,
                "focus:parts:tab:check" => FocusPartsTab::Check,
                _ => FocusPartsTab::Parts,
            };
            on_switch(next);
            w.workbench_event(|s| {
                s.workspace_action(handle);
                Ok(())
            });
        },
    )
}

/// `Timeline | Diff | Agent` segmented tab strip inside the Focus `History` floating card.
pub(super) fn history_tab_strip(w: Window, active: FocusHistoryTab) -> View {
    swiss_tab_strip(
        w,
        vec![
            SwissTabItem {
                handle: "focus:history:tab:timeline",
                label: "Timeline",
                active: active == FocusHistoryTab::Timeline,
                badge: None,
            },
            SwissTabItem {
                handle: "focus:history:tab:diff",
                label: "Diff",
                active: active == FocusHistoryTab::Diff,
                badge: None,
            },
            SwissTabItem {
                handle: "focus:history:tab:agent",
                label: "Agent",
                active: active == FocusHistoryTab::Agent,
                badge: None,
            },
        ],
        None,
        move |handle| {
            w.workbench_event(|s| {
                s.workspace_action(handle);
                Ok(())
            });
        },
    )
}

fn format_grouped_number(value: f64, decimals: usize) -> String {
    let mut s = format!("{value:.decimals$}");
    if let Some(dot) = s.find('.') {
        let negative = s.starts_with('-');
        let start = usize::from(negative);
        let mut idx = dot;
        while idx > start + 3 {
            idx -= 3;
            s.insert(idx, ',');
        }
    }
    s
}

/// Clean Swiss BOM view mounted inside the Focus `Parts` card (`BOM` tab).
pub(super) fn parts_bom_body(w: Window, max_h: Memo<f32>) -> View {
    let t = w.colors();
    let rows_memo = computed(move || {
        w.command_context.get();
        w.read(|s| s.session().bom())
    });
    view().flex().flex_col().w_full().min_w_0().child(
        scroll()
            .max_h(move || px((max_h.get() - 68.0).max(160.0)))
            .min_h(px(0.))
            .child(dynamic(move || {
            let rows = rows_memo.get();
            let row_metas: Vec<TableRowMeta> = rows
                .iter()
                .map(|r| {
                    let display = clean_name(&r.name, &r.definition);
                    let vol = r
                        .volume
                        .map_or_else(|| "—".into(), |v| format!("{v:.1} {}³", r.unit));
                    TableRowMeta::new(
                        r.definition.clone(),
                        format!("{display} ×{} · {vol}", r.quantity),
                    )
                })
                .collect();
            let table = use_table_parts(TablePartsConfig::new(
                "cadio.bom:table",
                "Bill of materials",
                row_metas,
            ));

            let mut list = view().flex().flex_col().w_full().min_w_0();
            if rows.is_empty() {
                return pane(
                    w,
                    "bom",
                    table.bind_root(
                        list.child(
                            view()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .px(px(12.))
                                .py(px(12.))
                                .child(
                                    text("No occurrences yet")
                                        .text_size(px(t.text_caption))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(crate::theme::nsh::foreground),
                                )
                                .child(
                                    text("Place assembly occurrences to generate a bill of materials.")
                                        .text_size(px(t.text_micro))
                                        .text_color(crate::theme::nsh::muted_foreground),
                                ),
                        ),
                    ),
                );
            }

            // Crisp Swiss column header.
            list = list.child(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .h(px(22.))
                    .px(px(12.))
                    .bg(crate::theme::nsh::muted)
                    .border_b(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(
                        text("Part")
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(crate::theme::nsh::muted_foreground),
                    )
                    .child(
                        text("Qty · Volume")
                            .font_family("monospace")
                            .text_size(px(t.text_micro))
                            .text_color(crate::theme::nsh::muted_foreground),
                    ),
            );

            let mut total_qty = 0_i64;
            let mut total_volume = 0.0_f64;
            let mut any_volume = false;
            let mut unit_str = String::from("mm");

            for r in rows {
                let display = clean_name(&r.name, &r.definition);
                total_qty += r.quantity;
                unit_str = r.unit.clone();
                if let Some(v) = r.volume {
                    total_volume += v * (r.quantity as f64);
                    any_volume = true;
                }
                let vol_text = r.volume.map_or_else(
                    || "—".into(),
                    |v| format!("{} {}³", format_grouped_number(v, 1), r.unit),
                );
                let qty_text = format!("×{}", r.quantity);
                let multi = r.quantity > 1;
                let row_label = format!("{display} {qty_text} · {vol_text}");
                let row_view = view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .min_w_0()
                    .h(px(28.))
                    .px(px(12.))
                    .gap(px(8.))
                    .border_b(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                    .child(
                        text(display)
                            .truncate()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::foreground),
                    )
                    .child(
                        view()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .flex_shrink_0()
                            .child(
                                text(qty_text)
                                    .font_family("monospace")
                                    .tabular_nums()
                                    .text_size(px(t.text_micro))
                                    .font_weight(if multi {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(move || {
                                        if multi {
                                            crate::theme::nsh::accent_ink()
                                        } else {
                                            crate::theme::nsh::muted_foreground()
                                        }
                                    }),
                            )
                            .child(
                                text(vol_text)
                                    .font_family("monospace")
                                    .tabular_nums()
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::dim),
                            ),
                    );
                list = list.child(pane(
                    w,
                    format!("bom:row:{}", r.definition),
                    table.bind_row(row_view, r.definition, row_label),
                ));
            }

            let total_summary = if any_volume {
                format!(
                    "{total_qty} pcs · {} {unit_str}³",
                    format_grouped_number(total_volume, 1)
                )
            } else {
                format!("{total_qty} pcs")
            };
            list = list.child(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(12.))
                    .py(px(7.))
                    .bg(crate::theme::nsh::muted)
                    .child(
                        text("Total")
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(crate::theme::nsh::dim),
                    )
                    .child(
                        text(total_summary)
                            .font_family("monospace")
                            .tabular_nums()
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(crate::theme::nsh::foreground),
                    ),
            );

            pane(w, "bom", table.bind_root(list))
        })),
    )
}

#[derive(Clone, PartialEq)]
struct CheckReport {
    bodies: usize,
    faces: usize,
    edges: usize,
    vertices: usize,
    volume: Option<f64>,
    area: Option<f64>,
}

#[derive(Clone, PartialEq)]
struct CheckOutcome {
    tab: u64,
    revision: u64,
    rollback: usize,
    ok: bool,
    headline: String,
    details: Vec<String>,
}

fn swiss_outline_button(
    w: Window,
    handle: &'static str,
    label: &'static str,
    on_press: impl Fn() -> Result<(), String> + Send + Sync + 'static,
) -> View {
    let t = w.colors();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{handle}"),
        label,
        on_press,
    ));
    let btn = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_1()
        .h(px(24.))
        .px(px(8.))
        .cursor(Cursor::Pointer)
        .bg(crate::theme::nsh::muted)
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .active(|v| v.bg(crate::theme::nsh::pressed))
        .child(
            text(label)
                .truncate()
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(crate::theme::nsh::foreground),
        );
    named(w, handle.to_owned(), None, None, parts.bind_trigger(btn))
}

fn kv_row(t: crate::theme::Tokens, key: &'static str, value: String) -> View {
    view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(24.))
        .px(px(12.))
        .gap(px(8.))
        .child(
            text(key)
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        )
        .child(
            text(value)
                .truncate()
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::foreground),
        )
}

fn stat_cell(t: crate::theme::Tokens, label: &'static str, value: usize, border_l: bool) -> View {
    let mut cell = view()
        .flex()
        .flex_col()
        .justify_center()
        .flex_1()
        .min_w_0()
        .h(px(36.))
        .px(px(10.))
        .border_color(crate::theme::nsh::border);
    if border_l {
        cell = cell.border_l(px(1.));
    }
    cell.child(
        text(label)
            .text_size(px(t.text_micro))
            .text_color(crate::theme::nsh::muted_foreground),
    )
    .child(
        text(value.to_string())
            .font_family("monospace")
            .tabular_nums()
            .text_size(px(t.text_body))
            .font_weight(FontWeight::MEDIUM)
            .text_color(crate::theme::nsh::foreground),
    )
}

/// Clean Swiss Assembly & Geometry Check view inside the Focus `Parts` card (`Check` tab).
/// Zero pink pills, zero ALL-CAPS headers, zero truncation.
pub(super) fn parts_check_body(w: Window, max_h: Memo<f32>) -> View {
    let t = w.colors();
    let clash_result: Signal<Option<CheckOutcome>> = signal(None);
    let lint_result: Signal<Option<CheckOutcome>> = signal(None);

    let summary = computed(move || {
        w.command_context.get();
        w.read(|s| {
            let doc = s.session();
            let report = crate::session::builtin::report_info(doc)
                .ok()
                .map(|info| CheckReport {
                    bodies: info.bodies,
                    faces: info.faces,
                    edges: info.edges,
                    vertices: info.vertices,
                    volume: info.volume,
                    area: info.area,
                });
            let unit = doc.unit().as_str();
            let open_edges: usize = doc
                .computed_features()
                .iter()
                .filter(|f| !f.suppressed)
                .filter_map(|f| f.body.as_deref())
                .map(crate::session::body_open_edges)
                .sum();
            let heal_target = doc
                .computed_features()
                .iter()
                .find(|f| {
                    !f.suppressed
                        && f.body
                            .as_deref()
                            .is_some_and(|b| crate::session::body_open_edges(b) > 0)
                })
                .map(|f| f.id.clone());
            let imported = s.imported_workspace();
            let has_step_asm = doc.features().iter().any(|f| {
                f.recipe
                    .as_ref()
                    .is_some_and(|r| r.command == "doc.import_assembly")
            });
            let bounds = doc.scene_bounds().map(|b| {
                let sz = b.max - b.min;
                format!("{:.1} × {:.1} × {:.1} {unit}", sz.x, sz.y, sz.z)
            });
            (
                s.active_tab_id(),
                doc.revision(),
                doc.rollback(),
                report,
                unit,
                open_edges,
                heal_target,
                imported,
                has_step_asm,
                bounds,
            )
        })
    });

    view().flex().flex_col().w_full().min_w_0().child(
        scroll()
            .max_h(move || px((max_h.get() - 68.0).max(160.0)))
            .min_h(px(0.))
            .child(dynamic(move || {
                let (
                    tab_id,
                    rev,
                    rb,
                    report,
                    unit,
                    open_edges,
                    heal_target,
                    imported,
                    has_step_asm,
                    bounds,
                ) = summary.get();

                let mut body = view().flex().flex_col().w_full().min_w_0();

                if let Some(info) = report {
                    let vol = info.volume.map_or_else(
                        || "—".into(),
                        |v| format!("{} {unit}³", format_grouped_number(v, 2)),
                    );
                    let area = info.area.map_or_else(
                        || "—".into(),
                        |v| format!("{} {unit}²", format_grouped_number(v, 2)),
                    );
                    body = body
                        .child(
                            view()
                                .flex()
                                .flex_col()
                                .py(px(6.))
                                .child(kv_row(t, "Bodies", info.bodies.to_string()))
                                .child(kv_row(t, "Volume", vol))
                                .child(kv_row(t, "Surface area", area)),
                        )
                        .child(
                            view()
                                .flex()
                                .flex_row()
                                .w_full()
                                .border_t(px(1.))
                                .border_b(px(1.))
                                .border_color(crate::theme::nsh::border)
                                .child(stat_cell(t, "Faces", info.faces, false))
                                .child(stat_cell(t, "Edges", info.edges, true))
                                .child(stat_cell(t, "Vertices", info.vertices, true)),
                        );
                } else {
                    body = body.child(
                        view().px(px(12.)).py(px(10.)).child(
                            text("No solid geometry to inspect.")
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::dim),
                        ),
                    );
                }

                // Topology watertightness / STEP check row.
                let mut topo_row = view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(12.))
                    .py(px(7.))
                    .gap(px(8.))
                    .border_b(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(
                        text("Topology")
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::dim),
                    )
                    .child(
                        text(if open_edges == 0 {
                            "Watertight · 0 open".to_owned()
                        } else {
                            format!(
                                "{open_edges} open edge{}",
                                if open_edges == 1 { "" } else { "s" }
                            )
                        })
                        .font_family("monospace")
                        .tabular_nums()
                        .text_size(px(t.text_micro))
                        .text_color(move || {
                            if open_edges == 0 {
                                crate::theme::nsh::ok()
                            } else {
                                crate::theme::nsh::warning()
                            }
                        }),
                    );
                if let Some(target) = heal_target {
                    let target_for_run = target.clone();
                    topo_row = topo_row.child(swiss_outline_button(
                        w,
                        "focus:parts:check:heal",
                        "Heal",
                        move || w.run("doc.heal", json!({"id": target_for_run})),
                    ));
                }
                body = body.child(topo_row);

                if imported {
                    let mut step_section = view()
                        .flex()
                        .flex_col()
                        .py(px(6.))
                        .border_b(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .child(kv_row(
                            t,
                            "STEP source",
                            if has_step_asm {
                                "STEP assembly".into()
                            } else {
                                "STEP part".into()
                            },
                        ));
                    if let Some(extents) = bounds {
                        step_section = step_section.child(kv_row(t, "Bounds", extents));
                    }
                    body = body.child(step_section);
                }

                // Explicit assembly check controls (never run geometric queries during redraw).
                let run_clash =
                    swiss_outline_button(w, "focus:parts:check:clash", "Interference", move || {
                        let mut outcome = None;
                        w.workbench_event(|s| {
                            let res = s.call("observe.clash", json!({}))?;
                            let count = res.result["clashes"].as_array().map_or(0, Vec::len);
                            let details = res.result["clashes"]
                                .as_array()
                                .map(|pairs| {
                                    pairs
                                        .iter()
                                        .take(4)
                                        .map(|p| {
                                            let a = p["a"].as_str().unwrap_or("?");
                                            let b = p["b"].as_str().unwrap_or("?");
                                            format!("{} ↔ {}", clean_name(a, a), clean_name(b, b))
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            outcome = Some(CheckOutcome {
                                tab: s.active_tab_id(),
                                revision: s.session().revision(),
                                rollback: s.session().rollback(),
                                ok: count == 0,
                                headline: if count == 0 {
                                    "No interference detected".into()
                                } else {
                                    format!(
                                        "{count} interfering pair{}",
                                        if count == 1 { "" } else { "s" }
                                    )
                                },
                                details,
                            });
                            Ok(())
                        });
                        if let Some(res) = outcome {
                            clash_result.set(Some(res));
                        }
                        Ok(())
                    });
                let run_lint =
                    swiss_outline_button(w, "focus:parts:check:lint", "Connectivity", move || {
                        let mut outcome = None;
                        w.workbench_event(|s| {
                            let res = s.call("observe.lint", json!({}))?;
                            let parsed: Option<crate::session::builtin::LintResult> =
                                serde_json::from_value(res.result.clone()).ok();
                            let (ok, headline, details) = match parsed {
                                Some(lint) if lint.clean => {
                                    (true, "All assembly checks passed".into(), Vec::new())
                                }
                                Some(lint) => {
                                    let count = lint.findings.len();
                                    let details = lint
                                        .findings
                                        .into_iter()
                                        .take(5)
                                        .map(|f| f.message)
                                        .collect();
                                    (
                                        false,
                                        format!(
                                            "{count} finding{}",
                                            if count == 1 { "" } else { "s" }
                                        ),
                                        details,
                                    )
                                }
                                None => (true, "Check complete".into(), Vec::new()),
                            };
                            outcome = Some(CheckOutcome {
                                tab: s.active_tab_id(),
                                revision: s.session().revision(),
                                rollback: s.session().rollback(),
                                ok,
                                headline,
                                details,
                            });
                            Ok(())
                        });
                        if let Some(res) = outcome {
                            lint_result.set(Some(res));
                        }
                        Ok(())
                    });

                let mut check_block = view()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .px(px(12.))
                    .py(px(10.))
                    .child(
                        text("Assembly check")
                            .text_size(px(t.text_caption))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(crate::theme::nsh::foreground),
                    )
                    .child(
                        view()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(run_clash)
                            .child(run_lint),
                    );

                let render_outcome =
                    |out: Option<CheckOutcome>, tag: &'static str| -> Option<View> {
                        let out = out
                            .filter(|o| o.tab == tab_id && o.revision == rev && o.rollback == rb)?;
                        let ok = out.ok;
                        let mut box_v = view()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .px(px(8.))
                            .py(px(6.))
                            .bg(crate::theme::nsh::muted)
                            .border(px(1.))
                            .border_color(crate::theme::nsh::border)
                            .child(
                                text(out.headline)
                                    .text_size(px(t.text_caption))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || {
                                        if ok {
                                            crate::theme::nsh::ok()
                                        } else {
                                            crate::theme::nsh::warning()
                                        }
                                    }),
                            );
                        for line in out.details {
                            box_v = box_v.child(
                                text(line)
                                    .truncate()
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::dim),
                            );
                        }
                        Some(pane(w, tag, box_v))
                    };
                if let Some(v) =
                    render_outcome(clash_result.get(), "focus:parts:check:clash_result")
                {
                    check_block = check_block.child(v);
                }
                if let Some(v) = render_outcome(lint_result.get(), "focus:parts:check:lint_result")
                {
                    check_block = check_block.child(v);
                }

                pane(w, "focus:parts:check_panel", body.child(check_block))
            })),
    )
}
