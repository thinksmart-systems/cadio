//! Property-based geometric and determinism invariants for `cadio-kernel`.
//!
//! Verifies that generated valid primitive solids and rigid transforms:
//! 1. Pass `cadio_kernel::validate::validate`.
//! 2. Match exact analytic volume and surface area.
//! 3. Preserve validity, volume, and surface area under rigid translations and rotations.
//! 4. Produce bit-identical deterministic output across repeated evaluations (K0 determinism).

use std::f64::consts::PI;

use cadio_kernel::mass::{area, volume};
use cadio_kernel::revolve::{plane_for, revolve, ring_profile};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude};
use cadio_model::{Axis, Profile, Tolerance};
use proptest::prelude::*;

fn axis_strategy() -> impl Strategy<Value = Axis> {
    prop_oneof![Just(Axis::X), Just(Axis::Y), Just(Axis::Z)]
}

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
        cases: 32,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn extruded_rectangles_validate_match_mass_and_are_deterministic(
        width in 1.0_f64..100.0,
        depth in 1.0_f64..100.0,
        limit_a in 0.5_f64..50.0,
        limit_b in 0.5_f64..50.0,
    ) {
        let profile = Profile::rectangle(width, depth);
        let tol = Tolerance::default();
        let body_a = extrude(&profile, Limit::offset(limit_a), Limit::offset(limit_b), tol)
            .expect("valid rectangular prism must extrude");
        let body_b = extrude(&profile, Limit::offset(limit_a), Limit::offset(limit_b), tol)
            .expect("repeated rectangular prism must extrude");

        prop_assert!(validate(&body_a).is_ok(), "validation failed: {:?}", validate(&body_a));

        let height = limit_a + limit_b;
        let expected_vol = width * depth * height;
        let expected_area = 2.0 * (width * depth + (width + depth) * height);
        assert_rel_close(volume(&body_a), expected_vol, 1e-6, "box volume");
        assert_rel_close(area(&body_a), expected_area, 1e-6, "box area");

        let json_a = serde_json::to_vec(&body_a).expect("serialize body_a");
        let json_b = serde_json::to_vec(&body_b).expect("serialize body_b");
        prop_assert_eq!(json_a, json_b, "extrude must be bit-identical across repeated calls");
    }

    #[test]
    fn extruded_cylinders_validate_match_mass_and_are_deterministic(
        radius in 1.0_f64..50.0,
        limit_a in 0.5_f64..50.0,
        limit_b in 0.5_f64..50.0,
    ) {
        let profile = Profile::circle(radius);
        let tol = Tolerance::default();
        let body_a = extrude(&profile, Limit::offset(limit_a), Limit::offset(limit_b), tol)
            .expect("valid cylinder must extrude");
        let body_b = extrude(&profile, Limit::offset(limit_a), Limit::offset(limit_b), tol)
            .expect("repeated cylinder must extrude");

        prop_assert!(validate(&body_a).is_ok(), "validation failed: {:?}", validate(&body_a));

        let height = limit_a + limit_b;
        let expected_vol = PI * radius * radius * height;
        let expected_area = 2.0 * PI * radius * (radius + height);
        assert_rel_close(volume(&body_a), expected_vol, 1e-5, "cylinder volume");
        assert_rel_close(area(&body_a), expected_area, 1e-5, "cylinder area");

        let json_a = serde_json::to_vec(&body_a).expect("serialize body_a");
        let json_b = serde_json::to_vec(&body_b).expect("serialize body_b");
        prop_assert_eq!(json_a, json_b, "cylinder extrude must be bit-identical");
    }

    #[test]
    fn revolved_rings_validate_match_mass_and_are_deterministic(
        inner in 1.0_f64..20.0,
        thickness in 1.0_f64..20.0,
        height in 1.0_f64..30.0,
        axis in axis_strategy(),
    ) {
        let outer = inner + thickness;
        let profile = ring_profile(inner, outer, outer, height);
        let plane = plane_for(axis);
        let tol = Tolerance::default();

        let body_a = revolve(&profile, plane, axis, tol)
            .expect("valid ring profile must revolve");
        let body_b = revolve(&profile, plane, axis, tol)
            .expect("repeated ring profile must revolve");

        prop_assert!(validate(&body_a).is_ok(), "validation failed: {:?}", validate(&body_a));

        let expected_vol = PI * (outer * outer - inner * inner) * height;
        let expected_area = 2.0 * PI * (outer * outer - inner * inner)
            + 2.0 * PI * (outer + inner) * height;
        assert_rel_close(volume(&body_a), expected_vol, 1e-5, "ring volume");
        assert_rel_close(area(&body_a), expected_area, 1e-5, "ring area");

        let json_a = serde_json::to_vec(&body_a).expect("serialize body_a");
        let json_b = serde_json::to_vec(&body_b).expect("serialize body_b");
        prop_assert_eq!(json_a, json_b, "revolve must be bit-identical across repeated calls");
    }

    #[test]
    fn rigid_transforms_preserve_validity_volume_area_and_determinism(
        is_cylinder in any::<bool>(),
        dim_a in 2.0_f64..40.0,
        dim_b in 2.0_f64..40.0,
        height in 2.0_f64..40.0,
        dx in -100.0_f64..100.0,
        dy in -100.0_f64..100.0,
        dz in -100.0_f64..100.0,
        axis in axis_strategy(),
        degrees in -360.0_f64..360.0,
    ) {
        let profile = if is_cylinder {
            Profile::circle(dim_a)
        } else {
            Profile::rectangle(dim_a, dim_b)
        };
        let half = height * 0.5;
        let base = extrude(&profile, Limit::offset(half), Limit::offset(half), Tolerance::default())
            .expect("base solid must extrude");
        prop_assert!(validate(&base).is_ok());

        let base_vol = volume(&base);
        let base_area = area(&base);

        let moved_a = base.translated([dx, dy, dz]).rotated_about(axis, degrees);
        let moved_b = base.translated([dx, dy, dz]).rotated_about(axis, degrees);

        prop_assert!(
            validate(&moved_a).is_ok(),
            "transformed solid failed validation: {:?}",
            validate(&moved_a),
        );
        assert_rel_close(volume(&moved_a), base_vol, 1e-5, "transformed volume");
        assert_rel_close(area(&moved_a), base_area, 1e-5, "transformed area");

        let json_a = serde_json::to_vec(&moved_a).expect("serialize moved_a");
        let json_b = serde_json::to_vec(&moved_b).expect("serialize moved_b");
        prop_assert_eq!(json_a, json_b, "rigid transform must be bit-identical");
    }
}
