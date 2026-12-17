//! Native desktop host. Session and command execution live on the nsh engine thread;
//! only immutable presentation data crosses to the GPU worker.

use std::{cell::RefCell, rc::Rc};
#[cfg(feature = "nsh")]
use std::{path::PathBuf, process::ExitCode};

use nsh_core::prelude::*;

macro_rules! color {
    ($t:expr, $field:ident) => {{
        let c = $t.$field;
        nsh_core::Rgba {
            r: c.r,
            g: c.g,
            b: c.b,
            a: c.a,
        }
    }};
}

mod agent;
mod alan_bar;
mod controls;
mod design;
mod drawing;
mod gizmo;
pub use controls::workbench;
mod hud;
mod input;
mod inspector;
mod journal;
#[cfg(feature = "nsh")]
mod lifecycle;
#[cfg(all(feature = "nsh", target_os = "linux"))]
mod linux;
mod parameters;
mod review;
mod shortcuts;
mod source;
pub mod state;
mod updates;
mod viewport;

type Shared = Rc<RefCell<state::Workbench>>;

/// Mount the native editor and its interactive GPU viewport in the current NSH root.
pub fn native_workbench(
    state: Rc<RefCell<state::Workbench>>,
    changed: Signal<u64>,
) -> impl IntoElement {
    crate::theme::nsh::apply_default();
    let sdk_registry = match nsh_ui_sdk::use_agent_registry() {
        Some(existing) => existing,
        None => {
            if let Some(attached) = state.borrow().sdk_registry() {
                nsh_ui_sdk::provide_agent_registry(attached);
            }
            nsh_ui_sdk::use_agent_root()
        }
    };
    state.borrow_mut().attach_sdk_registry(sdk_registry.clone());
    let detach_state = Rc::downgrade(&state);
    cleanup(move || {
        if let Some(state) = detach_state.upgrade() {
            state.borrow_mut().detach_sdk_registry();
        }
    });
    let (wake, ready) = async_channel::bounded(1);
    state.borrow_mut().rebuild_waker(wake);
    let owner = Rc::downgrade(&state);
    let _worker = spawn(async move {
        while ready.recv().await.is_ok() {
            let Some(state) = owner.upgrade() else { break };
            if state.borrow_mut().pump_rebuilds() {
                changed.update(|rev| *rev = rev.wrapping_add(1));
            }
        }
    });
    let agent_core = Rc::new(RefCell::new(crate::agent::AgentCore::new()));
    agent::mount(state.clone(), agent_core.clone(), sdk_registry, changed);
    alan_bar::mount(state.clone(), agent_core, changed);
    let camera_rev = signal(0_u64);
    let viewport = viewport::viewport(state.clone(), changed, camera_rev);
    controls::workbench_with_camera(state, changed, camera_rev, viewport)
}

#[cfg(feature = "nsh")]
#[derive(Clone, PartialEq, Props)]
struct LaunchProps {
    path: Prop<Option<SharedString>>,
}

#[cfg(feature = "nsh")]
#[component]
fn WorkbenchRoot(props: LaunchProps, _cx: Scope<NoEvent>) -> impl IntoElement {
    let registry = nsh_ui_sdk::use_agent_root();
    let mut workbench = state::Workbench::at_start();
    workbench.attach_sdk_registry(registry);
    workbench.follow_system = !std::env::args().any(|arg| arg == "--light");
    workbench.system_dark = nsh_core::element::dark();
    if workbench.follow_system {
        workbench.dark = workbench.system_dark;
    }
    workbench.enable_recovery();
    if let Some(path) = props.path.get_untracked()
        && let Err(error) = workbench.open_path(std::path::Path::new(path.as_str()))
    {
        eprintln!("Cannot open {path}: {error}");
    }
    let state = Rc::new(RefCell::new(workbench));
    let changed = signal(0_u64);
    let files_state = Rc::downgrade(&state);
    spawn(async move {
        loop {
            let paths = next_open_files().await;
            let Some(state) = files_state.upgrade() else {
                break;
            };
            let mut w = state.borrow_mut();
            for path in paths {
                if let Err(e) = w.open_path(&path) {
                    w.status = e.to_string();
                }
            }
            drop(w);
            changed.update(|v| *v = v.wrapping_add(1));
        }
    });
    let close = lifecycle::close_handler(state.clone(), changed);
    #[cfg(target_os = "linux")]
    {
        on_host_event("workbench.close", move |_| close());
        native_workbench(state, changed)
    }
    #[cfg(target_os = "macos")]
    {
        let quit = close.clone();
        nsh_core::element::desktop::on_quit_request(move || quit());
        let mut attributes = nsh_core::desktop::WindowAttributes::default();
        attributes.close_on_press = Some(false);
        let mut bar = nsh_core::desktop::TitleBarOptions::default();
        bar.style = nsh_core::desktop::TitleBarStyle::Hidden;
        bar.height = Some(px(crate::theme::APP_BAR_HEIGHT));
        attributes.title_bar = Some(bar);
        nsh_core::element::desktop::window()
            .id("main")
            .kind(nsh_core::desktop::WindowKind::Normal)
            .title("Cadio")
            .default_size(nsh_core::geometry::size(px(1440.), px(900.)))
            .attributes(attributes)
            .on_close_press(move |_| close())
            .content(move || native_workbench(state.clone(), changed))
    }
}

/// Opens Cadio's native desktop host, optionally loading a saved document.
#[cfg(feature = "nsh")]
pub fn launch(path: Option<PathBuf>) -> ExitCode {
    #[cfg(target_os = "linux")]
    use nsh_platform_linux as platform;
    #[cfg(target_os = "macos")]
    use nsh_platform_macos as platform;
    let path = match path
        .map(PathBuf::into_os_string)
        .map(|p| p.into_string())
        .transpose()
    {
        Ok(path) => path,
        Err(_) => {
            eprintln!("The document path must be UTF-8");
            return ExitCode::FAILURE;
        }
    };
    // GTK forwards the path through GApplication::open, including later launches.
    #[cfg(target_os = "linux")]
    let initial = None::<String>;
    #[cfg(target_os = "macos")]
    let initial = path;
    let root = platform::Root::new::<WorkbenchRoot>(move || LaunchProps {
        path: initial.clone().map(SharedString::from).into(),
    })
    .tokens(crate::theme::nsh::default_tokens())
    .app_id("systems.thinksmart.cadio")
    .url_schemes([nsh_core::file_type::FILE_SCHEME])
    .capabilities_json(r#"{"windows":{"kinds":["normal"],"levels":["normal"],"max":1},"picker":true,"clipboard":true,"host":["workbench.quit"]}"#);
    #[cfg(target_os = "linux")]
    return linux::run(root, path).into();
    #[cfg(target_os = "macos")]
    platform::run_app(
        platform::AppSource::Rust(root),
        platform::AppOptions {
            title: "Cadio".to_owned(),
            app_id: "systems.thinksmart.cadio".to_owned(),
            size: (1440, 900),
            background: std::env::var("CADIO_NSH_BACKGROUND").as_deref() == Ok("1"),
            ..Default::default()
        },
    )
}
