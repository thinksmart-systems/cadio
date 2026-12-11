use super::{Shared, state::Workbench};
use nsh_core::{AlertDialogRequest, DialogButton, DialogButtonStyle, element::dialog, prelude::*};
use std::rc::Rc;

/// The desktop owns tabs in one workbench window. Closing either the window or
/// the application asks about the same unsaved work.
pub(super) fn guard(workbench: &Workbench) -> bool {
    workbench.tabs().tabs.iter().any(|t| t.dirty)
        || workbench.task.is_some()
        || workbench.sketch_draft().is_some()
}

pub(super) fn close_handler(state: Shared, changed: Signal<u64>) -> Rc<dyn Fn()> {
    Rc::new(move || {
        if !guard(&state.borrow()) {
            quit();
            return;
        }
        if state.borrow().quit_dialog {
            return;
        }
        state.borrow_mut().quit_dialog = true;
        changed.update(|n| *n = n.wrapping_add(1));
        let state = state.clone();
        let answer = dialog(AlertDialogRequest {
            id: 0,
            title: Some("Quit Cadio?".into()),
            message: Some(
                "Open documents have unsaved changes. Keep editing to save them before quitting."
                    .into(),
            ),
            buttons: vec![
                DialogButton {
                    text: "Keep editing".into(),
                    style: DialogButtonStyle::Cancel,
                },
                DialogButton {
                    text: "Quit without saving".into(),
                    style: DialogButtonStyle::Destructive,
                },
            ],
            cancelable: true,
            sheet: false,
            input: None,
        });
        spawn(async move {
            let reply = answer.await;
            state.borrow_mut().quit_dialog = false;
            changed.update(|n| *n = n.wrapping_add(1));
            if reply.index == 1 {
                quit();
            }
        });
    })
}

fn quit() {
    #[cfg(target_os = "linux")]
    host_post("workbench.quit", serde_json::Value::Null);
    #[cfg(target_os = "macos")]
    nsh_core::element::desktop::quit();
}
