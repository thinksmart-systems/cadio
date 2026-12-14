#![allow(clippy::unwrap_used, reason = "integration test fixtures fail fast")]

mod agent_ap;
mod agent_channel;
mod agent_mcp;
mod agent_presence;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
mod agent_window;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
mod agent_window_coedit;
mod capability_report;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
mod channel_equivalence;
mod command_contract_matrix;
mod docs_cites;
mod driver;

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[path = "../support/native.rs"]
mod native;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
mod window;
