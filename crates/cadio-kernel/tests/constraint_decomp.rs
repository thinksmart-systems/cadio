use std::time::Instant;

use cadio_kernel::constraint::{
    AssemblySystem3, ConstraintStatus, DenseMatrix, Point2, Point3, SketchSystem2, SolveOptions,
    Vector3, drag_solve,
};

fn close(left: f64, right: f64, tolerance: f64) -> bool {
    (left - right).abs() <= tolerance
}

#[test]
fn decomposed_120_entity_2d_truss_converges_cleanly_and_fast() {
    let mut system = SketchSystem2::new();
    let sqrt3_2 = 3.0_f64.sqrt() * 0.5;
    let count = 120usize;

    let mut exact = Vec::with_capacity(count);
    for i in 0..count {
        let x = 0.5 * (i as f64);
        let y = if i % 2 == 0 { 0.0 } else { sqrt3_2 };
        exact.push(Point2::new(x, y));
        // Perturb initial guess so the solver has real work to do.
        let dx = if i < 2 {
            0.0
        } else {
            0.15 * ((i % 3) as f64 - 1.0)
        };
        let dy = if i < 2 {
            0.0
        } else {
            0.18 * (((i + 1) % 3) as f64 - 1.0)
        };
        system.add_point(x + dx, y + dy).unwrap();
    }

    system.fixed_point(0, exact[0]).unwrap();
    system.fixed_point(1, exact[1]).unwrap();
    for i in 2..count {
        system.distance(i - 2, i, 1.0).unwrap();
        system.distance(i - 1, i, 1.0).unwrap();
    }

    let start = Instant::now();
    let report = system.solve(&SolveOptions::default()).unwrap();
    let elapsed = start.elapsed();

    assert!(
        report.residual <= 1e-11,
        "120-entity 2D residual {} exceeded 1e-11",
        report.residual
    );
    assert_eq!(report.status, ConstraintStatus::WellConstrained);
    assert_eq!(report.dof, 0);
    assert!(
        elapsed.as_secs_f64() < 10.0,
        "120-entity 2D solve took too long: {elapsed:?}"
    );
    for (i, expected) in exact.iter().enumerate() {
        let got = system.point(i).unwrap();
        assert!(
            close(got.x, expected.x, 1e-8) && close(got.y, expected.y, 1e-8),
            "point {i} drifted: got {got:?}, expected {expected:?}"
        );
    }
}

#[test]
fn decomposed_120_entity_3d_assembly_converges_cleanly_and_fast() {
    let mut system = AssemblySystem3::new();
    let count = 120usize;

    for i in 0..count {
        let x = i as f64;
        let pert = if i == 0 {
            0.0
        } else {
            0.12 * ((i % 5) as f64 - 2.0)
        };
        let rot = if i == 0 {
            [0.0, 0.0, 0.0]
        } else {
            [0.05 * ((i % 3) as f64 - 1.0), 0.04, -0.03]
        };
        system
            .add_body(Point3::new(x + pert, pert, -pert), rot)
            .unwrap();
    }

    let origin = Point3::new(0.0, 0.0, 0.0);
    let step_local = Point3::new(1.0, 0.0, 0.0);
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let y_axis = Vector3::new(0.0, 1.0, 0.0);
    let x_axis = Vector3::new(1.0, 0.0, 0.0);
    system.fixed_body(0, origin, [0.0, 0.0, 0.0]).unwrap();

    for i in 1..count {
        system
            .coincident_point(i - 1, step_local, i, origin)
            .unwrap();
        system.parallel_axis(i - 1, x_axis, i, x_axis).unwrap();
        system
            .angle(i - 1, z_axis, i, y_axis, std::f64::consts::FRAC_PI_2)
            .unwrap();
    }

    let start = Instant::now();
    let report = system.solve(&SolveOptions::default()).unwrap();
    let elapsed = start.elapsed();

    assert!(
        report.residual <= 1e-11,
        "120-entity 3D residual {} exceeded 1e-11",
        report.residual
    );
    assert_eq!(report.status, ConstraintStatus::WellConstrained);
    assert_eq!(report.dof, 0);
    let limit_secs = if cfg!(debug_assertions) { 60.0 } else { 5.0 };
    assert!(
        elapsed.as_secs_f64() < limit_secs,
        "120-entity 3D solve took too long: {elapsed:?}"
    );
    let last = system.body(count - 1).unwrap();
    assert!(close(last.origin.x, (count - 1) as f64, 1e-8));
    assert!(close(last.origin.y, 0.0, 1e-8));
    assert!(close(last.origin.z, 0.0, 1e-8));
}

