#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use cadio_kernel::constraint::{
    AssemblySystem3, ConstraintError, ConstraintStatus, Point2, Point3, RigidBody3, SketchSystem2,
    SolveOptions, Vector3,
};

fn close(left: f64, right: f64, tolerance: f64) -> bool {
    (left - right).abs() <= tolerance
}

fn assert_residual(report: &cadio_kernel::constraint::SolveReport) {
    assert!(
        report.residual <= 1e-11,
        "residual {} exceeded 1e-11: {:?}",
        report.residual,
        report.status
    );
}

#[test]
fn constrained_rectangle_has_zero_dof() {
    let mut system = SketchSystem2::new();
    let p0 = system.add_point(0.0, 0.0).unwrap();
    let p1 = system.add_point(4.0, 0.0).unwrap();
    let p2 = system.add_point(4.0, 3.0).unwrap();
    let p3 = system.add_point(0.0, 3.0).unwrap();
    let bottom = system.add_line(p0, p1).unwrap();
    let right = system.add_line(p1, p2).unwrap();
    let top = system.add_line(p2, p3).unwrap();
    let left = system.add_line(p3, p0).unwrap();

    system.horizontal(bottom).unwrap();
    system.vertical(right).unwrap();
    system.horizontal(top).unwrap();
    system.vertical(left).unwrap();
    system.distance(p0, p1, 4.0).unwrap();
    system.distance(p1, p2, 3.0).unwrap();
    system.fixed_point(p0, Point2::new(0.0, 0.0)).unwrap();

    let report = system.solve(&SolveOptions::default()).unwrap();
    assert_residual(&report);
    assert_eq!(report.dof, 0);
    assert_eq!(report.status, ConstraintStatus::WellConstrained);
}

#[test]
fn rounded_slot_with_tangent_arcs_converges() {
    let mut system = SketchSystem2::new();
    let top_a = system.add_point(0.0, 1.0).unwrap();
    let top_b = system.add_point(4.0, 1.0).unwrap();
    let bottom_a = system.add_point(0.0, -1.0).unwrap();
    let bottom_b = system.add_point(4.0, -1.0).unwrap();
    let top = system.add_line(top_a, top_b).unwrap();
    let bottom = system.add_line(bottom_a, bottom_b).unwrap();
    let left = system.add_circle(0.2, 0.3, 0.8).unwrap();
    let right = system.add_circle(4.1, -0.2, 1.3).unwrap();

    for (point, target) in [
        (top_a, Point2::new(0.0, 1.0)),
        (top_b, Point2::new(4.0, 1.0)),
        (bottom_a, Point2::new(0.0, -1.0)),
        (bottom_b, Point2::new(4.0, -1.0)),
    ] {
        system.fixed_point(point, target).unwrap();
    }
    system.equal_radius(left, right).unwrap();
    system.tangent_line_circle(top, left).unwrap();
    system.tangent_line_circle(top, right).unwrap();
    system.tangent_line_circle(bottom, left).unwrap();
    system.tangent_line_circle(bottom, right).unwrap();

    let report = system.solve(&SolveOptions::default()).unwrap();
    assert_residual(&report);
    let left = system.circle(left).unwrap();
    let right = system.circle(right).unwrap();
    assert!(close(left.r, 1.0, 1e-8));
    assert!(close(right.r, 1.0, 1e-8));
    assert!(close(left.cy, 0.0, 1e-8));
    assert!(close(right.cy, 0.0, 1e-8));
    assert_eq!(report.dof, 2);
}

#[test]
fn triangle_inscribed_circle_matches_area_over_semiperimeter() {
    let mut system = SketchSystem2::new();
    let a = system.add_point(0.0, 0.0).unwrap();
    let b = system.add_point(4.0, 0.0).unwrap();
    let c = system.add_point(0.2, 2.9).unwrap();
    let ab = system.add_line(a, b).unwrap();
    let ac = system.add_line(a, c).unwrap();
    let bc = system.add_line(b, c).unwrap();
    let circle = system.add_circle(1.1, 1.0, 0.9).unwrap();

    system.fixed_point(a, Point2::new(0.0, 0.0)).unwrap();
    system.fixed_point(b, Point2::new(4.0, 0.0)).unwrap();
    system.distance(a, c, 3.0).unwrap();
    system.distance(b, c, 5.0).unwrap();
    system.tangent_line_circle(ab, circle).unwrap();
    system.tangent_line_circle(ac, circle).unwrap();
    system.tangent_line_circle(bc, circle).unwrap();

    let report = system.solve(&SolveOptions::default()).unwrap();
    assert_residual(&report);
    assert_eq!(report.dof, 0);

    let a = system.point(a).unwrap();
    let b = system.point(b).unwrap();
    let c = system.point(c).unwrap();
    let area = 0.5 * ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs();
    let semiperimeter = 0.5 * (a.distance(b) + b.distance(c) + c.distance(a));
    let inradius = area / semiperimeter;
    let solved = system.circle(circle).unwrap();
    assert!(
        close(solved.r, inradius, 1e-11),
        "radius {} differed from area/s {}",
        solved.r,
        inradius
    );
    assert!(close(inradius, 1.0, 1e-11));
}

