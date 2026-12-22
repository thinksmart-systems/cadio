//! Open a trusted design project, navigate its check report, and edit its authored Rust statements.
use super::{
    controls::{Window, button, pane, ui},
    state::Workbench,
};
use crate::{
    session::{
        Session,
        design::{FindingRow, inspect_builder},
    },
    source::active_design_file,
};
use nsh_core::{
    AlertDialogRequest, DialogButton, DialogButtonStyle, file_dialog::OpenDialog, prelude::*,
};
use serde_json::{Value, json};

#[derive(Clone, PartialEq)]
struct SourceLine {
    file: String,
    line: usize,
    text: String,
    params: Option<Value>,
    literals: Vec<String>,
}
#[derive(Clone, PartialEq)]
struct Report {
    name: String,
    header: String,
    status: String,
    notes: String,
    parts: Vec<String>,
    findings: Vec<(FindingRow, String)>,
    source: String,
    active_file: String,
    revealed: Option<SourceLine>,
    can_undo: bool,
}
impl Report {
    fn read(s: &Session) -> Option<Self> {
        let p = s.design()?;
        let file = active_design_file(p, s.design_reveal());
        let source = std::fs::read_to_string(p.dir.join(&file)).unwrap_or_default();
        let revealed = s.design_reveal().map(|(file, line, text)| {
            let params = p.record_at(file, *line).map(
                |(part, feature)| json!({"path":p.dir.join(file),"part":part,"feature":feature}),
            );
            let statement = p.statement_in(file, *line, &source).unwrap_or(text);
            SourceLine {
                file: file.clone(),
                line: *line,
                text: text.clone(),
                params,
                literals: crate::session::design::literals(statement)
                    .iter()
                    .map(|n| n.to_string())
                    .collect(),
            }
        });
        Some(Self {
            name: p.manifest.name.clone(),
            header: p.header.clone(),
            status: p.status_word().into(),
            notes: p.notes.clone(),
            parts: p.parts(),
            findings: p
                .findings
                .iter()
                .map(|f| {
                    (
                        f.clone(),
                        p.source_of(&f.entity)
                            .or_else(|| p.source_for_part(&f.entity))
                            .unwrap_or_default(),
                    )
                })
                .collect(),
            source,
            active_file: file,
            revealed,
            can_undo: s.has_design_undo(),
        })
    }
}

pub(super) fn open(w: Window) -> View {
    super::controls::pane(
        w,
        "design:open",
        super::controls::ui::action_button(
            w,
            "cadio.design:open",
            "Project…",
            super::controls::ui::ButtonVariant::Outline,
            move || {
                if let Err(reason) = super::native_panel::guard_open_panel() {
                    w.workbench_event(|_| {
                        Err(crate::session::CommandError::Refused(reason.clone()))
                    });
                    return Err(reason);
                }
                let tab = w.read(Workbench::active_tab_id);
                spawn(async move {
                    let paths = match super::native_panel::open_paths(
                        OpenDialog::folders().title("Open a Cadio design project"),
                    )
                    .await
                    {
                        Ok(Some(files)) => files,
                        Ok(None) => return,
                        Err(e) => {
                            w.workbench_event(|_| Err(crate::session::CommandError::Refused(e)));
                            return;
                        }
                    };
                    let Some(path) = paths.first() else {
                        return;
                    };
                    if tab != w.read(Workbench::active_tab_id) {
                        return;
                    }
                    let (name, builder) = match inspect_builder(path) {
                        Ok(info) => info,
                        Err(e) => {
                            w.workbench_event(|_| {
                                Err(crate::session::CommandError::Refused(e.to_string()))
                            });
                            return;
                        }
                    };
                    if !w.read(|s| s.session().is_design_builder_trusted(path, &builder)) {
                        let answer = match super::native_panel::alert_dialog(AlertDialogRequest {
                            id: 0,
                            title: Some(format!("Trust the builder for {name}?")),
                            message: Some(format!(
                                "Opening {} will run this project command on your computer:\n\n{builder}",
                                path.display()
                            )),
                            buttons: vec![
                                DialogButton {
                                    text: "Cancel".into(),
                                    style: DialogButtonStyle::Cancel,
                                },
                                DialogButton {
                                    text: "Trust and open".into(),
                                    style: DialogButtonStyle::Default,
                                },
                            ],
                            cancelable: true,
                            sheet: true,
                            input: None,
                        }) {
                            Ok(future) => future.await,
                            Err(reason) => {
                                w.workbench_event(|_| {
                                    Err(crate::session::CommandError::Refused(reason))
                                });
                                return;
                            }
                        };
                        if answer.index != 1 {
                            return;
                        }
                    }
                    if tab == w.read(Workbench::active_tab_id) {
                        w.workbench_event(|s| s.open_design_directory(path, &builder));
                    }
                });
                Ok(())
            },
        ),
    )
}

