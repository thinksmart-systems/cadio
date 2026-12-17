#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::PI;

use cadio_kernel::constraint::{
    AssemblyConstraint3, AssemblySystem3, ConstraintStatus, SolveOptions,
};
use cadio_kernel::kinematics::{MotionKind, analyze_dof, drag_part, sweep_kinematic_motion};
use cadio_model::{Point3, Vector3};

#[test]
fn free_fixed_and_standard_joint_dof_decompositions() {
    let opts = SolveOptions::default();

    // 1. Free rigid body -> 6 DoF (3T + 3R)
    let mut free_sys = AssemblySystem3::new();
    let b0 = free_sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("body");
    let free = analyze_dof(&free_sys, &opts).expect("free dof");
    assert_eq!(free.total_dof, 6);
    assert_eq!(free.jacobian_rank, 0);
    assert_eq!(free.part_dofs[0].translational_dof, 3);
    assert_eq!(free.part_dofs[0].rotational_dof, 3);
    assert_eq!(free.part_dofs[0].total_dof, 6);

    // 2. Fixed grounded body -> 0 DoF (0T + 0R)
    let mut fixed_sys = AssemblySystem3::new();
    let bf = fixed_sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("body");
    fixed_sys
        .add_constraint(AssemblyConstraint3::fixed_body(
            bf,
            Point3::new(0.0, 0.0, 0.0),
            [0.0; 3],
        ))
        .expect("fixed");
    let fixed = fixed_sys.analyze_dof(&opts).expect("fixed dof");
    assert_eq!(fixed.total_dof, 0);
    assert_eq!(fixed.status, ConstraintStatus::WellConstrained);
    assert_eq!(fixed.part_dofs[0].translational_dof, 0);
    assert_eq!(fixed.part_dofs[0].rotational_dof, 0);

    // 3. Revolute joint to grounded base (hinge at (2, 0, 0), Z-axis) -> 0T + 1R = 1 DoF
    let mut rev_sys = AssemblySystem3::new();
    let ground = rev_sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("ground");
    let link = rev_sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("link");
    rev_sys
        .add_constraint(AssemblyConstraint3::fixed_body(
            ground,
            Point3::new(0.0, 0.0, 0.0),
            [0.0; 3],
        ))
        .expect("fix");
    rev_sys
        .add_constraint(AssemblyConstraint3::coincident_point(
            ground,
            Point3::new(2.0, 0.0, 0.0),
            link,
            Point3::new(2.0, 0.0, 0.0),
        ))
        .expect("coincident");
    rev_sys
        .add_constraint(AssemblyConstraint3::parallel_axis(
            ground,
            Vector3::new(0.0, 0.0, 1.0),
            link,
            Vector3::new(0.0, 0.0, 1.0),
        ))
        .expect("parallel");
    let rev = rev_sys.analyze_dof(&opts).expect("revolute dof");
    assert_eq!(rev.total_dof, 1);
    assert_eq!(rev.part_dofs[link].translational_dof, 0);
    assert_eq!(rev.part_dofs[link].rotational_dof, 1);
    assert_eq!(
        rev.part_dofs[link].motion_axes[0].kind,
        MotionKind::Rotation
    );

    // 4. Prismatic slider along +X -> 1T + 0R = 1 DoF
    let mut pris_sys = AssemblySystem3::new();
    let g = pris_sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("ground");
    let s = pris_sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("slider");
    pris_sys
        .add_constraint(AssemblyConstraint3::fixed_body(
            g,
            Point3::new(0.0, 0.0, 0.0),
            [0.0; 3],
        ))
        .expect("fix");
    pris_sys
        .add_constraint(AssemblyConstraint3::coaxial(
            g,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            s,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        ))
        .expect("coaxial");
    pris_sys
        .add_constraint(AssemblyConstraint3::parallel_axis(
            g,
            Vector3::new(0.0, 1.0, 0.0),
            s,
            Vector3::new(0.0, 1.0, 0.0),
        ))
        .expect("anti-roll");
    let pris = pris_sys.analyze_dof(&opts).expect("prismatic dof");
    assert_eq!(pris.total_dof, 1);
    assert_eq!(pris.part_dofs[s].translational_dof, 1);
    assert_eq!(pris.part_dofs[s].rotational_dof, 0);
    assert_eq!(
        pris.part_dofs[s].motion_axes[0].kind,
        MotionKind::Translation
    );

    // 5. Cylindrical joint along +Z -> 1T + 1R = 2 DoF
    let mut cyl_sys = AssemblySystem3::new();
    let gc = cyl_sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("ground");
    let p = cyl_sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("piston");
    cyl_sys
        .add_constraint(AssemblyConstraint3::fixed_body(
            gc,
            Point3::new(0.0, 0.0, 0.0),
            [0.0; 3],
        ))
        .expect("fix");
    cyl_sys
        .add_constraint(AssemblyConstraint3::coaxial(
            gc,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            p,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        ))
        .expect("coaxial");
    let cyl = cyl_sys.analyze_dof(&opts).expect("cylindrical dof");
    assert_eq!(cyl.total_dof, 2);
    assert_eq!(cyl.part_dofs[p].translational_dof, 1);
    assert_eq!(cyl.part_dofs[p].rotational_dof, 1);

    // 6. Planar joint on XY plane -> 2T + 1R = 3 DoF
    let mut plan_sys = AssemblySystem3::new();
    let gp = plan_sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("ground");
    let carriage = plan_sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("carriage");
    plan_sys
        .add_constraint(AssemblyConstraint3::fixed_body(
            gp,
            Point3::new(0.0, 0.0, 0.0),
            [0.0; 3],
        ))
        .expect("fix");
    plan_sys
        .add_constraint(AssemblyConstraint3::coplanar(
            gp,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            carriage,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            0.0,
            Some(true),
        ))
        .expect("coplanar");
    let planar = plan_sys.analyze_dof(&opts).expect("planar dof");
    assert_eq!(planar.total_dof, 3);
    assert_eq!(planar.part_dofs[carriage].translational_dof, 2);
    assert_eq!(planar.part_dofs[carriage].rotational_dof, 1);
    assert_eq!(b0, 0);
}