#[test]
fn mcs_isolates_conflicting_pair_inside_50_constraint_sketch() {
    let mut system = SketchSystem2::new();
    let sqrt3_2 = 3.0_f64.sqrt() * 0.5;
    // Build 26 points => 2 fixed + 48 distance = 50 well-constrained constraints.
    for i in 0..26usize {
        let x = 0.5 * (i as f64);
        let y = if i % 2 == 0 { 0.0 } else { sqrt3_2 };
        system.add_point(x, y).unwrap();
    }
    system.fixed_point(0, Point2::new(0.0, 0.0)).unwrap();
    system.fixed_point(1, Point2::new(0.5, sqrt3_2)).unwrap();
    for i in 2..26usize {
        system.distance(i - 2, i, 1.0).unwrap();
        system.distance(i - 1, i, 1.0).unwrap();
    }
    assert_eq!(system.constraints.len(), 50);

    // Add an unrelated free line pair with fixed lengths and conflicting parallel + perpendicular constraints.
    let la_0 = system.add_point(10.0, 10.0).unwrap();
    let la_1 = system.add_point(12.0, 10.0).unwrap();
    let lb_0 = system.add_point(10.0, 12.0).unwrap();
    let lb_1 = system.add_point(11.4, 13.4).unwrap();
    let line_a = system.add_line(la_0, la_1).unwrap();
    let line_b = system.add_line(lb_0, lb_1).unwrap();
    system.distance(la_0, la_1, 2.0).unwrap();
    system.distance(lb_0, lb_1, 2.0).unwrap();
    let c_par = system.constraints.len();
    system.parallel(line_a, line_b).unwrap();
    let c_perp = system.constraints.len();
    system.perpendicular(line_a, line_b).unwrap();

    let report = system.solve(&SolveOptions::default()).unwrap();
    match report.status {
        ConstraintStatus::Inconsistent {
            conflicting_constraints,
            ..
        } => {
            assert_eq!(conflicting_constraints, vec![c_par, c_perp]);
        }
        other => panic!("expected Inconsistent, got {other:?}"),
    }
}

#[test]
fn mcs_isolates_conflicting_constraints_in_3d_assembly() {
    let mut system = AssemblySystem3::new();
    let origin = Point3::new(0.0, 0.0, 0.0);
    let x_axis = Vector3::new(1.0, 0.0, 0.0);
    let z_axis = Vector3::new(0.0, 0.0, 1.0);

    for i in 0..10usize {
        let rot = if i == 9 {
            [0.0, 0.0, 0.5]
        } else {
            [0.0, 0.0, 0.0]
        };
        system
            .add_body(Point3::new(i as f64, 0.0, 0.0), rot)
            .unwrap();
    }
    system.fixed_body(0, origin, [0.0, 0.0, 0.0]).unwrap();
    for i in 1..8usize {
        system
            .coincident_point(i - 1, Point3::new(1.0, 0.0, 0.0), i, origin)
            .unwrap();
        system.parallel_axis(i - 1, x_axis, i, x_axis).unwrap();
        system.parallel_axis(i - 1, z_axis, i, z_axis).unwrap();
    }
    // Conflicting pair on bodies 8 and 9: parallel + perpendicular on the same axes.
    let c_par = system.constraints.len();
    system.parallel_axis(8, x_axis, 9, x_axis).unwrap();
    let c_perp = system.constraints.len();
    system.perpendicular_axis(8, x_axis, 9, x_axis).unwrap();

    let report = system.solve(&SolveOptions::default()).unwrap();
    match report.status {
        ConstraintStatus::Inconsistent {
            conflicting_constraints,
            ..
        } => {
            assert_eq!(conflicting_constraints, vec![c_par, c_perp]);
        }
        other => panic!("expected Inconsistent, got {other:?}"),
    }
}

