//! Native text inputs own editing, including IME, selection and the clipboard.
use super::{
    controls::{Window, button, local_button, named, pane, ui},
    state::Workbench,
};
use crate::{
    session::builtin::SourceMode,
    source::{authored_rust_line_items, parse_source_lines, rust_source_snapshot},
};
use nsh_core::{element::input, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::json;

/// Maximum number of source lines rendered in a single window so large `.cadio`
/// documents (e.g. 200 KB+ assemblies) open in milliseconds without spiking memory.
const SOURCE_WINDOW_LINES: usize = 160;
/// Documents larger than this byte threshold skip mounting a full-file multiline text
/// input alongside the line viewer in Program mode.
const LARGE_PROGRAM_INPUT_BYTES: usize = 32 * 1024;
/// Documents larger than this many lines use windowed line rendering and skip
/// building thousands of per-literal scrubbers across the entire file.
const MAX_FULL_RENDER_LINES: usize = 250;

struct Literal {
    line: usize,
    nth: usize,
    value: f64,
    label: String,
}
struct Row {
    syntax: Vec<(cadio_design::DslTokenKind, String)>,
    line: usize,
    text: String,
    literals: Vec<Literal>,
    locks: Vec<String>,
    selected: bool,
}

struct WindowedRows {
    total_lines: usize,
    start_idx: usize,
    end_idx: usize,
    rows: Vec<Row>,
}

fn windowed_rows(w: &Workbench, page_start: usize, jump: Option<usize>) -> WindowedRows {
    let program = w.source_text();
    let rust = w.source().mode == SourceMode::Rust;
    let total_program_lines = program.lines().count();
    // Fast path for large Program documents: avoid parsing every JSON line or building
    // thousands of literal scrubbers; slice directly to the visible window.
    if !rust && total_program_lines > MAX_FULL_RENDER_LINES {
        let (start_idx, end_idx) = compute_window(total_program_lines, page_start, jump);
        let selected = w.session().selected_feature_ids();
        let rows = program
            .lines()
            .enumerate()
            .skip(start_idx)
            .take(end_idx - start_idx)
            .map(|(i, textline)| Row {
                syntax: Vec::new(),
                line: i + 1,
                text: textline.to_owned(),
                literals: Vec::new(),
                locks: Vec::new(),
                selected: selected.iter().any(|id| textline.contains(id.as_str())),
            })
            .collect();
        return WindowedRows {
            total_lines: total_program_lines,
            start_idx,
            end_idx,
            rows,
        };
    }

    // Fast path for large Rust documents: tokenize only the visible window instead of the
    // entire lifted/authored file.
    if rust && total_program_lines > MAX_FULL_RENDER_LINES {
        let text = if let Some(authored) = w.session().authored_rust_source() {
            authored.to_owned()
        } else {
            rust_source_snapshot(w.session(), &program).0
        };
        let total_lines = text.lines().count();
        let (start_idx, end_idx) = compute_window(total_lines, page_start, jump);
        let window_lines: Vec<&str> = text
            .lines()
            .skip(start_idx)
            .take(end_idx - start_idx)
            .collect();
        let window_text = window_lines.join("\n");
        let mut syntax = vec![Vec::new()];
        for token in cadio_design::tokenize_rust_dsl(&window_text) {
            for (i, part) in token.slice(&window_text).split('\n').enumerate() {
                if i != 0 {
                    syntax.push(Vec::new());
                }
                if !part.is_empty()
                    && let Some(line) = syntax.last_mut()
                {
                    line.push((token.kind, part.to_owned()));
                }
            }
        }
        let mut syntax = syntax.into_iter();
        let selected = w.session().selected_feature_ids();
        let rows = window_lines
            .into_iter()
            .enumerate()
            .map(|(offset, textline)| Row {
                syntax: syntax.next().unwrap_or_default(),
                line: start_idx + offset + 1,
                text: textline.to_owned(),
                literals: Vec::new(),
                locks: Vec::new(),
                selected: selected.iter().any(|id| textline.contains(id.as_str())),
            })
            .collect();
        return WindowedRows {
            total_lines,
            start_idx,
            end_idx,
            rows,
        };
    }

    let all = rows(w);
    let total_lines = all.len();
    WindowedRows {
        total_lines,
        start_idx: 0,
        end_idx: total_lines,
        rows: all,
    }
}

fn compute_window(total_lines: usize, page_start: usize, jump: Option<usize>) -> (usize, usize) {
    if total_lines <= SOURCE_WINDOW_LINES {
        return (0, total_lines);
    }
    let max_start = total_lines.saturating_sub(SOURCE_WINDOW_LINES);
    let start = if let Some(target_line) = jump {
        let target_idx = target_line.saturating_sub(1);
        if target_idx < page_start || target_idx >= page_start + SOURCE_WINDOW_LINES {
            target_idx
                .saturating_sub(SOURCE_WINDOW_LINES / 4)
                .min(max_start)
        } else {
            page_start.min(max_start)
        }
    } else {
        page_start.min(max_start)
    };
    (start, (start + SOURCE_WINDOW_LINES).min(total_lines))
}

fn rows(w: &Workbench) -> Vec<Row> {
    let program = w.source_text();
    let metas = parse_source_lines(&program);
    let selected = w.session().selected_feature_ids();
    let owns = |ids: &[String]| ids.iter().any(|id| selected.contains(id));
    let rust = w.source().mode == SourceMode::Rust;
    let (text, lifted, _) = if rust {
        rust_source_snapshot(w.session(), &program)
    } else {
        (program, None, false)
    };
    // Tokenize the whole source so multi-line comments and strings keep their colour.
    let mut syntax = vec![Vec::new()];
    if rust {
        for token in cadio_design::tokenize_rust_dsl(&text) {
            for (i, part) in token.slice(&text).split('\n').enumerate() {
                if i != 0 {
                    syntax.push(Vec::new());
                }
                if !part.is_empty()
                    && let Some(line) = syntax.last_mut()
                {
                    line.push((token.kind, part.to_owned()));
                }
            }
        }
    }
    let driven = w
        .bore_selected()
        .then(|| {
            w.session()
                .selected_feature_id()
                .and_then(|id| w.session().binding_for_feature_param(id, "radius"))
        })
        .flatten();
    let mut syntax = syntax.into_iter();
    let records: Vec<_> = metas.iter().filter(|m| m.command.is_some()).collect();
    text.lines()
        .enumerate()
        .map(|(i, textline)| {
            let line = i + 1;
            let mut row = Row {
                syntax: syntax.next().unwrap_or_default(),
                line,
                text: textline.to_owned(),
                literals: Vec::new(),
                locks: Vec::new(),
                selected: false,
            };
            if !rust {
                if let Some(meta) = metas.get(i) {
                    row.selected = owns(&meta.created) || owns(&meta.target);
                    for t in &meta.literals {
                        row.literals.push(Literal {
                            line,
                            nth: t.nth,
                            value: t.value,
                            label: t.key.clone().unwrap_or_default(),
                        });
                    }
                }
            } else if let Some(lift) = &lifted {
                row.selected = lift
                    .line_links
                    .iter()
                    .any(|l| l.line == line && owns(&l.entity_ids));
                for link in lift.literal_links.iter().filter(|l| l.line == line) {
                    if let Some(m) = records.get(link.record_index)
                        && let Some(t) = m
                            .literals
                            .iter()
                            .find(|t| t.key.as_deref() == Some(link.json_key.as_str()))
                    {
                        row.literals.push(Literal {
                            line: m.line,
                            nth: t.nth,
                            value: t.value,
                            label: link.json_key.clone(),
                        });
                    }
                }
            } else if w.session().authored_rust_source().is_some() {
                let (tokens, locks) = authored_rust_line_items(w.session(), &text, line);
                for (nth, t) in tokens.into_iter().enumerate() {
                    row.literals.push(Literal {
                        line,
                        nth,
                        value: t.ownership.value(),
                        label: String::new(),
                    });
                }
                row.locks = locks.into_iter().map(|lock| lock.label).collect();
                row.selected = w.session().program().iter().any(|record| {
                    record
                        .at
                        .as_ref()
                        .is_some_and(|at| at.line as usize == line)
                        && (selected.contains(&record.id)
                            || record.resolved.values().any(|ids| owns(ids)))
                });
            }
            if let Some((path, expr)) = driven {
                let key = expr.split('/').next().unwrap_or(expr).trim();
                let record = path.split('.').next().unwrap_or(path);
                if let Some(lift) = &lifted {
                    // The body can have several contributing records. Select the
                    // bound cut by identity regardless of its generated Rust spelling.
                    row.selected = textline.trim_start().starts_with(&format!("let {key}:"))
                        || lift
                            .line_links
                            .iter()
                            .any(|link| link.line == line && link.record_id == record);
                } else if !rust {
                    row.selected = textline.starts_with(&format!("! param {key} "))
                        || textline.contains(path)
                        || textline.starts_with(&format!("+ {record} "));
                }
            }
            row
        })
        .collect()
}

fn literal(w: Window, id: String, tok: Literal) -> View {
    let t = w.colors();
    let (line, nth, value) = (tok.line, tok.nth, tok.value);
    let initial = signal(None::<(f32, i32)>);
    pane(
        w,
        id,
        view()
            .flex_shrink_0()
            .px(px(4.))
            .rounded(px(t.radius_chip))
            .cursor(Cursor::ColResize)
            .bg(crate::theme::nsh::secondary)
            .claim_touches(TouchClaim::on_start())
            .on_responder_grant(move |e: &ResponderEvent| {
                if w.run("ui.source_scrub", json!({"line":line,"nth":nth}))
                    .is_ok()
                {
                    initial.set(Some((e.page.x.0, 0)));
                }
            })
            .on_responder_move(move |e: &ResponderEvent| {
                if let Some((x, last)) = initial.get_untracked() {
                    let steps = ((e.page.x.0 - x) / 12.).round() as i32;
                    if steps != last {
                        let _ = w.run(
                            "ui.source_scrub",
                            json!({"value":value+f64::from(steps)*0.25}),
                        );
                        initial.set(Some((x, steps)));
                    }
                }
            })
            .on_responder_release(move |_: &ResponderEvent| {
                // Dispatch can replace the source rows and dispose this signal.
                let drag = initial.get_untracked();
                initial.set(None);
                if drag.is_some_and(|(_, n)| n != 0) {
                    let _ = w.run("ui.source_scrub", json!({"commit":true}));
                }
            })
            .on_responder_terminate(move |_: &ResponderEvent| {
                let drag = initial.get_untracked();
                initial.set(None);
                if drag.is_some() {
                    let _ = w.run("ui.source_scrub_cancel", json!({}));
                }
            })
            .child(
                text(move || {
                    w.changed.get();
                    let v = w
                        .read(|s| s.scrub_target())
                        .filter(|(l, n, _)| (*l, *n) == (line, nth))
                        .map(|(_, _, v)| v)
                        .unwrap_or(value);
                    format!("{} {v}", tok.label)
                })
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::accent_ink),
            ),
    )
}

