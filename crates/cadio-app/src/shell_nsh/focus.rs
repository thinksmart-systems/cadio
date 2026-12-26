//! Swiss / Orthographic Industrial `Focus | Pro` workspace mode and collapsed-by-default
//! `Parameters` floating card hand-crafted on `nsh-core` and Cadio Kubai tokens.

use super::controls::{Window, named, pane};
use super::focus_param_tabs::{
    add_config_button, configs_body, mates_body, params_tab_strip, params_tab_visibility,
    resolve_params_tab,
};
use super::state::{FocusParamsTab, Workbench};
use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, RangePartsConfig, use_button_parts, use_slider_parts};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(in crate::shell_nsh) use super::focus_sketch::sketch_toolbar;

/// Right-hand `Parameters` floating card width in Focus mode (points).
pub(super) const DRAWER_WIDTH: f32 = 268.0;

/// Render a crisp `16×16` monochrome Focus Mode SVG icon tinted with `color`.
pub(in crate::shell_nsh) fn focus_icon(
    icon: crate::icons::FocusIcon,
    color: crate::theme::Rgba,
    size: f32,
) -> View {
    let markup = icon.markup(color);
    view()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .pointer_events(nsh_core::PointerEvents::None)
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(&markup))
                .w_full()
                .h_full(),
        )
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FocusParamRow {
    pub name: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub unit: String,
    pub is_integer: bool,
    pub line: Option<usize>,
    pub writable: bool,
    pub lock_badge: Option<String>,
}

impl FocusParamRow {
    pub(crate) fn format_value(&self, value: f64) -> String {
        let clean = if value.abs() < 1e-9 { 0.0 } else { value };
        let number = if self.is_integer {
            format!("{}", clean.round() as i64)
        } else if self.unit == "°" {
            format!("{clean:.1}")
        } else {
            format!("{clean:.2}")
        };
        if self.unit.is_empty() {
            number
        } else if self.unit == "°" {
            format!("{number}°")
        } else {
            format!("{number} {}", self.unit)
        }
    }
}

fn default_param_bounds(unit: &str, value: f64) -> (f64, f64) {
    if unit == "°" {
        (0.0, 360.0)
    } else if value >= 0.0 {
        (0.0, (value * 2.0).max(100.0))
    } else {
        (value - 50.0, value + 50.0)
    }
}

fn step_for_range(min: f64, max: f64, is_integer: bool, unit: &str) -> f64 {
    if is_integer {
        return 1.0;
    }
    let span = (max - min).abs();
    if unit == "°" {
        0.5
    } else if span <= 2.0 {
        0.01
    } else if span <= 50.0 {
        0.1
    } else {
        0.5
    }
}

fn live_focus_param_value(session: &crate::session::Session, name: &str, fallback: f64) -> f64 {
    session
        .evaluated_parameters()
        .get(name)
        .copied()
        .or_else(|| {
            session
                .parameters()
                .get(name)
                .and_then(|s| s.trim().parse::<f64>().ok())
        })
        .or_else(|| {
            session
                .declared_params()
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.value)
        })
        .filter(|v| v.is_finite())
        .unwrap_or(fallback)
}

fn collect_declared_focus_parameters(session: &crate::session::Session) -> Vec<FocusParamRow> {
    let declared = session.declared_params();
    if declared.is_empty() {
        return Vec::new();
    }
    let has_source = session.authored_rust_source().is_some();
    let mut ranged = Vec::new();
    let mut unranged = Vec::new();
    for p in declared {
        let live_val = live_focus_param_value(session, &p.name, p.value);
        let (min, max) = p
            .range
            .unwrap_or_else(|| default_param_bounds(&p.unit, live_val));
        let lock_badge = match &p.ownership {
            cadio_design::AstOwnership::FormulaLocked { expr, .. } => Some(format!("= {expr}")),
            cadio_design::AstOwnership::LoopLocked { loop_line, .. } => {
                Some(format!("loop L{loop_line}"))
            }
            _ => None,
        };
        let row = FocusParamRow {
            name: p.name.clone(),
            value: live_val,
            min,
            max,
            step: step_for_range(min, max, p.is_integer, &p.unit),
            unit: p.unit.clone(),
            is_integer: p.is_integer,
            line: has_source.then_some(p.line),
            writable: p.ownership.is_writable(),
            lock_badge,
        };
        if p.range.is_some() {
            ranged.push(row);
        } else {
            unranged.push(row);
        }
    }
    ranged.extend(unranged);
    ranged
}