#[test]
fn two_dimensional_four_bar_linkage_converges() {
    let mut system = SketchSystem2::new();
    let a = system.add_point(0.0, 0.0).unwrap();
    let b = system.add_point(1.0, 1.0).unwrap();
    let c = system.add_point(3.0, 1.0).unwrap();
    let d = system.add_point(4.0, 0.0).unwrap();
    system.fixed_point(a, Point2::new(0.0, 0.0)).unwrap();
    system.fixed_point(d, Point2::new(4.0, 0.0)).unwrap();
    system.distance(a, b, 2.0).unwrap();
    system.distance(b, c, 2.0).unwrap();
    system.distance(c, d, 2.0).unwrap();

    let report = system.solve(&SolveOptions::default()).unwrap();
    assert_residual(&report);
    assert_eq!(report.dof, 1);
    assert_eq!(report.status, ConstraintStatus::UnderConstrained { dof: 1 });
}

#[test]
fn symmetric_bracket_converges() {
    let mut system = SketchSystem2::new();
    let top = system.add_point(0.0, 4.0).unwrap();
    let bottom = system.add_point(0.0, -4.0).unwrap();
    let axis = system.add_line(top, bottom).unwrap();
    let left = system.add_point(-1.0, 1.0).unwrap();
    let right = system.add_point(1.1, 0.5).unwrap();
    system.fixed_point(top, Point2::new(0.0, 4.0)).unwrap();
    system.fixed_point(bottom, Point2::new(0.0, -4.0)).unwrap();
    system.symmetric(left, right, axis).unwrap();
    system.distance(left, right, 2.0).unwrap();

    let report = system.solve(&SolveOptions::default()).unwrap();
    assert_residual(&report);
    let left = system.point(left).unwrap();
    let right = system.point(right).unwrap();
    assert!(close(left.x + right.x, 0.0, 1e-8));
    assert!(close(left.y - right.y, 0.0, 1e-8));
}

#[test]
fn under_constrained_systems_report_exact_dof() {
    let mut one = SketchSystem2::new();
    let a = one.add_point(0.0, 0.0).unwrap();
    let b = one.add_point(3.0, 4.0).unwrap();
    one.fixed_point(a, Point2::new(0.0, 0.0)).unwrap();
    one.distance(a, b, 5.0).unwrap();
    let report = one.solve(&SolveOptions::default()).unwrap();
    assert_eq!(report.dof, 1);
    assert_eq!(report.status, ConstraintStatus::UnderConstrained { dof: 1 });

    let mut two = SketchSystem2::new();
    let a = two.add_point(0.0, 0.0).unwrap();
    let b = two.add_point(1.0, 1.0).unwrap();
    two.coincident(a, b).unwrap();
    let report = two.solve(&SolveOptions::default()).unwrap();
    assert_eq!(report.dof, 2);
    assert_eq!(report.status, ConstraintStatus::UnderConstrained { dof: 2 });
}

#[test]
fn redundant_and_conflicting_constraints_are_named() {
    let mut redundant = SketchSystem2::new();
    let point = redundant.add_point(0.0, 0.0).unwrap();
    redundant.fixed_point(point, Point2::new(0.0, 0.0)).unwrap();
    redundant.fixed_point(point, Point2::new(0.0, 0.0)).unwrap();
    let report = redundant.solve(&SolveOptions::default()).unwrap();
    assert_eq!(
        report.status,
        ConstraintStatus::OverConstrained {
            redundant_constraints: vec![1]
        }
    );

    let mut conflicting = SketchSystem2::new();
    let a = conflicting.add_point(0.0, 0.0).unwrap();
    let b = conflicting.add_point(1.0, 0.0).unwrap();
    conflicting.fixed_point(a, Point2::new(0.0, 0.0)).unwrap();
    conflicting.fixed_point(b, Point2::new(1.0, 0.0)).unwrap();
    conflicting.distance(a, b, 2.0).unwrap();
    let report = conflicting.solve(&SolveOptions::default()).unwrap();
    match report.status {
        ConstraintStatus::Inconsistent {
            residual,
            conflicting_constraints,
        } => {
            assert!(residual > 0.1);
            assert!(!conflicting_constraints.is_empty());
            assert!(
                conflicting_constraints
                    .iter()
                    .all(|index| *index < conflicting.constraints.len())
            );
        }
        other => panic!("expected inconsistent, got {other:?}"),
    }
}

