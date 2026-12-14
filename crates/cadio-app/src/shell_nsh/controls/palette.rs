//! Native command palette backed by `nsh_ui_sdk::CommandPaletteParts`.
use super::*;
use nsh_ui_sdk::{CommandPaletteItem, CommandPalettePartsConfig, use_command_palette_parts};

pub(super) fn render(w: Window) -> View {
    let t = w.colors();
    let query_rev = signal(0_u64);
    let palette_parts = use_command_palette_parts(
        CommandPalettePartsConfig::new(
            "cadio.command_palette",
            "Command palette",
            move || w.read(|s| s.palette),
            move |open| {
                if open {
                    if !w.read(|s| s.palette) {
                        w.run("ui.palette", json!({}))
                    } else {
                        Ok(())
                    }
                } else {
                    w.workbench_event(|s| {
                        s.palette = false;
                        s.query.clear();
                        Ok(())
                    });
                    Ok(())
                }
            },
        )
        .items_fn(move || {
            w.read(|s| {
                s.registry
                    .commands()
                    .iter()
                    .filter(|c| !matches!(c.id, "ui.palette_run" | "system.press" | "ui.task"))
                    .map(|c| {
                        let mut item = CommandPaletteItem::new(c.id, c.label)
                            .group(c.group.label())
                            .keywords([c.id, c.group.label()]);
                        if let Some(shortcut) = c.shortcut {
                            item = item.shortcut(super::super::shortcuts::label(shortcut));
                        }
                        if let Some(reason) = c.unavailable_reason(s.session()) {
                            item = item.disabled_reason(reason);
                        }
                        item
                    })
                    .collect()
            })
        })
        .on_select(move |id| {
            let _ = w.run("ui.palette_run", json!({"command": id}));
        }),
    );
    let query = computed(move || {
        w.changed.get();
        w.read(|s| s.query.clone())
    });
    let change_parts = palette_parts.clone();
    let field = palette_parts
        .bind_input(
            input()
                .placeholder("Find command by name, identifier or group")
                .h(px(t.control_height))
                .bg(crate::theme::nsh::secondary)
                .text_color(crate::theme::nsh::foreground),
        )
        .on_change(move |v: &str| {
            change_parts.set_query(v);
            query_rev.update(|n| *n = n.wrapping_add(1));
            let _ = w.run("ui.picker_query", json!({"query": v}));
        });
    col()
        .w_full()
        .h(px(230.))
        .p(px(6.))
        .bg(crate::theme::nsh::muted)
        .child(field)
        .child(scroll().flex_1().child(dynamic(move || {
            query_rev.get();
            let q = query.get();
            if palette_parts.query() != q {
                palette_parts.set_query(&q);
            }
            let mut list = col().gap(px(2.));
            for item in palette_parts.filtered_items() {
                let caption = format!(
                    "{}    {}    {}",
                    item.label,
                    item.group.as_deref().unwrap_or(""),
                    item.disabled_reason
                        .as_deref()
                        .or(item.shortcut.as_deref())
                        .unwrap_or("")
                );
                let id = item.key;
                list = list.child(button(
                    w,
                    format!("palette:{id}"),
                    caption,
                    "ui.palette_run",
                    json!({"command": id}),
                ));
            }
            list
        })))
}
