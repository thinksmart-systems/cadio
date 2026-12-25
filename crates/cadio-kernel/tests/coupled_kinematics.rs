//! Integration tests for Wave 3 Track 3B: pure-Rust thin SVD, analytical Jacobians,
//! coupled multi-loop `Gear`/`RackAndPinion`/`CamFollower`/`LimitDistance`/`LimitAngle`
//! active-set kinematics, SVD `OverConstraintReport`, and flexible sub-assembly promotion.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use std::collections::BTreeMap;
use std::f64::consts::PI;

use cadio_kernel::constraint::ConstraintStatus;
use cadio_kernel::constraint::assembly3_advanced::{
    CoupledEvalContext, CoupledState, LimitBoundState, RigidPose, cam_profile_signed_distance,
    max_central_diff_jacobian_error,
};
use cadio_kernel::kinematics::{
    CoupledSolveOptions, SubAssemblyInstance, solve_coupled_assembly,
    solve_coupled_assembly_with_seed, solve_coupled_assembly_with_sub_assemblies,
};
use cadio_model::OccurrencePlacement;
use cadio_model::mate::{AssemblyMate, MateKind, TopologyAnchor};
use cadio_model::mate_advanced::{CamProfile, CamSegment};

fn p(x: f64, y: f64, z: f64, spin: f64, tilt: f64, roll: f64) -> OccurrencePlacement {
    OccurrencePlacement {
        x,
        y,
        z,
        spin,
        tilt,
        roll,
    }
}

fn at(x: f64, y: f64, z: f64) -> OccurrencePlacement {
    p(x, y, z, 0.0, 0.0, 0.0)
}

fn anchor(entity: &str, origin: [f64; 3], normal: [f64; 3], ref_axis: [f64; 3]) -> TopologyAnchor {
    TopologyAnchor::new(entity, origin, normal, ref_axis, "a")
}

fn z_anchor(entity: &str, origin: [f64; 3]) -> TopologyAnchor {
    anchor(entity, origin, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0])
}

