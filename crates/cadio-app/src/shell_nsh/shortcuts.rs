//! Registry shortcuts use the host's primary modifier. Native inputs retain their editing keys.
use super::{controls::Window, state::Workbench};
use crate::session::builtin::SourceMode;
use nsh_core::{
    element::{KeyOptions, on_key_with},
    keymap::When,
};
use serde_json::{Value, json};

fn chord(keys: &str) -> String {
    keys.split('-')
        .map(|s| if s == "ctrl" { "mod" } else { s })
        .collect::<Vec<_>>()
        .join("+")
}
pub(super) fn label(keys: &str) -> String {
    nsh_core::element::key_label(&chord(keys))
}

fn declared(w: &Workbench) -> Vec<(String, &'static str)> {
    let mut all = w
        .registry
        .commands()
        .iter()
        .filter_map(|command| Some((chord(command.shortcut?), command.id)))
        .collect::<Vec<_>>();
    // Closing a document tab is a desktop window convention. Keep the native
    // alias until the table declares one, without overriding a future binding.
    if !all.iter().any(|(key, _)| key == "mod+w") {
        all.push(("mod+w".into(), "ui.close_tab"));
    }
    all
}
fn focus_policy(id: &str) -> When {
    match id {
        "ui.escape" | "doc.load_text" => When::Always,
        // Platform text fields decide whether they use one of these chords.
        "doc.save" | "ui.close_tab" | "ui.new_tab" | "ui.palette" | "ui.picker" | "ui.switcher"
        | "ui.toggle_text" => When::Auto,
        _ => When::NotEditing,
    }
}
pub(super) fn install(w: Window) {
    let mut bound = std::collections::BTreeSet::new();
    for (key, id) in w.read(declared) {
        if id != "doc.load_text" {
            bound.insert(key.clone());
            bind(w, &key, Some(id));
        }
    }
    for &key in super::adaptive_rail::RAIL_SHORTCUT_KEYS {
        if !bound.contains(key) {
            bind(w, key, None);
        }
    }
    on_key_with(
        "mod+i",
        KeyOptions {
            when: When::Auto,
            ..Default::default()
        },
        move |_| {
            w.workbench_event(|s| {
                if !s.quit_dialog {
                    s.toggle_agent_bar();
                }
                Ok(())
            });
        },
    );
}
// Keep source submission local to the lifetime of the pane. A closed editor
// must leave this keystroke available to the active native control.
pub(super) fn install_source(w: Window) {
    if let Some(key) = w.read(|s| {
        s.registry
            .get("doc.load_text")
            .and_then(|c| c.shortcut)
            .map(chord)
    }) {
        bind(w, &key, Some("doc.load_text"));
        // Existing Mac editor users can still apply with physical Control+Return.
        if key == "mod+enter" && nsh_core::element::apple_keys() {
            bind(w, "ctrl+enter", Some("doc.load_text"));
        }
    }
}
fn bind(w: Window, key: &str, id: Option<&'static str>) {
    let key_owned = key.to_owned();
    let when = id.map_or(When::NotEditing, focus_policy);
    let over_focused = if id == Some("doc.load_text") {
        nsh_core::keymap::OverFocused::Always
    } else {
        Default::default()
    };
    let pass_through = id == Some("select.next") || key.chars().count() == 1;
    on_key_with(
        key,
        KeyOptions {
            when,
            // The product Apply command owns this chord even while the Rust editor
            // has focus. Its ordinary Return still inserts an indented newline.
            over_focused,
            // Tab moves focus. Printable hotkeys can also belong to a focused
            // sketch canvas (e.g. the x in 8x4 or f in =flange).
            pass_through,
            ..Default::default()
        },
        move |_| {
            let resolved = w.read(|s| {
                if !s.quit_dialog
                    && !s.switcher
                    && !s.picker
                    && !s.palette
                    && s.closing_tab().is_none()
                    && s.menu.is_none()
                    && s.ribbon_menu.is_none()
                    && !s.focus_create_open()
                    && !s.focus_inspect_popover_open()
                    && !s.source_scrubbing()
                    && s.gizmo().inline.is_none()
                    && !(s.panels().source && s.source().editing)
                    && !s.sketch_open()
                    && s.typed.active().is_none()
                    && s.mate_preview.is_none()
                    && s.task.is_none()
                    && let Some(rail) = super::adaptive_rail::rail_shortcut_action(s, &key_owned)
                {
                    return Some(rail);
                }
                id.and_then(|cmd| action(s, cmd))
            });
            if let Some((command, params)) = resolved {
                let _ = w.run(command, params);
            }
        },
    );
}
pub(super) fn action(s: &Workbench, id: &'static str) -> Option<(&'static str, Value)> {
    if s.quit_dialog {
        return None;
    }
    let simple = |cmd| Some((cmd, json!({})));
    if id == "ui.escape" {
        return simple(id);
    }
    // The focused control owns Return in a switcher, confirmation, or open menu.
    if s.switcher
        || s.picker
        || s.palette
        || s.closing_tab().is_some()
        || s.menu.is_some()
        || s.ribbon_menu.is_some()
        || (s.focus_create_open() && id != "sketch.begin")
        || s.focus_inspect_popover_open()
    {
        return None;
    }
    if s.source_scrubbing() {
        return match id {
            "doc.commit_body" | "doc.load_text" => {
                Some(("ui.source_scrub", json!({"commit":true})))
            }
            "ui.toggle_text" => simple(id),
            _ => None,
        };
    }
    if s.gizmo().direct.inline.is_some() || s.gizmo().joint.inline.is_some() {
        return None;
    }
    if let Some((name, value)) = &s.gizmo().inline {
        return if id == "doc.commit_body" {
            value
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| {
                    (
                        "ui.gizmo_set",
                        json!({"handle":name,"value":s.inline_gizmo_value(name,v)}),
                    )
                })
        } else {
            None
        };
    }
    if id == "doc.load_text" {
        if !s.panels().source {
            return None;
        }
        return match s.source().mode {
            SourceMode::Rust if s.source().editing => {
                Some(("doc.apply_rust_dsl", json!({"source":s.source_display()})))
            }
            SourceMode::Program => simple(id),
            _ => None,
        };
    }
    if s.panels().source && s.source().editing && id != "ui.toggle_text" {
        return None;
    }
    if s.sketch_open() {
        return match id {
            "doc.commit_body" if !s.sketch_buffer().is_empty() => {
                Some(("sketch.input", json!({"value":s.sketch_buffer()})))
            }
            "doc.commit_body" => simple("sketch.close"),
            _ if !s.sketch_buffer().is_empty() => None,
            "edit.undo" => simple("sketch.undo_point"),
            "view.fit" | "view.projection" | "view.style_next" => simple(id),
            _ => None,
        };
    }
    if let Some((kind, _)) = s.typed.active() {
        return if id == "doc.commit_body" {
            Some((kind, json!({"commit":true})))
        } else {
            None
        };
    }
    if let Some((ref mate, value)) = s.mate_preview {
        return if id == "doc.commit_body" {
            Some((
                "ui.mate_preview",
                json!({"id":mate,"value":value,"commit":true}),
            ))
        } else {
            None
        };
    }
    if s.task.is_some() {
        return match id {
            "doc.commit_body" => simple("ui.task_commit"),
            "view.fit" | "view.projection" | "view.style_next" => simple(id),
            _ => None,
        };
    }
    if !s.command_available(id) {
        return None;
    }
    let command = s.registry.get(id)?;
    let args = match command.selection_param {
        Some(key) if command.selection_is_array() => {
            json!({key:s.session().selected_feature_ids()})
        }
        Some(key) => json!({key:s.session().selected_feature_id()?}),
        None => json!({}),
    };
    Some((id, args))
}
#[cfg(test)]
mod tests;