/// Primary Focus parameter for the status bar readout.
///
/// Strictly selects from declared `#[param]` parameters so internal non-`#[param]`
/// constants (e.g. `CRANK_THROW`) never leak into the Focus status strip.
pub(crate) fn primary_focus_parameter(session: &crate::session::Session) -> Option<FocusParamRow> {
    collect_declared_focus_parameters(session)
        .into_iter()
        .next()
}

/// Collect the Focus `PARAMETERS` drawer rows from the active session.
///
/// Prefers declared `#[param(range = ...)]` constants from Rust DSL source (preserving source
/// order and lock badges), and falls back to finite numeric document parameters when no declared
/// `#[param]` constants exist.
pub(crate) fn collect_focus_parameters(session: &crate::session::Session) -> Vec<FocusParamRow> {
    let declared = collect_declared_focus_parameters(session);
    if !declared.is_empty() {
        return declared;
    }

    let mut rows = Vec::new();
    for (name, expr) in session.parameters() {
        let Ok(value) = expr.trim().parse::<f64>() else {
            continue;
        };
        if !value.is_finite() {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let unit = if lower.ends_with("_deg")
            || lower.ends_with("deg")
            || lower.ends_with("_angle")
            || lower.ends_with("angle")
        {
            "°"
        } else if lower.ends_with("_mm") {
            "mm"
        } else {
            ""
        };
        let (min, max) = default_param_bounds(unit, value);
        rows.push(FocusParamRow {
            name: name.clone(),
            value,
            min,
            max,
            step: step_for_range(min, max, false, unit),
            unit: unit.to_owned(),
            is_integer: false,
            line: None,
            writable: true,
            lock_badge: None,
        });
    }
    rows
}

pub(crate) fn source_sync_label(session: &crate::session::Session) -> Option<String> {
    session.authored_rust_source()?;
    if let Some(path) = session.path() {
        let path = std::path::Path::new(path);
        if let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            if name.ends_with(".rs") {
                return Some(name.to_owned());
            }
            if let Some(stem) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(format!("{stem}.rs"));
            }
        }
    }
    let raw = super::controls::display_document_name(session);
    let stem = raw.trim();
    let stem = if stem.is_empty() { "design" } else { stem };
    if stem.ends_with(".rs") {
        Some(stem.to_owned())
    } else {
        Some(format!("{stem}.rs"))
    }
}

/// Top-bar `Focus | Pro` Swiss recessed Segmented Switch (`24px` tall, `0px` corners,
/// `1px` hairline track, crisp `card` / `secondary` active segment — zero orange underline).
pub(super) fn mode_switch(w: Window, compact: bool) -> View {
    let state = computed(move || {
        w.changed.get();
        w.read(|s| (s.focus_mode(), s.dark))
    });
    view()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .child(dynamic(move || {
            let (is_focus, dark) = state.get();
            let width = if compact { 44. } else { 50. };
            view()
                .flex()
                .flex_row()
                .items_center()
                .h(px(26.))
                .p(px(2.))
                .bg(crate::theme::nsh::muted)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .window_drag(false)
                .flex_shrink_0()
                .child(mode_tab(
                    w,
                    "workspace:focus",
                    "Focus",
                    is_focus,
                    dark,
                    width,
                ))
                .child(mode_tab(w, "workspace:pro", "Pro", !is_focus, dark, width))
        }))
}