fn lines(w: Window, page_start: Signal<usize>, focus_compact: bool) -> View {
    let t = w.colors();
    let rust = w.read(|s| s.source().mode == SourceMode::Rust);
    let editor = element_ref();
    let anchor = editor;
    let jump = w.read(|s| s.source().line);
    let current_start = page_start.get();
    let windowed = w.read(|s| windowed_rows(s, current_start, jump));
    let total_lines = windowed.total_lines;
    let start_idx = windowed.start_idx;
    let end_idx = windowed.end_idx;
    let mut col = view().flex().flex_col().flex_none();
    let mut preceding_tools = 0;
    for r in windowed.rows {
        let line = r.line;
        let prefix = if rust { "source:rust:" } else { "source:" };
        let row_hovered = signal(false);
        let mut v = view()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(11.))
            .pl(px(4.))
            .pr(px(8.))
            .border_l(px(3.))
            .border_color(crate::theme::nsh::card)
            .h(px(21.))
            .flex_shrink_0()
            .on_mouse_enter(move |_: &MouseEvent| {
                row_hovered.set(true);
                let _ = w.run("ui.source_hover", json!({"line":line}));
            })
            .on_mouse_leave(move |_: &MouseEvent| {
                row_hovered.set(false);
            })
            .child(
                text(format!("{line:>3}"))
                    .font_family("monospace")
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::muted_foreground),
            );
        if r.selected || jump == Some(line) {
            v = v
                .bg(crate::theme::nsh::accent_soft)
                .border_color(crate::theme::nsh::accent);
        }
        // Keep number scrubbing reachable even for long statements and narrow docks.
        // In Focus compact mode, never break Rust lines onto extra rows beneath the code;
        // tuck scrubbers quietly at end-of-line and reveal them cleanly on row hover or active scrub.
        let has_tools = !r.literals.is_empty() || !r.locks.is_empty();
        let scrub_lines: Vec<usize> = r.literals.iter().map(|tok| tok.line).collect();
        let mut tools = view()
            .flex()
            .flex_row()
            .gap(px(3.))
            .items_center()
            .flex_shrink_0();
        for (i, tok) in r.literals.into_iter().enumerate() {
            tools = tools.child(literal(w, format!("{prefix}literal:{line}:{i}"), tok));
        }
        for (i, badge) in r.locks.into_iter().enumerate() {
            tools = tools.child(button(
                w,
                format!("source:rust:lock:{line}:{i}"),
                badge,
                "ui.jump_source_line",
                json!({"line":line}),
            ));
        }
        let label = if rust {
            use cadio_design::DslTokenKind::*;
            text("").children(r.syntax.into_iter().map(|(kind, word)| {
                let ink: fn() -> AdaptiveColor = match kind {
                    Keyword => crate::theme::nsh::accent,
                    TypeOrBuilder => crate::theme::nsh::accent_ink,
                    Number => crate::theme::nsh::warning,
                    String => crate::theme::nsh::ok,
                    Comment => crate::theme::nsh::muted_foreground,
                    Operator => crate::theme::nsh::dim,
                    Identifier | Whitespace => crate::theme::nsh::foreground,
                };
                text(word).text_color(ink)
            }))
        } else {
            text(r.text)
        };
        let label = label
            .font_family("monospace")
            .text_size(px(t.text_body))
            .text_color(crate::theme::nsh::foreground);
        v = if !has_tools {
            v.child(label)
        } else if rust && focus_compact {
            let active_scrub = computed(move || {
                w.changed.get();
                w.read(|s| {
                    s.scrub_target()
                        .is_some_and(|(sl, _, _)| sl == line || scrub_lines.contains(&sl))
                })
            });
            v.child(label).child(tools.ml(px(8.)).opacity(move || {
                if row_hovered.get() || active_scrub.get() {
                    1.0_f32
                } else {
                    0.0_f32
                }
            }))
        } else if rust {
            if jump.is_some_and(|n| n > line) {
                preceding_tools += 1;
            }
            view()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .child(v.child(label))
                .child(tools.h(px(25.)).pl(px(24.)))
        } else {
            v.child(tools).child(label)
        };
        col = col.child(pane(w, format!("{prefix}line:{line}"), v));
    }
    let metrics = w.read(|s| {
        let doc = s.session();
        if !rust || !s.motor_available() || doc.authored_rust_source().is_some() {
            return None;
        }
        let bore = doc.evaluated_parameters().get("bore")?;
        let volume = doc.computed_features().first()?.volume()?;
        Some((bore / 2., volume, doc.unit().as_str()))
    });
    let mut list = scroll()
        .element_ref(&editor)
        .flex_1()
        .min_h(px(0.))
        .on_layout(move |_: &Bounds<Points>| {
            if let Some(n) = jump {
                let rel = n.saturating_sub(1).saturating_sub(start_idx);
                anchor.scroll_to(
                    point(
                        px(0.),
                        px((rel as f32) * 21. + preceding_tools as f32 * 25.),
                    ),
                    false,
                );
            }
        })
        .child(
            scroll()
                .horizontal()
                .test_id("source:horizontal")
                .w_full()
                .flex_shrink_0()
                .child(col),
        );
    if let Some((radius, volume, unit)) = metrics {
        let mut detail = view()
            .flex()
            .flex_col()
            .px(px(10.))
            .py(px(12.))
            .gap(px(8.))
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border)
            .bg(crate::theme::nsh::card)
            .child(
                text("Derived from document · Drag the bore literal to preview.")
                    .text_color(crate::theme::nsh::dim)
                    .text_size(px(t.text_body)),
            );
        for (key, value) in [
            ("bore / 2", format!("{radius:.2} {unit}")),
            ("Volume", format!("{volume:.2} {unit}³")),
        ] {
            detail = detail.child(
                view()
                    .flex()
                    .flex_row()
                    .child(
                        text(key)
                            .flex_1()
                            .text_size(px(t.text_body))
                            .text_color(crate::theme::nsh::dim),
                    )
                    .child(
                        text(value)
                            .font_family("monospace")
                            .text_size(px(t.text_body))
                            .text_color(crate::theme::nsh::foreground),
                    ),
            );
        }
        list = list.child(detail);
    }
    let mut container = view()
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .min_h(px(0.))
        .on_mouse_leave(move |_: &MouseEvent| {
            let _ = w.run("ui.source_hover", json!({}));
        });
    if total_lines > SOURCE_WINDOW_LINES {
        let has_prev = start_idx > 0;
        let has_next = end_idx < total_lines;
        let prev_start = start_idx.saturating_sub(SOURCE_WINDOW_LINES);
        let next_start =
            (start_idx + SOURCE_WINDOW_LINES).min(total_lines.saturating_sub(SOURCE_WINDOW_LINES));
        container = container.child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .gap(px(6.))
                .px(px(8.))
                .py(px(4.))
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(crate::theme::nsh::muted)
                .child(
                    text(format!(
                        "Lines {}–{} of {total_lines}",
                        start_idx + 1,
                        end_idx
                    ))
                    .flex_1()
                    .tabular_nums()
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::dim),
                )
                .child(
                    local_button(w, "source:page:prev", "Prev", move || {
                        if has_prev {
                            w.clear_source_jump();
                            page_start.set(prev_start);
                        }
                    })
                    .h(px(20.)),
                )
                .child(
                    local_button(w, "source:page:next", "Next", move || {
                        if has_next {
                            w.clear_source_jump();
                            page_start.set(next_start);
                        }
                    })
                    .h(px(20.)),
                ),
        );
    }
    pane(
        w,
        if rust {
            "source:rust"
        } else {
            "source:program"
        },
        container.child(list),
    )
}

