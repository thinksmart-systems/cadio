//! Window commands use the SDK's button behavior and the same published press path.
use super::*;
use crate::workspace::{Layout, Mode};

pub(super) fn action(w: Window, name: &'static str, label: &'static str, selected: bool) -> View {
    let t = w.colors();
    let params = json!({"name":name});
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
    let tab = matches!(
        name,
        "workspace:model" | "workspace:code" | "workspace:review"
    );
    let v = row()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .min_w(px(28.))
        .px(px(6.))
        .style_when(tab, |v| v.w(px(65.)).pt(px(2.)).border_b(px(2.)))
        .h(px(if tab { t.app_bar_height - 1. } else { 25. }))
        .bg(move || {
            if selected && !tab {
                crate::theme::nsh::secondary()
            } else {
                crate::theme::nsh::card()
            }
        })
        .border_color(move || {
            if selected && tab {
                crate::theme::nsh::accent()
            } else if selected {
                crate::theme::nsh::secondary()
            } else {
                crate::theme::nsh::card()
            }
        })
        .hover(move |v| v.bg(crate::theme::nsh::secondary))
        .child(
            text(label)
                .text_size(px(if tab {
                    crate::theme::type_scale::PANEL_TITLE
                } else if name == "workspace:new" {
                    t.text_lead
                } else {
                    t.text_ui
                }))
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
        parts.bind_trigger(v),
    )
}

pub(super) fn modes(w: Window) -> View {
    let mode = computed(move || {
        w.changed.get();
        w.read(Workbench::mode)
    });
    row()
        .flex_shrink_0()
        .child(dynamic(move || mode_buttons(w, mode.get())))
}

fn mode_buttons(w: Window, mode: Mode) -> View {
    row()
        .flex_shrink_0()
        .child(action(w, "workspace:model", "Model", mode == Mode::Model))
        .child(action(w, "workspace:code", "Code", mode == Mode::Code))
        .child(action(
            w,
            "workspace:review",
            "Review",
            mode == Mode::Review,
        ))
}

pub(super) fn has_task(s: &Workbench) -> bool {
    s.task.is_some() || s.typed.active().is_some() || s.typed_preview_error.is_some()
}

pub(super) fn layout(w: Window) -> Memo<Layout> {
    computed(move || {
        w.changed.get();
        w.read(|s| {
            s.workspace.visible(
                s.mode(),
                s.window_width,
                has_task(s),
                s.imported_workspace(),
            )
        })
    })
}

pub(super) fn docks(w: Window) -> View {
    let visible = layout(w);

    let right = computed(move || visible.get().side);
    let history = computed(move || visible.get().history);
    row()
        .gap(px(2.))
        .flex_shrink_0()
        .child(dynamic(move || {
            action(w, "workspace:history", "⊟", history.get()).w(px(29.))
        }))
        .child(dynamic(move || {
            action(w, "workspace:side", "◨", right.get()).w(px(29.))
        }))
}
