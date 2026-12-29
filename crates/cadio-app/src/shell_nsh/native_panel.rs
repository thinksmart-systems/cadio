//! Guards for blocking native OS modal panels (`NSOpenPanel`, `NSSavePanel`, `NSAlert`).
//!
//! During an in-flight Agent action (`nsh_ui_sdk::is_agent_action_in_progress()`),
//! native OS panels must never be opened because they block the UI thread and
//! steal macOS screen/focus from the human. Human interactions pass through unchanged.

use nsh_core::{
    AlertDialogRequest,
    element::{DialogAnswer, dialog},
    prelude::FileDialog,
};
use std::path::PathBuf;

pub(super) const OPEN_PANEL_SURFACE: &str = "NSOpenPanel";
pub(super) const SAVE_PANEL_SURFACE: &str = "NSSavePanel";
pub(super) const ALERT_DIALOG_SURFACE: &str = "NSAlert";

/// Gate a native open-file/folder panel synchronously before spawning an async task.
///
/// `nsh_ui_sdk::with_agent_action_guard` is thread-local and ends when the
/// synchronous UI action/effect returns, so async callers must check this before
/// calling `spawn(...)`.
pub(super) fn guard_open_panel() -> Result<(), String> {
    nsh_ui_sdk::suppress_during_agent_action(OPEN_PANEL_SURFACE, || ())
}

/// Gate a native save-file panel synchronously before spawning an async task.
pub(super) fn guard_save_panel() -> Result<(), String> {
    nsh_ui_sdk::suppress_during_agent_action(SAVE_PANEL_SURFACE, || ())
}

/// Guarded wrapper around `FileDialog::open_file`.
///
/// Checks `is_agent_action_in_progress()` before invoking `open_file` so direct
/// async callers under `with_agent_action_guard` never open a native panel.
pub(super) async fn open_file(request: FileDialog) -> Result<Option<PathBuf>, String> {
    guard_open_panel()?;
    request.open_file().await
}

/// Guarded wrapper around `FileDialog::open_files`.
///
/// Checks `is_agent_action_in_progress()` before invoking `open_files` so direct
/// async callers under `with_agent_action_guard` never open a native panel.
#[cfg(not(target_arch = "wasm32"))]
pub(super) async fn open_files(request: FileDialog) -> Result<Vec<PathBuf>, String> {
    guard_open_panel()?;
    request.open_files().await
}

/// Guarded wrapper around `FileDialog::open_folder`.
///
/// Checks `is_agent_action_in_progress()` before invoking `open_folder` so direct
/// async callers under `with_agent_action_guard` never open a native panel.
pub(super) async fn open_folder(request: FileDialog) -> Result<Option<PathBuf>, String> {
    guard_open_panel()?;
    request.open_folder().await
}

/// Guarded wrapper around `FileDialog::save_file`.
pub(super) async fn save_file(request: FileDialog) -> Result<Option<PathBuf>, String> {
    guard_save_panel()?;
    request.save_file().await
}

