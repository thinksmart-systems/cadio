//! Commands reachable from the keyboard.
//!
//! A binding carries the command id it runs, so a keystroke, a tile and a remote
//! caller all reach the same command through the same path. The bindings are
//! derived from the command table, which keeps the shortcuts a caller reads from
//! `system.commands` from drifting away from the ones the window honours.

use gpui_kit::{Action, KeyBinding};
use schemars::JsonSchema;
use serde::Deserialize;

/// Run a registered command by id.
#[derive(Clone, PartialEq, Debug, Deserialize, JsonSchema, Action)]
#[action(namespace = cadio)]
pub struct RunCommand {
    pub id: String,
}

/// One binding per declared shortcut, in command-table order.
pub fn bindings() -> Vec<KeyBinding> {
    crate::session::builtin()
        .into_iter()
        .filter_map(|command| {
            let keys = command.shortcut?;
            Some(KeyBinding::new(
                keys,
                RunCommand {
                    id: command.id.to_owned(),
                },
                None,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declared() -> Vec<&'static str> {
        crate::session::builtin()
            .into_iter()
            .filter_map(|command| command.shortcut)
            .collect()
    }

    #[test]
    fn every_declared_shortcut_is_bound() {
        let shortcuts = declared();
        assert!(
            !shortcuts.is_empty(),
            "the command table declares shortcuts"
        );
        assert_eq!(
            bindings().len(),
            shortcuts.len(),
            "a declared shortcut that is not bound would be advertised and dead"
        );
    }

    #[test]
    fn a_shortcut_is_bound_once() {
        let mut shortcuts = declared();
        shortcuts.sort_unstable();
        let unique = shortcuts.len();
        shortcuts.dedup();
        assert_eq!(unique, shortcuts.len(), "two commands claim the same keys");
    }

    #[test]
    fn every_shortcut_parses() {
        // `KeyBinding::new` panics on a malformed keystroke such as "ctrl-".
        for command in crate::session::builtin() {
            if let Some(keys) = command.shortcut {
                let _ = KeyBinding::new(
                    keys,
                    RunCommand {
                        id: command.id.to_owned(),
                    },
                    None,
                );
            }
        }
    }
}
