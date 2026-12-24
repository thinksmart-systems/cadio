use super::*;
use nsh_ui_sdk::{PopoverPartsConfig, use_popover_parts};

fn is_temp_test_path(path: &str) -> bool {
    path.starts_with("/var/folders/")
        || path.starts_with("/private/var/folders/")
        || path.starts_with("/tmp/")
        || path.starts_with("/private/tmp/")
}

fn short_recent_label(path: &str) -> String {
    let p = std::path::Path::new(path);
    let file = p
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(path);
    match p
        .parent()
        .and_then(|d| d.file_name())
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
    {
        Some(parent) => format!("{file}  ·  {parent}"),
        None => file.to_owned(),
    }
}

pub(super) fn panels(w: Window) -> View {
    let closing = computed(move || {
        w.changed.get();
        w.read(Workbench::closing_tab)
    });
    col().child(dynamic(move || {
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
}

/// Anchored floating `280px` Swiss document/project dropdown popover beneath `appbar:switcher`.
pub(super) fn switcher_overlay(w: Window) -> impl IntoElement {
    let choosing = computed(move || {
        w.changed.get();
        w.read(|s| s.switcher)
    });
    let popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.switcher",
        "Documents",
        move || w.read(|s| s.switcher),
        move |next| {
            w.workbench_event(|s| {
                s.switcher = next;
                Ok(())
            });
        },
    ));
    dynamic(move || {
        if !choosing.get() {
            return view().hidden();
        }
        let t = w.colors();
        let popover_w = 280.0_f32;
        let (x, y) = w.read(|s| {
            s.handles
                .get("appbar:switcher")
                .map(|h| {
                    let clamped_x =
                        h.x.min((s.window_width - popover_w - 8.0).max(8.0))
                            .max(8.0);
                    (clamped_x, h.y + h.height + 4.0)
                })
                .unwrap_or((12.0, t.app_bar_height + 4.0))
        });

        let tabs = w.read(|s| s.tabs().tabs);
        let section_label = |label: &'static str| {
            view().px(px(10.)).pt(px(8.)).pb(px(4.)).child(
                text(label)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(crate::theme::nsh::muted_foreground),
            )
        };

        let mut rows = col().w_full().pb(px(6.));
        rows = rows.child(section_label("Open documents"));
        for tab in &tabs {
            let label = format!("{}{}", tab.title, if tab.dirty { " •" } else { "" });
            let idx = tab.index;
            let active = tab.active;
            let switch_btn = button(
                w,
                format!("switcher:tab:{idx}"),
                label,
                "ui.switch_tab",
                json!({"index": idx}),
            )
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .h(px(26.))
            .bg(move || {
                if active {
                    crate::theme::nsh::accent_soft()
                } else {
                    AdaptiveColor::TRANSPARENT
                }
            });
            let close_btn = button(
                w,
                format!("appbar:tab:close:{idx}"),
                "×",
                "ui.close_tab",
                json!({"index": idx}),
            )
            .w(px(22.))
            .h(px(22.))
            .px(px(0.))
            .justify_center()
            .bg(AdaptiveColor::TRANSPARENT);
            rows = rows.child(
                row()
                    .w_full()
                    .px(px(6.))
                    .gap(px(4.))
                    .child(switch_btn)
                    .child(close_btn),
            );
        }

        rows = rows
            .child(
                view()
                    .w_full()
                    .h(px(1.))
                    .my(px(4.))
                    .bg(crate::theme::nsh::border),
            )
            .child(section_label("Actions"))
            .child(
                col()
                    .px(px(6.))
                    .gap(px(2.))
                    .child(
                        button(
                            w,
                            "switcher:new_tab",
                            "New document",
                            "ui.new_tab",
                            json!({}),
                        )
                        .w_full()
                        .h(px(26.))
                        .bg(AdaptiveColor::TRANSPARENT),
                    )
                    .child(
                        button(w, "appbar:open", "Open file…", "ui.picker", json!({}))
                            .w_full()
                            .h(px(26.))
                            .bg(AdaptiveColor::TRANSPARENT),
                    )
                    .child(
                        button(w, "appbar:save", "Save", "doc.save", json!({}))
                            .w_full()
                            .h(px(26.))
                            .bg(AdaptiveColor::TRANSPARENT),
                    )
                    .child(
                        ribbon::menu_button(
                            w,
                            crate::ribbon::RibbonMenu::Export,
                            "appbar:export",
                            "Export…",
                        )
                        .w_full()
                        .h(px(26.))
                        .bg(AdaptiveColor::TRANSPARENT),
                    )
                    .child(super::super::design::open(w)),
            );

        let paths: Vec<String> = crate::session::program::recent_paths()
            .into_iter()
            .filter(|p| !is_temp_test_path(p))
            .take(8)
            .collect();
        if !paths.is_empty() {
            rows = rows
                .child(
                    view()
                        .w_full()
                        .h(px(1.))
                        .my(px(4.))
                        .bg(crate::theme::nsh::border),
                )
                .child(section_label("Recently opened"));
            for (i, path) in paths.iter().enumerate() {
                rows = rows.child(
                    view().px(px(6.)).child(
                        button(
                            w,
                            format!("switcher:recent:{i}"),
                            short_recent_label(path),
                            "ui.open_tab",
                            json!({"path": path}),
                        )
                        .w_full()
                        .h(px(26.))
                        .overflow_hidden()
                        .bg(AdaptiveColor::TRANSPARENT),
                    ),
                );
            }
        }

        let recent_h = if paths.is_empty() {
            0.0
        } else {
            38.0 + paths.len() as f32 * 26.0
        };
        let card_h = (30.0 + tabs.len() as f32 * 26.0 + 38.0 + 5.0 * 28.0 + recent_h + 16.0)
            .clamp(180.0, 380.0);
        let card = popover.bind_content(
            col()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(popover_w))
                .h(px(card_h))
                .bg(crate::theme::nsh::card)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(scroll().flex_1().min_h(px(0.)).child(rows)),
        );

        view()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w_full()
            .h_full()
            .z_index(32)
            .child(popover.bind_backdrop(view().absolute().w_full().h_full()))
            .child(pane(w, "switcher", card))
    })
}
