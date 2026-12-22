//! Behavioral tests for closed-loop kinematic assembly solving (`solve_kinematic_assembly`),
//! including exact analytical verification of the 5-cylinder radial aircraft engine mechanism.

#![allow(clippy::expect_used, reason = "test fixtures")]

use std::collections::BTreeMap;

use cadio_kernel::kinematics::solve_kinematic_assembly;
use cadio_model::{
    AssemblyMate, MateDofKind, MateError, MateKind, OccurrencePlacement, TopologyAnchor,
    anchor_world_frame, solve_mate_tree,
};
use serde_json::json;

fn anchor(
    entity: &str,
    origin: [f64; 3],
    normal: [f64; 3],
    ref_axis: [f64; 3],
    label: &str,
) -> TopologyAnchor {
    TopologyAnchor::new(entity, origin, normal, ref_axis, label)
}

fn angle_diff_deg(a: f64, b: f64) -> f64 {
    let mut d = (a - b) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d.abs()
}

fn assert_close(actual: f64, expected: f64, tol: f64, label: &str) {
    let err = (actual - expected).abs();
    assert!(
        err < tol,
        "{label}: expected {expected:.9}, got {actual:.9} (err {err:.3e}, tol {tol:.1e})"
    );
}

fn assert_angle_close(actual: f64, expected: f64, tol: f64, label: &str) {
    let err = angle_diff_deg(actual, expected);
    assert!(
        err < tol,
        "{label}: expected {expected:.9}°, got {actual:.9}° (err {err:.3e}°, tol {tol:.1e}°)"
    );
}

