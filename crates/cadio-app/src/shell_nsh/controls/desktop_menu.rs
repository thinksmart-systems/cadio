use super::*;
pub(super) fn install(w: Window, updater: super::super::updates::Updater) {
    use nsh_core::{
        desktop::MenuRole,
        element::desktop::{MenuItem as Item, set_application_menu},
    };
    let command = |title: &str, id: &'static str| {
        Item::new(title).on_select(move || {
            let _ = w.run(id, json!({}));
        })
    };
    let channel = |title: &str, name: &'static str| {
        Item::new(title)
            .disabled(!updater.installed())
            .on_select(move || updater.channel(name))
    };
    set_application_menu(Some(vec![
        Item::submenu(
            "Cadio",
            [
                Item::role(MenuRole::About),
                Item::separator(),
                Item::new("Check for Updates…")
                    .disabled(!updater.installed())
                    .on_select(move || updater.check()),
                Item::submenu(
                    "Update Channel",
                    [channel("Stable", "stable"), channel("Beta", "beta")],
                ),
                Item::separator(),
                Item::role(MenuRole::Hide),
                Item::role(MenuRole::Quit),
            ],
        ),
        Item::submenu(
            "File",
            [
                command("New Document", "ui.new_tab"),
                command("Open…", "ui.picker"),
                command("Save", "doc.save"),
                command("Close Tab", "ui.close_tab"),
            ],
        ),
        Item::submenu(
            "Edit",
            [
                command("Undo Document", "edit.undo"),
                command("Redo Document", "doc.redo"),
                Item::separator(),
                Item::role(MenuRole::Cut),
                Item::role(MenuRole::Copy),
                Item::role(MenuRole::Paste),
                Item::role(MenuRole::SelectAll),
            ],
        ),
        Item::submenu(
            "View",
            [
                command("Fit Model", "view.fit"),
                command("Toggle Theme", "ui.toggle_theme"),
                Item::role(MenuRole::ToggleFullScreen),
            ],
        ),
        Item::submenu(
            "Window",
            [Item::role(MenuRole::Minimize), Item::role(MenuRole::Zoom)],
        ),
    ]));
}
