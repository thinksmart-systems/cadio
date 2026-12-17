//! The document owns the temporary geometry. All three input modes update that transaction.
use super::*;
use crate::session::params::{ParamRow, pending_rows};

fn field(w: Window, row: ParamRow) -> View {
    let name = format!("param:{}", row.key);
    let r = stored(row);
    let t = w.colors();
    let drag = signal(None::<(f32, f32)>);
    let focus = element_ref();
    let current = computed(move || {
        w.changed.get();
        w.read(|s| {
            r.with(|r| {
                pending_rows(&s.registry, s.session().pending())
                    .into_iter()
                    .find(|f| f.key == r.key)
            })
        })
    });
    let change = move |value: f32| {
        let (command, params) = r.with(|r| (r.command, r.parameters(value)));
        let _ = w.run(command, params);
    };
    let label = r.with(|r| r.label.clone());
    let slider = view()
        .focusable(true)
        .element_ref(&focus)
        .w(px(90.))
        .h(px(t.control_height))
        .child(
            text(move || {
                current
                    .get()
                    .map(|r| format!("{label}   {:.2}", r.value))
                    .unwrap_or_default()
            })
            .text_color(crate::theme::nsh::foreground),
        )
        .on_press_down(move |e: &PressEvent| {
            focus.focus();
            if let Some(r) = current.get() {
                drag.set(Some((e.position.x.0, r.fraction())))
            }
        })
        .on_mouse_move(move |e: &MouseEvent| {
            if e.pressed_button == Some(MouseButton::Left) {
                if let (Some((x, f)), Some(r)) = (drag.get_untracked(), current.get()) {
                    change(r.value_at(f + (e.position.x.0 - x) / 160.));
                }
            } else {
                drag.set(None);
            }
        })
        .on_press_up(move |_: &PressEvent| drag.set(None))
        .on_key_down(move |e: &KeyEvent| {
            let step = match e.key.as_str() {
                "ArrowLeft" | "Left" => -0.01,
                "ArrowRight" | "Right" => 0.01,
                _ => return,
            };
            if let Some(r) = current.get() {
                change(r.value_at(r.fraction() + step));
            }
        });
    let pending_key = r.with(|row| row.key.clone());
    let input_parts = use_input_parts(InputPartsConfig::new(
        format!("cadio.pending:{pending_key}:input"),
        r.with(|row| row.label.clone()),
        move || {
            w.read(|s| {
                r.with(|row| {
                    if let Some(draft) = s.pending_input(&row.key) {
                        return draft.to_owned();
                    }
                    pending_rows(&s.registry, s.session().pending())
                        .into_iter()
                        .find(|f| f.key == row.key)
                        .map_or_else(String::new, |f| f.value.to_string())
                })
            })
        },
        move |text| {
            w.workbench_event(|s| {
                r.with(|row| s.edit_pending_input(&row.key, text));
                Ok(())
            });
            Ok(())
        },
    ));
    let submit_parts = input_parts.clone();
    let editor = input_parts
        .bind_text_input(
            input()
                .test_id(&format!("{name}:input"))
                .flex_1()
                .h(px(t.control_height))
                .value(move || {
                    w.changed.get();
                    w.read(|s| {
                        current.with(|row| {
                            row.as_ref().map_or_else(String::new, |row| {
                                s.pending_input(&row.key)
                                    .map_or_else(|| row.value.to_string(), str::to_owned)
                            })
                        })
                    })
                })
                .text_color(crate::theme::nsh::foreground),
        )
        .on_submit(move |text: &str| {
            let _ = submit_parts.set_value(text);
        });
    row_container().child(pane(w, name, slider)).child(editor)
}
fn row_container() -> View {
    view().flex().flex_row().items_center().gap(px(4.))
}
pub(super) fn panel(w: Window) -> impl IntoElement {
    let active = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.session()
                .pending()
                .filter(|_| !s.task_owns_pending())
                .map(|p| p.label().to_owned())
        })
    });
    dynamic(move || {
        if active.get().is_none() {
            return view();
        }
        let mut panel = col().gap(px(4.));
        for row in w.read(|s| pending_rows(&s.registry, s.session().pending())) {
            panel = panel.child(field(w, row));
        }
        panel.child(
            row_container()
                .child(button(
                    w,
                    "panel:commit",
                    "Apply",
                    "doc.commit_body",
                    json!({}),
                ))
                .child(button(
                    w,
                    "panel:cancel",
                    "Cancel",
                    "doc.cancel_body",
                    json!({}),
                )),
        )
    })
}

/// Keep the two common entry points in the fixed inspector footer.
pub(super) fn ready(w: Window) -> impl IntoElement {
    let visible = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.session().pending().is_none()
                && s.task.is_none()
                && !s.sketch_open()
                && s.session().features().is_empty()
        })
    });
    dynamic(move || {
        if !visible.get() {
            return view();
        }
        let t = w.colors();
        let key = |id| {
            w.read(|s| s.registry.get(id).and_then(|c| c.shortcut))
                .map(super::super::shortcuts::label)
                .unwrap_or_default()
        };
        let hints = format!(
            "{} · add body      {} · preview",
            key("doc.create_body"),
            key("doc.begin_body")
        );
        col()
            .h(px(46.))
            .gap(px(3.))
            .pt(px(6.))
            .border_t(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                row_container()
                    .gap(px(t.gap))
                    .child(
                        button(
                            w,
                            "panel:add_body",
                            "Add body",
                            "doc.create_body",
                            json!({}),
                        )
                        .h(px(22.))
                        .flex_1()
                        .justify_center(),
                    )
                    .child(
                        button(
                            w,
                            "panel:begin_body",
                            "Preview",
                            "doc.begin_body",
                            json!({}),
                        )
                        .h(px(22.))
                        .flex_1()
                        .justify_center(),
                    ),
            )
            .child(
                text(hints)
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::muted_foreground)
                    .self_center(),
            )
    })
}
