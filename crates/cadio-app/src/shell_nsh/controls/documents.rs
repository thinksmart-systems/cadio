use super::*;
pub(super) fn panels(w: Window) -> View {
    let closing = computed(move || {
        w.changed.get();
        w.read(Workbench::closing_tab)
    });
    let choosing = computed(move || {
        w.changed.get();
        w.read(|s| s.switcher)
    });
    col()
        .child(dynamic(move || {
            let Some((index, title)) = closing.get() else {
                return view();
            };
            let t = w.colors();
            pane(
                w,
                "confirm",
                row()
                    .h(px(t.row_height))
                    .px(px(8.))
                    .bg(crate::theme::nsh::muted)
                    .gap(px(8.))
                    .child(
                        text(format!("Discard unsaved changes to {title}?"))
                            .text_color(crate::theme::nsh::foreground),
                    )
                    .child(ui::command_button(
                        w,
                        "confirm:cancel",
                        "Keep editing",
                        "ui.escape",
                        json!({}),
                        ui::ButtonVariant::Outline,
                    ))
                    .child(ui::command_button(
                        w,
                        "confirm:close",
                        "Discard and close",
                        "ui.close_tab",
                        json!({"index": index, "discard": true}),
                        ui::ButtonVariant::Accent,
                    )),
            )
        }))
        .child(dynamic(move || {
            if !choosing.get() {
                return view();
            }
            let tabs = w.read(|s| s.tabs().tabs);
            let mut rows = col()
                .gap(px(2.))
                .child(file_tools(w).child(button(
                    w,
                    "switcher:new_tab",
                    "New",
                    "ui.new_tab",
                    json!({}),
                )))
                .child(text("Open documents").text_color(crate::theme::nsh::dim));
            if tabs.len() == 1 {
                rows = rows.child(super::super::design::open(w));
                rows = rows.child(button(
                    w,
                    "appbar:tab:close:0",
                    "Close document",
                    "ui.close_tab",
                    json!({"index":0}),
                ));
            }
            for tab in tabs {
                let title = if tab.active {
                    format!("▸ {}", tab.title)
                } else {
                    tab.title
                };
                rows = rows.child(button(
                    w,
                    format!("switcher:tab:{}", tab.index),
                    title,
                    "ui.switch_tab",
                    json!({"index":tab.index}),
                ));
            }
            let paths = crate::session::program::recent_paths();
            if !paths.is_empty() {
                rows = rows.child(text("Recently opened").text_color(crate::theme::nsh::dim));
                for (i, path) in paths.iter().enumerate() {
                    rows = rows.child(button(
                        w,
                        format!("switcher:recent:{i}"),
                        path,
                        "ui.open_tab",
                        json!({"path":path}),
                    ));
                }
            }
            pane(
                w,
                "switcher",
                col()
                    .w_full()
                    .max_h(px(220.))
                    .bg(crate::theme::nsh::card)
                    .child(scroll().flex_1().min_h(px(0.)).child(rows))
                    .child(button(w, "switcher:close", "Close", "ui.escape", json!({}))),
            )
        }))
}