/// Guarded wrapper around `nsh_core::element::dialog`.
///
/// `nsh_core::element::dialog` opens the native alert immediately when called
/// (before `.await`), so the guard runs synchronously before constructing the future.
pub(super) fn alert_dialog(request: AlertDialogRequest) -> Result<DialogAnswer, String> {
    nsh_ui_sdk::suppress_during_agent_action(ALERT_DIALOG_SURFACE, || dialog(request))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell_nsh::state::Workbench;
    use nsh_core::{DialogButton, DialogButtonStyle};
    use serde_json::json;

    #[test]
    fn guard_helpers_allow_human_and_suppress_during_agent_action() {
        assert!(!nsh_ui_sdk::is_agent_action_in_progress());
        assert_eq!(guard_open_panel(), Ok(()));
        assert_eq!(guard_save_panel(), Ok(()));

        nsh_ui_sdk::with_agent_action_guard(|| {
            assert!(nsh_ui_sdk::is_agent_action_in_progress());

            let open_err = guard_open_panel().expect_err("open panel must be suppressed");
            assert!(open_err.contains(OPEN_PANEL_SURFACE), "{open_err}");
            assert!(
                open_err.contains("suppressed during agent action"),
                "{open_err}"
            );

            let save_err = guard_save_panel().expect_err("save panel must be suppressed");
            assert!(save_err.contains(SAVE_PANEL_SURFACE), "{save_err}");
            assert!(
                save_err.contains("suppressed during agent action"),
                "{save_err}"
            );
        });

        assert!(!nsh_ui_sdk::is_agent_action_in_progress());
        assert_eq!(guard_open_panel(), Ok(()));
        assert_eq!(guard_save_panel(), Ok(()));
    }

    #[test]
    fn async_and_alert_panel_helpers_suppress_during_agent_action() {
        use nsh_core::prelude::file_dialog;

        nsh_ui_sdk::with_agent_action_guard(|| {
            let open_file_err = pollster::block_on(open_file(file_dialog()))
                .expect_err("open_file must refuse during agent action");
            assert!(
                open_file_err.contains(OPEN_PANEL_SURFACE),
                "{open_file_err}"
            );

            let open_files_err = pollster::block_on(open_files(file_dialog()))
                .expect_err("open_files must refuse during agent action");
            assert!(
                open_files_err.contains(OPEN_PANEL_SURFACE),
                "{open_files_err}"
            );

            let open_folder_err = pollster::block_on(open_folder(file_dialog()))
                .expect_err("open_folder must refuse during agent action");
            assert!(
                open_folder_err.contains(OPEN_PANEL_SURFACE),
                "{open_folder_err}"
            );

            let save_err = pollster::block_on(save_file(file_dialog()))
                .expect_err("save_file must refuse during agent action");
            assert!(save_err.contains(SAVE_PANEL_SURFACE), "{save_err}");

            let alert_err = match alert_dialog(AlertDialogRequest {
                id: 0,
                title: Some("Confirm".into()),
                message: Some("Proceed?".into()),
                buttons: vec![DialogButton {
                    text: "Cancel".into(),
                    style: DialogButtonStyle::Cancel,
                }],
                cancelable: true,
                sheet: true,
                input: None,
            }) {
                Ok(_) => panic!("alert_dialog must refuse during agent action"),
                Err(err) => err,
            };
            assert!(alert_err.contains(ALERT_DIALOG_SURFACE), "{alert_err}");
        });
    }

    #[test]
    fn workbench_open_and_save_pickers_are_suppressed_during_agent_action() {
        let mut w = Workbench::new();
        nsh_ui_sdk::with_agent_action_guard(|| {
            let picker_err = w
                .call("ui.picker", json!({}))
                .expect_err("ui.picker must refuse during agent action");
            assert!(
                picker_err.to_string().contains(OPEN_PANEL_SURFACE),
                "{picker_err}"
            );
            assert!(!w.picker, "agent action must not arm native open picker");
            assert!(w.status.contains(OPEN_PANEL_SURFACE), "{}", w.status);

            let save_err = w
                .press_control("doc.save", json!({}), None)
                .expect_err("doc.save without path must refuse during agent action");
            assert!(
                save_err.to_string().contains(SAVE_PANEL_SURFACE),
                "{save_err}"
            );
            assert!(
                w.save_picker.is_none(),
                "agent action must not arm native save picker"
            );
            assert!(w.status.contains(SAVE_PANEL_SURFACE), "{}", w.status);
        });

        // Outside an agent action, normal human picker triggers remain intact.
        w.call("ui.picker", json!({}))
            .expect("human ui.picker must still open");
        assert!(w.picker);

        w.press_control("doc.save", json!({}), None)
            .expect("human untitled doc.save must still arm save_picker");
        assert!(w.save_picker.is_some());
    }

    #[cfg(feature = "nsh")]
    #[test]
    fn lifecycle_close_handler_suppresses_quit_alert_during_agent_action() {
        use std::{cell::RefCell, rc::Rc};

        let rt = nsh_core::element::Runtime::default();
        let _guard = rt.enter();

        let state = Rc::new(RefCell::new(Workbench::new()));
        // Make the active document dirty so lifecycle::guard(&workbench) is true.
        state
            .borrow_mut()
            .call("doc.create_body", json!({}))
            .expect("create body");
        assert!(crate::shell_nsh::lifecycle::guard(&state.borrow()));

        let changed = nsh_core::prelude::signal(0_u64);
        let close = crate::shell_nsh::lifecycle::close_handler(state.clone(), changed);

        nsh_ui_sdk::with_agent_action_guard(|| {
            close();
        });

        let w = state.borrow();
        assert!(!w.quit_dialog, "agent action must not open quit alert");
        assert!(w.status.contains(ALERT_DIALOG_SURFACE), "{}", w.status);
        assert_eq!(changed.get_untracked(), 1);
    }
}