pub(super) fn modes(w: Window) -> View {
    let mode = computed(move || {
        w.changed.get();
        w.read(|s| s.source().mode)
    });
    view().child(dynamic(move || {
        let mode = mode.get();
        let mut tabs = view()
            .flex()
            .flex_row()
            .border(px(1.))
            .border_color(crate::theme::nsh::border);
        for (key, label, active) in [
            ("rust", "Rust DSL", mode == SourceMode::Rust),
            ("program", "Program", mode == SourceMode::Program),
        ] {
            tabs = tabs.child(
                button(
                    w,
                    format!("source:mode:{key}"),
                    label,
                    "ui.source_mode",
                    json!({"mode":key}),
                )
                .justify_center()
                .h(px(25.))
                .bg(move || {
                    if active {
                        crate::theme::nsh::foreground()
                    } else {
                        crate::theme::nsh::card()
                    }
                })
                .hover(move |v| {
                    v.bg(move || {
                        if active {
                            crate::theme::nsh::foreground()
                        } else {
                            crate::theme::nsh::secondary()
                        }
                    })
                }),
            );
        }
        tabs
    }))
}
fn focus_mode_tab(w: Window, key: &'static str, label: &'static str, active: bool) -> View {
    let t = w.colors();
    let name = format!("source:mode:{key}");
    let params = json!({"mode": key});
    let run_params = params.clone();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label,
        move || w.run("ui.source_mode", run_params.clone()),
    ));
    let tab = view()
        .flex()
        .flex_col()
        .justify_between()
        .h(px(34.))
        .px(px(6.))
        .flex_shrink_0()
        .cursor(Cursor::Pointer)
        .bg(AdaptiveColor::TRANSPARENT)
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .child(view().h(px(2.)))
        .child(
            text(label)
                .text_size(px(t.text_caption))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(move || {
                    if active {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::muted_foreground()
                    }
                }),
        )
        .child(view().w_full().h(px(2.)).bg(move || {
            if active {
                crate::theme::nsh::accent()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        }));
    named(
        w,
        name,
        Some("ui.source_mode".into()),
        Some(params),
        parts.bind_trigger(tab),
    )
}

