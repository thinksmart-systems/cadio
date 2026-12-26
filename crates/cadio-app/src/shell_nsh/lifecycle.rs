use super::{Shared, state::Workbench};
use nsh_core::{AlertDialogRequest, DialogButton, DialogButtonStyle, prelude::*};
use std::rc::Rc;

/// The desktop owns tabs in one workbench window. Closing either the window or
/// the application asks about the same unsaved work.
pub(super) fn guard(workbench: &Workbench) -> bool {
    workbench.tabs().tabs.iter().any(|t| t.dirty)
        || workbench.task.is_some()
        || workbench.has_sketch_drafts()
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
        let answer = match super::native_panel::alert_dialog(AlertDialogRequest {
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
        }) {
            Ok(answer) => answer,
            Err(reason) => {
                state.borrow_mut().status = reason;
                changed.update(|n| *n = n.wrapping_add(1));
                return;
            }
        };
        {
            let mut wb = state.borrow_mut();
            wb.focus_create = false;
            wb.quit_dialog = true;
        }
        changed.update(|n| *n = n.wrapping_add(1));
        let state = state.clone();
        spawn(async move {
            let reply = answer.await;
            state.borrow_mut().quit_dialog = false;
            if reply.index == 1 {
                quit();
                return;
            }
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            nsh_core::element::desktop::cancel_quit_request();
            changed.update(|n| *n = n.wrapping_add(1));
        });
    })
}

fn quit() {
    #[cfg(target_os = "linux")]
    host_post("workbench.quit", serde_json::Value::Null);
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    nsh_core::element::desktop::quit();
}

#[cfg(all(test, any(target_os = "macos", target_os = "windows")))]
mod tests {
    use super::*;
    use nsh_core::{
        ApproxTextEngine, Command, Core, EventKind, EventPayload, MountItem, PayloadValue, ROOT_ID,
        desktop::{DesktopCommand, WindowEvent},
        element::{Component, NoEvent, Root, Scope},
    };
    use serde_json::json;
    use std::cell::RefCell;