fn x_anchor(entity: &str, origin: [f64; 3]) -> TopologyAnchor {
    anchor(entity, origin, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
}

fn angle_err_deg(actual: f64, expected: f64) -> f64 {
    let mut d = (actual - expected) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d.abs()
}

#[test]
fn analytical_jacobians_match_central_differences_across_all_advanced_mates() {
    let mut base = BTreeMap::new();
    base.insert("g".to_owned(), p(0.0, 0.0, 0.0, 0.0, 0.0, 0.0));
    base.insert("gear_a".to_owned(), p(0.0, 0.0, 0.0, 12.0, 3.0, -4.0));
    base.insert("gear_b".to_owned(), p(30.0, 0.0, 0.0, -25.0, -2.0, 5.0));
    base.insert("rack".to_owned(), p(30.0, 15.0, 0.0, 5.0, 1.0, -2.0));
    base.insert("fol_c".to_owned(), p(29.0, 3.0, 0.0, 7.0, -1.0, 2.0));
    base.insert("fol_e".to_owned(), p(31.0, 6.0, 0.0, 0.0, 0.0, 0.0));
    base.insert("fol_p".to_owned(), p(18.0, 4.0, 0.0, 0.0, 0.0, 0.0));
    base.insert("fol_n".to_owned(), p(16.0, 5.0, 0.0, 0.0, 0.0, 0.0));

    let square = CamProfile::from_segments(vec![
        CamSegment::Line {
            start: [-10.0, -10.0],
            end: [10.0, -10.0],
        },
        CamSegment::Line {
            start: [10.0, -10.0],
            end: [10.0, 10.0],
        },
        CamSegment::Line {
            start: [10.0, 10.0],
            end: [-10.0, 10.0],
        },
        CamSegment::Line {
            start: [-10.0, 10.0],
            end: [-10.0, -10.0],
        },
    ]);
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let closed_nurbs = CamProfile::nurbs(
        2,
        vec![
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
            [-10.0, 10.0],
            [-10.0, 0.0],
            [-10.0, -10.0],
            [0.0, -10.0],
            [10.0, -10.0],
            [10.0, 0.0],
        ],
        vec![1.0, w, 1.0, w, 1.0, w, 1.0, w, 1.0],
        vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ],
    );

    let mates = vec![
        AssemblyMate {
            id: "gear".to_owned(),
            parent: z_anchor("gear_a", [0.0, 0.0, 0.0]),
            child: z_anchor("gear_b", [0.0, 0.0, 0.0]),
            kind: MateKind::Gear {
                ratio: 2.0,
                reverse: true,
            },
        },
        AssemblyMate {
            id: "rack_pinion".to_owned(),
            parent: z_anchor("gear_b", [0.0, 0.0, 0.0]),
            child: x_anchor("rack", [0.0, 0.0, 0.0]),
            kind: MateKind::RackAndPinion {
                pitch_radius: 15.0,
                reverse: true,
            },
        },
        AssemblyMate {
            id: "cam_circle".to_owned(),
            parent: z_anchor("gear_a", [0.0, 0.0, 0.0]),
            child: z_anchor("fol_c", [0.0, 0.0, 0.0]),
            kind: MateKind::CamFollower {
                profile: CamProfile::circle([5.0, 0.0], 20.0),
                follower_radius: 4.0,
                contact_sense: 1.0,
            },
        },
        AssemblyMate {
            id: "cam_ellipse".to_owned(),
            parent: z_anchor("gear_a", [0.0, 0.0, 0.0]),
            child: z_anchor("fol_e", [0.0, 0.0, 0.0]),
            kind: MateKind::CamFollower {
                profile: CamProfile::ellipse([2.0, -1.0], 22.0, 14.0, 20.0),
                follower_radius: 3.0,
                contact_sense: 1.0,
            },
        },
        AssemblyMate {
            id: "cam_profile".to_owned(),
            parent: z_anchor("gear_a", [0.0, 0.0, 0.0]),
            child: z_anchor("fol_p", [0.0, 0.0, 0.0]),
            kind: MateKind::CamFollower {
                profile: square,
                follower_radius: 2.0,
                contact_sense: 1.0,
            },
        },
        AssemblyMate {
            id: "cam_nurbs".to_owned(),
            parent: z_anchor("gear_a", [0.0, 0.0, 0.0]),
            child: z_anchor("fol_n", [0.0, 0.0, 0.0]),
            kind: MateKind::CamFollower {
                profile: closed_nurbs,
                follower_radius: 2.5,
                contact_sense: 1.0,
            },
        },
        AssemblyMate {
            id: "lim_dist".to_owned(),
            parent: x_anchor("g", [0.0, 0.0, 0.0]),
            child: x_anchor("rack", [0.0, 0.0, 0.0]),
            kind: MateKind::LimitDistance {
                min: 10.0,
                max: 40.0,
            },
        },
        AssemblyMate {
            id: "lim_ang".to_owned(),
            parent: z_anchor("g", [0.0, 0.0, 0.0]),
            child: z_anchor("gear_a", [0.0, 0.0, 0.0]),
            kind: MateKind::LimitAngle {
                min_deg: -45.0,
                max_deg: 45.0,
            },
        },
    ];

    let ctx = CoupledEvalContext::build(&base, &["g".to_owned()], &mates).expect("ctx");
    let mut state = CoupledState {
        poses: base
            .values()
            .copied()
            .map(RigidPose::from_placement)
            .collect(),
        unwrapped_angles: BTreeMap::new(),
    };
    state.poses[ctx.occ_to_body["gear_a"]] =
        RigidPose::from_placement(p(0.5, -0.3, 0.1, 27.0, 4.0, -3.0));
    state.poses[ctx.occ_to_body["gear_b"]] =
        RigidPose::from_placement(p(30.2, 0.4, -0.2, -52.0, -1.0, 2.0));
    state.refresh_unwrapped(&mates, &ctx);

    let mut active = BTreeMap::new();
    active.insert("lim_dist".to_owned(), LimitBoundState::ActiveUpper);
    active.insert("lim_ang".to_owned(), LimitBoundState::ActiveLower);

    let err = max_central_diff_jacobian_error(&state, &mates, &ctx, &active, 1e-6);
    assert!(
        err < 1e-5,
        "analytical Jacobian diverged from central differences: max_err = {err:.3e}"
    );
}

