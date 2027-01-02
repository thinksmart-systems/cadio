#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

mod agent_bench_v2;
mod enclosure_edits;
mod glint;
mod large_scale_streaming;
mod mechanical_benchmarks;
mod mid_scale_assembly;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[path = "../support/native.rs"]
mod native;
mod tnp_survival;
