//! Swiss / Orthographic Industrial `Focus | Pro` workspace mode and collapsed-by-default
//! `PARAMETERS` drawer built on `ely-nsh-base 0.3.4` and Cadio Kubai tokens.

use super::controls::{Window, named, pane};
use super::state::Workbench;
use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, RangePartsConfig, use_button_parts, use_number_field_parts};
use serde_json::json;

/// Right-hand `PARAMETERS` drawer width in Focus mode (points).
pub(super) const DRAWER_WIDTH: f32 = 280.0;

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
    pub(crate) fn fraction(&self, value: f64) -> f32 {
        let span = self.max - self.min;
        if !span.is_finite() || span.abs() < 1e-9 {
            return 0.0;
        }
        ((value - self.min) / span).clamp(0.0, 1.0) as f32
    }

    pub(crate) fn value_for_fraction(&self, fraction: f64) -> f64 {
        let f = fraction.clamp(0.0, 1.0);
        let raw = self.min + (self.max - self.min) * f;
        let snapped = if self.is_integer {
            raw.round()
        } else if self.step > 0.0 {
            self.min + ((raw - self.min) / self.step).round() * self.step
        } else {
            raw
        };
        snapped.clamp(self.min, self.max)
    }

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

/// Collect the Focus `PARAMETERS` drawer rows from the active session.
///
/// Prefers declared `#[param(range = ...)]` constants from Rust DSL source (preserving source
/// order and lock badges), and falls back to finite numeric document parameters when no declared
/// `#[param]` constants exist.
pub(crate) fn collect_focus_parameters(session: &crate::session::Session) -> Vec<FocusParamRow> {
    let declared = session.declared_params();
    if !declared.is_empty() {
        let mut ranged = Vec::new();
        let mut unranged = Vec::new();
        for p in declared {
            let live_val = session
                .evaluated_parameters()
                .get(&p.name)
                .copied()
                .or_else(|| {
                    session
                        .parameters()
                        .get(&p.name)
                        .and_then(|s| s.trim().parse::<f64>().ok())
                })
                .filter(|v| v.is_finite())
                .unwrap_or(p.value);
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
                line: Some(p.line),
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
        return ranged;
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

fn source_sync_label(session: &crate::session::Session) -> Option<String> {
    session.authored_rust_source()?;
    let raw = super::controls::display_document_name(session);
    let stem = raw.trim();
    let stem = if stem.is_empty() { "design" } else { stem };
    if stem.ends_with(".rs") {
        Some(stem.to_owned())
    } else {
        Some(format!("{stem}.rs"))
    }
}

/// Top-bar `Focus | Pro` mode switcher (`0px` corners, `2px` Signal Vermilion bottom rule).
pub(super) fn mode_switch(w: Window, compact: bool) -> View {
    let focus_active = computed(move || {
        w.changed.get();
        w.read(Workbench::focus_mode)
    });
    view()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .child(dynamic(move || {
            let is_focus = focus_active.get();
            let width = if compact { 50. } else { 65. };
            view()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .child(mode_tab(w, "workspace:focus", "Focus", is_focus, width))
                .child(mode_tab(w, "workspace:pro", "Pro", !is_focus, width))
        }))
}

fn mode_tab(
    w: Window,
    name: &'static str,
    label: &'static str,
    selected: bool,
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
    let item = view()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(width))
        .h(px(t.app_bar_height - 1.))
        .pt(px(2.))
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .border_b(px(2.))
        .bg(crate::theme::nsh::card)
        .border_color(move || {
            if selected {
                crate::theme::nsh::accent()
            } else {
                crate::theme::nsh::card()
            }
        })
        .hover(move |v| v.bg(crate::theme::nsh::secondary))
        .child(
            text(label)
                .text_size(px(crate::theme::type_scale::PANEL_TITLE))
                .text_color(move || {
                    if selected {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::dim()
                    }
                })
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                }),
        );
    named(
        w,
        name.into(),
        Some("system.press".into()),
        Some(params),
        parts.bind_trigger(item),
    )
}

