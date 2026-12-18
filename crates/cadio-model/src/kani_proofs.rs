//! Bounded model-checking proof harnesses for `cadio-model` (`cargo kani`).
//!
//! Run with `cargo kani -p cadio-model` when Kani is installed.

use crate::tolerance::Tolerance;
use crate::topology::{BodyId, Builder, EdgeId, EntityId, FaceId, Sense, TopologyChange, VertexId};

/// Every accepted `Tolerance::stated` value is strictly positive, finite, and
/// within its domain upper bound (`< f64::MAX` for linear/resolution, `< PI` for angular).
#[kani::proof]
fn tolerance_stated_accepts_only_positive_bounded_values() {
    let linear: f64 = kani::any();
    let angular: f64 = kani::any();
    let resolution: f64 = kani::any();

    if let Some(tol) = Tolerance::stated(linear, angular, resolution) {
        assert!(tol.linear().is_finite() && tol.linear() > 0.0 && tol.linear() < f64::MAX);
        assert!(
            tol.angular().is_finite()
                && tol.angular() > 0.0
                && tol.angular() < std::f64::consts::PI
        );
        assert!(
            tol.resolution().is_finite() && tol.resolution() > 0.0 && tol.resolution() < f64::MAX
        );
        assert!(tol.linear() == linear);
        assert!(tol.angular() == angular);
        assert!(tol.resolution() == resolution);
    }
}

/// Any non-positive, non-finite, or out-of-range component is rejected by `Tolerance::stated`.
#[kani::proof]
fn tolerance_stated_rejects_invalid_bounds() {
    let linear: f64 = kani::any();
    let angular: f64 = kani::any();
    let resolution: f64 = kani::any();

    kani::assume(
        !linear.is_finite()
            || linear <= 0.0
            || linear >= f64::MAX
            || !angular.is_finite()
            || angular <= 0.0
            || angular >= std::f64::consts::PI
            || !resolution.is_finite()
            || resolution <= 0.0
            || resolution >= f64::MAX,
    );

    assert!(Tolerance::stated(linear, angular, resolution).is_none());
}

/// `Tolerance::for_scale` always produces strictly positive finite bounds with
/// `linear < resolution` across normal positive scales and invalid fallback scales.
#[kani::proof]
fn tolerance_for_scale_positivity_and_ordering() {
    let scale: f64 = kani::any();
    // Constrain positive scales to normal non-overflowing magnitudes; invalid
    // scales (NaN, infinity, <= 0) are covered without restriction.
    kani::assume(!scale.is_finite() || scale <= 0.0 || (scale >= 1e-100 && scale <= 1e100));

    let tol = Tolerance::for_scale(scale);
    assert!(tol.linear().is_finite() && tol.linear() > 0.0);
    assert!(
        tol.angular().is_finite() && tol.angular() > 0.0 && tol.angular() < std::f64::consts::PI
    );
    assert!(tol.resolution().is_finite() && tol.resolution() > 0.0);
    assert!(tol.linear() < tol.resolution());
}

/// `EntityId` preserves its inner `u64` value and agrees with `u64` equality and total ordering.
#[kani::proof]
fn entity_id_value_and_order_invariants() {
    let a_raw: u64 = kani::any();
    let b_raw: u64 = kani::any();

    let a = EntityId::new(a_raw);
    let b = EntityId::new(b_raw);

    assert_eq!(a.value(), a_raw);
    assert_eq!(b.value(), b_raw);
    assert_eq!(a == b, a_raw == b_raw);
    assert_eq!(a.cmp(&b), a_raw.cmp(&b_raw));
}

/// Typed topology IDs (`VertexId`, `EdgeId`, `FaceId`, `BodyId`) preserve round-trip
/// equality and ordering with their underlying `EntityId`.
#[kani::proof]
fn typed_ids_preserve_entity_id_roundtrip_and_order() {
    let a_raw: u64 = kani::any();
    let b_raw: u64 = kani::any();

    let va = VertexId::new(a_raw);
    let vb = VertexId::new(b_raw);
    let ea = EdgeId::new(a_raw);
    let fa = FaceId::new(a_raw);
    let ba = BodyId::new(a_raw);

    assert_eq!(va.as_entity(), EntityId::new(a_raw));
    assert_eq!(ea.as_entity(), EntityId::new(a_raw));
    assert_eq!(fa.as_entity(), EntityId::new(a_raw));
    assert_eq!(ba.as_entity(), EntityId::new(a_raw));
    assert_eq!(va.cmp(&vb), a_raw.cmp(&b_raw));
}

/// `Sense::flipped` is a fixed-point-free involution.
#[kani::proof]
fn sense_flipped_involution() {
    let sense = if kani::any() {
        Sense::Forward
    } else {
        Sense::Reversed
    };

    assert_ne!(sense.flipped(), sense);
    assert_eq!(sense.flipped().flipped(), sense);
}

/// `Builder` always mints non-zero, strictly increasing `EntityId`s without reuse.
#[kani::proof]
fn builder_mints_strictly_increasing_nonzero_ids() {
    let start: u64 = kani::any();
    kani::assume(start <= u64::MAX - 3);

    let mut builder = Builder::starting_at(start);
    let id1 = builder.id();
    let id2 = builder.id();
    let id3 = builder.id();

    assert!(id1.value() >= 1);
    assert!(id1 < id2 && id2 < id3);
    assert_eq!(id2.value(), id1.value() + 1);
    assert_eq!(id3.value(), id2.value() + 1);
}

/// A journalled `Builder` records `TopologyChange::Created` in exact minting order.
#[kani::proof]
fn builder_journal_records_created_ids_in_order() {
    let start: u64 = kani::any();
    kani::assume(start <= u64::MAX - 2);

    let mut builder = Builder::starting_at(start).journalled();
    let id1 = builder.id();
    let id2 = builder.id();

    let journal = builder
        .take_journal()
        .expect("journalled builder produces a journal");
    assert_eq!(journal.len(), 2);
    assert!(!journal.is_empty());
    assert_eq!(journal.changes()[0], TopologyChange::Created { id: id1 });
    assert_eq!(journal.changes()[1], TopologyChange::Created { id: id2 });
    assert!(builder.journal().is_none());
}