fn focus_header_action(
    w: Window,
    name: &'static str,
    label: &'static str,
    command: Option<(&'static str, serde_json::Value)>,
    accent: bool,
    on_press: impl Fn() -> Result<(), String> + Send + Sync + 'static,
) -> View {
    let t = w.colors();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label,
        on_press,
    ));
    let body = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .h(px(22.))
        .px(px(7.))
        .flex_shrink_0()
        .cursor(Cursor::Pointer)
        .bg(move || {
            if accent {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            v.bg(move || {
                if accent {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        })
        .child(
            text(label)
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if accent {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::dim()
                    }
                }),
        );
    let (cmd, params) = match command {
        Some((c, p)) => (Some(c.to_owned()), Some(p)),
        None => (None, None),
    };
    named(w, name.to_owned(), cmd, params, parts.bind_trigger(body))
}

fn focus_header(
    w: Window,
    layout: Memo<(SourceMode, bool, u64, bool)>,
    content: Memo<String>,
    scrub: Memo<bool>,
) -> View {
    let t = w.colors();
    let vdiv = || view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border);
    let top_row = view()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(34.))
        .px(px(12.))
        .gap(px(8.))
        .flex_shrink_0()
        .bg(crate::theme::nsh::card)
        .border_b(px(1.))
        .border_color(crate::theme::nsh::border)
        .child(
            text(move || {
                if layout.get().0 == SourceMode::Rust {
                    "document.rs"
                } else {
                    "program.cadio"
                }
            })
            .truncate()
            .min_w_0()
            .font_family("monospace")
            .text_size(px(t.text_caption))
            .text_color(crate::theme::nsh::muted_foreground),
        )
        .child(vdiv())
        .child(dynamic(move || {
            let mode = layout.get().0;
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .flex_shrink_0()
                .child(focus_mode_tab(w, "rust", "Rust", mode == SourceMode::Rust))
                .child(
                    text("·")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(focus_mode_tab(
                    w,
                    "program",
                    "Program",
                    mode == SourceMode::Program,
                ))
        }))
        .child(view().flex_1().min_w_0())
        .child(dynamic(move || {
            let (mode, edit, _, _) = layout.get();
            let mut actions = view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .flex_shrink_0();
            if mode == SourceMode::Program {
                actions = actions.child(focus_header_action(
                    w,
                    "source:apply",
                    "Apply",
                    Some(("doc.load_text", json!({}))),
                    true,
                    move || w.run("doc.load_text", json!({})),
                ));
            } else if edit {
                actions = actions
                    .child(focus_header_action(
                        w,
                        "source:rust:cancel",
                        "Done",
                        Some(("ui.rust_edit", json!({"active": false}))),
                        false,
                        move || w.run("ui.rust_edit", json!({"active": false})),
                    ))
                    .child(focus_header_action(
                        w,
                        "source:rust:apply",
                        "Apply",
                        Some(("doc.apply_rust_dsl", json!({"source": content.get()}))),
                        true,
                        move || w.run("doc.apply_rust_dsl", json!({"source": content.get()})),
                    ));
            } else {
                actions = actions
                    .child(focus_header_action(
                        w,
                        "source:rust:edit",
                        "Edit",
                        Some(("ui.rust_edit", json!({"active": true}))),
                        false,
                        move || w.run("ui.rust_edit", json!({"active": true})),
                    ))
                    .child(focus_header_action(
                        w,
                        "source:copy_rust",
                        "Copy",
                        None,
                        false,
                        move || {
                            drop(nsh_core::element::set_clipboard_text(
                                w.read(Workbench::source_display),
                            ));
                            Ok(())
                        },
                    ));
            }
            actions
        }))
        .child(vdiv())
        .child(super::focus_dock::close_button(w));

    view()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w_full()
        .child(top_row)
        .child(dynamic(move || {
            if scrub.get() {
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .px(px(12.))
                    .py(px(4.))
                    .border_b(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .bg(crate::theme::nsh::muted)
                    .child(
                        input()
                            .w(px(76.))
                            .text_color(crate::theme::nsh::foreground)
                            .bg(crate::theme::nsh::card)
                            .default_value(w.read(|s| {
                                s.scrub_target()
                                    .map(|(_, _, v)| v.to_string())
                                    .unwrap_or_default()
                            }))
                            .on_change(move |s: &str| {
                                if let Ok(v) = s.parse::<f64>()
                                    && v.is_finite()
                                {
                                    let _ = w.run("ui.source_scrub", json!({"value":v}));
                                }
                            }),
                    )
                    .child(button(
                        w,
                        "source:scrub_apply",
                        "Commit",
                        "ui.source_scrub",
                        json!({"commit":true}),
                    ))
                    .child(button(
                        w,
                        "source:scrub_cancel",
                        "Cancel",
                        "ui.source_scrub_cancel",
                        json!({}),
                    ))
            } else {
                view()
            }
        }))
}

pub(super) fn panel(w: Window) -> View {
    nsh_ui_sdk::provide_agent_scope(nsh_ui_sdk::AgentScope::section("source"));
    let t = w.colors();
    let focus_compact = w.read(Workbench::focus_mode);
    let layout = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.source().mode,
                s.source().editing,
                s.active_tab_id(),
                s.dark,
            )
        })
    });
    let content_version = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.active_tab_id(),
                s.source().mode,
                s.source().editing,
                s.session().revision(),
                s.source().edits,
                s.source_generation(),
            )
        })
    });
    let content = computed(move || {
        content_version.get();
        w.read(Workbench::source_display)
    });
    super::shortcuts::install_source(w);
    // Changes to the displayed number must leave the literal being dragged mounted.
    let row_key = computed(move || {
        w.changed.get();
        w.read(|s| {
            (
                s.session().revision(),
                s.source().mode,
                s.source().line,
                s.session().selected_feature_ids(),
                s.bore_selected(),
                s.source().edits,
            )
        })
    });
    let scrub = computed(move || {
        w.changed.get();
        w.read(Workbench::source_scrubbing)
    });
    let header = if focus_compact {
        focus_header(w, layout, content, scrub)
    } else {
        view()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .child(ui::panel_header(
                w,
                "Source",
                None,
                Some(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            button(
                                w,
                                "dock:split",
                                if w.read(|s| s.dock_split) {
                                    "Unsplit"
                                } else {
                                    "Split"
                                },
                                "ui.right_dock_split",
                                json!({}),
                            )
                            .tooltip(super::controls::tooltip_text(
                                t,
                                "Toggle split with Inspector".into(),
                            )),
                        )
                        .child(button(
                            w,
                            "source:inspector",
                            "Inspector",
                            "ui.source_mode",
                            json!({"mode":"inspector"}),
                        )),
                ),
            ))
            .child({
                let in_bar = computed(move || {
                    w.changed.get();
                    w.read(|s| s.mode_tools(crate::workspace::Mode::Code))
                });
                dynamic(move || {
                    if in_bar.get() {
                        view()
                    } else {
                        modes(w).mx(px(8.)).my(px(5.))
                    }
                })
            })
            .child(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .px(px(9.))
                    .py(px(4.))
                    .border_t(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(
                        text(move || {
                            if layout.get().0 == SourceMode::Rust {
                                "document.rs"
                            } else {
                                "Program"
                            }
                        })
                        .font_family("monospace")
                        .text_size(px(t.text_caption))
                        .text_color(crate::theme::nsh::foreground),
                    )
                    .child(view().flex_1())
                    .child(dynamic(move || {
                        let (mode, edit, _, _) = layout.get();
                        if mode == SourceMode::Program {
                            button(
                                w,
                                "source:apply",
                                "Apply source",
                                "doc.load_text",
                                json!({}),
                            )
                        } else {
                            let switch = if edit {
                                button(
                                    w,
                                    "source:rust:cancel",
                                    "Exit editor",
                                    "ui.rust_edit",
                                    json!({"active":false}),
                                )
                            } else {
                                button(
                                    w,
                                    "source:rust:edit",
                                    "Edit",
                                    "ui.rust_edit",
                                    json!({"active":true}),
                                )
                            };
                            view()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .min_w(px(0.))
                                .child(switch)
                                .child(local_button(w, "source:copy_rust", "Copy", move || {
                                    drop(nsh_core::element::set_clipboard_text(
                                        w.read(Workbench::source_display),
                                    ));
                                }))
                                .child(dynamic(move || {
                                    if !edit {
                                        return view();
                                    }
                                    button(
                                        w,
                                        "source:rust:apply",
                                        "Apply",
                                        "doc.apply_rust_dsl",
                                        json!({"source":content.get()}),
                                    )
                                }))
                        }
                    })),
            )
            .child(dynamic(move || {
                if scrub.get() {
                    view()
                        .flex()
                        .flex_row()
                        .gap(px(3.))
                        .child(
                            input()
                                .w(px(76.))
                                .text_color(crate::theme::nsh::foreground)
                                .bg(crate::theme::nsh::card)
                                .default_value(w.read(|s| {
                                    s.scrub_target()
                                        .map(|(_, _, v)| v.to_string())
                                        .unwrap_or_default()
                                }))
                                .on_change(move |s: &str| {
                                    if let Ok(v) = s.parse::<f64>()
                                        && v.is_finite()
                                    {
                                        let _ = w.run("ui.source_scrub", json!({"value":v}));
                                    }
                                }),
                        )
                        .child(button(
                            w,
                            "source:scrub_apply",
                            "Commit value",
                            "ui.source_scrub",
                            json!({"commit":true}),
                        ))
                        .child(button(
                            w,
                            "source:scrub_cancel",
                            "Cancel",
                            "ui.source_scrub_cancel",
                            json!({}),
                        ))
                } else {
                    view()
                }
            }))
    };
    let page_start = signal(0usize);
    let editors = dynamic(move || {
        let (mode, edit, _, _) = layout.get();
        let mut r = view().flex().flex_row().w_full().flex_1().min_h(px(0.));
        let mount_program_input = mode == SourceMode::Program
            && w.read(|s| s.source_text().len() <= LARGE_PROGRAM_INPUT_BYTES);
        if edit || mount_program_input {
            r = r.child(pane(
                w,
                if edit {
                    "source:rust:edit"
                } else {
                    "source:edit"
                },
                if edit {
                    view().flex().flex_1().h_full().child(
                        nsh_base::editor()
                            .accessibility_label("Rust DSL source")
                            .text_color(crate::theme::nsh::foreground)
                            .bg(crate::theme::nsh::card)
                            .language("rust")
                            .soft_wrap(false)
                            .scroll_beyond_last_line(false)
                            .tab_size(4u32)
                            .auto_focus(true)
                            .value(move || SharedString::from(content.get()))
                            .on_change(move |value: &SharedString| {
                                w.edit_rust_buffer(value.as_ref())
                            })
                            .size_full(),
                    )
                } else {
                    view().flex().flex_1().h_full().child(
                        input()
                            .flex_1()
                            .h_full()
                            .multiline(true)
                            .value(move || content.get())
                            .text_color(crate::theme::nsh::foreground)
                            .on_change(move |value: &str| {
                                let _ = w.run("ui.set_text", json!({"text":value}));
                            }),
                    )
                },
            ));
        }
        if !edit {
            r = r.child(dynamic(move || {
                row_key.get();
                lines(w, page_start, focus_compact)
            }));
        }
        r
    });
    pane(
        w,
        "text:pane",
        (if w.read(|s| s.dock_split) {
            view().h(px(175.))
        } else {
            view().h_full()
        })
        .flex()
        .flex_col()
        .w_full()
        .bg(crate::theme::nsh::card)
        .child(header)
        .child(dynamic(move || {
            content_version.get();
            let imported = w.read(|s| s.source().mode == SourceMode::Rust && s.session().features().iter().any(|f|
                f.recipe.as_ref().is_some_and(|r| matches!(r.command.as_str(),"doc.import_step" | "doc.import_assembly"))));
            if imported {
                pane(w,"source:step", view().py(px(4.)).child(
                    text("Imported STEP · Original feature history unavailable. Inspect the import in Program.")
                        .text_size(px(t.text_body)).text_color(crate::theme::nsh::dim)))
            } else {view()}
        }))
        .child(dynamic(move || {
            w.changed.get();
            let (rust, reason) = w.read(|s| {
                (
                    s.source().mode == SourceMode::Rust,
                    s.source().refusal.clone(),
                )
            });
            if let Some(reason) = reason {
                pane(
                    w,
                    if rust {
                        "source:rust:error"
                    } else {
                        "source:preview_status"
                    },
                    view().child(
                        text(reason)
                            .text_color(crate::theme::nsh::warning)
                            .text_size(px(t.text_micro)),
                    ),
                )
            } else {
                view()
            }
        }))
        .child(editors),
    )
}