fn label(w: Window, word: impl Into<String>) -> View {
    let t = w.colors();
    view().flex_shrink_0().child(
        text(word.into())
            .text_size(px(t.text_caption))
            .text_color(crate::theme::nsh::foreground),
    )
}
fn literal(w: Window, n: usize, from: &str, base: &Value) -> View {
    let t = w.colors();
    let value = from.parse::<f64>().unwrap_or_default();
    let mut p = base.clone();
    p["from"] = json!(from);
    p["nth"] = json!(n);
    let args = stored(p.clone());
    let drag = signal(None::<(f32, i32)>);
    let step = |delta: f64| {
        let mut next = p.clone();
        next["to"] = json!(format!("{:.2}", value + delta));
        next
    };
    let token = view()
        .px(px(6.))
        .bg(crate::theme::nsh::secondary)
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |e: &ResponderEvent| drag.set(Some((e.page.x.0, 0))))
        .on_responder_move(move |e: &ResponderEvent| {
            if let Some((x, _)) = drag.get_untracked() {
                drag.set(Some((x, ((e.page.x.0 - x) / 12.).round() as i32)));
            }
        })
        .on_responder_release(move |_: &ResponderEvent| {
            if let Some((_, steps)) = drag.get_untracked()
                && steps != 0
            {
                let mut a = args.with(|v| v.clone());
                a["to"] = json!(format!("{:.2}", value + f64::from(steps) * 0.25));
                let _ = w.run("design.edit", a);
            }
            drag.set(None);
        })
        .on_responder_terminate(move |_: &ResponderEvent| drag.set(None))
        .child(
            text(move || {
                format!(
                    "{:.2}",
                    value + f64::from(drag.get().map_or(0, |p| p.1)) * 0.25
                )
            })
            .text_size(px(t.text_ui))
            .text_color(crate::theme::nsh::accent_ink),
        );
    view()
        .flex()
        .flex_row()
        .items_center()
        .child(button(
            w,
            format!("design:literal:{n}:less"),
            "−",
            "design.edit",
            step(-0.25),
        ))
        .child(pane(w, format!("design-literal:{n}:value"), token))
        .child(button(
            w,
            format!("design:literal:{n}:more"),
            "+",
            "design.edit",
            step(0.25),
        ))
}

