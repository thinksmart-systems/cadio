//! Property-based geometric and determinism invariants for `cadio-kernel`.
//!
//! Verifies that generated valid primitive solids and rigid transforms:
//! 1. Pass `cadio_kernel::validate::validate`.
//! 2. Match exact analytic volume and surface area.
//! 3. Preserve validity, volume, and surface area under rigid translations and rotations.
//! 4. Produce bit-identical deterministic output across repeated evaluations (K0 determinism).

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::PI;

use cadio_kernel::constraint::{
    ConstraintStatus, Point2 as SketchPoint2, SketchSystem2, SolveOptions,
};
use cadio_kernel::fillet::{fillet_vertical_edges, vertical_edges};
use cadio_kernel::mass::{area, volume};
use cadio_kernel::revolve::{plane_for, revolve, ring_profile};
use cadio_kernel::shell::shell;
use cadio_kernel::validate::validate;
use cadio_kernel::{Hole, Limit, cut_through_hole, extrude};
use cadio_model::commands::ShellParams;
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

    #[test]
    fn through_hole_booleans_validate_match_volume_and_are_deterministic(
        width in 10.0_f64..60.0,
        depth in 10.0_f64..60.0,
        height in 2.0_f64..30.0,
        radius_frac in 0.10_f64..0.32,
        offset_frac_x in -0.10_f64..0.10,
        offset_frac_y in -0.10_f64..0.10,
    ) {
        let tol = Tolerance::default();
        let half = height * 0.5;
        let plate = extrude(&Profile::rectangle(width, depth), Limit::offset(half), Limit::offset(half), tol)
            .expect("plate must extrude");
        let min_span = width.min(depth);
        let hole = Hole::at(
            min_span * offset_frac_x,
            min_span * offset_frac_y,
            min_span * radius_frac,
        );

        let cut_a = cut_through_hole(&plate, hole).expect("through-hole boolean must succeed");
        let cut_b = cut_through_hole(&plate, hole).expect("repeated through-hole must succeed");

        prop_assert!(validate(&cut_a).is_ok(), "boolean validation failed: {:?}", validate(&cut_a));

        let expected_vol = width * depth * height - PI * hole.radius * hole.radius * height;
        assert_rel_close(volume(&cut_a), expected_vol, 1e-5, "through-hole volume");

        let json_a = serde_json::to_vec(&cut_a).expect("serialize cut_a");
        let json_b = serde_json::to_vec(&cut_b).expect("serialize cut_b");
        prop_assert_eq!(json_a, json_b, "boolean cut must be bit-identical");
    }

    #[test]
    fn vertical_edge_fillets_validate_match_volume_and_are_deterministic(
        width in 10.0_f64..60.0,
        depth in 10.0_f64..60.0,
        height in 2.0_f64..30.0,
        radius_frac in 0.08_f64..0.28,
    ) {
        let tol = Tolerance::default();
        let half = height * 0.5;
        let block = extrude(&Profile::rectangle(width, depth), Limit::offset(half), Limit::offset(half), tol)
            .expect("block must extrude");
        let radius = width.min(depth) * radius_frac;
        let edges = vertical_edges(&block);

        let filleted_a =
            fillet_vertical_edges(&block, &edges, radius).expect("vertical edge fillet must succeed");
        let filleted_b = fillet_vertical_edges(&block, &edges, radius)
            .expect("repeated vertical edge fillet must succeed");

        prop_assert!(
            validate(&filleted_a).is_ok(),
            "fillet validation failed: {:?}",
            validate(&filleted_a),
        );

        let expected_vol = (width * depth - (4.0 - PI) * radius * radius) * height;
        assert_rel_close(volume(&filleted_a), expected_vol, 1e-5, "filleted block volume");

        let json_a = serde_json::to_vec(&filleted_a).expect("serialize filleted_a");
        let json_b = serde_json::to_vec(&filleted_b).expect("serialize filleted_b");
        prop_assert_eq!(json_a, json_b, "fillet must be bit-identical");
    }

    #[test]
    fn shelled_boxes_validate_match_volume_and_are_deterministic(
        width in 10.0_f64..60.0,
        depth in 10.0_f64..60.0,
        height in 6.0_f64..40.0,
        wall_frac in 0.08_f64..0.25,
    ) {
        let tol = Tolerance::default();
        let half = height * 0.5;
        let block = extrude(&Profile::rectangle(width, depth), Limit::offset(half), Limit::offset(half), tol)
            .expect("block must extrude");
        let wall = width.min(depth).min(height) * wall_frac;
        let params = ShellParams {
            id: "block".to_owned(),
            wall,
            open: Some("top".to_owned()),
            face_ids: None,
            selector: None,
        };

        let shelled_a = shell(&block, &params, tol).expect("shell must succeed");
        let shelled_b = shell(&block, &params, tol).expect("repeated shell must succeed");

        prop_assert!(
            validate(&shelled_a).is_ok(),
            "shell validation failed: {:?}",
            validate(&shelled_a),
        );

        let outer_vol = width * depth * height;
        let cavity_vol = (width - 2.0 * wall) * (depth - 2.0 * wall) * (height - wall);
        assert_rel_close(volume(&shelled_a), outer_vol - cavity_vol, 1e-5, "shelled box volume");

        let json_a = serde_json::to_vec(&shelled_a).expect("serialize shelled_a");
        let json_b = serde_json::to_vec(&shelled_b).expect("serialize shelled_b");
        prop_assert_eq!(json_a, json_b, "shell must be bit-identical");
    }

    #[test]
    fn constrained_rectangle_solver_converges_and_is_deterministic(
        width in 1.0_f64..80.0,
        height in 1.0_f64..80.0,
        dx in -0.25_f64..0.25,
        dy in -0.25_f64..0.25,
    ) {
        let build_and_solve = || {
            let mut system = SketchSystem2::new();
            let p0 = system.add_point(0.0, 0.0).expect("p0");
            let p1 = system.add_point(width + dx, dy).expect("p1");
            let p2 = system.add_point(width - dx, height + dy).expect("p2");
            let p3 = system.add_point(dx, height - dy).expect("p3");
            let bottom = system.add_line(p0, p1).expect("bottom");
            let right = system.add_line(p1, p2).expect("right");
            let top = system.add_line(p2, p3).expect("top");
            let left = system.add_line(p3, p0).expect("left");

            system.horizontal(bottom).expect("horizontal bottom");
            system.vertical(right).expect("vertical right");
            system.horizontal(top).expect("horizontal top");
            system.vertical(left).expect("vertical left");
            system.distance(p0, p1, width).expect("width distance");
            system.distance(p1, p2, height).expect("height distance");
            system.fixed_point(p0, SketchPoint2::new(0.0, 0.0)).expect("fix p0");

            let report = system.solve(&SolveOptions::default()).expect("solve");
            let coords = [p0, p1, p2, p3]
                .map(|id| system.point(id).expect("solved point"));
            (report, coords)
        };

        let (report_a, pts_a) = build_and_solve();
        let (_report_b, pts_b) = build_and_solve();

        prop_assert_eq!(report_a.status, ConstraintStatus::WellConstrained);
        prop_assert_eq!(report_a.dof, 0);
        prop_assert!(report_a.residual <= 1e-10, "residual too large: {}", report_a.residual);

        let solved_w = ((pts_a[1].x - pts_a[0].x).powi(2) + (pts_a[1].y - pts_a[0].y).powi(2)).sqrt();
        let solved_h = ((pts_a[2].x - pts_a[1].x).powi(2) + (pts_a[2].y - pts_a[1].y).powi(2)).sqrt();
        assert_rel_close(solved_w, width, 1e-8, "solved width");
        assert_rel_close(solved_h, height, 1e-8, "solved height");

        prop_assert_eq!(pts_a, pts_b, "constraint solver must be deterministic");
    }
}
