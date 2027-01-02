//! One most-recent measurement per viewport. A new tier never inherits
//! samples taken at a different resolution or from a retired device.
use super::{MAX_INTERACTIVE_ORBIT_PIXELS_HW, trace};
use crate::gpu::pathtrace::StudioPathTracer;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

const TIERS: [u64; 6] = [
    320_000,
    460_000,
    MAX_INTERACTIVE_ORBIT_PIXELS_HW,
    950_000,
    1_400_000,
    2_000_000,
];

pub(super) struct Pacing {
    tier: usize,
    streak: i8,
    pending: Arc<AtomicU64>,
}

impl Default for Pacing {
    fn default() -> Self {
        Self {
            tier: 2,
            streak: 0,
            pending: Arc::default(),
        }
    }
}

impl Pacing {
    pub(super) fn budget(&mut self) -> u64 {
        let ns = self.pending.swap(0, Ordering::AcqRel);
        self.streak = match ns {
            0 => self.streak,
            1..=10_000_000 => self.streak.max(0).saturating_add(1),
            18_000_000.. => self.streak.min(0).saturating_sub(1),
            _ => 0,
        };
        let next = match self.streak {
            ..=-3 => self.tier.saturating_sub(1),
            8.. => (self.tier + 1).min(TIERS.len() - 1),
            _ => self.tier,
        };
        if next != self.tier {
            self.tier = next;
            self.streak = 0;
            self.pending = Arc::default();
        }
        TIERS[self.tier]
    }

    pub(super) fn finish(
        &self,
        tracer: &mut StudioPathTracer,
        encoder: &mut wgpu::CommandEncoder,
        frame: u64,
        moving: bool,
    ) {
        let pending = Arc::clone(&self.pending);
        tracer.finish_timing(encoder, move |ns, stages| {
            if moving {
                pending.store(ns, Ordering::Release);
            }
            trace::event(
                "gpu_time",
                || json!({"frame":frame, "elapsed_ns":ns, "stages_ns":stages}),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacing_hysteresis_rejects_late_and_missing_completions() {
        let mut pacing = Pacing::default();
        let early = pacing.pending.clone();
        for _ in 0..2 {
            early.store(30_000_000, Ordering::Release);
            assert_eq!(pacing.budget(), 650_000);
            assert_eq!(pacing.budget(), 650_000);
        }
        early.store(30_000_000, Ordering::Release);
        assert_eq!(pacing.budget(), 460_000);
        for _ in 0..10 {
            early.store(30_000_000, Ordering::Release);
            assert_eq!(pacing.budget(), 460_000);
        }
        for _ in 0..7 {
            pacing.pending.store(7_000_000, Ordering::Release);
            assert_eq!(pacing.budget(), 460_000);
        }
        pacing.pending.store(7_000_000, Ordering::Release);
        assert_eq!(pacing.budget(), 650_000);
    }
}