#[test]
fn closed_loop_four_bar_mobility_and_kinematic_sweep() {
    let opts = SolveOptions {
        tolerance: 1e-9,
        max_iterations: 80,
    };
    let mut sys = AssemblySystem3::new();
    let ground = sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("ground");
    let crank = sys
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("crank");
    let coupler = sys
        .add_body(Point3::new(0.0, 2.0, 0.0), [0.0; 3])
        .expect("coupler");
    let rocker = sys
        .add_body(Point3::new(4.0, 2.0, 0.0), [0.0; 3])
        .expect("rocker");

    sys.add_constraint(AssemblyConstraint3::fixed_body(
        ground,
        Point3::new(0.0, 0.0, 0.0),
        [0.0; 3],
    ))
    .expect("fix");
    for body_id in [crank, coupler, rocker] {
        sys.add_constraint(AssemblyConstraint3::coplanar(
            ground,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            body_id,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            0.0,
            Some(true),
        ))
        .expect("planar");
    }
    sys.add_constraint(AssemblyConstraint3::coincident_point(
        ground,
        Point3::new(0.0, 0.0, 0.0),
        crank,
        Point3::new(0.0, 0.0, 0.0),
    ))
    .expect("j0");
    sys.add_constraint(AssemblyConstraint3::coincident_point(
        crank,
        Point3::new(0.0, 2.0, 0.0),
        coupler,
        Point3::new(0.0, 0.0, 0.0),
    ))
    .expect("j1");
    sys.add_constraint(AssemblyConstraint3::coincident_point(
        coupler,
        Point3::new(4.0, 0.0, 0.0),
        rocker,
        Point3::new(0.0, 0.0, 0.0),
    ))
    .expect("j2");
    sys.add_constraint(AssemblyConstraint3::coincident_point(
        rocker,
        Point3::new(0.0, -2.0, 0.0),
        ground,
        Point3::new(4.0, 0.0, 0.0),
    ))
    .expect("j3");

    let report = sys.solve(&opts).expect("solve initial 4-bar");
    assert!(report.residual <= 1e-8);
    let dof = analyze_dof(&sys, &opts).expect("analyze 4-bar");
    // Planar Coplanar3 (1 normal + 2 orientation = 3 eqns per body) + 4 CoincidentPoint3 (2 planar eqns
    // net after out-of-plane redundancy: 4*(3) vs independent planar rows -> 1 net internal planar loop DoF).
    assert!(
        dof.total_dof >= 1,
        "expected mobile closed loop, got {:?}",
        dof
    );

    let targets = vec![
        Point3::new(0.5, 2.0, 0.0),
        Point3::new(1.0, 1.8, 0.0),
        Point3::new(1.2, 1.6, 0.0),
    ];
    let sweep = sweep_kinematic_motion(&sys, coupler, &targets, &opts).expect("sweep");
    assert!(sweep.converged, "4-bar sweep failed: {:?}", sweep);
    assert!(
        sweep.max_residual <= 1e-6,
        "sweep max residual {} too high",
        sweep.max_residual
    );
    assert_eq!(sweep.points.len(), 3);

    // Drag in place validates DragResult + consistency.
    let mut dragged = sys.clone();
    let drag_res =
        drag_part(&mut dragged, coupler, Point3::new(0.8, 1.9, 0.0), &opts).expect("drag");
    assert!(drag_res.report.residual <= 1e-6);
}