pub(super) fn panel(w: Window) -> View {
    let t = w.colors();
    let key = computed(move || {
        w.changed.get();
        w.read(|s| (s.active_tab_id(), s.design_revision()))
    });
    let report = computed(move || {
        key.get();
        w.read(|s| Report::read(s.session()))
    });
    let picked = computed(move || {
        w.changed.get();
        w.read(|s| {
            let p = s.session().view().selection();
            p.preselect()
                .into_iter()
                .chain(p.picks())
                .find(|p| p.kind == cadio_viewer::PickKind::Face)
                .map(|p| (p.entity.to_string(), p.index))
        })
    });
    let amount = signal(1.5_f64);
    let picked = dynamic(move || {
        if let Some((entity, index)) = picked.get() {
            button(
                w,
                "design:pick",
                "Locate picked face",
                "design.pick",
                json!({"entity":entity,"index":index}),
            )
        } else {
            view()
        }
    });
    let body = dynamic(move || {
        let Some(r) = report.get() else {
            return view();
        };
        let revealed_line = r.revealed.as_ref().map(|s| s.line);
        let mut v = view()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(pane(
                w,
                format!("design:status:{}", r.status),
                label(w, format!("{} · {}", r.name, r.status)),
            ))
            .child(label(w, r.header));
        if !r.notes.trim().is_empty() {
            v = v.child(label(w, r.notes));
        }
        for part in &r.parts {
            v = v.child(button(
                w,
                format!("design:part:{part}"),
                part,
                "design.open_source",
                json!({"part":part}),
            ));
        }
        for (f, source) in r.findings {
            v = v.child(button(
                w,
                format!("design:finding:{}:{}", f.entity, f.subject),
                format!(
                    "{} · {} {} · {}  {}",
                    f.subject, f.value, f.outcome, f.entity, source
                ),
                "design.open_source",
                json!({"part":f.entity}),
            ));
        }
        if r.can_undo {
            v = v.child(button(
                w,
                "design:undo",
                "Undo source change",
                "edit.undo",
                json!({}),
            ));
        }
        if let Some(a) = r.revealed {
            v = v.child(pane(
                w,
                format!("design:source:{}:{}", a.file, a.line),
                label(w, format!("{}:{}\n{}", a.file, a.line, a.text)),
            ));
            if let Some(p) = a.params {
                let mut literals = view().flex().flex_row().flex_wrap().gap(px(2.));
                for (n, num) in a.literals.iter().enumerate() {
                    literals = literals.child(literal(w, n, num, &p));
                }
                v = v.child(pane(w, "design:literals", literals));
                let controls = view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(super::controls::local_button(
                        w,
                        "design:add:amount:less",
                        "−",
                        move || amount.update(|x| *x = (*x - 0.25).max(0.25)),
                    ))
                    .child(pane(
                        w,
                        "design:add:amount",
                        view().child(
                            text(move || format!("{:.2} mm", amount.get()))
                                .text_size(px(t.text_ui))
                                .text_color(crate::theme::nsh::foreground),
                        ),
                    ))
                    .child(super::controls::local_button(
                        w,
                        "design:add:amount:more",
                        "+",
                        move || amount.update(|x| *x = (*x + 0.25).min(100.)),
                    ));
                v=v.child(controls).child(dynamic(move||{
                    let val=amount.get();let mut adders=view().flex().flex_row().flex_wrap().gap(px(2.));
                    for (id,title) in [("shell","+ Hollow"),("fillet","+ Round"),("join","+ Join")]{
                        adders=adders.child(button(w,format!("design:add:{id}"),title,"design.add",json!({"path":p["path"],"part":p["part"],"after":p["feature"],"statement":id,"amount":val})));
                    }pane(w,"design:adders",adders)
                }));
            }
        }
        if !r.source.is_empty() {
            let file = stored(r.active_file.clone());
            v = v.child(label(w, r.active_file));
            let mut list = view().flex().flex_col();
            for (i, line) in r.source.lines().enumerate() {
                let n = i + 1;
                list = list.child(pane(
                    w,
                    format!("design:line:{n}"),
                    view()
                        .h(px(22.))
                        .flex_shrink_0()
                        .bg(move || {
                            if revealed_line == Some(n) {
                                crate::theme::nsh::accent_soft()
                            } else {
                                crate::theme::nsh::card()
                            }
                        })
                        .child(
                            text(format!("{n:>3}  {line}"))
                                .number_of_lines(1)
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::foreground),
                        )
                        .on_press(move |_: &PressEvent| {
                            w.workbench_event(|s| {
                                s.reveal_design_line(&file.with(|f| f.clone()), n);
                                Ok(())
                            });
                        })
                        .on_mouse_enter(move |_: &MouseEvent| {
                            let _ = w.run("ui.source_hover", json!({"line":n}));
                        }),
                ));
            }
            let element = element_ref();
            let anchor = element;
            v = v.child(pane(
                w,
                "design:source",
                view().h(px(255.)).child(
                    scroll()
                        .element_ref(&element)
                        .h_full()
                        .on_layout(move |_: &Bounds<Points>| {
                            if let Some(n) = revealed_line {
                                anchor.scroll_to(
                                    point(px(0.), px(n.saturating_sub(2) as f32 * 22.)),
                                    false,
                                );
                            }
                        })
                        .child(list.on_mouse_leave(move |_: &MouseEvent| {
                            let _ = w.run("ui.source_hover", json!({}));
                        })),
                ),
            ));
        }
        v
    });
    pane(
        w,
        "design",
        view()
            .flex()
            .flex_col()
            .w(px(360.))
            .h_full()
            .bg(crate::theme::nsh::card)
            .child(ui::panel_header(w, "Design", None, None))
            .child(
                view()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .px(px(8.))
                    .pt(px(6.))
                    .child(picked)
                    .child(scroll().flex_1().min_h(px(0.)).child(body)),
            ),
    )
}
