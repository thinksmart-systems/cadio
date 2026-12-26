//! Windows desktop host powered by `nsh-platform-windows`.
//!
//! Launches Cadio's `WorkbenchRoot` through `nsh_platform_windows::run_app` with standard
//! `1440 x 900` initial sizing, standalone engine limits, single-instance handoff (bypassed by
//! `--new-instance`), and optional background launch for automated harnesses.

use std::process::ExitCode;

use nsh_platform_windows::{AppOptions, AppSource, Limits, Root, run_app};

const APP_ID: &str = "systems.thinksmart.cadio";
const WINDOW_TITLE: &str = "Cadio";
const DEFAULT_WINDOW_SIZE: (i32, i32) = (1440, 900);

fn app_options(new_instance: bool, background: bool) -> AppOptions {
    AppOptions {
        title: WINDOW_TITLE.to_owned(),
        app_id: APP_ID.to_owned(),
        size: DEFAULT_WINDOW_SIZE,
        limits: Limits::standalone(),
        single_instance: !new_instance,
        background,
        ..Default::default()
    }
}

pub(super) fn run(root: Root, new_instance: bool, background: bool) -> ExitCode {
    run_app(AppSource::Rust(root), app_options(new_instance, background))
}

#[cfg(test)]
mod tests {
    use super::{APP_ID, DEFAULT_WINDOW_SIZE, WINDOW_TITLE, app_options};

    #[test]
    fn windows_app_options_honors_single_instance_and_new_instance_flag() {
        let single = app_options(false, false);
        assert_eq!(single.title, WINDOW_TITLE);
        assert_eq!(single.app_id, APP_ID);
        assert_eq!(single.size, DEFAULT_WINDOW_SIZE);
        assert!(single.single_instance);
        assert!(!single.background);

        let separate = app_options(true, true);
        assert!(!separate.single_instance);
        assert!(separate.background);
    }
}
