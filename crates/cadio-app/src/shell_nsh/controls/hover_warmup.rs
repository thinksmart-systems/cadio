//! Group hover warmup for toolbar and ribbon tooltips (Kubai 025).
//!
//! First hover in a toolbar group waits `WARMUP_DELAY` (360 ms) to filter casual
//! pointer pass-through. Once a tooltip has shown, switching to a sibling in the
//! same group opens with `SIBLING_DELAY` (0 ms). Leaving the group cools down
//! after `COOLDOWN_DELAY` (400 ms) back to the initial warmup delay.

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use nsh_core::prelude::*;

pub(super) const WARMUP_DELAY: Duration = Duration::from_millis(360);
pub(super) const SIBLING_DELAY: Duration = Duration::ZERO;
pub(super) const COOLDOWN_DELAY: Duration = Duration::from_millis(400);

/// Pure state machine for group tooltip warmup and cooldown timing.
#[derive(Debug, Default)]
pub(super) struct HoverWarmupState {
    active_count: usize,
    warm_until: Option<Instant>,
    cooldown_generation: u64,
}

impl HoverWarmupState {
    pub(super) fn is_warm(&self, now: Instant) -> bool {
        self.active_count > 0 || self.warm_until.is_some_and(|until| now < until)
    }

    pub(super) fn delay(&self, now: Instant) -> Duration {
        if self.is_warm(now) {
            SIBLING_DELAY
        } else {
            WARMUP_DELAY
        }
    }

    pub(super) fn on_show(&mut self) {
        self.active_count = self.active_count.saturating_add(1);
        self.warm_until = None;
        self.cooldown_generation = self.cooldown_generation.wrapping_add(1);
    }

    /// Returns the cooldown generation token if the last active tooltip hid and a
    /// cooldown timer should be scheduled.
    pub(super) fn on_hide(&mut self, now: Instant) -> Option<u64> {
        self.active_count = self.active_count.saturating_sub(1);
        if self.active_count == 0 {
            self.warm_until = Some(now + COOLDOWN_DELAY);
            self.cooldown_generation = self.cooldown_generation.wrapping_add(1);
            Some(self.cooldown_generation)
        } else {
            None
        }
    }

    /// Returns `true` when the scheduled cooldown generation still matches and the
    /// group has cooled down to its initial state.
    pub(super) fn finish_cooldown(&mut self, generation: u64) -> bool {
        if self.active_count == 0 && self.cooldown_generation == generation {
            self.warm_until = None;
            true
        } else {
            false
        }
    }
}

/// Shared reactive hover-warmup group provided to sibling toolbar/ribbon controls.
#[derive(Clone)]
pub(super) struct HoverGroup {
    state: Rc<RefCell<HoverWarmupState>>,
    warm: Signal<bool>,
}

impl HoverGroup {
    pub(super) fn new() -> Self {
        Self {
            state: Rc::new(RefCell::new(HoverWarmupState::default())),
            warm: signal(false),
        }
    }

    pub(super) fn delay(&self) -> Duration {
        let _ = self.warm.get();
        self.state.borrow().delay(Instant::now())
    }

    pub(super) fn note_show(&self) {
        self.state.borrow_mut().on_show();
        if !self.warm.get_untracked() {
            self.warm.set(true);
        }
    }

    pub(super) fn note_hide(&self) {
        let generation = self.state.borrow_mut().on_hide(Instant::now());
        if let Some(generation) = generation {
            let group = self.clone();
            spawn(async move {
                nsh_core::element::timer(COOLDOWN_DELAY).await;
                if group.state.borrow_mut().finish_cooldown(generation) {
                    group.warm.set(false);
                }
            });
        }
    }
}

/// Attach a tooltip that participates in the enclosing `HoverGroup` (when present)
/// so scanning across sibling CAD controls switches with 0 ms after initial warmup.
pub(super) fn attach_tooltip(target: View, t: crate::theme::Tokens, hint: String) -> View {
    let content = super::tooltip_text(t, hint);
    let Some(group) = use_context::<HoverGroup>() else {
        return target.child(
            nsh_core::element::overlay()
                .hint(WARMUP_DELAY)
                .placement(nsh_core::overlay::Placement::Top)
                .offset(px(4.))
                .margin(px(4.))
                .pointer_events(nsh_core::PointerEvents::None)
                .child(content),
        );
    };
    let delay_group = group.clone();
    let show_group = group.clone();
    let hide_group = group;
    target.child(
        nsh_core::element::overlay()
            .hint(move || delay_group.delay())
            .placement(nsh_core::overlay::Placement::Top)
            .offset(px(4.))
            .margin(px(4.))
            .pointer_events(nsh_core::PointerEvents::None)
            .on_hint_show(move |_: &nsh_core::element::HintReason| show_group.note_show())
            .on_hint_hide(move |_: &nsh_core::element::HintReason| hide_group.note_hide())
            .child(content),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_group_warms_up_switches_instantly_and_cools_down() {
        let mut state = HoverWarmupState::default();
        let t0 = Instant::now();
        assert_eq!(state.delay(t0), WARMUP_DELAY);

        state.on_show();
        assert_eq!(state.delay(t0), SIBLING_DELAY);

        let gen1 = state
            .on_hide(t0)
            .expect("hiding last tooltip starts cooldown");
        assert_eq!(state.delay(t0 + Duration::from_millis(100)), SIBLING_DELAY);
        assert_eq!(state.delay(t0 + COOLDOWN_DELAY), WARMUP_DELAY);

        // Entering a sibling before cooldown expires cancels the pending cooldown.
        state.on_show();
        assert!(!state.finish_cooldown(gen1));
        assert_eq!(state.delay(t0 + Duration::from_millis(500)), SIBLING_DELAY);

        // Leaving again and letting the matching cooldown finish resets to cold.
        let gen2 = state
            .on_hide(t0 + Duration::from_millis(500))
            .expect("second hide starts cooldown");
        assert!(state.finish_cooldown(gen2));
        assert_eq!(state.delay(t0 + Duration::from_millis(500)), WARMUP_DELAY);
    }
}
