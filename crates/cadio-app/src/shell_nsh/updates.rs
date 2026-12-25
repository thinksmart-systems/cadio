//! Installed windows check in the background. Only an explicit press installs the indicated release.
use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use std::process::Command;

#[derive(Clone, PartialEq)]
enum Status {
    Idle,
    Busy(&'static str),
    Available { version: String, channel: String },
    Done(String),
}

impl Status {
    fn label(&self) -> String {
        match self {
            Self::Idle => "Check for updates".into(),
            Self::Busy(s) => s.to_string(),
            Self::Available { version, .. } => format!("Install Cadio {version}"),
            Self::Done(s) => s.clone(),
        }
    }
}

fn update(release: Option<(String, String)>, passive: bool) -> Result<Status, String> {
    let binary = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cli = Command::new(binary);
    cli.arg("update");
    if let Some((version, channel)) = &release {
        cli.args(["--version", version, "--channel", channel]);
    } else {
        cli.args(["--check", "--json"]);
        if passive {
            cli.arg("--passive");
        }
    }
    let out = cli.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    if release.is_some() {
        return Ok(Status::Done("Update installed. Reopen Cadio.".into()));
    }
    #[derive(serde::Deserialize)]
    struct Check {
        available: bool,
        version: String,
        channel: String,
    }
    let checked: Check = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    Ok(if checked.available {
        Status::Available {
            version: checked.version,
            channel: checked.channel,
        }
    } else if passive {
        Status::Idle
    } else {
        Status::Done(format!("Cadio {} is up to date", checked.version))
    })
}

fn start(status: Signal<Status>, passive: bool) {
    let release = match status.get_untracked() {
        Status::Busy(_) => return,
        Status::Available { version, channel } if !passive => Some((version, channel)),
        _ => None,
    };
    status.set(Status::Busy(if release.is_some() {
        "Installing update…"
    } else {
        "Checking for updates…"
    }));
    let (sender, receiver) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = sender.send_blocking(update(release, passive));
    });
    let _task = spawn(async move {
        if let Ok(result) = receiver.recv().await {
            status.set(result.unwrap_or_else(|e| {
                if passive {
                    Status::Idle
                } else {
                    Status::Done(format!("Update failed: {e}"))
                }
            }));
        }
    });
}

#[derive(Clone, Copy)]
pub(super) struct Updater {
    status: Signal<Status>,
    installed: bool,
}
impl Updater {
    pub(super) fn new() -> Self {
        let status = signal(Status::Idle);
        let installed = crate::distribution::is_installed();
        let flag = |name| {
            std::env::var(name).is_ok_and(|v| {
                !v.trim().is_empty() && v.trim() != "0" && !v.trim().eq_ignore_ascii_case("false")
            })
        };
        if crate::distribution::is_public_install()
            && !cfg!(test)
            && !flag("CI")
            && !flag("CADIO_NO_UPDATE_CHECK")
        {
            start(status, true);
        }
        Self { status, installed }
    }
    #[cfg(target_os = "macos")]
    pub(super) fn installed(self) -> bool {
        self.installed
    }
    #[cfg(target_os = "macos")]
    pub(super) fn check(self) {
        if matches!(self.status.get_untracked(), Status::Busy(_)) {
            return;
        }
        self.status.set(Status::Idle);
        start(self.status, false);
    }
    pub(super) fn channel(self, channel: &'static str) {
        if !self.installed || matches!(self.status.get_untracked(), Status::Busy(_)) {
            return;
        }
        self.status.set(Status::Busy("Changing channel…"));
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = std::env::current_exe()
                .and_then(|exe| {
                    Command::new(exe)
                        .args(["update", "channel", channel])
                        .output()
                })
                .map_err(|e| e.to_string())
                .and_then(|out| {
                    if out.status.success() {
                        Ok(format!("Update channel: {channel}"))
                    } else {
                        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
                    }
                });
            let _ = tx.send_blocking(result);
        });
        spawn(async move {
            if let Ok(result) = rx.recv().await {
                self.status.set(Status::Done(
                    result.unwrap_or_else(|e| format!("Channel change failed: {e}")),
                ));
            }
        });
    }
    pub(super) fn control(
        self,
        ink: impl Fn() -> AdaptiveColor + Copy + 'static,
        size: f32,
        focus_mode: Memo<bool>,
    ) -> View {
        if !self.installed {
            return view();
        }
        let status = self.status;
        let parts = use_button_parts(
            ButtonPartsConfig::new("cadio.updates", "Check for updates", move || {
                start(status, false);
                Ok(())
            })
            .disabled_fn(move || matches!(status.get(), Status::Busy(_))),
        );
        let trigger = parts
            .bind_trigger(view().test_id("updates"))
            .label(move || status.get().label())
            .child(
                text(move || status.get().label())
                    .text_color(ink)
                    .text_size(px(size)),
            );
        let channels = dynamic(move || {
            if focus_mode.get() {
                return view();
            }
            let mut picks = view().flex().flex_row().items_center().gap(px(7.));
            for (title, name) in [("Stable", "stable"), ("Beta", "beta")] {
                let pick = use_button_parts(ButtonPartsConfig::new(
                    format!("cadio.updates.{name}"),
                    format!("Select {title} update channel"),
                    move || {
                        self.channel(name);
                        Ok(())
                    },
                ));
                picks = picks.child(
                    pick.bind_trigger(view())
                        .child(text(title).text_color(ink).text_size(px(size))),
                );
            }
            picks
        });
        view()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(7.))
            .child(view().w(px(1.)).h(px(12.)).bg(crate::theme::nsh::border))
            .child(trigger)
            .child(channels)
    }
}