fn mode_tab(
    w: Window,
    name: &'static str,
    label: &'static str,
    selected: bool,
    dark: bool,
    width: f32,
) -> View {
    let t = w.colors();
    let params = json!({"name": name});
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
    let bg_color = if !selected {
        crate::theme::nsh::muted()
    } else if dark {
        crate::theme::nsh::secondary()
    } else {
        crate::theme::nsh::card()
    };
    let fg_color = if selected {
        crate::theme::nsh::foreground()
    } else {
        crate::theme::nsh::dim()
    };
    let item = view()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(px(22.))
        .min_w(px(width))
        .px(px(9.))
        .window_drag(false)
        .cursor(Cursor::Pointer)
        .bg(bg_color)
        .child(
            view().pointer_events(nsh_core::PointerEvents::None).child(
                text(label)
                    .text_size(px(t.text_caption))
                    .font_weight(if selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(fg_color),
            ),
        );
    named(
        w,
        name.into(),
        Some("system.press".into()),
        Some(params),
        parts.bind_trigger(item),
    )
}

/// Top-right quiet borderless Title Case `Parameters` toggle in Focus mode.
pub(super) fn parameters_toggle(w: Window) -> View {
    let t = w.colors();
    let open = computed(move || {
        w.changed.get();
        w.read(Workbench::focus_parameters_open)
    });
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.workspace:parameters",
        "Parameters",
        move || {
            w.workbench_event(|s| {
                s.workspace_action("workspace:parameters");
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
            view().pointer_events(nsh_core::PointerEvents::None).child(
                text("Parameters")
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
        "workspace:parameters".into(),
        Some("system.press".into()),
        Some(json!({"name": "workspace:parameters"})),
        parts.bind_trigger(body),
    )
}

/// Top-right floating quiet Swiss `Parameters` instrument card in Focus mode
/// (`268px` wide, whisper-light `1px` border hairline, adaptive `Params | Mates | Configs` tabs).
pub(super) fn parameters_drawer(w: Window) -> View {
    let header_meta = computed(move || {
        w.changed.get();
        w.read(|s| {
            let session = s.session();
            let max_h = (session.view().viewport().height * 0.65).clamp(240.0, 560.0);
            let (has_mates, has_configs) = params_tab_visibility(s);
            let active_tab = resolve_params_tab(s.focus_params_tab(), has_mates, has_configs);
            (
                source_sync_label(session),
                max_h,
                has_mates,
                has_configs,
                active_tab,
            )
        })
    });
    let max_h = computed(move || header_meta.get().1);
    let rows_memo = computed(move || {
        w.changed.get();
        w.read(|s| collect_focus_parameters(s.session()))
    });
    let row_keys = computed(move || {
        w.changed.get();
        let tab = w.read(Workbench::active_tab_id);
        let keys: Vec<(String, bool, bool, bool, Option<String>)> = rows_memo
            .get()
            .into_iter()
            .map(|r| {
                (
                    r.name,
                    r.is_integer,
                    r.writable,
                    r.line.is_some(),
                    r.lock_badge,
                )
            })
            .collect();
        (tab, keys)
    });

    let t = w.colors();
    let close_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:parameters:close",
        "Close parameters",
        move || {
            w.workbench_event(|s| {
                s.workspace_action("workspace:parameters");
                Ok(())
            });
            Ok(())
        },
    ));
    let close_btn = named(
        w,
        "focus:parameters:close".into(),
        Some("system.press".into()),
        Some(json!({"name": "focus:parameters:close"})),
        close_parts.bind_trigger(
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
    );

    let card_header = view()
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
            text("Parameters")
                .flex_shrink_0()
                .text_size(px(t.text_body))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(crate::theme::nsh::foreground),
        )
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .flex_1()
                .gap(px(6.))
                .min_w_0()
                .child(
                    text(move || header_meta.get().0.unwrap_or_default())
                        .truncate()
                        .min_w_0()
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(dynamic(move || {
                    let (_, _, has_mates, has_configs, _) = header_meta.get();
                    if !has_mates && !has_configs {
                        add_config_button(w, true)
                    } else {
                        view()
                    }
                }))
                .child(close_btn),
        );

    let adaptive_tabs = dynamic(move || {
        let (_, _, has_mates, has_configs, active_tab) = header_meta.get();
        if has_mates || has_configs {
            params_tab_strip(w, active_tab, has_mates, has_configs)
        } else {
            view()
        }
    });

    let tab_body = dynamic(move || match header_meta.get().4 {
        FocusParamsTab::Params => view().flex().flex_col().w_full().min_w_0().child(
            scroll()
                .max_h(move || {
                    let (_, h, has_mates, has_configs, _) = header_meta.get();
                    let chrome = if has_mates || has_configs { 68.0 } else { 40.0 };
                    px((h - chrome).max(160.0))
                })
                .min_h(px(0.))
                .child(dynamic(move || {
                    let (_, keys) = row_keys.get();
                    let mut list = view().flex().flex_col();
                    if keys.is_empty() {
                        return list.child(
                            view().px(px(12.)).py(px(10.)).child(
                                text("No declared #[param] parameters in this document.")
                                    .text_size(px(t.text_caption))
                                    .text_color(crate::theme::nsh::dim),
                            ),
                        );
                    }
                    let initial_rows = rows_memo.get_untracked();
                    let count = keys.len();
                    for (idx, (name, _, _, _, _)) in keys.into_iter().enumerate() {
                        if let Some(row) = initial_rows.iter().find(|r| r.name == name).cloned() {
                            list = list.child(parameter_row(
                                w,
                                rows_memo,
                                row,
                                idx == 0,
                                idx + 1 == count,
                            ));
                        }
                    }
                    list
                })),
        ),
        FocusParamsTab::Mates => mates_body(w, max_h),
        FocusParamsTab::Configs => configs_body(w, max_h),
    });

    view()
        .absolute()
        .right(px(12.))
        .top(px(10.))
        .w(px(DRAWER_WIDTH))
        .max_h(move || px(header_meta.get().1))
        .pointer_events(nsh_core::PointerEvents::Auto)
        .child(pane(
            w,
            "focus:parameters_drawer",
            view()
                .flex()
                .flex_col()
                .w_full()
                .bg(crate::theme::nsh::card)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(card_header)
                .child(adaptive_tabs)
                .child(tab_body),
        ))
}

/// Fillet overflow/chordal mode buttons shared by the Inspector and Focus Task Card Options.
pub(super) fn fillet_mode_buttons(w: Window) -> View {
    let fillet = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.task
                .as_ref()
                .filter(|task| task.command == "doc.fillet")
                .map(|task| task.params.clone())
        })
    });
    view().child(dynamic(move || {
        let Some(base) = fillet.get() else {
            return view();
        };
        let mut chordal = base.clone();
        chordal["radius"] = json!(0);
        chordal["chordal_width"] = json!(1.0);
        if let Some(map) = chordal.as_object_mut() {
            map.remove("overflow_mode");
        }
        let mut trim = base;
        if let Some(map) = trim.as_object_mut() {
            map.remove("chordal_width");
        }
        trim["overflow_mode"] = json!("trim_at_keep_edge");
        if trim["radius"].as_f64().unwrap_or(0.) <= 0. {
            trim["radius"] = json!(1.);
        }
        view()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .child(super::controls::button(
                w,
                "task:fillet:mode:chordal",
                "Chordal",
                "ui.task",
                json!({"command":"doc.fillet","params":chordal}),
            ))
            .child(super::controls::button(
                w,
                "task:fillet:mode:trim_at_keep_edge",
                "Trim at keep edge",
                "ui.task",
                json!({"command":"doc.fillet","params":trim}),
            ))
    }))
}

