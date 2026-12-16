#![allow(clippy::unwrap_used, reason = "integration test fixtures fail fast")]

mod enclosure_edits;
mod mechanical_benchmarks;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[path = "../support/native.rs"]
mod native;
