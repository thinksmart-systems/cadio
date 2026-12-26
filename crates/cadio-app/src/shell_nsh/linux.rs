//! nsh 0.9.0 ticks embedded GPU views on the root GTK widget's frame clock.
//! A standalone Window v2 leaves that widget on a hidden launch window.
//! Own the visible window and embed the public AppView directly in it.
use nsh_platform_linux::{
    App, AppOptions, AppView, Root,
    gtk4::{self as gtk, gio, glib, prelude::*},
};
use std::{cell::RefCell, rc::Rc};

struct WorkbenchWindow {
    window: gtk::ApplicationWindow,
    view: Rc<AppView>,
}

fn application_flags(new_instance: bool) -> gio::ApplicationFlags {
    if new_instance {
        gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::NON_UNIQUE
    } else {
        gio::ApplicationFlags::HANDLES_OPEN
    }
}

fn forwarding_notice(path: Option<&str>) -> String {
    match path {
        Some(path) => format!(
            "cadio: forwarded `{path}` to the existing Cadio instance \
             (pass --new-instance to open a separate window)"
        ),
        None => "cadio: activated the existing Cadio instance \
                 (pass --new-instance to open a separate window)"
            .to_owned(),
    }
}

pub(super) fn run(root: Root, path: Option<String>, new_instance: bool) -> glib::ExitCode {
    const APP_ID: &str = "systems.thinksmart.cadio";
    glib::set_prgname(Some(APP_ID));
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(application_flags(new_instance))
        .register_session(!new_instance)
        .build();
    let shown = Rc::new(RefCell::new(None::<WorkbenchWindow>));
    let main = shown.clone();
    app.connect_activate(move |app| {
        if let Some(workbench) = main.borrow().as_ref() {
            workbench.window.present();
            return;
        }
        let view = AppView::new(AppOptions {
            app_id: APP_ID.to_owned(),
            title: "Cadio".into(),
            limits: nsh_platform_linux::Limits::standalone(),
            ..Default::default()
        });
        let win = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Cadio")
            .default_width(1440)
            .default_height(900)
            .child(&view.widget())
            .build();
        let host = view.host();
        let (quit, approved) = async_channel::bounded(1);
        host.handle("workbench.quit", move |_| {
            let _ = quit.try_send(());
        });
        let weak = app.downgrade();
        glib::spawn_future_local(async move {
            if approved.recv().await.is_ok()
                && let Some(app) = weak.upgrade()
            {
                app.quit();
            }
        });
        let ask = move || {
            let _ = host.send("workbench.close", serde_json::Value::Null);
        };
        let close = ask.clone();
        win.connect_close_request(move |_| {
            close();
            glib::Propagation::Stop
        });
        let quit_action = gio::SimpleAction::new("quit", None);
        let quit = ask.clone();
        quit_action.connect_activate(move |_, _| quit());
        app.add_action(&quit_action);
        app.set_accels_for_action("app.quit", &["<Control>q"]);
        app.set_accels_for_action("window.close", &["<Control>w"]);
        app.connect_query_end(move |_| ask());
        view.load(App::Rust(root.clone()));
        *main.borrow_mut() = Some(WorkbenchWindow {
            window: win.clone(),
            view,
        });
        win.present();
    });
    app.connect_open(move |app, files, _| {
        app.activate();
        if let Some(workbench) = shown.borrow().as_ref() {
            for file in files {
                workbench.view.open_url(&file.uri());
            }
        }
    });
    if !new_instance {
        if let Err(error) = app.register(gio::Cancellable::NONE) {
            tracing::warn!(target: "cadio::linux", %error, "could not register D-Bus application");
        } else if app.is_remote() {
            tracing::info!(target: "cadio::linux", "{}", forwarding_notice(path.as_deref()));
        }
    }
    let mut args = vec!["cadio".to_string()];
    args.extend(path);
    app.run_with_args(&args)
}

#[cfg(test)]
mod tests {
    use super::{application_flags, forwarding_notice};
    use nsh_platform_linux::gtk4::gio;

    #[test]
    fn new_instance_sets_non_unique_flag() {
        let single = application_flags(false);
        assert!(single.contains(gio::ApplicationFlags::HANDLES_OPEN));
        assert!(!single.contains(gio::ApplicationFlags::NON_UNIQUE));

        let independent = application_flags(true);
        assert!(independent.contains(gio::ApplicationFlags::HANDLES_OPEN));
        assert!(independent.contains(gio::ApplicationFlags::NON_UNIQUE));
    }

    #[test]
    fn forwarding_notice_explains_remote_handoff_and_flag() {
        let with_path = forwarding_notice(Some("examples/showcase/radial_5_aircraft_engine.rs"));
        assert!(with_path.contains("radial_5_aircraft_engine.rs"));
        assert!(with_path.contains("--new-instance"));

        let without_path = forwarding_notice(None);
        assert!(without_path.contains("existing Cadio instance"));
        assert!(without_path.contains("--new-instance"));
    }
}
