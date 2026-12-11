//! Native text inputs own editing, including IME, selection and the clipboard.
use super::{
    controls::{Window, button, local_button, pane},
    state::Workbench,
};
use crate::{
    session::builtin::SourceMode,
    source::{authored_rust_line_items, parse_source_lines, rust_source_snapshot},
};
use nsh_core::{element::input, prelude::*};
use serde_json::json;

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
                if !part.is_empty() {
                    syntax
                        .last_mut()
                        .expect("a source line")
                        .push((token.kind, part.to_owned()));
                }
            }
        }
    }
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
            .bg(color!(t, chip))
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
                if initial.get_untracked().is_some_and(|(_, n)| n != 0) {
                    let _ = w.run("ui.source_scrub", json!({"commit":true}));
                }
                initial.set(None);
            })
            .on_responder_terminate(move |_: &ResponderEvent| {
                if initial.get_untracked().is_some() {
                    let _ = w.run("ui.source_scrub_cancel", json!({}));
                }
                initial.set(None);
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
                .text_color(color!(t, accent_ink)),
            ),
    )
}

fn lines(w: Window) -> View {
    let t = w.colors();
    let rust = w.read(|s| s.source().mode == SourceMode::Rust);
    let editor = element_ref();
    let anchor = editor;
    let jump = w.read(|s| s.source().line);
    let mut col = view().flex().flex_col().flex_none();
    for r in w.read(rows) {
        let line = r.line;
        let prefix = if rust { "source:rust:" } else { "source:" };
        let mut v = view()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(3.))
            .h(px(22.))
            .flex_shrink_0()
            .on_mouse_enter(move |_: &MouseEvent| {
                let _ = w.run("ui.source_hover", json!({"line":line}));
            })
            .child(
                text(format!("{line}"))
                    .text_size(px(t.text_micro))
                    .text_color(color!(t, muted)),
            );
        if r.selected || jump == Some(line) {
            v = v.bg(color!(t, accent_soft));
        }
        for (i, tok) in r.literals.into_iter().enumerate() {
            v = v.child(literal(w, format!("{prefix}literal:{line}:{i}"), tok));
        }
        for (i, badge) in r.locks.into_iter().enumerate() {
            v = v.child(button(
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
                let ink = match kind {
                    Keyword => color!(t, accent),
                    TypeOrBuilder => color!(t, accent_ink),
                    Number => color!(t, warning),
                    String => color!(t, ok),
                    Comment => color!(t, muted),
                    Operator => color!(t, dim),
                    Identifier | Whitespace => color!(t, ink),
                };
                text(word).text_color(ink)
            }))
        } else {
            text(r.text)
        };
        v = v.child(
            label
                .text_size(px(t.text_caption))
                .text_color(color!(t, ink)),
        );
        col = col.child(pane(w, format!("{prefix}line:{line}"), v));
    }
    let list = scroll()
        .element_ref(&editor)
        .flex_1()
        .h_full()
        .on_layout(move |_: &Bounds<Points>| {
            if let Some(n) = jump {
                anchor.scroll_to(point(px(0.), px((n.saturating_sub(1) as f32) * 22.)), false);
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
    pane(
        w,
        if rust {
            "source:rust"
        } else {
            "source:program"
        },
        view()
            .flex()
            .flex_1()
            .h_full()
            .on_mouse_leave(move |_: &MouseEvent| {
                let _ = w.run("ui.source_hover", json!({}));
            })
            .child(list),
    )
}

pub(super) fn panel(w: Window) -> View {
    let t = w.colors();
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
                s.source().edits,
            )
        })
    });
    let scrub = computed(move || {
        w.changed.get();
        w.read(Workbench::source_scrubbing)
    });
    let header = view()
        .flex()
        .flex_row()
        .flex_wrap()
        .w_full()
        .min_w(px(0.))
        .gap(px(6.))
        .items_center()
        .child(button(
            w,
            "source:mode:program",
            "Document Program",
            "ui.source_mode",
            json!({"mode":"program"}),
        ))
        .child(button(
            w,
            "source:mode:rust",
            "Rust DSL",
            "ui.source_mode",
            json!({"mode":"rust"}),
        ))
        .child(button(
            w,
            "source:inspector",
            "Inspector",
            "ui.source_mode",
            json!({"mode":"inspector"}),
        ))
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
                        "Edit Rust DSL",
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
                    .child(local_button(
                        w,
                        "source:copy_rust",
                        "Copy Rust",
                        move || {
                            drop(nsh_core::element::set_clipboard_text(
                                w.read(Workbench::source_display),
                            ));
                        },
                    ))
                    .child(dynamic(move || {
                        button(
                            w,
                            "source:rust:apply",
                            "Apply Rust DSL",
                            "doc.apply_rust_dsl",
                            json!({"source":content.get()}),
                        )
                    }))
            }
        }))
        .child(dynamic(move || {
            if scrub.get() {
                view()
                    .flex()
                    .flex_row()
                    .gap(px(3.))
                    .child(
                        input()
                            .w(px(76.))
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
        }));
    let editors = dynamic(move || {
        let (mode, edit, _, _) = layout.get();
        let mut r = view().flex().flex_row().w_full().flex_1().min_h(px(0.));
        if edit || mode == SourceMode::Program {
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
                            .language("rust")
                            .soft_wrap(false)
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
                            .text_color(color!(t, ink))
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
                lines(w)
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
        .p(px(5.))
        .bg(color!(t, card))
        .child(header)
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
                            .text_color(color!(t, warning))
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