/// Top-right floating `264px` Swiss Task Card for active Focus Mode operations
/// (`Extrude`, `Offset`, `Fillet`, `Chamfer`, `Shell`, `Measure`, etc.).
pub(super) fn task_card(w: Window) -> View {
    let t = w.colors();
    let card_h = computed(move || {
        w.changed.get();
        w.read(|s| (s.session().view().viewport().height * 0.45).clamp(250.0, 400.0))
    });
    let close_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.focus:task_card:close",
        "Close tool card",
        move || {
            let measure_only = w.read(|s| {
                s.task.is_none()
                    && s.typed.active().is_none()
                    && s.session().pending().is_none()
                    && s.panels().measure
            });
            if measure_only {
                w.run("ui.toggle_measure", json!({}))
            } else {
                w.run("ui.escape", json!({}))
            }
        },
    ));
    let close_btn = named(
        w,
        "focus:task_card:close".into(),
        Some("ui.escape".into()),
        Some(json!({})),
        close_parts.bind_trigger(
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
    );
    let title = computed(move || {
        w.changed.get();
        w.read(|s| {
            if let Some(task) = &s.task {
                match task.command.as_str() {
                    "doc.create_body" => "Box".to_owned(),
                    "doc.create_cylinder" => "Cylinder".to_owned(),
                    "doc.import_step" => "Import STEP".to_owned(),
                    "doc.fillet" => "Fillet".to_owned(),
                    "doc.fillet_variable" => "Variable fillet".to_owned(),
                    "doc.shell" => "Shell".to_owned(),
                    "doc.boolean" => "Combine".to_owned(),
                    other => s
                        .registry
                        .get(other)
                        .map_or(
                            other,
                            |c| if c.short.is_empty() { c.label } else { c.short },
                        )
                        .to_owned(),
                }
            } else if let Some((cmd, _)) = s.typed.active() {
                match cmd {
                    "ui.begin_push_pull" => "Push / Pull".to_owned(),
                    "ui.begin_chamfer" => "Chamfer".to_owned(),
                    "ui.begin_draft" => "Draft".to_owned(),
                    "ui.begin_mirror" => "Mirror".to_owned(),
                    "ui.begin_pattern" => "Pattern".to_owned(),
                    "ui.begin_loft" => "Loft".to_owned(),
                    "ui.mate_wizard" => "Mate".to_owned(),
                    _ => "Tool".to_owned(),
                }
            } else if s.panels().measure {
                "Measure".to_owned()
            } else {
                "Tool".to_owned()
            }
        })
    });
    view()
        .absolute()
        .right(px(12.))
        .top(px(10.))
        .w(px(264.))
        .h(move || px(card_h.get()))
        .pointer_events(nsh_core::PointerEvents::Auto)
        .child(pane(
            w,
            "focus:task_card",
            view()
                .flex()
                .flex_col()
                .w_full()
                .h_full()
                .bg(crate::theme::nsh::card)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .px(px(12.))
                        .py(px(8.))
                        .border_b(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .child(
                            text(move || title.get())
                                .text_size(px(t.text_body))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(crate::theme::nsh::foreground),
                        )
                        .child(close_btn),
                )
                .child(
                    super::controls::properties(w)
                        .w_full()
                        .flex_1()
                        .min_h(px(0.)),
                ),
        ))
}