#[test]
fn concentric_coplanar_mate_leaves_axial_spin() {
    let mut system = AssemblySystem3::new();
    let ground = system
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
        .unwrap();
    let moving = system
        .add_body(Point3::new(0.2, 0.3, 1.0), [0.1, 0.2, 0.5])
        .unwrap();
    let origin = Point3::new(0.0, 0.0, 0.0);
    let axis = Vector3::new(0.0, 0.0, 1.0);
    system.fixed_body(ground, origin, [0.0, 0.0, 0.0]).unwrap();
    system
        .coaxial(ground, origin, axis, moving, origin, axis)
        .unwrap();
    system
        .coplanar(ground, origin, axis, moving, origin, axis, 0.0, None)
        .unwrap();

    let report = system.solve(&SolveOptions::default()).unwrap();
    assert_residual(&report);
    assert_eq!(report.dof, 1);
    assert_eq!(report.status, ConstraintStatus::UnderConstrained { dof: 1 });
    let moving = system.body(moving).unwrap();
    assert!(close(moving.origin.x, 0.0, 1e-8));
    assert!(close(moving.origin.y, 0.0, 1e-8));
    assert!(close(moving.origin.z, 0.0, 1e-8));
}

fn world_point(body: RigidBody3, local: Point3) -> Point3 {
    let rotation = body.rotation_matrix();
    let local = Vector3::from(local);
    let world = Vector3::new(
        rotation[0][0] * local.x + rotation[0][1] * local.y + rotation[0][2] * local.z,
        rotation[1][0] * local.x + rotation[1][1] * local.y + rotation[1][2] * local.z,
        rotation[2][0] * local.x + rotation[2][1] * local.y + rotation[2][2] * local.z,
    );
    body.origin + world
}

fn world_direction(body: RigidBody3, local: Vector3) -> Vector3 {
    let rotation = body.rotation_matrix();
    Vector3::new(
        rotation[0][0] * local.x + rotation[0][1] * local.y + rotation[0][2] * local.z,
        rotation[1][0] * local.x + rotation[1][1] * local.y + rotation[1][2] * local.z,
        rotation[2][0] * local.x + rotation[2][1] * local.y + rotation[2][2] * local.z,
    )
}

