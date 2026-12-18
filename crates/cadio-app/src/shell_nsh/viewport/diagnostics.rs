//! Map a model check's result to the bodies shown by both native presenters,
//! and record structured 120 FPS viewport frame-budget telemetry.
use super::*;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// Target frame budget for 120 FPS rendering (8.333... ms).
pub(super) const FRAME_BUDGET_120FPS_MS: f64 = 1_000.0 / 120.0;
const FRAME_BUDGET_120FPS_US: u64 = 8_333;
const FRAME_WINDOW_CAPACITY: usize = 120;

/// Summary of a fixed-size CPU viewport-encoding timing window against the 120 FPS (8.33 ms) budget.
///
/// Measures CPU-side viewport command encoding latency (`ModelRenderer::render_inner`); asynchronous
/// GPU execution and compositor presentation are outside this measurement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FrameBudgetSummary {
    pub(super) count: usize,
    pub(super) cpu_encode_p50_ms: f64,
    pub(super) cpu_encode_p95_ms: f64,
    pub(super) cpu_encode_p99_ms: f64,
    pub(super) cpu_encode_max_ms: f64,
    pub(super) cpu_encode_over_budget_count: usize,
    pub(super) budget_ms: f64,
}

/// Zero-overhead-when-disabled ring buffer tracking CPU-side viewport-encoding durations
/// against the 120 FPS (8.33 ms) frame budget.
///
/// When `RUST_LOG` is unset, no `tracing` subscriber is installed, so `tracing::enabled!`
/// short-circuits before `Instant::now()` is even called. Because `wgpu` command buffers
/// execute asynchronously on the GPU, these percentiles track CPU encoding latency only.
pub(super) struct FrameBudgetRecorder {
    samples_us: [u64; FRAME_WINDOW_CAPACITY],
    len: usize,
    cursor: usize,
    since_emit: usize,
}

impl Default for FrameBudgetRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameBudgetRecorder {
    pub(super) const fn new() -> Self {
        Self {
            samples_us: [0; FRAME_WINDOW_CAPACITY],
            len: 0,
            cursor: 0,
            since_emit: 0,
        }
    }

    /// Returns `Some(Instant::now())` only when the `cadio::perf::frame_budget` tracing
    /// target is enabled at `DEBUG` or higher (i.e. `RUST_LOG` activates it).
    #[inline]
    pub(super) fn begin_frame(&self) -> Option<Instant> {
        tracing::enabled!(target: "cadio::perf::frame_budget", tracing::Level::DEBUG)
            .then(Instant::now)
    }

    /// Completes a frame started by [`Self::begin_frame`], emitting structured `tracing`
    /// metrics every [`FRAME_WINDOW_CAPACITY`] frames.
    #[inline]
    pub(super) fn finish_frame(&mut self, started: Option<Instant>) {
        let Some(start) = started else {
            return;
        };
        if let Some(summary) = self.record_sample(start.elapsed()) {
            Self::emit_summary(&summary);
        }
    }

    /// Record one frame duration into the fixed ring buffer.
    ///
    /// Returns `Some(FrameBudgetSummary)` once every [`FRAME_WINDOW_CAPACITY`] frames.
    pub(super) fn record_sample(&mut self, duration: Duration) -> Option<FrameBudgetSummary> {
        let us = u64::try_from(duration.as_micros()).unwrap_or(u64::MAX);
        self.samples_us[self.cursor] = us;
        self.cursor = (self.cursor + 1) % FRAME_WINDOW_CAPACITY;
        if self.len < FRAME_WINDOW_CAPACITY {
            self.len += 1;
        }
        self.since_emit += 1;
        if self.since_emit >= FRAME_WINDOW_CAPACITY {
            self.since_emit = 0;
            return self.summary();
        }
        None
    }

