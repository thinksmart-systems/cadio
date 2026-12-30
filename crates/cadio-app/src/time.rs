//! Cross-platform monotonic and wall-clock time types.
//!
//! On native targets these alias [`std::time`]. On `wasm32-unknown-unknown`, `std::time::Instant`
//! and `std::time::SystemTime` panic at runtime, so this module transparently delegates to
//! [`web_time`] (backed by `performance.now()` and `Date.now()`).

#[cfg(not(target_arch = "wasm32"))]
pub use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(target_arch = "wasm32")]
pub use web_time::{Duration, Instant, SystemTime, UNIX_EPOCH};
