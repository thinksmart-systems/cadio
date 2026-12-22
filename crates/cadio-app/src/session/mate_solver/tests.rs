use super::*;
use crate::session::Session;
use cadio_model::mate::{MateKind, TopologyAnchor, anchor_world_frame};

fn anchor(entity: &str, origin: [f64; 3], normal: [f64; 3], ref_axis: [f64; 3]) -> TopologyAnchor {
    TopologyAnchor::new(entity, origin, normal, ref_axis, "anchor")
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn euler_and_so3_axis_angle_round_trip_accurately() {
    let cases = [
        (0.0, 0.0, 0.0),
        (35.0, -20.0, 45.0),
        (-120.0, 90.0, 0.0),
        (180.0, 0.0, 0.0),
        (25.0, -89.5, 110.0),
    ];
    for (spin, tilt, roll) in cases {
        let placement = OccurrencePlacement {
            x: 12.5,
            y: -3.25,
            z: 7.0,
            spin,
            tilt,
            roll,
        };
        let body = placement_to_rigid_body(placement);
        let recovered = rigid_body_to_placement(body);
        let r_orig = euler_to_rotation_matrix(spin, tilt, roll);
        let r_rec = euler_to_rotation_matrix(recovered.spin, recovered.tilt, recovered.roll);
        for r in 0..3 {
            for c in 0..3 {
                assert!(
                    close(r_orig[r][c], r_rec[r][c], 1e-9),
                    "matrix mismatch for ({spin}, {tilt}, {roll}) at [{r}][{c}]: {} vs {}",
                    r_orig[r][c],
                    r_rec[r][c]
                );
            }
        }
        assert!(close(recovered.x, placement.x, 1e-12));
        assert!(close(recovered.y, placement.y, 1e-12));
        assert!(close(recovered.z, placement.z, 1e-12));
    }
}

#[test]
fn acyclic_mate_tree_preserves_closed_form_and_reports_dof() {
    let mut base = BTreeMap::new();
    base.insert("base".to_owned(), OccurrencePlacement::at_origin());
    base.insert("arm".to_owned(), OccurrencePlacement::at_origin());

    let mates = vec![AssemblyMate {
        id: "m_rev".to_owned(),
        parent: anchor("base", [10.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        child: anchor("arm", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        kind: MateKind::Revolute { angle: 45.0 },
    }];

    let outcome = solve_assembly_mates(&base, &mates).unwrap();
    assert!(!outcome.has_cycles);
    assert_eq!(outcome.mate_count, 1);
    assert_eq!(outcome.dof, 0);
    assert_eq!(outcome.rank, 12);
    assert_eq!(outcome.status, ConstraintStatus::WellConstrained);
    assert!(outcome.residual <= 1e-11);

    let arm = outcome.placements["arm"];
    assert!(close(arm.x, 10.0, 1e-11));
    assert!(close(arm.spin, 45.0, 1e-11));
}

#[test]
fn closed_triangular_truss_loop_solves_law_of_cosines() {
    // 3-4-5 right triangle of pinned links:
    // ground (fixed, length 4 along +X) -> link_a (length 3) -> link_b (length 5) -> ground
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
    base.insert(
        "link_a".to_owned(),
        OccurrencePlacement {
            x: 0.2,
            y: 0.3,
            z: 0.0,
            spin: 80.0,
            tilt: 0.0,
            roll: 0.0,
        },
    );
    base.insert(
        "link_b".to_owned(),
        OccurrencePlacement {
            x: 0.5,
            y: 3.1,
            z: 0.0,
            spin: -35.0,
            tilt: 0.0,
            roll: 0.0,
        },
    );

    let mates = vec![
        AssemblyMate {
            id: "m1".to_owned(),
            parent: anchor("ground", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("link_a", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "m2".to_owned(),
            parent: anchor("link_a", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("link_b", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "m3".to_owned(),
            parent: anchor("ground", [4.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("link_b", [5.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
    ];

    let outcome = solve_assembly_mates(&base, &mates).unwrap();
    assert!(outcome.has_cycles);
    assert!(
        outcome.residual <= 1e-10,
        "residual was {}",
        outcome.residual
    );

    let joint_a = anchor_world_frame(
        &anchor("link_a", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        outcome.placements["link_a"],
    )
    .unwrap();
    let joint_b = anchor_world_frame(
        &anchor("link_a", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        outcome.placements["link_a"],
    )
    .unwrap();
    let joint_c = anchor_world_frame(
        &anchor("link_b", [5.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        outcome.placements["link_b"],
    )
    .unwrap();

    assert!(close(joint_a.origin[0], 0.0, 1e-9));
    assert!(close(joint_a.origin[1], 0.0, 1e-9));
    assert!(close(joint_b.origin[0], 0.0, 1e-9));
    assert!(close(joint_b.origin[1].abs(), 3.0, 1e-9));
    assert!(close(joint_c.origin[0], 4.0, 1e-9));
    assert!(close(joint_c.origin[1], 0.0, 1e-9));
}

#[test]
fn closed_four_bar_linkage_solves_and_articulates_with_crank_angle() {
    // Four-bar linkage: ground (0..4 along X), crank (length 2), coupler (length 3), rocker (length 3).
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
    base.insert(
        "crank".to_owned(),
        OccurrencePlacement {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            spin: 45.0,
            tilt: 0.0,
            roll: 0.0,
        },
    );
    base.insert(
        "coupler".to_owned(),
        OccurrencePlacement {
            x: 1.4,
            y: 1.4,
            z: 0.0,
            spin: 15.0,
            tilt: 0.0,
            roll: 0.0,
        },
    );
    base.insert(
        "rocker".to_owned(),
        OccurrencePlacement {
            x: 4.0,
            y: 0.0,
            z: 0.0,
            spin: 85.0,
            tilt: 0.0,
            roll: 0.0,
        },
    );

    let mates = vec![
        AssemblyMate {
            id: "crank_drive".to_owned(),
            parent: anchor("ground", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("crank", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Revolute { angle: 60.0 },
        },
        AssemblyMate {
            id: "pin_b".to_owned(),
            parent: anchor("crank", [2.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("coupler", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "pin_c".to_owned(),
            parent: anchor("coupler", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("rocker", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "pin_d".to_owned(),
            parent: anchor("ground", [4.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("rocker", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
    ];

    let solved = solve_assembly_mates(&base, &mates).unwrap();
    assert!(solved.has_cycles);
    assert!(solved.residual <= 1e-10);
    assert!(close(solved.placements["crank"].spin, 60.0, 1e-8));

    // Verify coupler-rocker pin coincidence in world space.
    let coupler_tip = anchor_world_frame(
        &anchor("coupler", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        solved.placements["coupler"],
    )
    .unwrap();
    let rocker_tip = anchor_world_frame(
        &anchor("rocker", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        solved.placements["rocker"],
    )
    .unwrap();
    for i in 0..3 {
        assert!(close(coupler_tip.origin[i], rocker_tip.origin[i], 1e-8));
    }

    // Articulate crank to 30 degrees via drag_assembly_dof keeping loop closed.
    let articulated = drag_assembly_dof(
        &base,
        &solved.placements,
        &mates,
        "crank_drive",
        None,
        Some(30.0),
    )
    .unwrap();
    assert!(articulated.residual <= 1e-10);
    assert!(close(articulated.placements["crank"].spin, 30.0, 1e-8));
}

#[test]
fn inconsistent_closed_loop_is_refused_without_mutating_inputs() {
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
    base.insert(
        "link_a".to_owned(),
        OccurrencePlacement {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            spin: 0.0,
            tilt: 0.0,
            roll: 0.0,
        },
    );
    base.insert(
        "link_b".to_owned(),
        OccurrencePlacement {
            x: 2.0,
            y: 0.0,
            z: 0.0,
            spin: 0.0,
            tilt: 0.0,
            roll: 0.0,
        },
    );

    // Impossible triangle: base span = 10.0, link_a = 2.0, link_b = 3.0 (2 + 3 < 10).
    let mates = vec![
        AssemblyMate {
            id: "m1".to_owned(),
            parent: anchor("ground", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("link_a", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "m2".to_owned(),
            parent: anchor("link_a", [2.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("link_b", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "m3".to_owned(),
            parent: anchor("ground", [10.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("link_b", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
    ];

    let base_snapshot = base.clone();
    let err = solve_assembly_mates(&base, &mates).unwrap_err();
    assert!(matches!(err, MateSolverError::Inconsistent { .. }));
    assert_eq!(base, base_snapshot);
}

#[test]
fn drag_assembly_dof_articulates_free_dof_and_refuses_unreachable_scalar() {
    let mut base = BTreeMap::new();
    base.insert("rail".to_owned(), OccurrencePlacement::at_origin());
    base.insert("carriage".to_owned(), OccurrencePlacement::at_origin());

    let mates = vec![AssemblyMate {
        id: "slide".to_owned(),
        parent: anchor("rail", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        child: anchor(
            "carriage",
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
        ),
        kind: MateKind::Concentric,
    }];

    let initial = solve_assembly_mates(&base, &mates).unwrap();
    assert_eq!(initial.dof, 2);

    // Dragging carriage by [5.0, 3.0, 12.0] should slide along Z=12.0 while staying coaxial (X=0, Y=0).
    let dragged = drag_assembly_dof(
        &base,
        &initial.placements,
        &mates,
        "carriage",
        Some([5.0, 3.0, 12.0]),
        None,
    )
    .unwrap();
    let c = dragged.placements["carriage"];
    assert!(close(c.x, 0.0, 1e-9));
    assert!(close(c.y, 0.0, 1e-9));
    assert!(close(c.z, 12.0, 1e-9));

    // Grounded occurrence cannot be dragged.
    let grounded_err = drag_assembly_dof(
        &base,
        &initial.placements,
        &mates,
        "rail",
        Some([1.0, 0.0, 0.0]),
        None,
    )
    .unwrap_err();
    assert!(matches!(
        grounded_err,
        MateSolverError::InvalidTarget { .. }
    ));
}

#[test]
fn fastened_slider_distance_and_angle_mates_lower_and_solve_cleanly() {
    let mut base = BTreeMap::new();
    base.insert("base".to_owned(), OccurrencePlacement::at_origin());
    base.insert("slide".to_owned(), OccurrencePlacement::at_origin());
    base.insert("plate".to_owned(), OccurrencePlacement::at_origin());
    base.insert("bracket".to_owned(), OccurrencePlacement::at_origin());

    let mates = vec![
        AssemblyMate {
            id: "m_slide".to_owned(),
            parent: anchor("base", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("slide", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Slider { offset: 15.0 },
        },
        AssemblyMate {
            id: "m_fastened".to_owned(),
            parent: anchor("slide", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("plate", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Fastened {
                offset: [2.0, 3.0, 0.0],
                angles: [90.0, 0.0, 0.0],
            },
        },
        AssemblyMate {
            id: "m_dist".to_owned(),
            parent: anchor("base", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("bracket", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Distance { value: 7.5 },
        },
    ];

    let outcome = solve_assembly_mates(&base, &mates).unwrap();
    assert!(!outcome.has_cycles);
    assert!(outcome.residual <= 1e-11);
    assert_eq!(outcome.dof, 3);
    assert!(close(outcome.placements["slide"].z, 15.0, 1e-10));
    assert!(close(outcome.placements["plate"].x, 2.0, 1e-10));
    assert!(close(outcome.placements["plate"].y, 3.0, 1e-10));
    assert!(close(outcome.placements["plate"].z, 15.0, 1e-10));
    assert!(close(outcome.placements["plate"].spin, 90.0, 1e-10));
    assert!(close(outcome.placements["bracket"].z, 7.5, 1e-10));
}

fn two_box_slider_session() -> (Session, String, String) {
    let mut session = Session::new();
    let rail = session
        .create_body(10.0, 10.0, 2.0, 2.0, None, Some("rail".to_owned()))
        .expect("rail")
        .id
        .clone();
    let carriage = session
        .create_body(10.0, 10.0, 2.0, 2.0, None, Some("carriage".to_owned()))
        .expect("carriage")
        .id
        .clone();
    session
        .add_mate(AssemblyMate {
            id: "slide".to_owned(),
            parent: anchor(&rail, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor(&carriage, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Concentric,
        })
        .expect("concentric mate");
    (session, rail, carriage)
}

#[test]
fn kinematic_sweep_measures_positive_clearance_and_preserves_session() {
    let (session, rail, carriage) = two_box_slider_session();
    let rev_before = session.revision();
    let features_before: Vec<_> = session
        .features()
        .iter()
        .map(|f| (f.id.clone(), f.placement))
        .collect();

    let outcome = sweep_assembly_kinematics(
        &session,
        &ObserveKinematicSweepParams {
            target: carriage.clone(),
            waypoints: vec![[0.0, 0.0, 6.0], [0.0, 0.0, 10.0]],
            check_interference: true,
            tolerance: None,
        },
    )
    .expect("collision-free sweep");

    assert!(outcome.converged);
    assert!(outcome.max_residual <= 1e-9);
    assert!(!outcome.has_clash);
    let min_clearance = outcome.min_clearance.expect("clearance measured");
    assert!(
        close(min_clearance, 2.0, 1e-4),
        "expected min_clearance ~2.0, got {min_clearance} (wp0={:?}, wp1={:?})",
        outcome.waypoints[0].min_clearance,
        outcome.waypoints[1].min_clearance
    );
    assert_eq!(outcome.waypoints.len(), 2);

    // Concentric mate constrains X=0, Y=0 while allowing Z translation.
    assert!(close(outcome.waypoints[0].achieved[0], 0.0, 1e-9));
    assert!(close(outcome.waypoints[0].achieved[1], 0.0, 1e-9));
    assert!(close(outcome.waypoints[0].achieved[2], 6.0, 1e-9));
    assert!(close(
        outcome.waypoints[0].min_clearance.unwrap(),
        2.0,
        1e-4
    ));
    assert!(outcome.waypoints[0].colliding_pairs.is_empty());
    assert!(close(outcome.waypoints[1].achieved[2], 10.0, 1e-9));
    assert!(close(
        outcome.waypoints[1].min_clearance.unwrap(),
        6.0,
        1e-4
    ));
    assert!(outcome.waypoints[0].placements.contains_key(&rail));
    assert!(outcome.waypoints[0].placements.contains_key(&carriage));

    // Read-only invariant: Session revision and placements are untouched.
    assert_eq!(session.revision(), rev_before);
    let features_after: Vec<_> = session
        .features()
        .iter()
        .map(|f| (f.id.clone(), f.placement))
        .collect();
    assert_eq!(features_before, features_after);
}

#[test]
fn kinematic_sweep_detects_colliding_waypoint_and_skips_when_disabled() {
    let (session, rail, carriage) = two_box_slider_session();

    let clash_outcome = sweep_assembly_kinematics(
        &session,
        &ObserveKinematicSweepParams {
            target: "slide".to_owned(),
            waypoints: vec![[0.0, 0.0, 6.0], [0.0, 0.0, 1.0]],
            check_interference: true,
            tolerance: Some(1e-9),
        },
    )
    .expect("sweep with clash");

    assert!(clash_outcome.converged);
    assert!(clash_outcome.has_clash);
    assert_eq!(clash_outcome.min_clearance, Some(0.0));
    assert!(clash_outcome.waypoints[0].colliding_pairs.is_empty());
    assert_eq!(clash_outcome.waypoints[1].colliding_pairs.len(), 1);
    let pair = &clash_outcome.waypoints[1].colliding_pairs[0];
    let mut expected_pair = [rail.as_str(), carriage.as_str()];
    expected_pair.sort();
    assert_eq!(pair.a, expected_pair[0]);
    assert_eq!(pair.b, expected_pair[1]);
    assert!(pair.overlap_volume > 200.0);

    let no_check = sweep_assembly_kinematics(
        &session,
        &ObserveKinematicSweepParams {
            target: carriage,
            waypoints: vec![[0.0, 0.0, 2.0]],
            check_interference: false,
            tolerance: None,
        },
    )
    .expect("sweep without interference check");
    assert!(!no_check.has_clash);
    assert_eq!(no_check.min_clearance, None);
    assert!(no_check.waypoints[0].colliding_pairs.is_empty());
}

#[test]
fn kinematic_sweep_closed_loop_maintains_constraints() {
    let mut session = Session::new();
    let base_id = session
        .create_body(4.0, 4.0, 2.0, 2.0, None, Some("base".to_owned()))
        .expect("base")
        .id
        .clone();
    let crank_id = session
        .create_body(4.0, 4.0, 2.0, 2.0, None, Some("crank".to_owned()))
        .expect("crank")
        .id
        .clone();
    let coupler_id = session
        .create_body(4.0, 4.0, 2.0, 2.0, None, Some("coupler".to_owned()))
        .expect("coupler")
        .id
        .clone();

    session
        .add_mate(AssemblyMate {
            id: "m_base_crank".to_owned(),
            parent: anchor(&base_id, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor(
                &crank_id,
                [-5.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
            ),
            kind: MateKind::Coincident,
        })
        .expect("base-crank");
    session
        .add_mate(AssemblyMate {
            id: "m_crank_coupler".to_owned(),
            parent: anchor(&crank_id, [5.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor(
                &coupler_id,
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
            ),
            kind: MateKind::Coincident,
        })
        .expect("crank-coupler");
    session
        .add_mate(AssemblyMate {
            id: "m_base_coupler".to_owned(),
            parent: anchor(&base_id, [10.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor(
                &coupler_id,
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
            ),
            kind: MateKind::Parallel,
        })
        .expect("base-coupler");

    let outcome = sweep_assembly_kinematics(
        &session,
        &ObserveKinematicSweepParams {
            target: coupler_id,
            waypoints: vec![[8.0, 6.0, 0.0], [6.0, 8.0, 0.0]],
            check_interference: false,
            tolerance: None,
        },
    )
    .expect("closed-loop sweep");

    assert!(outcome.converged);
    assert!(outcome.max_residual <= 1e-8);
    assert_eq!(outcome.waypoints.len(), 2);
}

#[test]
fn kinematic_sweep_refuses_invalid_inputs_and_grounded_target() {
    let (session, rail, carriage) = two_box_slider_session();

    let empty_target = sweep_assembly_kinematics(
        &session,
        &ObserveKinematicSweepParams {
            target: "   ".to_owned(),
            waypoints: vec![[0.0, 0.0, 10.0]],
            check_interference: false,
            tolerance: None,
        },
    )
    .unwrap_err();
    assert!(empty_target.contains("empty"));

    let unknown_target = sweep_assembly_kinematics(
        &session,
        &ObserveKinematicSweepParams {
            target: "missing_occ".to_owned(),
            waypoints: vec![[0.0, 0.0, 10.0]],
            check_interference: false,
            tolerance: None,
        },
    )
    .unwrap_err();
    assert!(unknown_target.contains("unknown"));

    let grounded_target = sweep_assembly_kinematics(
        &session,
        &ObserveKinematicSweepParams {
            target: rail,
            waypoints: vec![[0.0, 0.0, 10.0]],
            check_interference: false,
            tolerance: None,
        },
    )
    .unwrap_err();
    assert!(grounded_target.contains("grounded"));

    let empty_waypoints = sweep_assembly_kinematics(
        &session,
        &ObserveKinematicSweepParams {
            target: carriage.clone(),
            waypoints: Vec::new(),
            check_interference: false,
            tolerance: None,
        },
    )
    .unwrap_err();
    assert!(empty_waypoints.contains("waypoint"));

    let nan_waypoint = sweep_assembly_kinematics(
        &session,
        &ObserveKinematicSweepParams {
            target: carriage.clone(),
            waypoints: vec![[f64::NAN, 0.0, 0.0]],
            check_interference: false,
            tolerance: None,
        },
    )
    .unwrap_err();
    assert!(nan_waypoint.contains("non-finite"));

    let bad_tol = sweep_assembly_kinematics(
        &session,
        &ObserveKinematicSweepParams {
            target: carriage,
            waypoints: vec![[0.0, 0.0, 10.0]],
            check_interference: false,
            tolerance: Some(0.0),
        },
    )
    .unwrap_err();
    assert!(bad_tol.contains("tolerance"));
}

#[test]
fn geometric_loop_alongside_disconnected_free_joint_falls_back_to_numerical_solver() {
    // 3-4-5 Coincident triangle loop plus a disconnected ground2/arm FreeRevolute pair.
    let mut base = BTreeMap::new();
    base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
    base.insert(
        "link_a".to_owned(),
        OccurrencePlacement {
            x: 0.2,
            y: 0.3,
            z: 0.0,
            spin: 80.0,
            tilt: 0.0,
            roll: 0.0,
        },
    );
    base.insert(
        "link_b".to_owned(),
        OccurrencePlacement {
            x: 0.5,
            y: 3.1,
            z: 0.0,
            spin: -35.0,
            tilt: 0.0,
            roll: 0.0,
        },
    );
    base.insert("ground2".to_owned(), OccurrencePlacement::at_origin());
    base.insert("arm".to_owned(), OccurrencePlacement::at_origin());

    let mates = vec![
        AssemblyMate {
            id: "m1".to_owned(),
            parent: anchor("ground", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("link_a", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "m2".to_owned(),
            parent: anchor("link_a", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("link_b", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "m3".to_owned(),
            parent: anchor("ground", [4.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("link_b", [5.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "free_arm".to_owned(),
            parent: anchor("ground2", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("arm", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::FreeRevolute,
        },
    ];

    let placed = solve_assembly_mates_placements(&base, &mates).unwrap();
    let tip = anchor_world_frame(&mates[1].parent, placed.placements["link_a"]).unwrap();
    assert!(close(tip.origin[0], 0.0, 1e-6));
    assert!(close(tip.origin[1], 3.0, 1e-6));

    let outcome = solve_assembly_mates(&base, &mates).unwrap();
    assert!(outcome.residual <= 1e-9);

    // Changing the disconnected joint to FreeSlider with arm initialized at 180° spin must
    // still enforce directed frame alignment (spin == 0°), matching standalone slider solving.
    base.insert(
        "arm".to_owned(),
        OccurrencePlacement {
            spin: 180.0,
            ..OccurrencePlacement::at_origin()
        },
    );
    let mut slider_mates = mates;
    slider_mates[3].kind = MateKind::FreeSlider;
    let slider_placed = solve_assembly_mates_placements(&base, &slider_mates).unwrap();
    assert!(close(slider_placed.placements["arm"].spin, 0.0, 1e-6));
    let slider_outcome = solve_assembly_mates(&base, &slider_mates).unwrap();
    assert!(close(slider_outcome.placements["arm"].spin, 0.0, 1e-6));
}

#[test]
fn drag_assembly_dof_with_grounded_preserves_grounded_mate_child() {
    let mut base = BTreeMap::new();
    base.insert("parent".to_owned(), OccurrencePlacement::at_origin());
    base.insert(
        "child".to_owned(),
        OccurrencePlacement {
            z: 20.0,
            ..OccurrencePlacement::at_origin()
        },
    );
    let mates = vec![AssemblyMate {
        id: "slide".to_owned(),
        parent: TopologyAnchor::new("parent", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
        child: TopologyAnchor::new("child", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
        kind: MateKind::Slider { offset: 5.0 },
    }];
    let grounded = vec!["child".to_owned()];
    let dragged =
        drag_assembly_dof_with_grounded(&base, &base, &mates, "slide", None, Some(12.0), &grounded)
            .expect("scalar drag with grounded child");
    // Child stays fixed at z=20; parent moves to z=8 so child_z - parent_z == 12.
    assert!(close(dragged.placements["child"].z, 20.0, 1e-4));
    assert!(close(dragged.placements["parent"].z, 8.0, 1e-4));
}
