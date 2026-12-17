//! Property-based STEP AP214/AP242 roundtrip and determinism invariants for `cadio-exchange`.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_exchange::step::{parse_step_with_report, step_text};
use cadio_kernel::mass::{area, volume};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude};
use cadio_model::{Profile, Tolerance, Unit};
use proptest::prelude::*;

fn assert_rel_close(actual: f64, expected: f64, rel_tol: f64, label: &str) {
    let diff = (actual - expected).abs();
    let bound = rel_tol * expected.abs().max(1.0);
    assert!(
        diff <= bound,
        "{label}: actual={actual:.12}, expected={expected:.12}, diff={diff:.3e}, bound={bound:.3e}",
    );
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 24,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn step_roundtrip_preserves_validity_mass_and_determinism(
        is_cylinder in any::<bool>(),
        dim_a in 2.0_f64..50.0,
        dim_b in 2.0_f64..50.0,
        height in 2.0_f64..50.0,
    ) {
        let profile = if is_cylinder {
            Profile::circle(dim_a)
        } else {
            Profile::rectangle(dim_a, dim_b)
        };
        let half = height * 0.5;
        let original = extrude(
            &profile,
            Limit::offset(half),
            Limit::offset(half),
            Tolerance::default(),
        )
        .expect("primitive solid must extrude");
        prop_assert!(validate(&original).is_ok());

        let text_a = step_text(&original, Unit::Millimetre).expect("step export must succeed");
        let text_b = step_text(&original, Unit::Millimetre).expect("repeated step export must succeed");
        prop_assert_eq!(&text_a, &text_b, "STEP export must be byte-identical");

        let (imported, report) =
            parse_step_with_report(&text_a).expect("STEP import of exported solid must succeed");
        prop_assert!(report.diagnostic.closed, "imported solid must be closed");
        prop_assert_eq!(report.diagnostic.open_edges, 0, "imported solid must have zero open edges");
        prop_assert!(
            validate(&imported).is_ok(),
            "imported solid failed validation: {:?}",
            validate(&imported),
        );

        assert_rel_close(volume(&imported), volume(&original), 1e-5, "STEP roundtrip volume");
        assert_rel_close(area(&imported), area(&original), 1e-5, "STEP roundtrip area");
    }
}