fn parameter_row(
    w: Window,
    rows_memo: Memo<Vec<FocusParamRow>>,
    row: FocusParamRow,
    featured: bool,
    is_last: bool,
) -> View {
    let t = w.colors();
    let key = format!("focus:param:{}", row.name);
    let initial_val = row.value;
    let writable = row.writable;
    let is_integer = row.is_integer;
    let fallback_row = stored(row.clone());
    let live_row = computed({
        let name = row.name.clone();
        move || {
            rows_memo
                .get()
                .into_iter()
                .find(|r| r.name == name)
                .unwrap_or_else(|| fallback_row.with(|r| r.clone()))
        }
    });

    let used_fast_path = Arc::new(AtomicBool::new(false));
    let get_name = row.name.clone();
    let preview_name = row.name.clone();
    let commit_name = row.name.clone();
    let cancel_name = row.name.clone();
    let used_fast_preview = Arc::clone(&used_fast_path);
    let used_fast_commit = Arc::clone(&used_fast_path);
    let used_fast_cancel = Arc::clone(&used_fast_path);

    let slider = use_slider_parts(
        RangePartsConfig::new(
            format!("cadio.{key}"),
            row.name.clone(),
            move || {
                let _ = w.changed.try_get();
                w.read(|wb| live_focus_param_value(wb.session(), &get_name, initial_val))
            },
            |_| Ok(()),
        )
        .bounds(row.min, row.max, row.step)
        .bounds_fn(move || {
            let r = live_row.get();
            (r.min, r.max, r.step)
        })
        .fine_step_multiplier(if is_integer { 1.0 } else { 0.1 })
        .disabled_fn(move || !writable)
        .on_preview(move |next| {
            if !writable {
                return Err("parameter is read-only".into());
            }
            let mut fast = false;
            let mut err_out = None;
            w.viewport_event(|wb| {
                match wb
                    .session_mut()
                    .try_set_focus_parameter_preview(&preview_name, next)
                {
                    Ok(applied) => {
                        if applied {
                            fast = true;
                            wb.finish_fast_motion_edit(false);
                        }
                        Ok(())
                    }
                    Err(msg) => {
                        err_out = Some(msg.clone());
                        Err(crate::session::CommandError::Refused(msg))
                    }
                }
            });
            if let Some(msg) = err_out {
                return Err(msg);
            }
            if fast {
                used_fast_preview.store(true, Ordering::Release);
            }
            Ok(())
        })
        .on_commit_change(move |prev, next| {
            if !writable {
                return Err("parameter is read-only".into());
            }
            let fast = used_fast_commit.swap(false, Ordering::AcqRel);
            let mut committed = false;
            let mut err_out = None;
            w.workbench_event(|wb| {
                if let Err(err) = wb.commit_focus_parameter(&commit_name, prev, next, fast) {
                    err_out = Some(err.to_string());
                    return Err(err);
                }
                committed = true;
                Ok(())
            });
            match err_out {
                Some(msg) => Err(msg),
                None if committed => Ok(()),
                None => Err("parameter edit did not run".into()),
            }
        })
        .on_cancel(move |origin| {
            // `SliderParts::cancel_drag` invokes `on_preview(origin)` before `on_cancel`
            // whenever a preview diverged; clear the fast-path flag and ensure the viewport
            // pose is settled at `origin` without leaving stale drag state behind.
            if used_fast_cancel.swap(false, Ordering::AcqRel) {
                w.viewport_event(|wb| {
                    let current = live_focus_param_value(wb.session(), &cancel_name, origin);
                    if (current - origin).abs() > 1e-9 {
                        let _ = wb
                            .session_mut()
                            .try_set_focus_parameter_preview(&cancel_name, origin);
                        wb.finish_fast_motion_edit(false);
                    }
                    Ok(())
                });
            }
        }),
    )
    .with_test_id(format!("{key}:slider"));

    let mut header = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.))
                .min_w_0()
                .child(
                    text(row.name.clone())
                        .truncate()
                        .font_family("monospace")
                        .text_size(px(t.text_caption))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(crate::theme::nsh::dim),
                )
                .child(if row.line.is_some() {
                    text(move || {
                        live_row
                            .get()
                            .line
                            .map(|l| format!("L{l}"))
                            .unwrap_or_default()
                    })
                    .font_family("monospace")
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::muted_foreground)
                } else {
                    text("").hidden()
                }),
        );
    if !featured {
        let slider_val = slider.clone();
        header = header.child(
            text(move || live_row.get().format_value(slider_val.display_value()))
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || {
                    if writable {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::dim()
                    }
                }),
        );
    }

    let mut body = view()
        .flex()
        .flex_col()
        .gap(px(if featured { 6. } else { 5. }))
        .px(px(12.))
        .py(px(10.))
        .style_when(!is_last, |v| {
            v.border_b(px(1.)).border_color(crate::theme::nsh::border)
        })
        .child(header);

    if featured {
        let slider_val = slider.clone();
        body = body.child(
            text(move || live_row.get().format_value(slider_val.display_value()))
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(crate::theme::type_scale::PARAM_HERO))
                .font_weight(FontWeight::BOLD)
                .text_color(move || {
                    if writable {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::dim()
                    }
                }),
        );
    }

    if let Some(badge) = &row.lock_badge {
        body = body.child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(
                    view()
                        .px(px(5.))
                        .py(px(2.))
                        .bg(crate::theme::nsh::secondary)
                        .child(
                            text(badge.clone())
                                .font_family("monospace")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::dim),
                        ),
                )
                .child(
                    text("Read-only")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                ),
        );
    }

    // Swiss hairline slider track (`2px` hairline rail + foreground fill + crisp `10x10` vermilion thumb, zero black border).
    let thumb_size = 10.0_f32;
    let slider_fill = slider.clone();
    let slider_thumb = slider.clone();
    let thumb = slider.bind_thumb(
        view()
            .test_id(&format!("{key}:thumb"))
            .absolute()
            .top(px(4.))
            .left(move || {
                let width = slider_thumb.track_extent() as f32;
                let usable = (width - thumb_size).max(0.0);
                px(usable * slider_thumb.fraction() as f32)
            })
            .w(px(thumb_size))
            .h(px(thumb_size))
            .style_when(writable, |v| v.cursor(Cursor::Pointer))
            .bg(move || {
                if writable {
                    crate::theme::nsh::accent()
                } else {
                    crate::theme::nsh::muted_foreground()
                }
            }),
    );
    let slider_area = slider.bind_track(
        view()
            .test_id(&format!("{key}:slider"))
            .relative()
            .w_full()
            .h(px(18.))
            .flex()
            .flex_row()
            .items_center()
            .style_when(writable, |v| v.cursor(Cursor::Pointer))
            .child(
                view()
                    .w_full()
                    .h(px(2.))
                    .bg(crate::theme::nsh::border)
                    .relative()
                    .pointer_events(nsh_core::PointerEvents::None)
                    .child(
                        view()
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .bottom(px(0.))
                            .w(move || percentage(slider_fill.fraction() as f32))
                            .pointer_events(nsh_core::PointerEvents::None)
                            .bg(move || {
                                if writable {
                                    crate::theme::nsh::foreground()
                                } else {
                                    crate::theme::nsh::muted_foreground()
                                }
                            }),
                    ),
            )
            .child(thumb),
    );

    let bounds_row = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            text(move || {
                let r = live_row.get();
                r.format_value(r.min)
            })
            .font_family("monospace")
            .tabular_nums()
            .text_size(px(t.text_micro))
            .text_color(crate::theme::nsh::muted_foreground),
        )
        .child(
            text(move || {
                let r = live_row.get();
                r.format_value(r.max)
            })
            .font_family("monospace")
            .tabular_nums()
            .text_size(px(t.text_micro))
            .text_color(crate::theme::nsh::muted_foreground),
        );

    pane(w, key, body.child(slider_area).child(bounds_row))
}
