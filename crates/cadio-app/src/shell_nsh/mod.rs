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

mod adaptive_rail;
#[cfg(not(target_arch = "wasm32"))]
mod agent;
#[cfg(not(target_arch = "wasm32"))]
pub use agent::request_agent_startup;
pub mod agent_bar;
mod alan_bar;
#[cfg(unix)]
pub mod co_use_ipc;
mod controls;
mod design;
mod drawing;
mod drawing_actions;
pub mod ely;
mod focus;
mod focus_create;
mod focus_custom_feature_params;
mod focus_dock;
mod focus_feature_params;
mod focus_material_popover;
mod focus_measure_detail;
mod focus_panels;
mod focus_panels_tabs;
mod focus_param_tabs;
mod focus_parts_actions;
mod focus_sketch;
mod focus_sketch_rail;
mod gizmo;
pub use controls::workbench;
mod hud;
mod hud_display;
mod input;
mod inspector;
#[cfg(feature = "nsh")]
mod lifecycle;
#[cfg(all(feature = "nsh", target_os = "linux"))]
mod linux;
mod motion_bar;
mod native_panel;
mod parameters;
mod presence;
mod print_preview;
mod review;
pub mod share;
mod shortcuts;
mod source;
pub mod state;
mod stress_heatmap;
mod updates;
mod viewport;
pub mod web;
#[cfg(all(feature = "nsh", target_os = "windows"))]
mod windows;

type Shared = Rc<RefCell<state::Workbench>>;

pub(super) fn cadio_agent_actor() -> nsh_ui_sdk::AgentActor {
    nsh_ui_sdk::AgentActor::new("cadio-agent", "Agent")
}

/// Mount the native editor and its interactive GPU viewport in the current NSH root.
pub fn native_workbench(
    state: Rc<RefCell<state::Workbench>>,
    changed: Signal<u64>,
) -> impl IntoElement {
    ely::install_cadio_ely_theme();
    let agent_registry = nsh_ui_sdk::use_agent_root();
    let sdk_bridge = nsh_ui_sdk::use_live_agent_bridge().with_actor(cadio_agent_actor());
    let presence = nsh_ui_sdk::use_agent_presence();
    state.borrow_mut().attach_sdk_bridge(sdk_bridge.clone());
    #[cfg(unix)]
    {
        let co_use_dir = state.borrow().agent_directory.clone();
        co_use_ipc::mount(agent_registry, co_use_dir, changed);
    }
    #[cfg(not(unix))]
    let _ = agent_registry;
    let detach_state = Rc::downgrade(&state);
    cleanup(move || {
        if let Some(state) = detach_state.upgrade() {
            state.borrow_mut().detach_sdk_bridge();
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
    #[cfg(not(target_arch = "wasm32"))]
    agent::mount(
        state.clone(),
        agent_core.clone(),
        sdk_bridge,
        presence.clone(),
        changed,
    );
    #[cfg(target_arch = "wasm32")]
    let _ = sdk_bridge;
    alan_bar::mount(state.clone(), agent_core, changed);
    let camera_rev = signal(0_u64);
    let focus_dock_width = signal(None::<f32>);
    let command_bar_size = signal([0.0_f32; 2]);
    let viewport = viewport::viewport(state.clone(), changed, camera_rev);
    let presence_overlay = presence::overlay(
        state.clone(),
        changed,
        presence,
        focus_dock_width,
        command_bar_size,
    );
    view()
        .relative()
        .w_full()
        .h_full()
        .child(controls::workbench_with_camera(
            state,
            changed,
            camera_rev,
            focus_dock_width,
            command_bar_size,
            viewport,
        ))
        .child(presence_overlay)
}

#[cfg(feature = "nsh")]
#[derive(Clone, PartialEq, Props)]
struct LaunchProps {
    path: Prop<Option<SharedString>>,
}

#[cfg(feature = "nsh")]
#[component]
fn WorkbenchRoot(props: LaunchProps, _cx: Scope<NoEvent>) -> impl IntoElement {
    nsh_ui_sdk::provide_layer_stack();
    let bridge = nsh_ui_sdk::use_live_agent_bridge().with_actor(cadio_agent_actor());
    let mut workbench = state::Workbench::at_start();
    workbench.attach_sdk_bridge(bridge);
    workbench.follow_system = !std::env::args().any(|arg| arg == "--light");
    workbench.system_dark = nsh_core::element::dark();
    if workbench.follow_system {
        workbench.dark = workbench.system_dark;
    }
    workbench.enable_recovery();
    if let Some(path) = props.path.get_untracked()
        && let Err(error) = workbench.open_path(std::path::Path::new(path.as_str()))
    {
        let message = format!("Cannot open {path}: {error}");
        tracing::warn!(target: "cadio::shell", "{message}");
        workbench.status = message;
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
                    let message = format!("Cannot open {}: {e}", path.display());
                    tracing::warn!(target: "cadio::shell", "{message}");
                    w.status = message;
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
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let quit = close.clone();
        nsh_core::element::desktop::on_quit_request(move || quit());
        let mut attributes = nsh_core::desktop::WindowAttributes::default();
        attributes.close_on_press = Some(false);
        #[cfg(target_os = "macos")]
        {
            let mut bar = nsh_core::desktop::TitleBarOptions::default();
            bar.style = nsh_core::desktop::TitleBarStyle::Hidden;
            bar.height = Some(px(crate::theme::APP_BAR_HEIGHT));
            attributes.title_bar = Some(bar);
        }
        let (width, height) = initial_size();
        nsh_core::element::desktop::window()
            .id("main")
            .kind(nsh_core::desktop::WindowKind::Normal)
            .title("Cadio")
            .default_size(nsh_core::geometry::size(px(width), px(height)))
            .attributes(attributes)
            .on_close_press(move |_| close())
            .content(move || native_workbench(state.clone(), changed))
    }
}

#[cfg(any(
    all(feature = "nsh", any(target_os = "macos", target_os = "windows")),
    test
))]
const CADIO_BACKGROUND_ENV: &str = "CADIO_NSH_BACKGROUND";

