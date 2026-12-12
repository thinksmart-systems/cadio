//! Window commands use the SDK's button behavior and the same published press path.
use super::*;
use crate::workspace::Mode;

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
        .justify_center()
        .min_w(px(28.))
        .px(px(6.))
        .style_when(tab, |v| v.w(px(65.)).pt(px(3.)))
        .h(px(if tab { t.app_bar_height - 1. } else { 25. }))
        .bg(if selected && !tab {
            color!(t, chip)
        } else {
            color!(t, card)
        })
        .border_b(px(2.))
        .border_color(if selected && tab {
            color!(t, accent)
        } else if selected {
            color!(t, chip)
        } else {
            color!(t, card)
        })
        .hover(move |v| v.bg(color!(t, hover)))
        .child(
            text(label)
                .text_size(px(if tab {
                    crate::theme::type_scale::PANEL_TITLE
                } else if name == "workspace:new" {
                    t.text_lead
                } else {
                    t.text_ui
                }))
                .text_color(if selected {
                    color!(t, ink)
                } else {
                    color!(t, dim)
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