#[test]
fn redundant_and_conflicting_constraints_and_determinism() {
    let opts = SolveOptions::default();

    // Redundant consistent constraints: fix b0 twice identically.
    let mut red = AssemblySystem3::new();
    let b0 = red
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("b0");
    red.add_constraint(AssemblyConstraint3::fixed_body(
        b0,
        Point3::new(0.0, 0.0, 0.0),
        [0.0; 3],
    ))
    .expect("c0");
    red.add_constraint(AssemblyConstraint3::fixed_body(
        b0,
        Point3::new(0.0, 0.0, 0.0),
        [0.0; 3],
    ))
    .expect("c1");
    let red_dof = analyze_dof(&red, &opts).expect("red dof");
    assert_eq!(red_dof.total_dof, 0);
    assert!(
        !red_dof.redundant.is_empty(),
        "redundant constraints reported"
    );
    assert!(
        red_dof.conflicting.is_empty(),
        "consistent system has no conflicts"
    );
    assert!(matches!(
        red_dof.status,
        ConstraintStatus::OverConstrained { .. }
    ));

    // Conflicting constraints: fix b0 at two distinct origins along X.
    let mut conf = AssemblySystem3::new();
    let bc = conf
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0; 3])
        .expect("bc");
    conf.add_constraint(AssemblyConstraint3::fixed_body(
        bc,
        Point3::new(0.0, 0.0, 0.0),
        [0.0; 3],
    ))
    .expect("c0");
    conf.add_constraint(AssemblyConstraint3::fixed_body(
        bc,
        Point3::new(5.0, 0.0, 0.0),
        [0.0; 3],
    ))
    .expect("c1");
    let _ = conf.solve(&opts).expect("solve inconsistent");
    let conf_dof = analyze_dof(&conf, &opts).expect("conf dof");
    assert!(
        !conf_dof.conflicting.is_empty(),
        "conflicting constraints identified"
    );
    assert!(matches!(
        conf_dof.status,
        ConstraintStatus::Inconsistent { .. }
    ));

    // Determinism across repeated runs.
    let conf_dof_2 = analyze_dof(&conf, &opts).expect("conf dof 2");
    assert_eq!(conf_dof, conf_dof_2);

    // Unused PI sanity check avoids any clippy unused warning.
    assert!((PI - std::f64::consts::PI).abs() < 1e-12);
}
