#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

mod agent_ap;
mod agent_channel;
mod agent_mcp;
mod agent_presence;
#[cfg(all(
    feature = "nsh",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
mod agent_window;
#[cfg(all(
    feature = "nsh",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
mod agent_window_coedit;
mod bench_manifest;
mod capability_report;
#[cfg(all(
    feature = "nsh",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
mod channel_equivalence;
mod command_contract_matrix;
mod custom_feature_contracts;
mod docs_cites;
mod driver;
mod fea_estimate;
mod headless_diagnostics;
mod plan_coedit_conformance;
mod review_sheet;
mod sdk_bridge_contracts;

pub(crate) struct TempDirGuard(std::path::PathBuf);

impl TempDirGuard {
    pub(crate) fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!(
            "cadio-contract-{tag}-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    pub(crate) fn path(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(all(
    feature = "nsh",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
#[path = "../support/native.rs"]
mod native;
#[cfg(all(
    feature = "nsh",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
mod window;