/// Build the 5-cylinder radial aircraft engine kinematic assembly matching the exact geometry
/// constants of `examples/showcase/radial_5_aircraft_engine.rs`:
/// - Crank throw R = 13.0 mm (at 0 deg, crankpin at (0, 13, 0), rotating CCW about +Z)
/// - Master rod length L_m = 64.0 mm (big end at local (0,0,0), small end at local (0,64,0))
/// - 4 knuckle pins on master rod at radius 18.0 mm, angles 18°, -54°, -126°, -198° from +X
/// - 4 articulated link rods of length L_l = 46.0 mm (big end at local (0,0,0), small end at (0,46,0))
/// - 5 pistons sliding along radial cylinder axes at 90°, 18°, -54°, -126°, -198° from +X
/// - Rigid fastened children on crank (prop_spinner, spinner_bolt_1) and piston 0 (piston_crown_0)
fn build_radial_5_engine(
    crank_deg: f64,
) -> (BTreeMap<String, OccurrencePlacement>, Vec<AssemblyMate>) {
    const R: f64 = 13.0;
    const L_M: f64 = 64.0;
    const R_K: f64 = 18.0;
    const L_L: f64 = 46.0;

    // Cylinder axes from +X in degrees: cyl 0 is +Y (90°), cyls 1..4 are -72° steps.
    let cyl_angles_deg: [f64; 5] = [90.0, 18.0, -54.0, -126.0, -198.0];

    // Base placements at crank_deg = 0° (reference assembly configuration for branch selection).
    let mut base = BTreeMap::new();
    base.insert("crankcase".to_owned(), OccurrencePlacement::default());
    base.insert("crankshaft".to_owned(), OccurrencePlacement::default());
    base.insert("prop_spinner".to_owned(), OccurrencePlacement::default());
    base.insert(
        "spinner_bolt_1".to_owned(),
        OccurrencePlacement {
            x: 16.5,
            ..Default::default()
        },
    );
    base.insert(
        "master_rod".to_owned(),
        OccurrencePlacement {
            y: R,
            ..Default::default()
        },
    );
    base.insert(
        "piston_0".to_owned(),
        OccurrencePlacement {
            y: R + L_M,
            ..Default::default()
        },
    );
    base.insert(
        "piston_crown_0".to_owned(),
        OccurrencePlacement {
            y: R + L_M + 9.6,
            ..Default::default()
        },
    );

    for i in 1..=4 {
        let a_rad = cyl_angles_deg[i].to_radians();
        let (sa, ca) = a_rad.sin_cos();
        let kx = R_K * ca;
        let ky = R + R_K * sa;
        let s_par = kx * ca + ky * sa;
        let s_perp = -kx * sa + ky * ca;
        let s = s_par + (L_L * L_L - s_perp * s_perp).sqrt();
        base.insert(
            format!("link_rod_{i}"),
            OccurrencePlacement {
                x: kx,
                y: ky,
                spin: -(72.0 * (i as f64)),
                ..Default::default()
            },
        );
        base.insert(
            format!("piston_{i}"),
            OccurrencePlacement {
                x: s * ca,
                y: s * sa,
                ..Default::default()
            },
        );
    }

    let mut mates = vec![
        // 1. Driven crank revolute about +Z.
        AssemblyMate {
            id: "crank_drive".to_owned(),
            parent: anchor(
                "crankcase",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "main_journal",
            ),
            child: anchor(
                "crankshaft",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "crank_axis",
            ),
            kind: MateKind::Revolute { angle: crank_deg },
        },
        // Rigid fastened children on crankshaft.
        AssemblyMate {
            id: "spinner_fasten".to_owned(),
            parent: anchor(
                "crankshaft",
                [0.0, 0.0, 40.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "prop_flange",
            ),
            child: anchor(
                "prop_spinner",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "spinner_base",
            ),
            kind: MateKind::Fastened {
                offset: [0.0, 0.0, 0.0],
                angles: [0.0, 0.0, 0.0],
            },
        },
        AssemblyMate {
            id: "spinner_bolt_1_fasten".to_owned(),
            parent: anchor(
                "crankshaft",
                [16.5, 0.0, 40.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "bolt_hole_1",
            ),
            child: anchor(
                "spinner_bolt_1",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "bolt_shank",
            ),
            kind: MateKind::Fastened {
                offset: [0.0, 0.0, 0.0],
                angles: [0.0, 0.0, 0.0],
            },
        },
        // 2. Master rod slider-crank loop (cylinder 0 along +Y).
        AssemblyMate {
            id: "master_big_end".to_owned(),
            parent: anchor(
                "crankshaft",
                [0.0, R, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "crankpin",
            ),
            child: anchor(
                "master_rod",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "big_end",
            ),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "piston_0_slider".to_owned(),
            parent: anchor(
                "crankcase",
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                "cyl_0_bore",
            ),
            child: anchor(
                "piston_0",
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                "piston_0_axis",
            ),
            kind: MateKind::FreeSlider,
        },
        AssemblyMate {
            id: "master_wrist_pin".to_owned(),
            parent: anchor(
                "master_rod",
                [0.0, L_M, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "small_end",
            ),
            child: anchor(
                "piston_0",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "wrist_pin",
            ),
            kind: MateKind::FreeRevolute,
        },
        // Rigid child on piston_0.
        AssemblyMate {
            id: "piston_crown_0_fasten".to_owned(),
            parent: anchor(
                "piston_0",
                [0.0, 9.6, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                "crown_seat",
            ),
            child: anchor(
                "piston_crown_0",
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                "crown_base",
            ),
            kind: MateKind::Fastened {
                offset: [0.0, 0.0, 0.0],
                angles: [0.0, 0.0, 0.0],
            },
        },
    ];

    // 3. Four articulated link-rod loops (cylinders 1..=4).
    for i in 1..=4 {
        let a_rad = cyl_angles_deg[i].to_radians();
        let (sa, ca) = a_rad.sin_cos();
        let cyl_dir = [ca, sa, 0.0];
        let knuckle_local = [R_K * ca, R_K * sa, 0.0];

        mates.push(AssemblyMate {
            id: format!("knuckle_pin_{i}"),
            parent: anchor(
                "master_rod",
                knuckle_local,
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "knuckle",
            ),
            child: anchor(
                &format!("link_rod_{i}"),
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "link_big_end",
            ),
            kind: MateKind::FreeRevolute,
        });
        mates.push(AssemblyMate {
            id: format!("piston_{i}_slider"),
            parent: anchor(
                "crankcase",
                [0.0, 0.0, 0.0],
                cyl_dir,
                [0.0, 0.0, 1.0],
                "cyl_bore",
            ),
            child: anchor(
                &format!("piston_{i}"),
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                "piston_axis",
            ),
            kind: MateKind::FreeSlider,
        });
        mates.push(AssemblyMate {
            id: format!("link_wrist_pin_{i}"),
            parent: anchor(
                &format!("link_rod_{i}"),
                [0.0, L_L, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "link_small_end",
            ),
            child: anchor(
                &format!("piston_{i}"),
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "wrist_pin",
            ),
            kind: MateKind::FreeRevolute,
        });
    }

    (base, mates)
}

#[test]
fn radial_5_engine_matches_analytical_kinematics_across_full_revolution() {
    const R: f64 = 13.0;
    const L_M: f64 = 64.0;
    const R_K: f64 = 18.0;
    const L_L: f64 = 46.0;
    let cyl_angles_deg: [f64; 5] = [90.0, 18.0, -54.0, -126.0, -198.0];

    for crank_deg in [
        0.0, 30.0, 72.0, 90.0, 144.0, 180.0, 216.0, 270.0, 288.0, 360.0,
    ] {
        let (base, mates) = build_radial_5_engine(crank_deg);
        let solved = solve_kinematic_assembly(&base, &mates, &["crankcase".to_owned()])
            .expect("radial 5 engine solve");

        let theta = crank_deg.to_radians();
        let (st, ct) = theta.sin_cos();

        // Crankpin world position.
        let cx = -R * st;
        let cy = R * ct;

        // Rigid fastened children on crankshaft.
        let spinner = solved.placement("prop_spinner").expect("prop_spinner");
        assert_angle_close(spinner.spin, crank_deg, 1e-6, "prop_spinner.spin");
        assert_close(spinner.z, 40.0, 1e-6, "prop_spinner.z");

        let bolt1 = solved.placement("spinner_bolt_1").expect("spinner_bolt_1");
        assert_close(bolt1.x, 16.5 * ct, 1e-6, "spinner_bolt_1.x");
        assert_close(bolt1.y, 16.5 * st, 1e-6, "spinner_bolt_1.y");

        // Analytical master rod & piston 0.
        let phi_m = -(R / L_M * st).asin();
        let phi_m_deg = phi_m.to_degrees();
        let y_p0 = R * ct + (L_M * L_M - R * R * st * st).sqrt();

        let master = solved.placement("master_rod").expect("master_rod");
        assert_close(master.x, cx, 1e-6, &format!("master_rod.x @ {crank_deg}°"));
        assert_close(master.y, cy, 1e-6, &format!("master_rod.y @ {crank_deg}°"));
        assert_angle_close(
            master.spin,
            phi_m_deg,
            1e-6,
            &format!("master_rod.spin @ {crank_deg}°"),
        );

        let p0 = solved.placement("piston_0").expect("piston_0");
        assert_close(p0.x, 0.0, 1e-6, &format!("piston_0.x @ {crank_deg}°"));
        assert_close(p0.y, y_p0, 1e-6, &format!("piston_0.y @ {crank_deg}°"));

        let crown0 = solved.placement("piston_crown_0").expect("piston_crown_0");
        assert_close(crown0.x, 0.0, 1e-6, "piston_crown_0.x");
        assert_close(crown0.y, y_p0 + 9.6, 1e-6, "piston_crown_0.y");

        // Analytical 4 articulated link rods & pistons 1..=4.
        for i in 1..=4 {
            let alpha = cyl_angles_deg[i].to_radians();
            let (sa, ca) = alpha.sin_cos();

            // Knuckle pin world position on master rod.
            let kx = cx + R_K * (alpha + phi_m).cos();
            let ky = cy + R_K * (alpha + phi_m).sin();

            // Projection onto cylinder `i` axis.
            let s_par = kx * ca + ky * sa;
            let s_perp = -kx * sa + ky * ca;
            let s_i = s_par + (L_L * L_L - s_perp * s_perp).sqrt();
            let wx = s_i * ca;
            let wy = s_i * sa;

            // Link rod spin: local +Y points from knuckle to wrist pin.
            let link_spin_deg = -(72.0 * (i as f64)) - (s_perp / L_L).asin().to_degrees();

            let link = solved
                .placement(&format!("link_rod_{i}"))
                .expect("link_rod");
            assert_close(link.x, kx, 1e-6, &format!("link_rod_{i}.x @ {crank_deg}°"));
            assert_close(link.y, ky, 1e-6, &format!("link_rod_{i}.y @ {crank_deg}°"));
            assert_angle_close(
                link.spin,
                link_spin_deg,
                1e-6,
                &format!("link_rod_{i}.spin @ {crank_deg}°"),
            );

            let pi = solved.placement(&format!("piston_{i}")).expect("piston");
            assert_close(pi.x, wx, 1e-6, &format!("piston_{i}.x @ {crank_deg}°"));
            assert_close(pi.y, wy, 1e-6, &format!("piston_{i}.y @ {crank_deg}°"));

            // Also verify SolvedMateInfo reports the solved slider offset accurately.
            let slider_info = solved
                .mate(&format!("piston_{i}_slider"))
                .expect("slider mate info");
            match slider_info.dof {
                MateDofKind::Slider { offset, .. } => {
                    assert_close(offset, s_i, 1e-6, &format!("piston_{i}_slider.offset"));
                }
                ref other => panic!("expected Slider DOF, got {other:?}"),
            }
        }
    }
}

#[test]
fn four_bar_rrr_linkage_solves_analytically_with_consistent_branch() {
    // Grounded base pins at A0 = (0, 0, 0) and B0 = (40, 0, 0).
    // Crank L1 = 15, Coupler L2 = 35, Rocker L3 = 30.
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), OccurrencePlacement::default());
    base.insert("crank".to_owned(), OccurrencePlacement::default());
    // Approximate initial base placements (coupler joint above +X axis -> positive branch).
    base.insert(
        "coupler".to_owned(),
        OccurrencePlacement {
            x: 15.0,
            y: 0.0,
            ..Default::default()
        },
    );
    base.insert(
        "rocker".to_owned(),
        OccurrencePlacement {
            x: 40.0,
            y: 0.0,
            spin: 90.0,
            ..Default::default()
        },
    );

    for crank_deg in [0.0, 45.0, 90.0, 180.0, 270.0] {
        let mates = vec![
            AssemblyMate {
                id: "crank_rev".to_owned(),
                parent: anchor(
                    "ground",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "a0",
                ),
                child: anchor(
                    "crank",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "c0",
                ),
                kind: MateKind::Revolute { angle: crank_deg },
            },
            AssemblyMate {
                id: "crank_coupler".to_owned(),
                parent: anchor(
                    "crank",
                    [15.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "c1",
                ),
                child: anchor(
                    "coupler",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "p1",
                ),
                kind: MateKind::FreeRevolute,
            },
            AssemblyMate {
                id: "coupler_rocker".to_owned(),
                parent: anchor(
                    "coupler",
                    [35.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "p2",
                ),
                child: anchor(
                    "rocker",
                    [30.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "r2",
                ),
                kind: MateKind::FreeRevolute,
            },
            AssemblyMate {
                id: "rocker_ground".to_owned(),
                parent: anchor(
                    "ground",
                    [40.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "b0",
                ),
                child: anchor(
                    "rocker",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "r0",
                ),
                kind: MateKind::FreeRevolute,
            },
        ];

        let solved = solve_kinematic_assembly(&base, &mates, &[]).expect("four-bar solve");
        let coupler_tip = anchor_world_frame(
            &anchor(
                "coupler",
                [35.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "p2",
            ),
            *solved.placement("coupler").expect("coupler"),
        )
        .expect("coupler tip");
        let rocker_tip = anchor_world_frame(
            &anchor(
                "rocker",
                [30.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "r2",
            ),
            *solved.placement("rocker").expect("rocker"),
        )
        .expect("rocker tip");

        assert_close(coupler_tip.origin[0], rocker_tip.origin[0], 1e-6, "pin2.x");
        assert_close(coupler_tip.origin[1], rocker_tip.origin[1], 1e-6, "pin2.y");
        // Rocker tip stays in the positive-Y half-plane (consistent branch).
        assert!(
            rocker_tip.origin[1] > 0.0,
            "branch flipped at {crank_deg}°: rocker_tip.y = {}",
            rocker_tip.origin[1]
        );
    }
}

#[test]
fn open_chain_matches_solve_mate_tree_identically() {
    let mut base = BTreeMap::new();
    base.insert("base".to_owned(), OccurrencePlacement::default());
    base.insert("arm".to_owned(), OccurrencePlacement::default());
    base.insert("slider".to_owned(), OccurrencePlacement::default());

    let mates = vec![
        AssemblyMate {
            id: "m1".to_owned(),
            parent: anchor(
                "base",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "p1",
            ),
            child: anchor(
                "arm",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "c1",
            ),
            kind: MateKind::Revolute { angle: 45.0 },
        },
        AssemblyMate {
            id: "m2".to_owned(),
            parent: anchor(
                "arm",
                [20.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                "p2",
            ),
            child: anchor(
                "slider",
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                "c2",
            ),
            kind: MateKind::Slider { offset: 12.0 },
        },
    ];

    let tree = solve_mate_tree(&base, &mates).expect("solve_mate_tree");
    let kin = solve_kinematic_assembly(&base, &mates, &[]).expect("solve_kinematic_assembly");
    assert_eq!(tree, kin);
}

#[test]
fn refuses_unsolvable_overconstrained_and_non_finite_loops() {
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), OccurrencePlacement::default());
    base.insert("crank".to_owned(), OccurrencePlacement::default());
    base.insert("rod".to_owned(), OccurrencePlacement::default());
    base.insert(
        "piston".to_owned(),
        OccurrencePlacement {
            y: 30.0,
            ..Default::default()
        },
    );

    // 1. Rod too short (length 10 < crank throw 25 at 90 deg -> distance 25 > 10).
    let unsolvable = vec![
        AssemblyMate {
            id: "crank_rev".to_owned(),
            parent: anchor(
                "ground",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "g",
            ),
            child: anchor(
                "crank",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "c",
            ),
            kind: MateKind::Revolute { angle: 90.0 },
        },
        AssemblyMate {
            id: "big_end".to_owned(),
            parent: anchor(
                "crank",
                [0.0, 25.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "cp",
            ),
            child: anchor(
                "rod",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "r0",
            ),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "piston_slide".to_owned(),
            parent: anchor(
                "ground",
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                "cyl",
            ),
            child: anchor(
                "piston",
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                "p",
            ),
            kind: MateKind::FreeSlider,
        },
        AssemblyMate {
            id: "wrist_pin".to_owned(),
            parent: anchor(
                "rod",
                [0.0, 10.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "r1",
            ),
            child: anchor(
                "piston",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "wp",
            ),
            kind: MateKind::FreeRevolute,
        },
    ];
    assert!(
        matches!(
            solve_kinematic_assembly(&base, &unsolvable, &[]),
            Err(MateError::Unsolvable { .. })
        ),
        "short rod must be refused as Unsolvable"
    );

    // 2. Over-constrained: two conflicting Fastened mates on `crank`.
    let overconstrained = vec![
        AssemblyMate {
            id: "f1".to_owned(),
            parent: anchor(
                "ground",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "g1",
            ),
            child: anchor(
                "crank",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "c1",
            ),
            kind: MateKind::Fastened {
                offset: [10.0, 0.0, 0.0],
                angles: [0.0, 0.0, 0.0],
            },
        },
        AssemblyMate {
            id: "f2".to_owned(),
            parent: anchor(
                "ground",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "g2",
            ),
            child: anchor(
                "crank",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "c2",
            ),
            kind: MateKind::Fastened {
                offset: [25.0, 0.0, 0.0],
                angles: [0.0, 0.0, 0.0],
            },
        },
    ];
    assert!(
        matches!(
            solve_kinematic_assembly(&base, &overconstrained, &[]),
            Err(MateError::OverConstrained { .. })
        ),
        "conflicting mates must be refused as OverConstrained"
    );

    // 3. Non-finite placement.
    let mut bad_base = base.clone();
    bad_base.insert(
        "crank".to_owned(),
        OccurrencePlacement {
            x: f64::NAN,
            ..Default::default()
        },
    );
    assert_eq!(
        solve_kinematic_assembly(&bad_base, &[], &[]),
        Err(MateError::NonFinite)
    );
}

#[test]
fn free_mate_kinds_wire_compatibility_and_strict_deserialization() {
    let fr: MateKind =
        serde_json::from_value(json!({ "kind": "free_revolute" })).expect("free_revolute");
    assert_eq!(fr, MateKind::FreeRevolute);
    assert!(fr.is_free());
    assert_eq!(fr.name(), "free_revolute");
    assert_eq!(fr.scalar_value(), None);
    assert_eq!(
        serde_json::to_value(&fr).expect("ser"),
        json!({ "kind": "free_revolute" })
    );

    let fs: MateKind =
        serde_json::from_value(json!({ "kind": "free_slider" })).expect("free_slider");
    assert_eq!(fs, MateKind::FreeSlider);
    assert!(fs.is_free());
    assert_eq!(fs.name(), "free_slider");
    assert_eq!(fs.scalar_value(), None);
    assert_eq!(
        serde_json::to_value(&fs).expect("ser"),
        json!({ "kind": "free_slider" })
    );

    // deny_unknown_fields must reject extra fields on unit variants.
    assert!(
        serde_json::from_value::<MateKind>(json!({ "kind": "free_revolute", "angle": 0.0 }))
            .is_err()
    );
    assert!(
        serde_json::from_value::<MateKind>(json!({ "kind": "free_slider", "offset": 0.0 }))
            .is_err()
    );

    // Existing driven revolute/slider JSON still deserializes identically.
    let rev: MateKind =
        serde_json::from_value(json!({ "kind": "revolute", "angle": 45.0 })).expect("revolute");
    assert_eq!(rev, MateKind::Revolute { angle: 45.0 });
    assert!(!rev.is_free());
    let sld: MateKind =
        serde_json::from_value(json!({ "kind": "slider", "offset": -3.5 })).expect("slider");
    assert_eq!(sld, MateKind::Slider { offset: -3.5 });
    assert!(!sld.is_free());
}

#[test]
fn radial_5_engine_solves_from_origin_without_initial_guesses() {
    const R: f64 = 13.0;
    const L_M: f64 = 64.0;
    const R_K: f64 = 18.0;
    const L_L: f64 = 46.0;
    let cyl_angles_deg: [f64; 5] = [90.0, 18.0, -54.0, -126.0, -198.0];

    for crank_deg in [
        0.0, 30.0, 72.0, 90.0, 144.0, 180.0, 216.0, 270.0, 288.0, 360.0,
    ] {
        let (mut base, mut mates) = build_radial_5_engine(crank_deg);

        // Add additional rigid Fastened children on master_rod, link_rod_1, and piston_1
        // to exercise rigid sub-assembly chains attached to closed-loop solved bodies.
        base.insert("master_shank".to_owned(), OccurrencePlacement::at_origin());
        base.insert(
            "link_small_end_1".to_owned(),
            OccurrencePlacement::at_origin(),
        );
        base.insert(
            "piston_crown_1".to_owned(),
            OccurrencePlacement::at_origin(),
        );

        mates.push(AssemblyMate {
            id: "master_shank_fasten".to_owned(),
            parent: anchor(
                "master_rod",
                [0.0, 36.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "shank_mid",
            ),
            child: anchor(
                "master_shank",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "center",
            ),
            kind: MateKind::Fastened {
                offset: [0.0, 0.0, 0.0],
                angles: [0.0, 0.0, 0.0],
            },
        });
        mates.push(AssemblyMate {
            id: "link_small_end_1_fasten".to_owned(),
            parent: anchor(
                "link_rod_1",
                [0.0, L_L, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "link_small_end",
            ),
            child: anchor(
                "link_small_end_1",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "center",
            ),
            kind: MateKind::Fastened {
                offset: [0.0, 0.0, 0.0],
                angles: [0.0, 0.0, 0.0],
            },
        });
        mates.push(AssemblyMate {
            id: "piston_crown_1_fasten".to_owned(),
            parent: anchor(
                "piston_1",
                [0.0, 9.6, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                "crown_seat",
            ),
            child: anchor(
                "piston_crown_1",
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                "crown_base",
            ),
            kind: MateKind::Fastened {
                offset: [0.0, 0.0, 0.0],
                angles: [0.0, 0.0, 0.0],
            },
        });

        // Zero-initial-guess: EVERY occurrence starts at OccurrencePlacement::at_origin().
        for placement in base.values_mut() {
            *placement = OccurrencePlacement::at_origin();
        }

        let solved = solve_kinematic_assembly(&base, &mates, &["crankcase".to_owned()])
            .expect("radial 5 engine solve from origin");

        let theta = crank_deg.to_radians();
        let (st, ct) = theta.sin_cos();
        let cx = -R * st;
        let cy = R * ct;

        // Rigid fastened children on crankshaft.
        let spinner = solved.placement("prop_spinner").expect("prop_spinner");
        assert_angle_close(spinner.spin, crank_deg, 1e-6, "origin prop_spinner.spin");
        assert_close(spinner.z, 40.0, 1e-6, "origin prop_spinner.z");

        let bolt1 = solved.placement("spinner_bolt_1").expect("spinner_bolt_1");
        assert_close(bolt1.x, 16.5 * ct, 1e-6, "origin spinner_bolt_1.x");
        assert_close(bolt1.y, 16.5 * st, 1e-6, "origin spinner_bolt_1.y");

        // Analytical master rod, fastened shank, and piston 0 + crown.
        let phi_m = -(R / L_M * st).asin();
        let phi_m_deg = phi_m.to_degrees();
        let y_p0 = R * ct + (L_M * L_M - R * R * st * st).sqrt();

        let master = solved.placement("master_rod").expect("master_rod");
        assert_close(
            master.x,
            cx,
            1e-6,
            &format!("origin master_rod.x @ {crank_deg}°"),
        );
        assert_close(
            master.y,
            cy,
            1e-6,
            &format!("origin master_rod.y @ {crank_deg}°"),
        );
        assert_angle_close(
            master.spin,
            phi_m_deg,
            1e-6,
            &format!("origin master_rod.spin @ {crank_deg}°"),
        );

        let shank = solved.placement("master_shank").expect("master_shank");
        assert_close(
            shank.x,
            cx - 36.0 * phi_m.sin(),
            1e-6,
            &format!("origin master_shank.x @ {crank_deg}°"),
        );
        assert_close(
            shank.y,
            cy + 36.0 * phi_m.cos(),
            1e-6,
            &format!("origin master_shank.y @ {crank_deg}°"),
        );
        assert_angle_close(
            shank.spin,
            phi_m_deg,
            1e-6,
            &format!("origin master_shank.spin @ {crank_deg}°"),
        );

        let p0 = solved.placement("piston_0").expect("piston_0");
        assert_close(
            p0.x,
            0.0,
            1e-6,
            &format!("origin piston_0.x @ {crank_deg}°"),
        );
        assert_close(
            p0.y,
            y_p0,
            1e-6,
            &format!("origin piston_0.y @ {crank_deg}°"),
        );

        let crown0 = solved.placement("piston_crown_0").expect("piston_crown_0");
        assert_close(crown0.x, 0.0, 1e-6, "origin piston_crown_0.x");
        assert_close(crown0.y, y_p0 + 9.6, 1e-6, "origin piston_crown_0.y");

        // Analytical 4 articulated link rods & pistons 1..=4.
        for i in 1..=4 {
            let alpha = cyl_angles_deg[i].to_radians();
            let (sa, ca) = alpha.sin_cos();

            let kx = cx + R_K * (alpha + phi_m).cos();
            let ky = cy + R_K * (alpha + phi_m).sin();

            let s_par = kx * ca + ky * sa;
            let s_perp = -kx * sa + ky * ca;
            let s_i = s_par + (L_L * L_L - s_perp * s_perp).sqrt();
            let wx = s_i * ca;
            let wy = s_i * sa;

            let link_spin_deg = -(72.0 * (i as f64)) - (s_perp / L_L).asin().to_degrees();

            let link = solved
                .placement(&format!("link_rod_{i}"))
                .expect("link_rod");
            assert_close(
                link.x,
                kx,
                1e-6,
                &format!("origin link_rod_{i}.x @ {crank_deg}°"),
            );
            assert_close(
                link.y,
                ky,
                1e-6,
                &format!("origin link_rod_{i}.y @ {crank_deg}°"),
            );
            assert_angle_close(
                link.spin,
                link_spin_deg,
                1e-6,
                &format!("origin link_rod_{i}.spin @ {crank_deg}°"),
            );

            let pi = solved.placement(&format!("piston_{i}")).expect("piston");
            assert_close(
                pi.x,
                wx,
                1e-6,
                &format!("origin piston_{i}.x @ {crank_deg}°"),
            );
            assert_close(
                pi.y,
                wy,
                1e-6,
                &format!("origin piston_{i}.y @ {crank_deg}°"),
            );

            if i == 1 {
                let lse1 = solved
                    .placement("link_small_end_1")
                    .expect("link_small_end_1");
                assert_close(
                    lse1.x,
                    wx,
                    1e-6,
                    &format!("origin link_small_end_1.x @ {crank_deg}°"),
                );
                assert_close(
                    lse1.y,
                    wy,
                    1e-6,
                    &format!("origin link_small_end_1.y @ {crank_deg}°"),
                );

                let crown1 = solved.placement("piston_crown_1").expect("piston_crown_1");
                assert_close(
                    crown1.x,
                    (s_i + 9.6) * ca,
                    1e-6,
                    &format!("origin piston_crown_1.x @ {crank_deg}°"),
                );
                assert_close(
                    crown1.y,
                    (s_i + 9.6) * sa,
                    1e-6,
                    &format!("origin piston_crown_1.y @ {crank_deg}°"),
                );
            }
        }
    }
}

#[test]
fn rrp_dyad_prefers_outward_at_origin_and_preserves_explicit_negative_branch() {
    let mates = vec![
        AssemblyMate {
            id: "crank_rev".to_owned(),
            parent: anchor(
                "ground",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "g",
            ),
            child: anchor(
                "crank",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "c",
            ),
            kind: MateKind::Revolute { angle: 0.0 },
        },
        AssemblyMate {
            id: "big_end".to_owned(),
            parent: anchor(
                "crank",
                [0.0, 13.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "cp",
            ),
            child: anchor(
                "rod",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "r0",
            ),
            kind: MateKind::FreeRevolute,
        },
        AssemblyMate {
            id: "piston_slide".to_owned(),
            parent: anchor(
                "ground",
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                "cyl",
            ),
            child: anchor(
                "piston",
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                "p",
            ),
            kind: MateKind::FreeSlider,
        },
        AssemblyMate {
            id: "wrist_pin".to_owned(),
            parent: anchor(
                "rod",
                [0.0, 64.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "r1",
            ),
            child: anchor(
                "piston",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "wp",
            ),
            kind: MateKind::FreeRevolute,
        },
    ];

    // All at origin -> outward (+Y) branch: y = 13 + 64 = +77.
    let mut base_origin = BTreeMap::new();
    for id in ["ground", "crank", "rod", "piston"] {
        base_origin.insert(id.to_owned(), OccurrencePlacement::at_origin());
    }
    let solved_outward =
        solve_kinematic_assembly(&base_origin, &mates, &["ground".to_owned()]).expect("outward");
    assert_close(
        solved_outward.placement("piston").expect("piston").y,
        77.0,
        1e-6,
        "origin piston.y outward",
    );

    // Explicit negative reference pose -> preserves inward (-Y) branch: y = 13 - 64 = -51.
    let mut base_inward = base_origin;
    base_inward.insert(
        "piston".to_owned(),
        OccurrencePlacement {
            y: -50.0,
            ..OccurrencePlacement::at_origin()
        },
    );
    let solved_inward =
        solve_kinematic_assembly(&base_inward, &mates, &["ground".to_owned()]).expect("inward");
    assert_close(
        solved_inward.placement("piston").expect("piston").y,
        -51.0,
        1e-6,
        "explicit inward piston.y",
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
            y: 0.0,
            z: 0.0,
            ..OccurrencePlacement::at_origin()
        },
    );
    base.insert(
        "rocker".to_owned(),
        OccurrencePlacement {
            x: 40.0,
            y: 25.0,
            z: 0.0,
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
            AssemblyMate {
                id: "crank_coupler".to_owned(),
                parent: anchor(
                    "crank",
                    [15.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "c1",
                ),
                child: anchor(
                    "coupler",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "k0",
                ),
                kind: MateKind::FreeRevolute,
            },
            AssemblyMate {
                id: "coupler_rocker".to_owned(),
                parent: anchor(
                    "coupler",
                    [35.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "k1",
                ),
                child: anchor(
                    "rocker",
                    [25.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "r1",
                ),
                kind: MateKind::FreeRevolute,
            },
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
    base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
    base.insert("carrier".to_owned(), OccurrencePlacement::at_origin());
    base.insert("crank".to_owned(), OccurrencePlacement::at_origin());
    base.insert(
        "coupler".to_owned(),
        OccurrencePlacement {
            x: 15.0,
            y: 0.0,
            z: 0.0,
            ..OccurrencePlacement::at_origin()
        },
    );
    base.insert(
        "rocker".to_owned(),
        OccurrencePlacement {
            x: 40.0,
            y: 25.0,
            z: 0.0,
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
            AssemblyMate {
                id: "crank_coupler".to_owned(),
                parent: anchor(
                    "crank",
                    [15.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "k1",
                ),
                child: anchor(
                    "coupler",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "p0",
                ),
                kind: MateKind::FreeRevolute,
            },
            AssemblyMate {
                id: "coupler_rocker".to_owned(),
                parent: anchor(
                    "coupler",
                    [35.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "p1",
                ),
                child: anchor(
                    "rocker",
                    [25.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "r1",
                ),
                kind: MateKind::FreeRevolute,
            },
            AssemblyMate {
                id: "rocker_carrier".to_owned(),
                parent: anchor(
                    "carrier",
                    [40.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "c1",
                ),
                child: anchor(
                    "rocker",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    "r0",
                ),
                kind: MateKind::FreeRevolute,
            },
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
            Some(ref_y) => {
                assert_close(
                    pin_b_in_carrier.y,
                    ref_y,
                    1e-6,
                    &format!("carrier-local pin B y at tilt={tilt_deg}°"),
                );
            }
        }
    }
}