#[test]
fn coupled_gear_rack_pinion_and_eccentric_cam_converge_to_closed_form() {
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), at(0.0, 0.0, 0.0));
    base.insert("shaft".to_owned(), at(0.0, 0.0, 0.0));
    base.insert("gear_b".to_owned(), at(45.0, 0.0, 0.0));
    base.insert("rack".to_owned(), at(45.0, 15.0, 0.0));
    base.insert("follower".to_owned(), at(29.0, 0.0, 0.0));

    let cam_profile = CamProfile::circle([5.0, 0.0], 20.0);
    let mates = vec![
        AssemblyMate {
            id: "drive_shaft".to_owned(),
            parent: z_anchor("ground", [0.0, 0.0, 0.0]),
            child: z_anchor("shaft", [0.0, 0.0, 0.0]),
            kind: MateKind::Revolute { angle: 30.0 },
        },
        AssemblyMate {
            id: "gear_b_bearing".to_owned(),
            parent: z_anchor("ground", [45.0, 0.0, 0.0]),
            child: z_anchor("gear_b", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "gear_mesh".to_owned(),
            parent: z_anchor("shaft", [0.0, 0.0, 0.0]),
            child: z_anchor("gear_b", [0.0, 0.0, 0.0]),
            kind: MateKind::Gear {
                ratio: 2.0,
                reverse: true,
            },
        },
        AssemblyMate {
            id: "rack_guide".to_owned(),
            parent: x_anchor("ground", [45.0, 15.0, 0.0]),
            child: x_anchor("rack", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeSlider,
        },
        AssemblyMate {
            id: "rack_pinion".to_owned(),
            parent: z_anchor("gear_b", [0.0, 0.0, 0.0]),
            child: x_anchor("rack", [0.0, 0.0, 0.0]),
            kind: MateKind::RackAndPinion {
                pitch_radius: 15.0,
                reverse: true,
            },
        },
        AssemblyMate {
            id: "follower_guide".to_owned(),
            parent: x_anchor("ground", [0.0, 0.0, 0.0]),
            child: x_anchor("follower", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeSlider,
        },
        AssemblyMate {
            id: "eccentric_cam".to_owned(),
            parent: z_anchor("shaft", [0.0, 0.0, 0.0]),
            child: z_anchor("follower", [0.0, 0.0, 0.0]),
            kind: MateKind::CamFollower {
                profile: cam_profile.clone(),
                follower_radius: 4.0,
                contact_sense: 1.0,
            },
        },
    ];

    let grounded = vec!["ground".to_owned()];
    let outcome = solve_coupled_assembly(&base, &mates, &grounded, CoupledSolveOptions::default())
        .expect("coupled gear/rack/cam solve");
    let repeat = solve_coupled_assembly(&base, &mates, &grounded, CoupledSolveOptions::default())
        .expect("repeat solve");

    assert_eq!(
        outcome.placements, repeat.placements,
        "K0 determinism: repeat coupled solves must produce bit-identical placements"
    );
    assert!(
        outcome.residual <= 1e-9,
        "expected residual <= 1e-9, got {:.3e}",
        outcome.residual
    );
    assert_eq!(outcome.report.total_dof, 0);
    assert_eq!(outcome.report.status, ConstraintStatus::WellConstrained);
    assert!(outcome.report.redundant_mates.is_empty());
    assert!(outcome.report.conflicting_mates.is_empty());

    // 1. Driven gear angle = -60.0 deg +- 1e-6 deg.
    let gear_b = outcome.placements["gear_b"];
    assert!(
        angle_err_deg(gear_b.spin, -60.0) <= 1e-6,
        "gear_b.spin = {:.8}, expected -60.0",
        gear_b.spin
    );

    // 2. Rack translation = 15.0 * (60 deg in rad) = 5*pi mm +- 1e-6 mm.
    let expected_rack_dx = 15.0 * (60.0_f64.to_radians());
    let actual_rack_dx = outcome.placements["rack"].x - 45.0;
    assert!(
        (actual_rack_dx - expected_rack_dx).abs() <= 1e-6,
        "rack dx = {actual_rack_dx:.8}, expected {expected_rack_dx:.8}"
    );

    // 3. Eccentric circular cam (e = 5, R = 20, r_f = 4) at theta = 30 deg:
    //    x_f = e cos(theta) + sqrt((R + r_f)^2 - (e sin(theta))^2).
    let theta = 30.0_f64.to_radians();
    let expected_xf = 5.0 * theta.cos() + (24.0_f64.powi(2) - (5.0 * theta.sin()).powi(2)).sqrt();
    let actual_xf = outcome.placements["follower"].x;
    assert!(
        (actual_xf - expected_xf).abs() <= 1e-6,
        "follower x = {actual_xf:.8}, expected {expected_xf:.8}"
    );
    // Direct contact distance check in cam local coordinates:
    let (s, c) = theta.sin_cos();
    let local_q = [c * actual_xf, -s * actual_xf];
    let sample = cam_profile_signed_distance(&cam_profile, local_q);
    assert!(
        (sample.signed_distance - 4.0).abs() <= 1e-6,
        "cam contact clearance = {:.8}, expected 4.0",
        sample.signed_distance
    );
}

#[test]
fn multi_loop_four_bar_and_gear_train_converges() {
    // Ground pins at (0,0) and (100,0); crank L1=30, coupler L2=90, rocker L3=60.
    // Rocker drives a 1.5x gear + rack-and-pinion simultaneously in one coupled system.
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), at(0.0, 0.0, 0.0));
    base.insert("crank".to_owned(), at(0.0, 0.0, 0.0));
    // Initial 0-deg pose: crank tip at (30, 0); circle intersection of (30,0,r=90) and (100,0,r=60):
    // x = 30 + (70^2 + 90^2 - 60^2) / (2 * 70) = 30 + 9400/140 = 97.142857, y = sqrt(60^2 - 2.857143^2) = 59.931934
    let bx0 = 30.0 + (70.0_f64.powi(2) + 90.0_f64.powi(2) - 60.0_f64.powi(2)) / 140.0;
    let by0 = (60.0_f64.powi(2) - (bx0 - 100.0).powi(2)).sqrt();
    let coupler_ang0 = by0.atan2(bx0 - 30.0).to_degrees();
    let rocker_ang0 = by0.atan2(bx0 - 100.0).to_degrees();
    base.insert(
        "coupler".to_owned(),
        p(30.0, 0.0, 0.0, coupler_ang0, 0.0, 0.0),
    );
    base.insert(
        "rocker".to_owned(),
        p(100.0, 0.0, 0.0, rocker_ang0, 0.0, 0.0),
    );
    base.insert("output_gear".to_owned(), at(140.0, 0.0, 0.0));
    base.insert("output_rack".to_owned(), at(140.0, 20.0, 0.0));

    let mates = vec![
        AssemblyMate {
            id: "crank_drive".to_owned(),
            parent: z_anchor("ground", [0.0, 0.0, 0.0]),
            child: z_anchor("crank", [0.0, 0.0, 0.0]),
            kind: MateKind::Revolute { angle: 40.0 },
        },
        AssemblyMate {
            id: "pin_b".to_owned(),
            parent: z_anchor("crank", [30.0, 0.0, 0.0]),
            child: z_anchor("coupler", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "pin_c".to_owned(),
            parent: z_anchor("coupler", [90.0, 0.0, 0.0]),
            child: z_anchor("rocker", [60.0, 0.0, 0.0]),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "pin_d".to_owned(),
            parent: z_anchor("ground", [100.0, 0.0, 0.0]),
            child: z_anchor("rocker", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "out_bearing".to_owned(),
            parent: z_anchor("ground", [140.0, 0.0, 0.0]),
            child: z_anchor("output_gear", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "rocker_gear".to_owned(),
            parent: z_anchor("rocker", [0.0, 0.0, 0.0]),
            child: z_anchor("output_gear", [0.0, 0.0, 0.0]),
            kind: MateKind::Gear {
                ratio: 1.5,
                reverse: true,
            },
        },
        AssemblyMate {
            id: "out_slider".to_owned(),
            parent: x_anchor("ground", [140.0, 20.0, 0.0]),
            child: x_anchor("output_rack", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeSlider,
        },
        AssemblyMate {
            id: "out_rp".to_owned(),
            parent: z_anchor("output_gear", [0.0, 0.0, 0.0]),
            child: x_anchor("output_rack", [0.0, 0.0, 0.0]),
            kind: MateKind::RackAndPinion {
                pitch_radius: 10.0,
                reverse: false,
            },
        },
    ];

    let outcome = solve_coupled_assembly(
        &base,
        &mates,
        &["ground".to_owned()],
        CoupledSolveOptions::default(),
    )
    .expect("multi-loop four-bar + gear train solve");
    assert!(
        outcome.residual <= 1e-9,
        "multi-loop residual = {:.3e}",
        outcome.residual
    );
    assert_eq!(outcome.report.total_dof, 0);

    // Closed-form verification of four-bar rocker angle at crank = 40 deg:
    let a = 40.0_f64.to_radians();
    let ax = 30.0 * a.cos();
    let ay = 30.0 * a.sin();
    let dx = 100.0 - ax;
    let dy = -ay;
    let d = dx.hypot(dy);
    let ex = dx / d;
    let ey = dy / d;
    let proj = (d * d + 90.0_f64.powi(2) - 60.0_f64.powi(2)) / (2.0 * d);
    let h = (90.0_f64.powi(2) - proj * proj).sqrt();
    let cx = ax + proj * ex - h * ey;
    let cy = ay + proj * ey + h * ex;
    let expected_rocker_deg = cy.atan2(cx - 100.0).to_degrees();
    let actual_rocker_deg = outcome.placements["rocker"].spin;
    assert!(
        angle_err_deg(actual_rocker_deg, expected_rocker_deg) <= 1e-6,
        "rocker angle = {actual_rocker_deg:.8}, expected {expected_rocker_deg:.8}"
    );

    let delta_rocker = actual_rocker_deg - rocker_ang0;
    let expected_gear_deg = -1.5 * delta_rocker;
    assert!(
        angle_err_deg(outcome.placements["output_gear"].spin, expected_gear_deg) <= 1e-6,
        "output gear angle = {:.8}, expected {expected_gear_deg:.8}",
        outcome.placements["output_gear"].spin
    );
    let expected_rack_x = 140.0 + 10.0 * expected_gear_deg.to_radians();
    assert!(
        (outcome.placements["output_rack"].x - expected_rack_x).abs() <= 1e-6,
        "output rack x = {:.8}, expected {expected_rack_x:.8}",
        outcome.placements["output_rack"].x
    );
}

#[test]
fn cam_follower_supports_ellipse_profile_and_nurbs_curves() {
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let cases = [
        (
            "ellipse",
            CamProfile::ellipse([0.0, 0.0], 25.0, 15.0, 0.0),
            3.0,
            28.0,
            25.0,
        ),
        (
            "profile_box",
            CamProfile::from_segments(vec![
                CamSegment::Line {
                    start: [-12.0, -12.0],
                    end: [12.0, -12.0],
                },
                CamSegment::Line {
                    start: [12.0, -12.0],
                    end: [12.0, 12.0],
                },
                CamSegment::Line {
                    start: [12.0, 12.0],
                    end: [-12.0, 12.0],
                },
                CamSegment::Line {
                    start: [-12.0, 12.0],
                    end: [-12.0, -12.0],
                },
            ]),
            2.0,
            18.0,
            14.0,
        ),
        (
            "nurbs_circle",
            CamProfile::nurbs(
                2,
                vec![
                    [15.0, 0.0],
                    [15.0, 15.0],
                    [0.0, 15.0],
                    [-15.0, 15.0],
                    [-15.0, 0.0],
                    [-15.0, -15.0],
                    [0.0, -15.0],
                    [15.0, -15.0],
                    [15.0, 0.0],
                ],
                vec![1.0, w, 1.0, w, 1.0, w, 1.0, w, 1.0],
                vec![
                    0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
                ],
            ),
            4.0,
            22.0,
            19.0,
        ),
    ];

    for (label, profile, follower_radius, seed_x, expected_min_x) in cases {
        let mut base = BTreeMap::new();
        base.insert("ground".to_owned(), at(0.0, 0.0, 0.0));
        base.insert("cam".to_owned(), at(0.0, 0.0, 0.0));
        base.insert("follower".to_owned(), at(seed_x, 0.0, 0.0));
        let mates = vec![
            AssemblyMate {
                id: "drive".to_owned(),
                parent: z_anchor("ground", [0.0, 0.0, 0.0]),
                child: z_anchor("cam", [0.0, 0.0, 0.0]),
                kind: MateKind::Revolute { angle: 45.0 },
            },
            AssemblyMate {
                id: "guide".to_owned(),
                parent: x_anchor("ground", [0.0, 0.0, 0.0]),
                child: x_anchor("follower", [0.0, 0.0, 0.0]),
                kind: MateKind::FreeSlider,
            },
            AssemblyMate {
                id: "cam_contact".to_owned(),
                parent: z_anchor("cam", [0.0, 0.0, 0.0]),
                child: z_anchor("follower", [0.0, 0.0, 0.0]),
                kind: MateKind::CamFollower {
                    profile: profile.clone(),
                    follower_radius,
                    contact_sense: 1.0,
                },
            },
        ];
        let out = solve_coupled_assembly(
            &base,
            &mates,
            &["ground".to_owned()],
            CoupledSolveOptions::default(),
        )
        .expect(label);
        assert!(
            out.residual <= 1e-9,
            "{label}: residual = {:.3e}",
            out.residual
        );
        let xf = out.placements["follower"].x;
        let (s, c) = (45.0_f64.to_radians()).sin_cos();
        let sample = cam_profile_signed_distance(&profile, [c * xf, -s * xf]);
        assert!(
            (sample.signed_distance - follower_radius).abs() <= 1e-6,
            "{label}: clearance = {:.8}, expected {follower_radius}",
            sample.signed_distance
        );
        assert!(
            xf > 0.5 * expected_min_x,
            "{label}: unexpected follower x = {xf}"
        );
    }
}

#[test]
fn limit_distance_and_limit_angle_clamp_and_release_smoothly() {
    // Part 1: Sliding actuator with LimitDistance [10.0, 40.0].
    let mut base = BTreeMap::new();
    base.insert("base".to_owned(), at(0.0, 0.0, 0.0));
    base.insert("slider".to_owned(), at(25.0, 0.0, 0.0));
    let dist_mates = vec![
        AssemblyMate {
            id: "slide".to_owned(),
            parent: x_anchor("base", [0.0, 0.0, 0.0]),
            child: x_anchor("slider", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeSlider,
        },
        AssemblyMate {
            id: "stop".to_owned(),
            parent: x_anchor("base", [0.0, 0.0, 0.0]),
            child: x_anchor("slider", [0.0, 0.0, 0.0]),
            kind: MateKind::LimitDistance {
                min: 10.0,
                max: 40.0,
            },
        },
    ];
    let grounded = vec!["base".to_owned()];

    // Interior pose (25.0): inactive limit, 1 free DOF preserved.
    let s1 = solve_coupled_assembly_with_seed(
        &base,
        &base,
        &dist_mates,
        &grounded,
        &BTreeMap::new(),
        CoupledSolveOptions::default(),
    )
    .expect("interior slider");
    assert!(s1.residual <= 1e-9);
    assert!((s1.placements["slider"].x - 25.0).abs() <= 1e-6);
    assert_eq!(s1.report.total_dof, 1);
    assert_eq!(s1.report.active_limits[0].state, "inactive");

    // Driven past max (55.0): clamps to 40.0 with active_upper recorded and positive dual multiplier.
    let mut seed_high = base.clone();
    seed_high.insert("slider".to_owned(), at(55.0, 0.0, 0.0));
    let s2 = solve_coupled_assembly_with_seed(
        &base,
        &seed_high,
        &dist_mates,
        &grounded,
        &s1.active_limits,
        CoupledSolveOptions::default(),
    )
    .expect("clamped high slider");
    assert!(s2.residual <= 1e-9);
    assert!((s2.placements["slider"].x - 40.0).abs() <= 1e-6);
    assert_eq!(s2.report.total_dof, 0);
    assert_eq!(s2.report.active_limits[0].state, "active_upper");
    assert!(s2.report.active_limits[0].dual_multiplier > 0.0);

    // Reverse drive back inside (20.0), warm-started with ActiveUpper from s2: releases smoothly!
    let mut seed_back = base.clone();
    seed_back.insert("slider".to_owned(), at(20.0, 0.0, 0.0));
    let s3 = solve_coupled_assembly_with_seed(
        &base,
        &seed_back,
        &dist_mates,
        &grounded,
        &s2.active_limits,
        CoupledSolveOptions::default(),
    )
    .expect("released slider");
    assert!(s3.residual <= 1e-9);
    assert!((s3.placements["slider"].x - 20.0).abs() <= 1e-6);
    assert_eq!(s3.report.total_dof, 1);
    assert_eq!(s3.report.active_limits[0].state, "inactive");

    // Driven below min (2.0): clamps to 10.0 with active_lower.
    let mut seed_low = base.clone();
    seed_low.insert("slider".to_owned(), at(2.0, 0.0, 0.0));
    let s4 = solve_coupled_assembly_with_seed(
        &base,
        &seed_low,
        &dist_mates,
        &grounded,
        &s3.active_limits,
        CoupledSolveOptions::default(),
    )
    .expect("clamped low slider");
    assert!(s4.residual <= 1e-9);
    assert!((s4.placements["slider"].x - 10.0).abs() <= 1e-6);
    assert_eq!(s4.report.active_limits[0].state, "active_lower");

    // Part 2: Hinge with LimitAngle [-45.0, 45.0] deg.
    let mut abase = BTreeMap::new();
    abase.insert("base".to_owned(), at(0.0, 0.0, 0.0));
    abase.insert("hinge".to_owned(), p(0.0, 0.0, 0.0, 20.0, 0.0, 0.0));
    let ang_mates = vec![
        AssemblyMate {
            id: "pin".to_owned(),
            parent: z_anchor("base", [0.0, 0.0, 0.0]),
            child: z_anchor("hinge", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "ang_stop".to_owned(),
            parent: z_anchor("base", [0.0, 0.0, 0.0]),
            child: z_anchor("hinge", [0.0, 0.0, 0.0]),
            kind: MateKind::LimitAngle {
                min_deg: -45.0,
                max_deg: 45.0,
            },
        },
    ];

    let a1 = solve_coupled_assembly_with_seed(
        &abase,
        &abase,
        &ang_mates,
        &grounded,
        &BTreeMap::new(),
        CoupledSolveOptions::default(),
    )
    .expect("interior hinge");
    assert!(a1.residual <= 1e-9);
    assert!(angle_err_deg(a1.placements["hinge"].spin, 20.0) <= 1e-6);
    assert_eq!(a1.report.total_dof, 1);
    assert_eq!(a1.report.active_limits[0].state, "inactive");

    let mut aseed_hi = abase.clone();
    aseed_hi.insert("hinge".to_owned(), p(0.0, 0.0, 0.0, 75.0, 0.0, 0.0));
    let a2 = solve_coupled_assembly_with_seed(
        &abase,
        &aseed_hi,
        &ang_mates,
        &grounded,
        &a1.active_limits,
        CoupledSolveOptions::default(),
    )
    .expect("clamped high hinge");
    assert!(a2.residual <= 1e-9);
    assert!(angle_err_deg(a2.placements["hinge"].spin, 45.0) <= 1e-6);
    assert_eq!(a2.report.total_dof, 0);
    assert_eq!(a2.report.active_limits[0].state, "active_upper");

    let mut aseed_back = abase.clone();
    aseed_back.insert("hinge".to_owned(), p(0.0, 0.0, 0.0, -15.0, 0.0, 0.0));
    let a3 = solve_coupled_assembly_with_seed(
        &abase,
        &aseed_back,
        &ang_mates,
        &grounded,
        &a2.active_limits,
        CoupledSolveOptions::default(),
    )
    .expect("released hinge");
    assert!(a3.residual <= 1e-9);
    assert!(angle_err_deg(a3.placements["hinge"].spin, -15.0) <= 1e-6);
    assert_eq!(a3.report.total_dof, 1);
    assert_eq!(a3.report.active_limits[0].state, "inactive");
}

#[test]
fn opposing_incompatible_limits_report_inconsistent_without_cycling() {
    let mut base = BTreeMap::new();
    base.insert("base".to_owned(), at(0.0, 0.0, 0.0));
    base.insert("slider".to_owned(), at(25.0, 0.0, 0.0));
    let mates = vec![
        AssemblyMate {
            id: "slide".to_owned(),
            parent: x_anchor("base", [0.0, 0.0, 0.0]),
            child: x_anchor("slider", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeSlider,
        },
        AssemblyMate {
            id: "lim_high".to_owned(),
            parent: x_anchor("base", [0.0, 0.0, 0.0]),
            child: x_anchor("slider", [0.0, 0.0, 0.0]),
            kind: MateKind::LimitDistance {
                min: 30.0,
                max: 50.0,
            },
        },
        AssemblyMate {
            id: "lim_low".to_owned(),
            parent: x_anchor("base", [0.0, 0.0, 0.0]),
            child: x_anchor("slider", [0.0, 0.0, 0.0]),
            kind: MateKind::LimitDistance {
                min: 0.0,
                max: 20.0,
            },
        },
    ];
    let out = solve_coupled_assembly(
        &base,
        &mates,
        &["base".to_owned()],
        CoupledSolveOptions::default(),
    )
    .expect("returns report");
    assert!(matches!(
        out.report.status,
        ConstraintStatus::Inconsistent { .. }
    ));
    let ids = out.report.conflicting_mate_ids();
    assert!(
        ids.contains(&"lim_high".to_owned()) && ids.contains(&"lim_low".to_owned()),
        "expected both colliding limits in conflict report, got {ids:?}"
    );
}

#[test]
fn svd_over_constraint_report_separates_redundant_from_conflicting_mates() {
    // Case (a): Consistent redundant Parallel mate alongside an already-constrained loop.
    let mut base_a = BTreeMap::new();
    base_a.insert("ground".to_owned(), at(0.0, 0.0, 0.0));
    base_a.insert("arm".to_owned(), at(0.0, 0.0, 0.0));
    let mates_a = vec![
        AssemblyMate {
            id: "main_rev".to_owned(),
            parent: z_anchor("ground", [0.0, 0.0, 0.0]),
            child: z_anchor("arm", [0.0, 0.0, 0.0]),
            kind: MateKind::Revolute { angle: 30.0 },
        },
        AssemblyMate {
            id: "redundant_parallel".to_owned(),
            parent: z_anchor("ground", [0.0, 0.0, 0.0]),
            child: z_anchor("arm", [0.0, 0.0, 0.0]),
            kind: MateKind::Parallel,
        },
    ];
    let out_a = solve_coupled_assembly(
        &base_a,
        &mates_a,
        &["ground".to_owned()],
        CoupledSolveOptions::default(),
    )
    .expect("redundant solve");
    assert!(out_a.residual <= 1e-9);
    assert!(matches!(
        out_a.report.status,
        ConstraintStatus::OverConstrained { .. }
    ));
    assert_eq!(
        out_a.report.redundant_mate_ids(),
        vec!["redundant_parallel"]
    );
    assert!(out_a.report.redundant_mates[0].residual <= 1e-9);
    assert!(out_a.report.conflicting_mates.is_empty());

    // Case (b): Conflicting Distance mates (20 mm vs 25 mm) + unrelated healthy fastened body.
    let mut base_b = BTreeMap::new();
    base_b.insert("ground".to_owned(), at(0.0, 0.0, 0.0));
    base_b.insert("plate".to_owned(), at(0.0, 0.0, 22.0));
    base_b.insert("unrelated".to_owned(), at(50.0, 0.0, 0.0));
    let mates_b = vec![
        AssemblyMate {
            id: "unrelated_fastened".to_owned(),
            parent: z_anchor("ground", [50.0, 0.0, 0.0]),
            child: z_anchor("unrelated", [0.0, 0.0, 0.0]),
            kind: MateKind::Fastened {
                offset: [0.0; 3],
                angles: [0.0; 3],
            },
        },
        AssemblyMate {
            id: "dist_20".to_owned(),
            parent: z_anchor("ground", [0.0, 0.0, 0.0]),
            child: z_anchor("plate", [0.0, 0.0, 0.0]),
            kind: MateKind::Distance { value: 20.0 },
        },
        AssemblyMate {
            id: "dist_25".to_owned(),
            parent: z_anchor("ground", [0.0, 0.0, 0.0]),
            child: z_anchor("plate", [0.0, 0.0, 0.0]),
            kind: MateKind::Distance { value: 25.0 },
        },
    ];
    let out_b = solve_coupled_assembly(
        &base_b,
        &mates_b,
        &["ground".to_owned()],
        CoupledSolveOptions::default(),
    )
    .expect("conflicting solve");
    assert!(matches!(
        out_b.report.status,
        ConstraintStatus::Inconsistent { .. }
    ));
    assert_eq!(
        out_b.report.conflicting_mate_ids(),
        vec!["dist_20", "dist_25"]
    );
    for diag in &out_b.report.conflicting_mates {
        assert!(
            (diag.residual - 2.5).abs() <= 1e-4,
            "expected ~2.5 mm residual on `{}`, got {}",
            diag.mate_id,
            diag.residual
        );
    }
    assert!(out_b.report.redundant_mates.is_empty());
}

#[test]
fn flexible_sub_assembly_promotes_internal_slider_while_rigid_default_freezes() {
    // Sub-assembly `actuator` has housing + sliding rod along X.
    let mut sub_local = BTreeMap::new();
    sub_local.insert("housing".to_owned(), at(0.0, 0.0, 0.0));
    sub_local.insert("rod".to_owned(), at(90.0, 0.0, 0.0));
    let sub_mates = vec![AssemblyMate {
        id: "internal_slide".to_owned(),
        parent: x_anchor("housing", [0.0, 0.0, 0.0]),
        child: x_anchor("rod", [0.0, 0.0, 0.0]),
        kind: MateKind::FreeSlider,
    }];

    // Parent assembly: grounded frame, driven lever (L=40 at 30 deg), link (L=50) to actuator/rod.
    let mut parent_base = BTreeMap::new();
    parent_base.insert("frame".to_owned(), at(0.0, 0.0, 0.0));
    parent_base.insert("lever".to_owned(), at(0.0, 0.0, 0.0));
    parent_base.insert("link".to_owned(), at(40.0, 0.0, 0.0));
    let parent_mates = vec![
        AssemblyMate {
            id: "lever_drive".to_owned(),
            parent: z_anchor("frame", [0.0, 0.0, 0.0]),
            child: z_anchor("lever", [0.0, 0.0, 0.0]),
            kind: MateKind::Revolute { angle: 30.0 },
        },
        AssemblyMate {
            id: "mount_housing".to_owned(),
            parent: z_anchor("frame", [0.0, 0.0, 0.0]),
            child: z_anchor("actuator/housing", [0.0, 0.0, 0.0]),
            kind: MateKind::Fastened {
                offset: [0.0; 3],
                angles: [0.0; 3],
            },
        },
        AssemblyMate {
            id: "lever_link".to_owned(),
            parent: z_anchor("lever", [40.0, 0.0, 0.0]),
            child: z_anchor("link", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "link_rod".to_owned(),
            parent: z_anchor("link", [50.0, 0.0, 0.0]),
            child: z_anchor("actuator/rod", [0.0, 0.0, 0.0]),
            kind: MateKind::FreeRevolute,
        },
    ];
    let grounded = vec!["frame".to_owned()];

    // 1. Flexible sub-assembly (`flexible: true`): parent lever + internal slider solve simultaneously!
    let flex_sub = SubAssemblyInstance {
        mount_id: "actuator".to_owned(),
        mount_placement: at(0.0, 0.0, 0.0),
        flexible: true,
        local_placements: sub_local.clone(),
        internal_mates: sub_mates.clone(),
        internal_grounded: vec!["housing".to_owned()],
    };
    let (flex_out, infos) = solve_coupled_assembly_with_sub_assemblies(
        &parent_base,
        &parent_mates,
        &grounded,
        &[flex_sub],
        CoupledSolveOptions::default(),
    )
    .expect("flexible sub-assembly solve");
    assert!(flex_out.residual <= 1e-9);
    assert!(infos[0].flexible);
    let theta = 30.0_f64.to_radians();
    let expected_rod_x =
        40.0 * theta.cos() + (50.0_f64.powi(2) - (40.0 * theta.sin()).powi(2)).sqrt();
    let actual_rod_x = flex_out.placements["actuator/rod"].x;
    assert!(
        (actual_rod_x - expected_rod_x).abs() <= 1e-6,
        "flexible rod x = {actual_rod_x:.8}, expected {expected_rod_x:.8}"
    );
    assert_eq!(flex_out.report.total_dof, 0);

    // 2. Rigid default (`flexible: false`): internal slider is frozen at x = 90.0, cannot bridge link!
    let rigid_sub = SubAssemblyInstance {
        mount_id: "actuator".to_owned(),
        mount_placement: at(0.0, 0.0, 0.0),
        flexible: false,
        local_placements: sub_local,
        internal_mates: sub_mates,
        internal_grounded: vec!["housing".to_owned()],
    };
    let (rigid_out, rigid_infos) = solve_coupled_assembly_with_sub_assemblies(
        &parent_base,
        &parent_mates,
        &grounded,
        &[rigid_sub],
        CoupledSolveOptions::default(),
    )
    .expect("rigid sub-assembly solve returns report");
    assert!(!rigid_infos[0].flexible);
    assert!(
        matches!(
            rigid_out.report.status,
            ConstraintStatus::Inconsistent { .. }
        ),
        "rigid default sub-assembly must freeze internal slider and conflict with driven lever"
    );
}

#[test]
fn invalid_advanced_mate_parameters_refuse_upfront() {
    let mut base = BTreeMap::new();
    base.insert("a".to_owned(), at(0.0, 0.0, 0.0));
    base.insert("b".to_owned(), at(10.0, 0.0, 0.0));

    let bad_mates = [
        (
            "bad_gear",
            MateKind::Gear {
                ratio: 0.0,
                reverse: false,
            },
            "ratio",
        ),
        (
            "bad_rack",
            MateKind::RackAndPinion {
                pitch_radius: 0.0,
                reverse: false,
            },
            "pitch_radius",
        ),
        (
            "bad_cam",
            MateKind::CamFollower {
                profile: CamProfile::circle([0.0, 0.0], 10.0),
                follower_radius: -2.0,
                contact_sense: 1.0,
            },
            "follower_radius",
        ),
        (
            "bad_lim_d",
            MateKind::LimitDistance {
                min: 30.0,
                max: 10.0,
            },
            "min",
        ),
        (
            "bad_lim_a",
            MateKind::LimitAngle {
                min_deg: 50.0,
                max_deg: 10.0,
            },
            "min_deg",
        ),
    ];

    for (id, kind, param) in bad_mates {
        let mate = AssemblyMate {
            id: id.to_owned(),
            parent: z_anchor("a", [0.0, 0.0, 0.0]),
            child: z_anchor("b", [0.0, 0.0, 0.0]),
            kind,
        };
        let err = solve_coupled_assembly(
            &base,
            &[mate],
            &["a".to_owned()],
            CoupledSolveOptions::default(),
        )
        .expect_err("invalid mate must refuse upfront");
        let msg = err.to_string();
        assert!(
            msg.contains(id) && msg.contains(param),
            "expected refusal naming `{id}` and `{param}`, got `{msg}`"
        );
    }
    let _ = PI;
}