#[test]
fn drag_solve_moves_linkage_across_large_displacement_without_branch_flip() {
    let mut system = SketchSystem2::new();
    // 2-link arm: a=(0,0) fixed, |ab|=2, |bc|=2, starting with elbow b=(1.2, 1.6) (y > 0 branch)
    // and end c=(2.4, 0.0). Drag c to (0.0, 2.4) — elbow should stay in y > 0 branch!
    let a = system.add_point(0.0, 0.0).unwrap();
    let b = system.add_point(1.2, 1.6).unwrap();
    let c = system.add_point(2.4, 0.0).unwrap();
    system.fixed_point(a, Point2::new(0.0, 0.0)).unwrap();
    system.distance(a, b, 2.0).unwrap();
    system.distance(b, c, 2.0).unwrap();

    let report = system
        .drag_solve(c, Point2::new(0.0, 2.4), &SolveOptions::default())
        .unwrap();
    assert!(
        report.residual <= 1e-11,
        "drag_solve residual {} exceeded 1e-11",
        report.residual
    );
    let b_pos = system.point(b).unwrap();
    let c_pos = system.point(c).unwrap();
    assert!(
        b_pos.y > 0.0,
        "elbow flipped to negative-y branch: {b_pos:?}"
    );
    assert!(
        close(c_pos.x, 0.0, 1e-6) && close(c_pos.y, 2.4, 1e-6),
        "dragged point did not reach target (0.0, 2.4): {c_pos:?}"
    );
    assert!(close(a_dist(Point2::new(0.0, 0.0), b_pos), 2.0, 1e-8));
    assert!(close(a_dist(b_pos, c_pos), 2.0, 1e-8));
}

#[test]
fn generic_drag_solve_stays_on_circle_manifold() {
    // Point on unit circle starting at (1, 0), dragged toward (0, 1).
    let mut state = vec![1.0, 0.0];
    let report = drag_solve(
        &mut state,
        &[0, 1],
        &[-1.0, 1.0],
        SolveOptions::default(),
        |s| {
            let r = s[0] * s[0] + s[1] * s[1] - 1.0;
            let j = DenseMatrix::from_rows(&[vec![2.0 * s[0], 2.0 * s[1]]]);
            (vec![r], j)
        },
    );
    assert!(report.residual <= 1e-11);
    let radius = state[0].hypot(state[1]);
    assert!(close(radius, 1.0, 1e-10));
    assert!(
        state[1] > 0.5,
        "point did not move into +y quadrant: {state:?}"
    );
}

fn a_dist(p: Point2, q: Point2) -> f64 {
    (q.x - p.x).hypot(q.y - p.y)
}

#[test]
fn decomposed_solve_is_bit_identical_across_runs() {
    let build = || {
        let mut system = SketchSystem2::new();
        let sqrt3_2 = 3.0_f64.sqrt() * 0.5;
        for i in 0..30usize {
            let x = 0.5 * (i as f64);
            let y = if i % 2 == 0 { 0.0 } else { sqrt3_2 };
            let dx = if i < 2 {
                0.0
            } else {
                0.1 * ((i % 3) as f64 - 1.0)
            };
            let dy = if i < 2 {
                0.0
            } else {
                0.12 * (((i + 1) % 3) as f64 - 1.0)
            };
            system.add_point(x + dx, y + dy).unwrap();
        }
        system.fixed_point(0, Point2::new(0.0, 0.0)).unwrap();
        system.fixed_point(1, Point2::new(0.5, sqrt3_2)).unwrap();
        for i in 2..30usize {
            system.distance(i - 2, i, 1.0).unwrap();
            system.distance(i - 1, i, 1.0).unwrap();
        }
        system
    };

    let mut first = build();
    let mut second = build();
    let r1 = first.solve(&SolveOptions::default()).unwrap();
    let r2 = second.solve(&SolveOptions::default()).unwrap();
    assert_eq!(r1, r2);
    for (p1, p2) in first.points.iter().zip(&second.points) {
        assert_eq!(p1.x.to_bits(), p2.x.to_bits());
        assert_eq!(p1.y.to_bits(), p2.y.to_bits());
    }
}

#[test]
fn a_long_drag_reaches_the_free_coordinate_of_a_horizontal_line() {
    let mut system = SketchSystem2::new();
    let start = system.add_point(0., 0.).unwrap();
    let end = system.add_point(1., 0.).unwrap();
    let line = system.add_line(start, end).unwrap();
    system.fixed_point(start, Point2::new(0., 0.)).unwrap();
    system.horizontal(line).unwrap();
    let target = Point2::new(101., 0.);
    system
        .drag_solve(end, target, &SolveOptions::default())
        .unwrap();
    assert!(a_dist(system.point(end).unwrap(), target) < 1e-9);
}