    /// Compute nearest-rank P50/P95/P99 and budget-overrun counts over the active window.
    pub(super) fn summary(&self) -> Option<FrameBudgetSummary> {
        if self.len == 0 {
            return None;
        }
        let mut sorted = [0u64; FRAME_WINDOW_CAPACITY];
        sorted[..self.len].copy_from_slice(&self.samples_us[..self.len]);
        let window = &mut sorted[..self.len];
        window.sort_unstable();

        let over_budget_count = window
            .iter()
            .filter(|&&us| us > FRAME_BUDGET_120FPS_US)
            .count();
        let max_us = window[self.len - 1];

        Some(FrameBudgetSummary {
            count: self.len,
            cpu_encode_p50_ms: percentile_us(window, 50) as f64 / 1_000.0,
            cpu_encode_p95_ms: percentile_us(window, 95) as f64 / 1_000.0,
            cpu_encode_p99_ms: percentile_us(window, 99) as f64 / 1_000.0,
            cpu_encode_max_ms: max_us as f64 / 1_000.0,
            cpu_encode_over_budget_count: over_budget_count,
            budget_ms: FRAME_BUDGET_120FPS_MS,
        })
    }

    fn emit_summary(summary: &FrameBudgetSummary) {
        if summary.cpu_encode_p99_ms > summary.budget_ms {
            tracing::warn!(
                target: "cadio::perf::frame_budget",
                count = summary.count,
                cpu_encode_p50_ms = summary.cpu_encode_p50_ms,
                cpu_encode_p95_ms = summary.cpu_encode_p95_ms,
                cpu_encode_p99_ms = summary.cpu_encode_p99_ms,
                cpu_encode_max_ms = summary.cpu_encode_max_ms,
                cpu_encode_over_budget_count = summary.cpu_encode_over_budget_count,
                budget_ms = summary.budget_ms,
                cpu_encode_within_budget = false,
                "viewport 120fps cpu-encode budget exceeded"
            );
        } else {
            tracing::debug!(
                target: "cadio::perf::frame_budget",
                count = summary.count,
                cpu_encode_p50_ms = summary.cpu_encode_p50_ms,
                cpu_encode_p95_ms = summary.cpu_encode_p95_ms,
                cpu_encode_p99_ms = summary.cpu_encode_p99_ms,
                cpu_encode_max_ms = summary.cpu_encode_max_ms,
                cpu_encode_over_budget_count = summary.cpu_encode_over_budget_count,
                budget_ms = summary.budget_ms,
                cpu_encode_within_budget = true,
                "viewport 120fps cpu-encode budget summary"
            );
        }
    }
}

fn percentile_us(sorted: &[u64], pct: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (sorted.len() * pct).div_ceil(100);
    let idx = rank.saturating_sub(1).min(sorted.len() - 1);
    sorted[idx]
}

pub(super) struct Diagnostics {
    clashes: BTreeSet<String>,
    warnings: BTreeSet<String>,
}

impl Diagnostics {
    pub(super) fn read<'a>(w: &Workbench, ids: impl Iterator<Item = Cow<'a, str>>) -> Self {
        let mut clashes: BTreeSet<_> = w.session().interfering_entities().into_iter().collect();
        clashes.extend(w.sweep_clashes().iter().cloned());
        let mut warnings = BTreeSet::new();
        if let Some(card) = w.refusal_card() {
            warnings.extend(card.targets.iter().cloned());
        }
        if !w.findings_dismissed()
            && let Some(project) = w.session().design()
        {
            let drawn: Vec<_> = ids.collect();
            for finding in project.findings.iter().filter(|f| f.outcome != "ok") {
                let set = if finding.subject == "interference" {
                    &mut clashes
                } else {
                    &mut warnings
                };
                for id in &drawn {
                    if check_names_entity(&finding.entity, id) {
                        set.insert(id.as_ref().to_owned());
                    }
                }
            }
        }
        Self { clashes, warnings }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.clashes.is_empty() && self.warnings.is_empty()
    }

    pub(super) fn tint(&self, id: &str, t: &crate::theme::Tokens) -> Option<(nsh_core::Rgba, f32)> {
        if self.clashes.contains(id) {
            Some((color!(t, axis_x), 0.45))
        } else if self.warnings.contains(id) {
            Some((color!(t, warning), 0.42))
        } else {
            None
        }
    }
}