fn spatial_triangle() -> AssemblySystem3 {
    let mut system = AssemblySystem3::new();
    let ground = system
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
        .unwrap();
    let second = system
        .add_body(Point3::new(0.2, 0.3, 0.4), [0.2, 0.1, -0.3])
        .unwrap();
    let third = system
        .add_body(Point3::new(3.2, 4.1, -0.5), [0.1, -0.4, 0.2])
        .unwrap();

    system
        .fixed_body(ground, Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
        .unwrap();
    system
        .coincident_point(
            ground,
            Point3::new(0.0, 0.0, 0.0),
            second,
            Point3::new(0.0, 0.0, 0.0),
        )
        .unwrap();
    system
        .coincident_point(
            second,
            Point3::new(3.0, 0.0, 0.0),
            third,
            Point3::new(0.0, 0.0, 0.0),
        )
        .unwrap();
    system
        .coincident_point(
            third,
            Point3::new(5.0, 0.0, 0.0),
            ground,
            Point3::new(4.0, 0.0, 0.0),
        )
        .unwrap();
    system
}

#[test]
fn closed_loop_spatial_triangle_obeys_the_law_of_cosines() {
    let mut system = spatial_triangle();
    let report = system.solve(&SolveOptions::default()).unwrap();
    assert_residual(&report);

    let ground = system.body(0).unwrap();
    let second = system.body(1).unwrap();
    let third = system.body(2).unwrap();
    let first_joint = world_point(ground, Point3::new(0.0, 0.0, 0.0));
    let second_joint = world_point(second, Point3::new(3.0, 0.0, 0.0));
    let third_joint = world_point(third, Point3::new(5.0, 0.0, 0.0));

    let a = second_joint - first_joint;
    let b = third_joint - first_joint;
    let c = third_joint - second_joint;
    assert!(close(a.length(), 3.0, 1e-9));
    assert!(close(b.length(), 4.0, 1e-9));
    assert!(close(c.length(), 5.0, 1e-9));
    let cosine = a.dot(b) / (a.length() * b.length());
    assert!(
        cosine.abs() <= 1e-9,
        "right angle law-of-cosines residual was {cosine}"
    );
    assert_eq!(report.dof, 3);
}

#[test]
fn inconsistent_three_dimensional_constraints_are_detected() {
    let mut system = AssemblySystem3::new();
    let body = system
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
        .unwrap();
    system
        .fixed_body(body, Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
        .unwrap();
    system
        .fixed_body(body, Point3::new(1.0, 0.0, 0.0), [0.0, 0.0, 0.0])
        .unwrap();
    let report = system.solve(&SolveOptions::default()).unwrap();
    match report.status {
        ConstraintStatus::Inconsistent {
            residual,
            conflicting_constraints,
        } => {
            assert!(residual > 0.1);
            assert!(!conflicting_constraints.is_empty());
            assert!(
                conflicting_constraints
                    .iter()
                    .all(|index| *index < system.constraints.len())
            );
        }
        other => panic!("expected inconsistent, got {other:?}"),
    }
}

fn coplanar_aligned_from_wrong_side(start: [f64; 3], same: bool) {
    let mut system = AssemblySystem3::new();
    let ground = system
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
        .unwrap();
    let moving = system.add_body(Point3::new(0.0, 0.0, 0.0), start).unwrap();
    let origin = Point3::new(0.0, 0.0, 0.0);
    let normal = Vector3::new(0.0, 0.0, 1.0);
    system.fixed_body(ground, origin, [0.0, 0.0, 0.0]).unwrap();
    system
        .coplanar(
            ground,
            origin,
            normal,
            moving,
            origin,
            normal,
            0.0,
            Some(same),
        )
        .unwrap();

    let report = system.solve(&SolveOptions::default()).unwrap();
    assert_residual(&report);
    assert_eq!(report.dof, 3);
    assert_eq!(report.status, ConstraintStatus::UnderConstrained { dof: 3 });
    let moving = system.body(moving).unwrap();
    let solved = world_direction(moving, normal);
    let expected = if same { 1.0 } else { -1.0 };
    assert!(close(solved.x, 0.0, 1e-9));
    assert!(close(solved.y, 0.0, 1e-9));
    assert!(
        close(solved.z, expected, 1e-9),
        "expected aligned normal {expected}, got {solved:?}"
    );
}

#[test]
fn coplanar_aligned_rotates_out_of_the_antipodal_saddle() {
    coplanar_aligned_from_wrong_side([std::f64::consts::PI, 0.0, 0.0], true);
    coplanar_aligned_from_wrong_side([0.0, 0.0, 0.0], false);
}

#[test]
fn angle3_escapes_a_parallel_start() {
    for angle in [
        std::f64::consts::FRAC_PI_3,
        2.0 * std::f64::consts::FRAC_PI_3,
    ] {
        let mut system = AssemblySystem3::new();
        let first = system
            .add_body(Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
            .unwrap();
        let second = system
            .add_body(Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
            .unwrap();
        let direction = Vector3::new(1.0, 0.0, 0.0);
        system
            .angle(first, direction, second, direction, angle)
            .unwrap();

        let report = system.solve(&SolveOptions::default()).unwrap();
        assert_residual(&report);
        let first = world_direction(system.body(first).unwrap(), direction);
        let second = world_direction(system.body(second).unwrap(), direction);
        let solved = first.cross(second).length().atan2(first.dot(second));
        assert!(
            close(solved, angle, 1e-9),
            "expected angle {angle}, got {solved}"
        );
    }
}

#[test]
fn small_circle_radius_stays_positive_in_an_inconsistent_sketch() {
    let mut system = SketchSystem2::new();
    let circle = system.add_circle(0.0, 0.0, 1e-9).unwrap();
    for target in [
        Point2::new(0.0, 0.0),
        Point2::new(1.0, 0.0),
        Point2::new(0.0, 1.0),
        Point2::new(2.0, 0.0),
    ] {
        let point = system.add_point(target.x, target.y).unwrap();
        system.fixed_point(point, target).unwrap();
        system.point_on_circle(point, circle).unwrap();
    }

    let report = system.solve(&SolveOptions::default()).unwrap();
    assert!(matches!(
        report.status,
        ConstraintStatus::Inconsistent { .. }
    ));
    let circle = system.circle(circle).unwrap();
    assert!(circle.r > 0.0, "radius became {}", circle.r);
}

#[test]
fn angles_outside_the_unsigned_domain_are_refused() {
    let mut sketch = SketchSystem2::new();
    let a = sketch.add_point(0.0, 0.0).unwrap();
    let b = sketch.add_point(1.0, 0.0).unwrap();
    let line = sketch.add_line(a, b).unwrap();
    assert!(matches!(
        sketch.angle(line, line, -0.1),
        Err(ConstraintError::InvalidAngle { .. })
    ));
    assert!(matches!(
        sketch.angle(line, line, std::f64::consts::PI + 0.1),
        Err(ConstraintError::InvalidAngle { .. })
    ));

    let mut assembly = AssemblySystem3::new();
    let body = assembly
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
        .unwrap();
    let direction = Vector3::new(1.0, 0.0, 0.0);
    assert!(matches!(
        assembly.angle(body, direction, body, direction, -0.1),
        Err(ConstraintError::InvalidAngle { .. })
    ));
    assert!(matches!(
        assembly.angle(body, direction, body, direction, std::f64::consts::PI + 0.1),
        Err(ConstraintError::InvalidAngle { .. })
    ));
}

#[test]
fn invalid_three_dimensional_inputs_are_refused() {
    let mut system = AssemblySystem3::new();
    assert!(matches!(
        system.add_body(Point3::new(f64::NAN, 0.0, 0.0), [0.0, 0.0, 0.0]),
        Err(ConstraintError::NonFinite { .. })
    ));
    assert!(matches!(
        system.add_body(Point3::new(0.0, 0.0, 0.0), [0.0, f64::INFINITY, 0.0]),
        Err(ConstraintError::NonFinite { .. })
    ));
    let body = system
        .add_body(Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
        .unwrap();
    assert!(matches!(
        system.distance(
            body,
            Point3::new(0.0, 0.0, 0.0),
            body,
            Point3::new(1.0, 0.0, 0.0),
            0.0
        ),
        Err(ConstraintError::InvalidLength { .. })
    ));
    assert!(matches!(
        system.coincident_point(
            9,
            Point3::new(0.0, 0.0, 0.0),
            body,
            Point3::new(0.0, 0.0, 0.0)
        ),
        Err(ConstraintError::InvalidEntityId { id: 9 })
    ));
    assert!(matches!(
        system.coaxial(
            body,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 0.0),
            body,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        ),
        Err(ConstraintError::InvalidLength { .. })
    ));
    assert!(matches!(
        system.fixed_body(body, Point3::new(f64::INFINITY, 0.0, 0.0), [0.0, 0.0, 0.0]),
        Err(ConstraintError::NonFinite { .. })
    ));
}

#[test]
fn repeated_solves_are_bit_identical() {
    let mut first = spatial_triangle();
    let first_report = first.solve(&SolveOptions::default()).unwrap();
    let mut second = spatial_triangle();
    let second_report = second.solve(&SolveOptions::default()).unwrap();

    assert_eq!(first_report, second_report);
    assert_eq!(first.bodies, second.bodies);
    for (left, right) in first.bodies.iter().zip(&second.bodies) {
        assert_eq!(left.origin.x.to_bits(), right.origin.x.to_bits());
        assert_eq!(left.origin.y.to_bits(), right.origin.y.to_bits());
        assert_eq!(left.origin.z.to_bits(), right.origin.z.to_bits());
        for axis in 0..3 {
            assert_eq!(
                left.rotation[axis].to_bits(),
                right.rotation[axis].to_bits()
            );
        }
    }
}

#[test]
fn rank_and_row_selection_match_full_qr_with_dependent_and_tied_columns() {
    use cadio_kernel::constraint::{DenseMatrix, RowIndependence, matrix_rank, qr_column_pivoted};

    let rows = DenseMatrix::from_rows(&[
        vec![0., 1., 0.],
        vec![1., 0., 0.],
        vec![0., -1., 0.],
        vec![0., 0., 1e-8],
    ]);
    for matrix in [rows.transpose(), rows, DenseMatrix::zeros(4, 3)] {
        for tol in [1e-6, 1e-12] {
            assert_eq!(
                matrix_rank(&matrix, tol),
                qr_column_pivoted(&matrix, tol).rank
            );
            let selected = RowIndependence::of(&matrix, tol);
            let qr = qr_column_pivoted(&matrix.transpose(), tol);
            let mut expected = qr.pivot[..qr.rank].to_vec();
            expected.sort_unstable();
            assert_eq!(selected.rank, qr.rank);
            assert_eq!(selected.independent, expected);
        }
    }
}