/// Top-right `0px` `Parameters` toggle button in Focus mode (`26px` hairline Swiss button,
/// subtle `accent_soft` blush tint when active).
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
        .flex_shrink_0()
        .h(px(26.))
        .px(px(10.))
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(move || {
            if open.get() {
                crate::theme::nsh::accent()
            } else {
                crate::theme::nsh::border()
            }
        })
        .bg(move || {
            if open.get() {
                crate::theme::nsh::accent_soft()
            } else {
                crate::theme::nsh::card()
            }
        })
        .hover(move |v| v.bg(crate::theme::nsh::secondary))
        .cursor(Cursor::Pointer)
        .child(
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
        );
    named(
        w,
        "workspace:parameters".into(),
        Some("system.press".into()),
        Some(json!({"name": "workspace:parameters"})),
        parts.bind_trigger(body),
    )
}

/// Top-right floating `0px` Swiss / Orthographic Industrial `PARAMETERS` instrument card
/// in Focus mode (auto-height up to ~65% viewport height — zero dead whitespace slab).
pub(super) fn parameters_drawer(w: Window) -> View {
    let snapshot = computed(move || {
        w.changed.get();
        w.read(|s| {
            let session = s.session();
            let max_h = (session.view().viewport().height * 0.65).clamp(240.0, 560.0);
            (
                s.active_tab_id(),
                session.revision(),
                source_sync_label(session),
                collect_focus_parameters(session),
                max_h,
            )
        })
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
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .w(px(22.))
                .h(px(22.))
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .hover(|v| v.bg(crate::theme::nsh::secondary))
                .cursor(Cursor::Pointer)
                .child(
                    text("×")
                        .text_size(px(t.text_lead))
                        .text_color(crate::theme::nsh::dim),
                ),
        ),
    );

    view()
        .absolute()
        .right(px(12.))
        .top(px(10.))
        .w(px(DRAWER_WIDTH))
        .max_h(move || px(snapshot.get().4))
        .pointer_events(nsh_core::PointerEvents::Auto)
        .child(pane(
            w,
            "focus:parameters_drawer",
            view()
                .flex()
                .flex_col()
                .w_full()
                .max_h(move || px(snapshot.get().4))
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .bg(crate::theme::nsh::card)
                .border(ely_nsh_base::tokens::stroke::HAIRLINE)
                .border_color(crate::theme::nsh::border)
                .child(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .px(px(12.))
                        .py(px(8.))
                        .border_b(ely_nsh_base::tokens::stroke::HAIRLINE)
                        .border_color(crate::theme::nsh::border)
                        .child(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(
                                    text("PARAMETERS")
                                        .flex_shrink_0()
                                        .text_size(px(crate::theme::type_scale::PANEL_TITLE))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(crate::theme::nsh::foreground),
                                )
                                .child(dynamic(move || {
                                    let (_, _, sync_file, _, _) = snapshot.get();
                                    if let Some(file) = sync_file {
                                        view()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(4.))
                                            .min_w_0()
                                            .overflow_hidden()
                                            .child(
                                                view()
                                                    .w(px(5.))
                                                    .h(px(5.))
                                                    .flex_shrink_0()
                                                    .rounded(ely_nsh_base::tokens::radius::NONE)
                                                    .bg(crate::theme::nsh::ok),
                                            )
                                            .child(
                                                text(file)
                                                    .truncate()
                                                    .min_w_0()
                                                    .font_family("monospace")
                                                    .text_size(px(t.text_micro))
                                                    .text_color(
                                                        crate::theme::nsh::muted_foreground,
                                                    ),
                                            )
                                    } else {
                                        view().child(
                                            text("SESSION")
                                                .font_family("monospace")
                                                .text_size(px(t.text_micro))
                                                .text_color(crate::theme::nsh::dim),
                                        )
                                    }
                                })),
                        )
                        .child(close_btn),
                )
                .child(scroll().min_h(px(0.)).child(dynamic(move || {
                    let (_, _, _, rows, _) = snapshot.get();
                    if rows.is_empty() {
                        return view().p(px(14.)).child(
                            text("No declared #[param] parameters in this document.")
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::dim),
                        );
                    }
                    let count = rows.len();
                    let mut list = view().flex().flex_col();
                    for (idx, row) in rows.into_iter().enumerate() {
                        list = list.child(parameter_row(w, row, idx == 0, idx + 1 == count));
                    }
                    list
                }))),
        ))
}

