//! Where a frame's time goes, when someone asks.
//!
//! Off unless `CADIO_TRACE_FRAMES` is set: measurement that always runs is measurement that changes
//! the thing it measures. Each guarded call is timed and, every batch, the mean is printed — the mean
//! is what a frame pays per call, and the batch is large enough to be worth reading.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::OnceLock;

use crate::time::Instant;

#[cfg(not(target_arch = "wasm32"))]
use tracing_subscriber::EnvFilter;
#[cfg(not(target_arch = "wasm32"))]
use tracing_subscriber::fmt::format::FmtSpan;

#[cfg(any(not(target_arch = "wasm32"), test))]
fn rust_log_directive(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|value| !value.is_empty())
}

/// Initialize the global `tracing` subscriber when `RUST_LOG` is set and non-empty.
///
/// When `RUST_LOG` is unset, no subscriber is installed so `tracing` stays on its built-in
/// zero-overhead `NoSubscriber` fast path. Logs always write to `stderr` so stdio JSON-RPC
/// protocols (`cadio mcp`, `cadio lsp`) and `cadio run` stdout output stay clean.
///
/// On `wasm32`, no environment-filtered `stderr` subscriber is compiled or installed.
#[cfg(not(target_arch = "wasm32"))]
pub fn init_tracing() -> bool {
    let raw = std::env::var("RUST_LOG").ok();
    let Some(directive) = rust_log_directive(raw.as_deref()) else {
        return false;
    };
    let filter = EnvFilter::try_new(directive).unwrap_or_else(|_| EnvFilter::new("warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_span_events(FmtSpan::CLOSE)
        .try_init()
        .is_ok()
}

/// Initialize the global `tracing` subscriber (no-op on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub fn init_tracing() -> bool {
    false
}

/// Whether timing is on. Read once: a frame asks this on every pass, and an environment lock per
/// frame is a cost the measurement would then be measuring.
pub fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("CADIO_TRACE_FRAMES").is_some())
}

/// A clock, when timing is on.
pub fn start() -> Option<Instant> {
    enabled().then(Instant::now)
}

/// How many calls one printed mean covers. A test rendering a handful of frames sets this to 1.
fn batch() -> u64 {
    static BATCH: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *BATCH.get_or_init(|| {
        std::env::var("CADIO_TRACE_BATCH")
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|batch| *batch > 0)
            .unwrap_or(120)
    })
}

fn totals() -> &'static Mutex<BTreeMap<&'static str, (f64, u64)>> {
    static TOTALS: OnceLock<Mutex<BTreeMap<&'static str, (f64, u64)>>> = OnceLock::new();
    TOTALS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// Times one call from construction to drop.
pub struct Guard {
    started: Option<Instant>,
    label: &'static str,
}

impl Guard {
    pub fn new(started: Option<Instant>, label: &'static str) -> Self {
        Self { started, label }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let Some(started) = self.started else { return };
        let micros = started.elapsed().as_secs_f64() * 1e6;
        let mut totals = totals().lock().unwrap_or_else(|e| e.into_inner());
        let entry = totals.entry(self.label).or_insert((0.0, 0));
        entry.0 += micros;
        entry.1 += 1;
        if entry.1.is_multiple_of(batch()) {
            use std::io::Write as _;
            let _ = writeln!(
                std::io::stderr(),
                "TRACE {} mean {:.0} us over the last {} calls",
                self.label,
                entry.0 / batch() as f64,
                batch()
            );
            entry.0 = 0.0;
        }
    }
}

/// The gap between one frame and the next, printed with the other phases.
///
/// The difference between this and `render` is what the frame spends after the element tree is built —
/// layout, paint, and whatever the presentation path does. A frame capped by the compositor reads the
/// cap here, so the useful reading is a frame the application itself drives.
pub fn frame_gap() {
    if !enabled() {
        return;
    }
    static STATE: OnceLock<Mutex<(Option<Instant>, f64, u64)>> = OnceLock::new();
    let state = STATE.get_or_init(|| Mutex::new((None, 0.0, 0)));
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if let Some(previous) = state.0 {
        state.1 += previous.elapsed().as_secs_f64() * 1000.0;
        state.2 += 1;
        if state.2.is_multiple_of(batch()) {
            use std::io::Write as _;
            let _ = writeln!(
                std::io::stderr(),
                "TRACE frame gap mean {:.1} ms over the last {} frames",
                state.1 / batch() as f64,
                batch()
            );
            state.1 = 0.0;
        }
    }
    state.0 = Some(now);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_log_directive_skips_unset_or_blank_values() {
        assert_eq!(rust_log_directive(None), None);
        assert_eq!(rust_log_directive(Some("")), None);
        assert_eq!(rust_log_directive(Some("   \t\n ")), None);
        assert_eq!(
            rust_log_directive(Some("  cadio_kernel=debug,cadio_app=debug  ")),
            Some("cadio_kernel=debug,cadio_app=debug")
        );
    }
}