#[test]
fn driven_bore_highlights_the_parameter_and_its_lifted_cut_even_when_offset() {
    let plate = include_str!("../../../../examples/gallery/motor_plate.cadio");
    for (x, operation) in [(0., ".cut_hole("), (3., ".cut_hole_at(")] {
        let mut w = Workbench::new();
        let text = plate.replace(
            "\"radius\":10.5",
            &format!("\"radius\":10.5,\"hole_x\":{x}"),
        );
        w.call("doc.load_text", json!({"text":text})).unwrap();
        w.call("ui.source_mode", json!({"mode":"rust"})).unwrap();
        let feature = &w.session().features()[0];
        let index = super::state::studio::bore_face(feature).unwrap();
        w.call("select.face", json!({"entity":"f1","index":index}))
            .unwrap();
        assert!(w.bore_selected());
        let selected = rows(&w)
            .into_iter()
            .filter(|r| r.selected)
            .map(|r| r.text)
            .collect::<Vec<_>>();
        assert!(
            selected.iter().any(|s| s.contains(operation)),
            "{selected:?}"
        );
        assert!(
            selected.iter().any(|s| s.contains("let bore:")),
            "{selected:?}"
        );
        assert!(
            !selected.iter().any(|s| s.contains(".box_(")),
            "{selected:?}"
        );
    }
}