fn check_names_entity(query: &str, id: &str) -> bool {
    let pair = query.contains(" ↔ ");
    query.split(" ↔ ").any(|part| {
        let part = part.split('#').next().unwrap_or("").trim();
        if part.is_empty() {
            return false;
        }
        let prefix =
            |key: &str| id == key || id.strip_prefix(key).is_some_and(|s| s.starts_with('/'));
        let leaf = part.rsplit('/').next().unwrap_or(part);
        prefix(part) || (pair && (prefix(leaf) || id.rsplit('/').next() == Some(leaf)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clashes_colour_both_bodies_in_both_presenters_until_separated_or_dismissed() {
        let mut w = Workbench::new();
        for _ in 0..2 {
            w.call(
                "doc.create_body",
                json!({"width":20.,"height":20.,"below":10.,"above":10.}),
            )
            .unwrap();
        }
        w.call("doc.place", json!({"id":"f2","x":8.})).unwrap();
        let size = [600., 400.];
        let before = Snapshot::new(&w, size, None);
        w.call("observe.clash", json!({})).unwrap();
        let clash = Snapshot::new(&w, size, Some(&before));
        assert!(Arc::ptr_eq(&before.geometry, &clash.geometry));
        assert_ne!(before.paint_revision, clash.paint_revision);
        let red = |s: &Snapshot| {
            s.highlights
                .iter()
                .filter(|h| {
                    h.kind == gpu::HighlightKind::Entity
                        && h.rgba[0] > h.rgba[2]
                        && h.rgba[0] > h.rgba[1]
                })
                .count()
        };
        assert_eq!(red(&clash), 2);
        w.call("ui.escape", json!({})).unwrap();
        let clear = Snapshot::new(&w, size, Some(&clash));
        assert_eq!(red(&clear), 0);
        w.call("observe.clash", json!({})).unwrap();
        w.call("doc.place", json!({"id":"f2","x":60.})).unwrap();
        assert_eq!(red(&Snapshot::new(&w, size, None)), 0);
        w.call("doc.place", json!({"id":"f2","x":8.})).unwrap();
        w.call(
            "doc.fit",
            json!({"a":"f1","b":"f2","declared":0.5,"tolerance":0.05}),
        )
        .unwrap();
        assert_eq!(red(&Snapshot::new(&w, size, None)), 2);
    }

    #[test]
    fn frame_budget_recorder_computes_percentiles_and_overruns() {
        let mut recorder = FrameBudgetRecorder::new();
        assert!(recorder.summary().is_none());

        // 100 samples: 1ms..=100ms in 100us increments (1000us..=10000us)
        // Wait: use 120 samples: 1..=120 * 100us (0.1ms .. 12.0ms).
        let mut emitted = None;
        for i in 1..=120u64 {
            let step = recorder.record_sample(Duration::from_micros(i * 100));
            if i < 120 {
                assert!(step.is_none());
            } else {
                emitted = step;
            }
        }

        let summary = emitted.expect("window emits summary at 120 frames");
        assert_eq!(summary.count, 120);
        // Nearest-rank on 120 sorted elements (100..=12000us):
        // P50 -> idx 59 (60th = 6.0ms), P95 -> idx 113 (114th = 11.4ms), P99 -> idx 118 (119th = 11.9ms)
        assert!((summary.cpu_encode_p50_ms - 6.0).abs() < 1e-6);
        assert!((summary.cpu_encode_p95_ms - 11.4).abs() < 1e-6);
        assert!((summary.cpu_encode_p99_ms - 11.9).abs() < 1e-6);
        assert!((summary.cpu_encode_max_ms - 12.0).abs() < 1e-6);
        // Samples > 8333us are 8400us..=12000us -> 120 - 83 = 37 frames over budget.
        assert_eq!(summary.cpu_encode_over_budget_count, 37);
        assert!((summary.budget_ms - FRAME_BUDGET_120FPS_MS).abs() < 1e-9);
    }

    #[test]
    fn frame_budget_recorder_wraps_ring_buffer_and_skips_when_disabled() {
        let mut recorder = FrameBudgetRecorder::new();
        // When no subscriber is installed for cadio::perf::frame_budget, finish_frame(None) is a no-op.
        recorder.finish_frame(None);
        assert!(recorder.summary().is_none());

        // Fill with slow frames, then overwrite entire window with fast 2ms frames.
        for _ in 0..120 {
            let _ = recorder.record_sample(Duration::from_millis(20));
        }
        let mut latest = None;
        for _ in 0..120 {
            latest = recorder.record_sample(Duration::from_millis(2));
        }
        let summary = latest.expect("second window emits summary");
        assert_eq!(summary.cpu_encode_over_budget_count, 0);
        assert!((summary.cpu_encode_p99_ms - 2.0).abs() < 1e-6);
    }
}
