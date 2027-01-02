//! Native Shell 0.11.0 macOS host.
#![recursion_limit = "256"]
#![cfg(target_os = "macos")]
include!(concat!(env!("OUT_DIR"), "/src/lib.rs"));
