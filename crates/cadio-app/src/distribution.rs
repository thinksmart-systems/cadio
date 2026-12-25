//! Locate resources relative to the installed executable even when invoked via a CLI symlink.
use std::path::PathBuf;

pub(crate) fn resources() -> Option<PathBuf> {
    let binary = std::env::current_exe().ok()?.canonicalize().ok()?;
    let macos = binary.parent()?;
    if macos.file_name()? == "MacOS" && macos.parent()?.file_name()? == "Contents" {
        return Some(macos.join("../Resources"));
    }
    let resources = macos.parent()?.join("share/cadio");
    (macos.file_name()? == "bin" && resources.join("release.json").is_file()).then_some(resources)
}

/// True when this bundle is managed by the Cadio installer.
pub fn is_installed() -> bool {
    resources().is_some_and(|dir| dir.join("../../../.cadio-install.json").is_file())
}

/// The passive check runs only for installer-verified, publicly signed applications.
pub fn is_public_install() -> bool {
    resources()
        .and_then(|dir| std::fs::read(dir.join("../../../.cadio-install.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|receipt| {
            receipt["public"]
                .as_bool()
                .unwrap_or_else(|| receipt["team"].is_string())
        })
}

pub fn sdk_dir() -> PathBuf {
    std::env::var_os("CADIO_SDK_DIR")
        .map(PathBuf::from)
        .or_else(|| resources().map(|dir| dir.join("sdk")))
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

pub fn update(args: impl Iterator<Item = String>) -> i32 {
    use std::io::Write as _;

    let Some(resources) = resources() else {
        let _ = writeln!(
            std::io::stderr(),
            "This executable was built from source. Update the source checkout or use the native application installer."
        );
        return 1;
    };
    let Ok(app) = resources.join("../..").canonicalize() else {
        return 1;
    };
    let helper = if cfg!(target_os = "macos") {
        app.join("Contents/MacOS/cadio-installer")
    } else {
        app.join("bin/cadio-installer")
    };
    match std::process::Command::new(helper)
        .arg("--installed-app")
        .arg(app)
        .args(args)
        .status()
    {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            let _ = writeln!(
                std::io::stderr(),
                "could not start the Cadio updater: {error}"
            );
            1
        }
    }
}
