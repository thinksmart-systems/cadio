//! Locate resources relative to the installed executable even when invoked via a CLI symlink.
use std::path::{Path, PathBuf};

fn resources_for_binary(binary: &Path) -> Option<PathBuf> {
    let bin_dir = binary.parent()?;
    let parent = bin_dir.parent()?;
    if bin_dir.file_name()? == "MacOS" && parent.file_name()? == "Contents" {
        return Some(parent.join("Resources"));
    }
    let resources = parent.join("share").join("cadio");
    (bin_dir.file_name()? == "bin" && resources.join("release.json").is_file()).then_some(resources)
}

fn app_root_from_resources(resources: &Path) -> Option<PathBuf> {
    resources.parent()?.parent().map(Path::to_path_buf)
}

fn receipt_path_from_resources(resources: &Path) -> Option<PathBuf> {
    app_root_from_resources(resources)?
        .parent()
        .map(|dir| dir.join(".cadio-install.json"))
}

pub(crate) fn resources() -> Option<PathBuf> {
    let binary = std::env::current_exe().ok()?.canonicalize().ok()?;
    resources_for_binary(&binary)
}

/// True when this bundle is managed by the Cadio installer.
pub fn is_installed() -> bool {
    resources()
        .and_then(|dir| receipt_path_from_resources(&dir))
        .is_some_and(|receipt| receipt.is_file())
}

/// The passive check runs only for installer-verified, publicly signed applications.
pub fn is_public_install() -> bool {
    resources()
        .and_then(|dir| receipt_path_from_resources(&dir))
        .and_then(|receipt| std::fs::read(receipt).ok())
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
    let Some(app_root) = app_root_from_resources(&resources) else {
        return 1;
    };
    let Ok(app) = app_root.canonicalize() else {
        return 1;
    };
    let helper = if cfg!(target_os = "macos") {
        app.join("Contents").join("MacOS").join("cadio-installer")
    } else if cfg!(target_os = "windows") {
        app.join("bin").join("cadio-installer.exe")
    } else {
        app.join("bin").join("cadio-installer")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_app_root_and_receipt_without_dotdot_components() {
        let root = std::env::temp_dir().join(format!("cadio-dist-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = root.join("Cadio");
        let bin = app.join("bin");
        let share = app.join("share").join("cadio");
        std::fs::create_dir_all(&bin).expect("bin dir");
        std::fs::create_dir_all(&share).expect("share dir");
        std::fs::write(share.join("release.json"), "{}\n").expect("release.json");

        let exe = bin.join(if cfg!(windows) { "cadio.exe" } else { "cadio" });
        let res = resources_for_binary(&exe).expect("resources dir");
        assert_eq!(res, share);
        assert_eq!(
            app_root_from_resources(&res).as_deref(),
            Some(app.as_path())
        );
        assert_eq!(
            receipt_path_from_resources(&res),
            Some(root.join(".cadio-install.json"))
        );
        assert!(
            !res.components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
