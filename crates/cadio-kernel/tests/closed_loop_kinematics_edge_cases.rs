//! Regression tests for closed-loop kinematic edge cases: antiparallel pin normals,
//! tilting carriers, coaxial two-bearing shafts, and axial-step two-pin rods.

#![allow(clippy::expect_used, reason = "test fixtures")]

use std::collections::BTreeMap;

use cadio_kernel::kinematics::solve_kinematic_assembly;
use cadio_model::{
    AssemblyMate, MateError, MateKind, OccurrencePlacement, TopologyAnchor, anchor_world_frame,
};

fn anchor(
    entity: &str,
    origin: [f64; 3],
    normal: [f64; 3],
    ref_axis: [f64; 3],
    label: &str,
) -> TopologyAnchor {
    TopologyAnchor::new(entity, origin, normal, ref_axis, label)
}

fn z_free_rev(
    id: &str,
    parent: &str,
    p_orig: [f64; 3],
    child: &str,
    c_orig: [f64; 3],
) -> AssemblyMate {
    AssemblyMate {
        id: id.to_owned(),
        parent: anchor(parent, p_orig, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
        child: anchor(child, c_orig, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
        kind: MateKind::FreeRevolute,
    }
}

fn assert_close(actual: f64, expected: f64, tol: f64, label: &str) {
    let err = (actual - expected).abs();
    assert!(
        err < tol,
        "{label}: expected {expected:.9}, got {actual:.9} (err {err:.3e}, tol {tol:.1e})"
    );
}

fn assert_angle_close(actual: f64, expected: f64, tol: f64, label: &str) {
    let mut d = (actual - expected) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    assert!(
        d.abs() < tol,
        "{label}: expected {expected:.6}°, got {actual:.6}° (err {:.3e}°)",
        d.abs()
    );
}

#[test]
fn four_bar_linkage_with_antiparallel_rocker_pin_normals_solves_cleanly() {
    // Ground L0 = 40 along +X; crank L1 = 15; coupler L2 = 35; rocker L3 = 25.
    // The rocker_ground pin uses antiparallel -Z normals while crank/coupler use +Z.
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
    base.insert("crank".to_owned(), OccurrencePlacement::at_origin());
    base.insert(
        "coupler".to_owned(),
        OccurrencePlacement {
            x: 15.0,
            ..OccurrencePlacement::at_origin()
        },
    );
    base.insert(
        "rocker".to_owned(),
        OccurrencePlacement {
            x: 40.0,
            y: 25.0,
            ..OccurrencePlacement::at_origin()
        },
    );

    for step in 0..12 {
        let theta_deg = step as f64 * 30.0;
        let mates = vec![
            AssemblyMate {
                id: "crank_ground".to_owned(),
                parent: anchor(
                    "ground",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "g0",
                ),
                child: anchor(
                    "crank",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "c0",
                ),
                kind: MateKind::Revolute { angle: theta_deg },
            },
            z_free_rev(
                "crank_coupler",
                "crank",
                [15.0, 0.0, 0.0],
                "coupler",
                [0.0, 0.0, 0.0],
            ),
            z_free_rev(
                "coupler_rocker",
                "coupler",
                [35.0, 0.0, 0.0],
                "rocker",
                [25.0, 0.0, 0.0],
            ),
            AssemblyMate {
                id: "rocker_ground".to_owned(),
                parent: anchor(
                    "ground",
                    [40.0, 0.0, 0.0],
                    [0.0, 0.0, -1.0],
                    [1.0, 0.0, 0.0],
                    "g1",
                ),
                child: anchor(
                    "rocker",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, -1.0],
                    [1.0, 0.0, 0.0],
                    "r0",
                ),
                kind: MateKind::FreeRevolute,
            },
        ];

        let solved = solve_kinematic_assembly(&base, &mates, &["ground".to_owned()])
            .expect("antiparallel rocker_ground four-bar must solve");
        let k_tip = anchor_world_frame(
            &mates[2].parent,
            *solved.placement("coupler").expect("coupler"),
        )
        .expect("coupler tip");
        let r_tip = anchor_world_frame(
            &mates[2].child,
            *solved.placement("rocker").expect("rocker"),
        )
        .expect("rocker tip");
        assert_close(k_tip.origin[0], r_tip.origin[0], 1e-6, "pin B x");
        assert_close(k_tip.origin[1], r_tip.origin[1], 1e-6, "pin B y");
        assert_close(k_tip.origin[2], r_tip.origin[2], 1e-6, "pin B z");
    }
}

#[test]
fn four_bar_on_tilting_carrier_preserves_branch_past_90_degrees() {
    // A four-bar linkage mounted on a `carrier` driven to rotate about +X from 0° to 150°.
    // The linkage's branch in the carrier's local frame must not flip when crossing 90°.
    let mut base = BTreeMap::new();
    for id in ["ground", "carrier", "crank"] {
        base.insert(id.to_owned(), OccurrencePlacement::at_origin());
    }
    base.insert(
        "coupler".to_owned(),
        OccurrencePlacement {
            x: 15.0,
            ..OccurrencePlacement::at_origin()
        },
    );
    base.insert(
        "rocker".to_owned(),
        OccurrencePlacement {
            x: 40.0,
            y: 25.0,
            ..OccurrencePlacement::at_origin()
        },
    );

    let mut expected_local_y = None;
    for tilt_deg in [0.0_f64, 45.0, 90.0, 120.0, 150.0] {
        let mates = vec![
            AssemblyMate {
                id: "carrier_tilt".to_owned(),
                parent: anchor(
                    "ground",
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    "gx",
                ),
                child: anchor(
                    "carrier",
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    "cx",
                ),
                kind: MateKind::Revolute { angle: tilt_deg },
            },
            AssemblyMate {
                id: "crank_carrier".to_owned(),
                parent: anchor(
                    "carrier",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "c0",
                ),
                child: anchor(
                    "crank",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "k0",
                ),
                kind: MateKind::Revolute { angle: 30.0 },
            },
            z_free_rev(
                "crank_coupler",
                "crank",
                [15.0, 0.0, 0.0],
                "coupler",
                [0.0, 0.0, 0.0],
            ),
            z_free_rev(
                "coupler_rocker",
                "coupler",
                [35.0, 0.0, 0.0],
                "rocker",
                [25.0, 0.0, 0.0],
            ),
            z_free_rev(
                "rocker_carrier",
                "carrier",
                [40.0, 0.0, 0.0],
                "rocker",
                [0.0, 0.0, 0.0],
            ),
        ];

        let solved = solve_kinematic_assembly(&base, &mates, &["ground".to_owned()])
            .expect("tilted-carrier four-bar must solve");
        let carrier_p = *solved.placement("carrier").expect("carrier");
        let pin_b_world = anchor_world_frame(
            &mates[3].parent,
            *solved.placement("coupler").expect("coupler"),
        )
        .expect("pin B world");
        let pin_b_in_carrier = OccurrencePlacement {
            x: pin_b_world.origin[0],
            y: pin_b_world.origin[1],
            z: pin_b_world.origin[2],
            ..OccurrencePlacement::at_origin()
        }
        .relative_to(carrier_p);

        match expected_local_y {
            None => {
                assert!(pin_b_in_carrier.y > 0.0, "expected +Y branch at 0°");
                expected_local_y = Some(pin_b_in_carrier.y);
            }
            Some(ref_y) => assert_close(
                pin_b_in_carrier.y,
                ref_y,
                1e-6,
                &format!("carrier-local pin B y at tilt={tilt_deg}°"),
            ),
        }
    }
}

#[test]
fn coaxial_two_bearing_shaft_solves_and_retains_reference_spin() {
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
    base.insert(
        "shaft".to_owned(),
        OccurrencePlacement {
            spin: 35.0,
            ..OccurrencePlacement::at_origin()
        },
    );

    let mates = vec![
        z_free_rev(
            "bearing_front",
            "ground",
            [0.0, 0.0, 0.0],
            "shaft",
            [0.0, 0.0, 0.0],
        ),
        z_free_rev(
            "bearing_rear",
            "ground",
            [0.0, 0.0, 10.0],
            "shaft",
            [0.0, 0.0, 10.0],
        ),
    ];

    let solved = solve_kinematic_assembly(&base, &mates, &["ground".to_owned()])
        .expect("coaxial two-bearing shaft must solve");
    let shaft = solved.placement("shaft").expect("shaft");
    assert_close(shaft.x, 0.0, 1e-6, "shaft.x");
    assert_close(shaft.y, 0.0, 1e-6, "shaft.y");
    assert_close(shaft.z, 0.0, 1e-6, "shaft.z");
    assert_angle_close(shaft.spin, 35.0, 1e-6, "shaft.spin");

    // Mismatched axial separation between coaxial bearings must still be refused.
    let mut bad_mates = mates;
    bad_mates[1].child.origin = [0.0, 0.0, 12.0];
    let err = solve_kinematic_assembly(&base, &bad_mates, &["ground".to_owned()])
        .expect_err("axial mismatch must fail");
    assert!(matches!(err, MateError::Unsolvable { .. }), "{err:?}");
}

#[test]
fn two_pin_rod_with_antiparallel_normals_and_axial_step_solves_cleanly() {
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
    base.insert("rod".to_owned(), OccurrencePlacement::at_origin());
    let mates = vec![
        AssemblyMate {
            id: "pin1".to_owned(),
            parent: anchor(
                "ground",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "g1",
            ),
            child: anchor(
                "rod",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, -1.0],
                [1.0, 0.0, 0.0],
                "r1",
            ),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "pin2".to_owned(),
            parent: anchor(
                "ground",
                [10.0, 0.0, 5.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "g2",
            ),
            child: anchor(
                "rod",
                [10.0, 0.0, 5.0],
                [0.0, 0.0, -1.0],
                [1.0, 0.0, 0.0],
                "r2",
            ),
            kind: MateKind::FreeRevolute,
        },
    ];
    let solved = solve_kinematic_assembly(&base, &mates, &["ground".to_owned()])
        .expect("antiparallel two-pin rod with axial step must solve");
    let p2 = anchor_world_frame(&mates[1].child, *solved.placement("rod").expect("rod"))
        .expect("rod pin2");
    assert_close(p2.origin[0], 10.0, 1e-6, "pin2 x");
    assert_close(p2.origin[1], 0.0, 1e-6, "pin2 y");
    assert_close(p2.origin[2], 5.0, 1e-6, "pin2 z");
}

#[test]
fn rrp_dyad_with_antiparallel_rod_normals_and_axial_step_solves_cleanly() {
    let mut base = BTreeMap::new();
    for id in ["ground", "rod", "piston"] {
        base.insert(id.to_owned(), OccurrencePlacement::at_origin());
    }
    let mates = vec![
        AssemblyMate {
            id: "rod_ground".to_owned(),
            parent: anchor(
                "ground",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "g0",
            ),
            child: anchor(
                "rod",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, -1.0],
                [1.0, 0.0, 0.0],
                "r0",
            ),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "rod_piston".to_owned(),
            parent: anchor(
                "rod",
                [10.0, 0.0, 5.0],
                [0.0, 0.0, -1.0],
                [1.0, 0.0, 0.0],
                "r1",
            ),
            child: anchor(
                "piston",
                [10.0, 0.0, 5.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "p1",
            ),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "piston_slider".to_owned(),
            parent: anchor(
                "ground",
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                "gs",
            ),
            child: anchor(
                "piston",
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                "ps",
            ),
            kind: MateKind::FreeSlider,
        },
    ];
    let solved = solve_kinematic_assembly(&base, &mates, &["ground".to_owned()])
        .expect("antiparallel R-R-P dyad with axial step must solve");
    let p_pin = anchor_world_frame(
        &mates[1].child,
        *solved.placement("piston").expect("piston"),
    )
    .expect("piston pin");
    assert_close(p_pin.origin[0], 10.0, 1e-6, "piston pin x");
    assert_close(p_pin.origin[1], 0.0, 1e-6, "piston pin y");
    assert_close(p_pin.origin[2], 5.0, 1e-6, "piston pin z");
}

#[test]
fn rhombus_four_bar_with_coincident_base_pins_solves_cleanly() {
    // All four links have length 10; at crank angle 0°, crank tip coincides with rocker pivot
    // at (10, 0, 0). Equal coupler/rocker lengths must solve cleanly along the reference pose.
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
    base.insert("crank".to_owned(), OccurrencePlacement::at_origin());
    base.insert(
        "coupler".to_owned(),
        OccurrencePlacement {
            x: 10.0,
            spin: 90.0,
            ..OccurrencePlacement::at_origin()
        },
    );
    base.insert(
        "rocker".to_owned(),
        OccurrencePlacement {
            x: 10.0,
            spin: 90.0,
            ..OccurrencePlacement::at_origin()
        },
    );
    let mates = vec![
        AssemblyMate {
            id: "crank_ground".to_owned(),
            parent: anchor(
                "ground",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "g0",
            ),
            child: anchor(
                "crank",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "c0",
            ),
            kind: MateKind::Revolute { angle: 0.0 },
        },
        z_free_rev(
            "crank_coupler",
            "crank",
            [10.0, 0.0, 0.0],
            "coupler",
            [0.0, 0.0, 0.0],
        ),
        z_free_rev(
            "coupler_rocker",
            "coupler",
            [10.0, 0.0, 0.0],
            "rocker",
            [10.0, 0.0, 0.0],
        ),
        z_free_rev(
            "rocker_ground",
            "ground",
            [10.0, 0.0, 0.0],
            "rocker",
            [0.0, 0.0, 0.0],
        ),
    ];

    let solved = solve_kinematic_assembly(&base, &mates, &["ground".to_owned()])
        .expect("equal-link coincident-pin four-bar must solve");
    let k_tip = anchor_world_frame(
        &mates[2].parent,
        *solved.placement("coupler").expect("coupler"),
    )
    .expect("coupler tip");
    let r_tip = anchor_world_frame(
        &mates[2].child,
        *solved.placement("rocker").expect("rocker"),
    )
    .expect("rocker tip");
    assert_close(k_tip.origin[0], 10.0, 1e-6, "pin B x");
    assert_close(k_tip.origin[1], 10.0, 1e-6, "pin B y");
    assert_close(r_tip.origin[0], 10.0, 1e-6, "rocker tip x");
    assert_close(r_tip.origin[1], 10.0, 1e-6, "rocker tip y");
}

#[test]
fn directed_cycle_with_isolated_occurrence_grounds_component_independently() {
    let mut base = BTreeMap::new();
    for id in ["a", "b", "isolated"] {
        base.insert(id.to_owned(), OccurrencePlacement::at_origin());
    }
    let mates = vec![
        AssemblyMate {
            id: "ab".to_owned(),
            parent: anchor("a", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "a0"),
            child: anchor("b", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "b0"),
            kind: MateKind::Revolute { angle: 90.0 },
        },
        z_free_rev("ba", "b", [0.0, 0.0, 0.0], "a", [0.0, 0.0, 0.0]),
    ];

    let solved = solve_kinematic_assembly(&base, &mates, &[])
        .expect("directed cycle alongside isolated occurrence must solve");
    assert_angle_close(solved.placement("b").expect("b").spin, 90.0, 1e-6, "b.spin");
}

#[test]
fn rrp_branch_selection_is_invariant_to_world_origin_translation() {
    // Valid reference pose at identity with rod/piston pin at (-10, 0, 0) and slider at (-20, 0, 0).
    // Must preserve the -X branch both at world origin and when translated by +100 in X.
    let mates = vec![
        z_free_rev(
            "rod_ground",
            "ground",
            [0.0, 0.0, 0.0],
            "rod",
            [0.0, 0.0, 0.0],
        ),
        z_free_rev(
            "rod_piston",
            "rod",
            [-10.0, 0.0, 0.0],
            "piston",
            [-10.0, 0.0, 0.0],
        ),
        AssemblyMate {
            id: "piston_slider".to_owned(),
            parent: anchor(
                "ground",
                [-20.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                "gs",
            ),
            child: anchor(
                "piston",
                [-20.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                "ps",
            ),
            kind: MateKind::FreeSlider,
        },
    ];

    for shift_x in [0.0_f64, 100.0] {
        let mut base = BTreeMap::new();
        for id in ["ground", "rod", "piston"] {
            base.insert(
                id.to_owned(),
                OccurrencePlacement {
                    x: shift_x,
                    ..OccurrencePlacement::at_origin()
                },
            );
        }
        let solved = solve_kinematic_assembly(&base, &mates, &["ground".to_owned()])
            .expect("RRP at shifted origin must solve");
        let piston = solved.placement("piston").expect("piston");
        assert_close(
            piston.x,
            shift_x,
            1e-6,
            "piston.x preserves reference branch",
        );
    }
}