#[derive(Clone, Copy, PartialEq)]
struct DragSession {
    start_value: f64,
    current_value: f64,
    used_fast_path: bool,
    track_left: f32,
    track_width: f32,
}

fn parameter_row(w: Window, row: FocusParamRow, featured: bool, is_last: bool) -> View {
    let t = w.colors();
    let stored_row = stored(row.clone());
    let key = format!("focus:param:{}", row.name);
    let draft = signal(None::<f64>);
    let drag = signal(None::<DragSession>);
    let track_bounds = signal((0.0_f32, 220.0_f32));

    let current_value = move || draft.get().unwrap_or(row.value);
    let fraction = move || stored_row.with(|r| r.fraction(current_value()));

    let commit_name = row.name.clone();
    let initial_val = row.value;
    let writable = row.writable;
    let range_parts = use_number_field_parts(
        RangePartsConfig::new(
            format!("cadio.{key}"),
            row.name.clone(),
            current_value,
            move |next| {
                if !writable {
                    return Err("parameter is read-only".into());
                }
                let clamped = stored_row.with(|r| next.clamp(r.min, r.max));
                let mut err_out = None;
                w.workbench_event(|wb| {
                    if let Err(err) =
                        wb.commit_focus_parameter(&commit_name, initial_val, clamped, false)
                    {
                        err_out = Some(err.to_string());
                        return Err(err);
                    }
                    Ok(())
                });
                match err_out {
                    Some(msg) => Err(msg),
                    None => Ok(()),
                }
            },
        )
        .bounds(row.min, row.max, row.step)
        .disabled_fn(move || !writable),
    );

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
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(crate::theme::nsh::foreground),
                )
                .child(if let Some(line) = row.line {
                    text(format!("L{line}"))
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::dim)
                } else {
                    text("").hidden()
                }),
        );
    if !featured {
        header = header.child(
            text(move || stored_row.with(|r| r.format_value(current_value())))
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
        .gap(px(if featured { 8. } else { 6. }))
        .px(px(12.))
        .py(px(if featured { 12. } else { 10. }))
        .style_when(!is_last, |v| {
            v.border_b(ely_nsh_base::tokens::stroke::HAIRLINE)
                .border_color(crate::theme::nsh::border)
        })
        .child(header);

    if featured {
        body = body.child(
            text(move || stored_row.with(|r| r.format_value(current_value())))
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(crate::theme::type_scale::TITLE))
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
                        .rounded(ely_nsh_base::tokens::radius::NONE)
                        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
                        .border_color(crate::theme::nsh::border)
                        .bg(crate::theme::nsh::secondary)
                        .child(
                            text(badge.clone())
                                .truncate()
                                .font_family("monospace")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::accent_ink),
                        ),
                )
                .child(
                    text("READ-ONLY")
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::dim),
                ),
        );
    }

    // Swiss hairline slider track (`2px` hairline rail + vermilion fill + `0px` square accent thumb).
    let thumb_size = 10.0_f32;
    let track_visual = view()
        .relative()
        .w_full()
        .h(px(20.))
        .flex()
        .flex_row()
        .items_center()
        .on_layout(move |b: &Bounds<Points>| {
            if b.size.width.0 > 1.0 {
                track_bounds.set((b.origin.x.0, b.size.width.0));
            }
        })
        .child(
            view()
                .w_full()
                .h(px(2.))
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .bg(crate::theme::nsh::border)
                .relative()
                .child(
                    view()
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .bottom(px(0.))
                        .w(move || percentage(fraction()))
                        .pointer_events(nsh_core::PointerEvents::None)
                        .bg(move || {
                            if writable {
                                crate::theme::nsh::accent()
                            } else {
                                crate::theme::nsh::muted_foreground()
                            }
                        }),
                ),
        )
        .child(
            view()
                .absolute()
                .top(px(5.))
                .left(move || {
                    let (_, width) = track_bounds.get();
                    let usable = (width - thumb_size).max(0.0);
                    px(usable * fraction())
                })
                .w(px(thumb_size))
                .h(px(thumb_size))
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .border(ely_nsh_base::tokens::stroke::HAIRLINE)
                .border_color(crate::theme::nsh::foreground)
                .pointer_events(nsh_core::PointerEvents::None)
                .bg(move || {
                    if writable {
                        crate::theme::nsh::accent()
                    } else {
                        crate::theme::nsh::muted_foreground()
                    }
                }),
        );

    let slider_area = if writable {
        let name_grant = row.name.clone();
        let name_move = row.name.clone();
        let name_release = row.name.clone();
        let name_cancel = row.name.clone();
        let interactive = track_visual
            .test_id(&format!("{key}:slider"))
            .cursor(Cursor::Pointer)
            .claim_touches(TouchClaim::on_start())
            .on_responder_grant(move |e: &ResponderEvent| {
                let (origin_x, width) = track_bounds.get_untracked();
                let frac = f64::from((e.location.x.0 / width.max(1.0)).clamp(0.0, 1.0));
                let next = stored_row.with(|r| r.value_for_fraction(frac));
                let mut used_fast = false;
                let ok = w.viewport_event(|wb| {
                    let fast = wb
                        .session_mut()
                        .try_set_focus_parameter_preview(&name_grant, next)
                        .map_err(crate::session::CommandError::Refused)?;
                    if fast {
                        used_fast = true;
                        wb.finish_fast_motion_edit(false);
                    }
                    Ok(())
                });
                if ok {
                    draft.set(Some(next));
                }
                drag.set(Some(DragSession {
                    start_value: initial_val,
                    current_value: next,
                    used_fast_path: used_fast,
                    track_left: origin_x,
                    track_width: width.max(1.0),
                }));
            })
            .on_responder_move(move |e: &ResponderEvent| {
                let Some(mut session) = drag.get_untracked() else {
                    return;
                };
                let rel_x = e.location.x.0;
                let frac = f64::from((rel_x / session.track_width).clamp(0.0, 1.0));
                let next = stored_row.with(|r| r.value_for_fraction(frac));
                if (next - session.current_value).abs() < 1e-9 {
                    return;
                }
                let mut used_fast = session.used_fast_path;
                let ok = w.viewport_event(|wb| {
                    let fast = wb
                        .session_mut()
                        .try_set_focus_parameter_preview(&name_move, next)
                        .map_err(crate::session::CommandError::Refused)?;
                    if fast {
                        used_fast = true;
                        wb.finish_fast_motion_edit(false);
                    }
                    Ok(())
                });
                if ok {
                    session.current_value = next;
                    session.used_fast_path = used_fast;
                    let _ = session.track_left;
                    drag.set(Some(session));
                    draft.set(Some(next));
                }
            })
            .on_responder_release(move |_: &ResponderEvent| {
                let Some(session) = drag.get_untracked() else {
                    return;
                };
                drag.set(None);
                draft.set(None);
                w.workbench_event(|wb| {
                    wb.commit_focus_parameter(
                        &name_release,
                        session.start_value,
                        session.current_value,
                        session.used_fast_path,
                    )
                });
            })
            .on_responder_terminate(move |_: &ResponderEvent| {
                let Some(session) = drag.get_untracked() else {
                    return;
                };
                drag.set(None);
                draft.set(None);
                if session.used_fast_path {
                    w.viewport_event(|wb| {
                        let _ = wb
                            .session_mut()
                            .try_set_focus_parameter_preview(&name_cancel, session.start_value);
                        wb.finish_fast_motion_edit(false);
                        Ok(())
                    });
                }
            });
        range_parts.bind_scrub_area(interactive)
    } else {
        track_visual.test_id(&format!("{key}:slider"))
    };

    let bounds_row = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            text(row.format_value(row.min))
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::dim),
        )
        .child(
            text(row.format_value(row.max))
                .font_family("monospace")
                .tabular_nums()
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::dim),
        );

    pane(w, key, body.child(slider_area).child(bounds_row))
}