    #[test]
    fn dirty_close_confirming_quit_without_saving_emits_desktop_quit() {
        thread_local! {
            static STATE: RefCell<Option<Shared>> = const { RefCell::new(None) };
        }
        struct Host;
        impl Component for Host {
            type Props = ();
            type Event = NoEvent;
            fn view(_: (), _: Scope<Self::Event>) -> impl IntoElement {
                let state = Rc::new(RefCell::new(Workbench::new()));
                state
                    .borrow_mut()
                    .call("doc.create_body", json!({}))
                    .expect("dirty document");
                let changed = signal(0_u64);
                let close = close_handler(state.clone(), changed);
                nsh_core::element::desktop::on_quit_request(move || close());
                STATE.with(|s| *s.borrow_mut() = Some(state));
                view()
            }
        }

        let mut core = Core::new(ApproxTextEngine, size(px(800.), px(600.)));
        core.mount_root(&Root::new::<Host>(|| ()));
        let _ = core.commit();

        let state = STATE
            .with(|s| s.borrow_mut().take())
            .expect("workbench state");
        assert!(guard(&state.borrow()));

        // Trigger quit request on dirty workbench (simulating Cmd+Q / close).
        core.component_event(
            ROOT_ID,
            EventKind::Window,
            &EventPayload::Window(Box::new(WindowEvent::QuitRequest)),
        );

        let batch = core.commit().expect("dialog batch");
        let dialog_id = batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Command {
                    command: Command::Dialog(d),
                    ..
                } => Some(d.id),
                _ => None,
            })
            .expect("quit confirmation dialog emitted");
        assert!(state.borrow().quit_dialog);

        // User clicks "Quit without saving" (button index 1).
        core.component_event(
            ROOT_ID,
            EventKind::Dialog,
            &EventPayload::Map(vec![
                ("id", PayloadValue::Number(dialog_id as f64)),
                ("index", PayloadValue::Number(1.0)),
            ]),
        );
        core.run_component_tasks();
        let batch = core.commit().expect("quit batch");
        let quit_emitted = batch.items.iter().any(|item| {
            matches!(
                item,
                MountItem::Command {
                    id,
                    command: Command::Desktop(cmd),
                } if *id == ROOT_ID && matches!(cmd.as_ref(), DesktopCommand::Quit)
            )
        });
        assert!(
            quit_emitted,
            "confirming Quit without saving must emit DesktopCommand::Quit; batch={:?}",
            batch.items
        );
        assert!(!state.borrow().quit_dialog);
    }

    #[test]
    fn dirty_window_close_press_confirming_quit_without_saving_emits_desktop_quit() {
        thread_local! {
            static STATE: RefCell<Option<Shared>> = const { RefCell::new(None) };
        }
        struct WindowHost;
        impl Component for WindowHost {
            type Props = ();
            type Event = NoEvent;
            fn view(_: (), _: Scope<Self::Event>) -> impl IntoElement {
                let state = Rc::new(RefCell::new(Workbench::new()));
                state
                    .borrow_mut()
                    .call("doc.create_body", json!({}))
                    .expect("dirty document");
                let changed = signal(0_u64);
                let close = close_handler(state.clone(), changed);
                STATE.with(|s| *s.borrow_mut() = Some(state));
                let mut attributes = nsh_core::desktop::WindowAttributes::default();
                attributes.close_on_press = Some(false);
                nsh_core::element::desktop::window()
                    .id("main")
                    .kind(nsh_core::desktop::WindowKind::Normal)
                    .attributes(attributes)
                    .on_close_press(move |_| close())
                    .content(view)
            }
        }

        let mut core = Core::new(ApproxTextEngine, size(px(800.), px(600.)));
        core.set_environment(nsh_core::element::Environment {
            os: if cfg!(target_os = "windows") {
                nsh_core::platform::Os::Windows
            } else {
                nsh_core::platform::Os::MacOs
            },
            idiom: nsh_core::platform::Idiom::Desktop,
            ..Default::default()
        });
        core.mount_root(&Root::new::<WindowHost>(|| ()));
        let mount = core.commit().expect("window mount batch");
        let window_id = mount
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Command {
                    id,
                    command: Command::Desktop(cmd),
                } if matches!(cmd.as_ref(), DesktopCommand::OpenWindow(_)) => Some(*id),
                _ => None,
            })
            .expect("main window opened");

        let state = STATE
            .with(|s| s.borrow_mut().take())
            .expect("workbench state");
        assert!(guard(&state.borrow()));

        // User clicks the red close button on the dirty window.
        core.component_event(
            window_id,
            EventKind::Window,
            &EventPayload::Window(Box::new(WindowEvent::ClosePress {
                reason: nsh_core::desktop::CloseReason::CloseButton,
            })),
        );
        core.run_component_tasks();
        let batch = core.commit().expect("dialog batch");
        let dialog_id = batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Command {
                    command: Command::Dialog(d),
                    ..
                } => Some(d.id),
                _ => None,
            })
            .expect("quit confirmation dialog emitted");
        assert!(state.borrow().quit_dialog);

        // User clicks "Quit without saving" (button index 1).
        core.component_event(
            ROOT_ID,
            EventKind::Dialog,
            &EventPayload::Map(vec![
                ("id", PayloadValue::Number(dialog_id as f64)),
                ("index", PayloadValue::Number(1.0)),
            ]),
        );
        core.run_component_tasks();
        let batch = core.commit().expect("quit batch");
        let quit_emitted = batch.items.iter().any(|item| {
            matches!(
                item,
                MountItem::Command {
                    id,
                    command: Command::Desktop(cmd),
                } if *id == ROOT_ID && matches!(cmd.as_ref(), DesktopCommand::Quit)
            )
        });
        assert!(
            quit_emitted,
            "confirming Quit without saving on window close must emit DesktopCommand::Quit; batch={:?}",
            batch.items
        );
        assert!(!state.borrow().quit_dialog);
    }
}