#[cfg(any(
    all(feature = "nsh", any(target_os = "macos", target_os = "windows")),
    test
))]
fn background_launch_requested() -> bool {
    nsh_ui_sdk::is_background_launch_requested(Some(CADIO_BACKGROUND_ENV))
}

#[cfg(all(feature = "nsh", any(target_os = "macos", target_os = "windows")))]
fn initial_size() -> (f32, f32) {
    if background_launch_requested()
        && viewport::glint_trace::enabled()
        && let Ok(size) = std::env::var("CADIO_GLINT_WINDOW")
        && let Some((w, h)) = size.split_once('x')
        && let (Ok(w @ 640..=4608), Ok(h @ 480..=2880)) = (w.parse::<u32>(), h.parse::<u32>())
    {
        return (w as f32, h as f32);
    }
    (1440., 900.)
}

/// Options controlling native desktop launch.
#[cfg(feature = "nsh")]
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LaunchOptions {
    pub path: Option<PathBuf>,
    pub new_instance: bool,
}

/// Opens Cadio's native desktop host, optionally loading a saved document or `.rs` design.
#[cfg(feature = "nsh")]
pub fn launch(options: LaunchOptions) -> ExitCode {
    #[cfg(target_os = "linux")]
    use nsh_platform_linux as platform;
    #[cfg(target_os = "macos")]
    use nsh_platform_macos as platform;
    #[cfg(target_os = "windows")]
    use nsh_platform_windows as platform;
    let path = match options
        .path
        .map(PathBuf::into_os_string)
        .map(|p| p.into_string())
        .transpose()
    {
        Ok(path) => path,
        Err(_) => {
            tracing::error!(target: "cadio::shell", "The document path must be UTF-8");
            return ExitCode::FAILURE;
        }
    };
    // GTK forwards the path through GApplication::open, including later launches.
    #[cfg(target_os = "linux")]
    let initial = None::<String>;
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let initial = path;
    let root = platform::Root::new::<WorkbenchRoot>(move || LaunchProps {
        path: initial.clone().map(SharedString::from).into(),
    })
    .tokens(crate::theme::nsh::default_tokens())
    .app_id("systems.thinksmart.cadio")
    .url_schemes([nsh_core::file_type::FILE_SCHEME])
    .capabilities_json(r#"{"windows":{"kinds":["normal"],"levels":["normal"],"max":1},"picker":true,"clipboard":true,"host":["workbench.quit"]}"#);
    #[cfg(target_os = "linux")]
    return linux::run(root, path, options.new_instance).into();
    #[cfg(target_os = "windows")]
    return windows::run(root, options.new_instance, background_launch_requested());
    #[cfg(target_os = "macos")]
    {
        let _ = options.new_instance;
        platform::run_app(
            platform::AppSource::Rust(root),
            platform::AppOptions {
                title: "Cadio".to_owned(),
                app_id: "systems.thinksmart.cadio".to_owned(),
                size: (1440, 900),
                background: background_launch_requested(),
                ..Default::default()
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{CADIO_BACKGROUND_ENV, background_launch_requested};

    #[test]
    fn background_launch_accepts_global_and_cadio_env_flags() {
        assert_eq!(nsh_ui_sdk::ENV_AGENT_BACKGROUND, "NSH_AGENT_BACKGROUND");
        assert_eq!(CADIO_BACKGROUND_ENV, "CADIO_NSH_BACKGROUND");

        assert!(!nsh_ui_sdk::eval_background_launch(None, None));
        assert!(!nsh_ui_sdk::eval_background_launch(
            Some("0"),
            Some("false")
        ));
        assert!(nsh_ui_sdk::eval_background_launch(Some("1"), None));
        assert!(nsh_ui_sdk::eval_background_launch(Some("true"), None));
        assert!(nsh_ui_sdk::eval_background_launch(None, Some("1")));
        assert!(nsh_ui_sdk::eval_background_launch(None, Some("yes")));
        assert!(nsh_ui_sdk::eval_background_launch(Some("0"), Some("1")));

        let expected = nsh_ui_sdk::eval_background_launch(
            std::env::var(nsh_ui_sdk::ENV_AGENT_BACKGROUND)
                .ok()
                .as_deref(),
            std::env::var(CADIO_BACKGROUND_ENV).ok().as_deref(),
        );
        assert_eq!(background_launch_requested(), expected);
    }

    #[test]
    fn agent_presence_records_domain_actions_and_skips_observe_commands() {
        use nsh_core::element::{Runtime, create_root};
        use nsh_ui_sdk::{AgentPresenceStore, use_agent_presence};

        let rt = Runtime::default();
        let _guard = rt.enter();
        let mut presence_out: Option<AgentPresenceStore> = None;
        let _root = create_root(|| {
            presence_out = Some(use_agent_presence());
        });
        let presence = presence_out.expect("presence initialized");
        let registry = crate::session::Registry::new(crate::session::builtin::builtin());

        super::agent::report_domain_presence(&presence, &registry, "doc.box", true);
        let cursor = presence
            .cursor_for("cadio-agent")
            .expect("domain action recorded");
        assert_eq!(cursor.actor.name, "Agent");
        assert_eq!(cursor.action, "doc.box");
        assert!(cursor.bounds.is_none());
        assert!(cursor.detail.is_none());
        assert!(cursor.active);

        // Read-only observe, agent/system inspection, and SDK commands must not overwrite the active cursor.
        for skipped in [
            "observe.design",
            "agent.status",
            "agent.journal",
            "system.commands",
            "ui.sdk_snapshot",
            "ui.sdk_act",
        ] {
            super::agent::report_domain_presence(&presence, &registry, skipped, true);
        }
        let unchanged = presence
            .cursor_for("cadio-agent")
            .expect("cursor preserved");
        assert_eq!(unchanged.action, "doc.box");

        super::agent::report_domain_presence(&presence, &registry, "doc.fillet", false);
        let refused = presence
            .cursor_for("cadio-agent")
            .expect("refused domain action recorded");
        assert_eq!(refused.action, "doc.fillet");
        assert_eq!(refused.detail.as_deref(), Some("refused"));
    }

    #[test]
    fn cadio_agent_cursor_style_matches_industrial_reticle_contract() {
        let style = crate::theme::nsh::agent_cursor_style();
        assert_eq!(style.shape, nsh_ui_sdk::AgentCursorShape::Reticle);
        assert_eq!(style.corner_radius, 0.0);
        assert_eq!(style.border_width, 1.0);
        assert!(style.show_highlight_ring);
        assert!(style.show_label);
    }
}
