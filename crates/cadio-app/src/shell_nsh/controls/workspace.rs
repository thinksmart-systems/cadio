//! Window commands use the SDK's button behavior and the same published press path.
use super::*;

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
    let v = row()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .min_w(px(28.))
        .px(px(6.))
        .h(px(25.))
        .bg(move || {
            if selected {
                crate::theme::nsh::secondary()
            } else {
                crate::theme::nsh::card()
            }
        })
        .border_color(move || {
            if selected {
                crate::theme::nsh::secondary()
            } else {
                crate::theme::nsh::card()
            }
        })
        .hover(move |v| v.bg(crate::theme::nsh::secondary))
        .child(
            text(label)
                .text_size(px(if name == "workspace:new" {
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