#[test]
fn repeated_mounts_link_each_local_placement_to_its_own_instances() {
    let source = r#"use cadio_design::{Assembly, Part, Placement, mm};
pub fn plate() -> Part {
    Part::new("plate").box_("stock", 10.0, 8.0, 2.0, 2.0)
}
pub fn carrier() -> Result<Assembly, String> {
    let a = Assembly::new("carrier");
    let a = a.place("plate", Placement::origin(), 1)?;
    a.place("plate", Placement::at(mm(20.0),mm(0.0),mm(0.0)), 1)
}
pub fn module() -> Result<Assembly, String> {
    let a = Assembly::new("module");
    let a = a.place("carrier", Placement::origin(), 1)?;
    a.place("carrier", Placement::at(mm(0.0),mm(40.0),mm(0.0)), 1)
}"#;
    let doc = cadio_design::eval_rust_dsl(source).unwrap().document;
    let mut w = Workbench::new();
    w.call("doc.load_text", json!({"text":doc.to_text()}))
        .unwrap();
    w.call("ui.source_mode", json!({"mode":"rust"})).unwrap();
    assert!(w.session().authored_rust_source().is_none());
    let lines: Vec<_> = rows(&w)
        .iter()
        .filter(|r| r.text.contains("assembly.place(\"plate\""))
        .map(|r| r.line)
        .collect();
    assert_eq!(lines.len(), 2);
    for (i, line) in lines.into_iter().enumerate() {
        let ids = [&doc.program[1 + i].id, &doc.program[3 + i].id];
        let hover = w.call("ui.source_hover", json!({"line":line})).unwrap();
        assert_eq!(hover.result["entities"], json!(ids));
        for id in ids {
            w.call("select.entity", json!({"entity":id})).unwrap();
            let selected: Vec<_> = rows(&w)
                .iter()
                .filter(|r| r.selected)
                .map(|r| r.line)
                .collect();
            assert_eq!(selected, [line]);
        }
    }
}
