use super::assembly3_rows::rotation_vector_from_matrix;
use super::sketch2::SketchState;
use super::solver::multiply_rotation;
use super::*;

fn reconstructs(matrix: &DenseMatrix, factorization: &QrFactorization) {
    for row in 0..matrix.rows() {
        for position in 0..matrix.cols() {
            let column = factorization.pivot[position];
            let sum: f64 = (0..matrix.rows())
                .map(|k| factorization.q.get(row, k) * factorization.r.get(k, position))
                .sum();
            assert!((sum - matrix.get(row, column)).abs() < 1e-9);
        }
    }
}

#[test]
fn qr_names_the_independent_columns_of_a_dependent_matrix() {
    let matrix = DenseMatrix::from_rows(&[
        vec![1.0, 2.0, 3.0],
        vec![2.0, 1.0, 3.0],
        vec![3.0, 3.0, 6.0],
    ]);
    let factorization = qr_column_pivoted(&matrix, 1e-12);
    assert_eq!(factorization.rank, 2);
    reconstructs(&matrix, &factorization);
}

#[test]
fn qr_solves_a_least_squares_system() {
    let matrix = DenseMatrix::from_rows(&[vec![1.0, 0.0], vec![0.0, 1.0], vec![1.0, 1.0]]);
    let factorization = qr_column_pivoted(&matrix, 1e-12);
    let solution = factorization.solve_least_squares(&[1.0, 2.0, 3.0]);
    assert!((solution[0] - 1.0).abs() < 1e-10);
    assert!((solution[1] - 2.0).abs() < 1e-10);
}

#[test]
fn row_independence_separates_duplicate_constraints() {
    let matrix = DenseMatrix::from_rows(&[vec![1.0, 0.0], vec![0.0, 1.0], vec![1.0, 0.0]]);
    let independence = RowIndependence::of(&matrix, 1e-12);
    assert_eq!(independence.rank, 2);
    assert_eq!(independence.dependent, vec![2]);
}

#[test]
fn a_well_constrained_system_reaches_its_target() {
    let mut state = vec![0.0, 0.0];
    let report = solve(&mut state, SolveOptions::default(), |state| {
        let residual = vec![state[0] - 1.0, state[1] - 2.0];
        let jacobian = DenseMatrix::from_rows(&[vec![1.0, 0.0], vec![0.0, 1.0]]);
        (residual, jacobian)
    });
    assert!((state[0] - 1.0).abs() < 1e-8);
    assert!((state[1] - 2.0).abs() < 1e-8);
    assert_eq!(report.dof, 0);
    assert_eq!(report.rank, 2);
    assert_eq!(report.status, ConstraintStatus::WellConstrained);
}

#[test]
fn an_unfixed_parameter_is_reported_as_free() {
    let mut state = vec![0.0, 0.0];
    let report = solve(&mut state, SolveOptions::default(), |state| {
        (
            vec![state[0] - 1.0],
            DenseMatrix::from_rows(&[vec![1.0, 0.0]]),
        )
    });
    assert_eq!(report.rank, 1);
    assert_eq!(report.dof, 1);
    assert_eq!(report.status, ConstraintStatus::UnderConstrained { dof: 1 });
}

#[test]
fn contradictory_constraints_are_inconsistent() {
    let mut state = vec![0.0];
    let report = solve(&mut state, SolveOptions::default(), |state| {
        (
            vec![state[0] - 1.0, state[0] - 2.0],
            DenseMatrix::from_rows(&[vec![1.0], vec![1.0]]),
        )
    });
    assert!(matches!(
        report.status,
        ConstraintStatus::Inconsistent { .. }
    ));
    assert_eq!(report.rank, 1);
    assert_eq!(report.dof, 0);
}

#[test]
fn repeated_constraints_are_reported_as_redundant() {
    let mut state = vec![0.0];
    let report = solve(&mut state, SolveOptions::default(), |state| {
        (
            vec![state[0] - 1.0, state[0] - 1.0],
            DenseMatrix::from_rows(&[vec![1.0], vec![1.0]]),
        )
    });
    assert_eq!(
        report.status,
        ConstraintStatus::OverConstrained {
            redundant_constraints: vec![1]
        }
    );
}

#[test]
fn a_rotation_increment_is_orthonormal() {
    let mut rotation = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    apply_rotation_increment(
        &mut rotation,
        Vector3::new(0.0, 0.0, std::f64::consts::FRAC_PI_2),
    );
    assert!((rotation[0][0]).abs() < 1e-12);
    assert!((rotation[0][1] + 1.0).abs() < 1e-12);
    let product = multiply_rotation(
        rotation,
        [
            [rotation[0][0], rotation[1][0], rotation[2][0]],
            [rotation[0][1], rotation[1][1], rotation[2][1]],
            [rotation[0][2], rotation[1][2], rotation[2][2]],
        ],
    );
    for (row, values) in product.iter().enumerate() {
        for (col, value) in values.iter().enumerate() {
            let expected = if row == col { 1.0 } else { 0.0 };
            assert!((*value - expected).abs() < 1e-12);
        }
    }
}

fn master_system() -> SketchSystem2 {
    let mut system = SketchSystem2::new();
    let p0 = system.add_point(0.0, 0.0).unwrap();
    let p1 = system.add_point(4.0, 0.0).unwrap();
    let p2 = system.add_point(0.0, 3.0).unwrap();
    let p3 = system.add_point(4.0, 3.0).unwrap();
    let p4 = system.add_point(2.0, 0.0).unwrap();
    let p5 = system.add_point(4.0, 2.0).unwrap();
    let p6 = system.add_point(4.0, 0.0).unwrap();
    let p7 = system.add_point(2.0, 0.0).unwrap();
    let p8 = system.add_point(-1.0, 2.0).unwrap();
    let p9 = system.add_point(1.0, 2.0).unwrap();
    let p10 = system.add_point(2.0, 2.0 * 3.0_f64.sqrt()).unwrap();

    let l0 = system.add_line(p0, p1).unwrap();
    let l1 = system.add_line(p2, p3).unwrap();
    let l2 = system.add_line(p0, p2).unwrap();
    let l3 = system.add_line(p0, p10).unwrap();

    let c0 = system.add_circle(2.0, 2.0, 2.0).unwrap();
    let c1 = system.add_circle(6.0, 2.0, 2.0).unwrap();

    system.fixed_point(p0, Point2::new(0.0, 0.0)).unwrap();
    system.coincident(p6, p1).unwrap();
    system.distance(p0, p1, 4.0).unwrap();
    system.horizontal(l0).unwrap();
    system.vertical(l2).unwrap();
    system.parallel(l0, l1).unwrap();
    system.perpendicular(l0, l2).unwrap();
    system.angle(l0, l3, std::f64::consts::FRAC_PI_3).unwrap();
    system.point_on_line(p4, l0).unwrap();
    system.point_on_circle(p5, c0).unwrap();
    system.tangent_line_circle(l0, c0).unwrap();
    system.tangent_circle_circle(c0, c1).unwrap();
    system.equal_length(l0, l1).unwrap();
    system.equal_radius(c0, c1).unwrap();
    system.midpoint(p7, l0).unwrap();
    system.symmetric(p8, p9, l2).unwrap();
    system
}

fn assert_jacobian_matches_finite_differences(system: &SketchSystem2) {
    let state = system.state();
    let analytic = system.evaluate_state(&state);
    let step = 1e-6;
    for column in 0..state.len() {
        let mut plus = state.clone();
        plus[column] += step;
        let mut minus = state.clone();
        minus[column] -= step;
        let plus_residuals = system.evaluate_state(&plus).residuals;
        let minus_residuals = system.evaluate_state(&minus).residuals;
        for row in 0..analytic.residuals.len() {
            let finite = (plus_residuals[row] - minus_residuals[row]) / (2.0 * step);
            let analytical = analytic.jacobian.get(row, column);
            assert!(
                (finite - analytical).abs() <= 1e-4 * (1.0 + finite.abs()),
                "row {row}, column {column}: analytical {analytical}, finite {finite}"
            );
        }
    }
}

#[test]
fn every_constraint_has_the_analytical_jacobian_it_claims() {
    let system = master_system();
    let state = system.state();
    let evaluation = system.evaluate_state(&state);
    assert_eq!(system.constraints.len(), 16);
    assert!(evaluation.residuals.iter().all(|value| value.abs() < 1e-12));
    assert_jacobian_matches_finite_differences(&system);
}

#[test]
fn a_rectangle_reports_translation_as_free() {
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

    let report = system.solve(&SolveOptions::default()).unwrap();
    assert_eq!(report.dof, 2);
    assert_eq!(report.status, ConstraintStatus::UnderConstrained { dof: 2 });
    assert!(report.residual <= 1e-11);

    system.fixed_point(p0, Point2::new(0.0, 0.0)).unwrap();
    let report = system.solve(&SolveOptions::default()).unwrap();
    assert_eq!(report.dof, 0);
    assert_eq!(report.status, ConstraintStatus::WellConstrained);
    assert!(report.residual <= 1e-11);
}

#[test]
fn a_triangle_with_fixed_base_converges() {
    let mut system = SketchSystem2::new();
    let a = system.add_point(0.0, 0.0).unwrap();
    let b = system.add_point(4.0, 0.0).unwrap();
    let c = system.add_point(2.0, 0.5).unwrap();
    system.fixed_point(a, Point2::new(0.0, 0.0)).unwrap();
    system.fixed_point(b, Point2::new(4.0, 0.0)).unwrap();
    system.distance(a, c, 3.0).unwrap();
    system.distance(b, c, 3.0).unwrap();

    let report = system.solve(&SolveOptions::default()).unwrap();
    assert!(report.residual <= 1e-11);
    assert!(report.iterations > 0);
    assert_eq!(report.dof, 0);
    assert_eq!(report.status, ConstraintStatus::WellConstrained);
    let apex = system.point(c).unwrap();
    assert!((apex.x - 2.0).abs() < 1e-8);
    assert!((apex.y - 5.0_f64.sqrt()).abs() < 1e-8);
}

#[test]
fn a_triangle_inscribed_circle_converges() {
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
    assert!(report.residual <= 1e-11, "residual was {}", report.residual);
    assert_eq!(report.dof, 0);
    assert_eq!(report.status, ConstraintStatus::WellConstrained);
    let circle = system.circle(circle).unwrap();
    assert!((circle.cx - 1.0).abs() < 1e-6);
    assert!((circle.cy - 1.0).abs() < 1e-6);
    assert!((circle.r - 1.0).abs() < 1e-6);
}

#[test]
fn a_tangent_line_and_circle_converges() {
    let mut system = SketchSystem2::new();
    let a = system.add_point(0.0, 0.0).unwrap();
    let b = system.add_point(4.0, 0.0).unwrap();
    let line = system.add_line(a, b).unwrap();
    let circle = system.add_circle(2.0, 1.0, 1.5).unwrap();
    system.fixed_point(a, Point2::new(0.0, 0.0)).unwrap();
    system.fixed_point(b, Point2::new(4.0, 0.0)).unwrap();
    system.tangent_line_circle(line, circle).unwrap();

    let report = system.solve(&SolveOptions::default()).unwrap();
    assert!(report.residual <= 1e-11, "residual was {}", report.residual);
    let circle = system.circle(circle).unwrap();
    assert!(circle.r > 0.0);
    assert!((circle.cy.abs() - circle.r).abs() < 1e-8);
}

#[test]
fn external_and_internal_circle_tangency_are_both_available() {
    let mut external = SketchSystem2::new();
    let a = external.add_circle(0.0, 0.0, 2.0).unwrap();
    let b = external.add_circle(4.0, 0.0, 2.0).unwrap();
    external.tangent_circle_circle(a, b).unwrap();
    let report = external.solve(&SolveOptions::default()).unwrap();
    assert!(report.residual <= 1e-11);

    let mut internal = SketchSystem2::new();
    let a = internal.add_circle(0.0, 0.0, 3.0).unwrap();
    let b = internal.add_circle(1.0, 0.0, 2.0).unwrap();
    internal.tangent_circle_circle(a, b).unwrap();
    let report = internal.solve(&SolveOptions::default()).unwrap();
    assert!(report.residual <= 1e-11);
}

#[test]
fn redundant_and_conflicting_constraints_name_their_indices() {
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
    let point = conflicting.add_point(0.0, 0.0).unwrap();
    conflicting
        .fixed_point(point, Point2::new(0.0, 0.0))
        .unwrap();
    conflicting
        .fixed_point(point, Point2::new(1.0, 0.0))
        .unwrap();
    let report = conflicting.solve(&SolveOptions::default()).unwrap();
    match report.status {
        ConstraintStatus::Inconsistent {
            residual,
            conflicting_constraints,
        } => {
            assert!(residual > 0.5);
            assert_eq!(conflicting_constraints, vec![0, 1]);
        }
        other => panic!("expected inconsistent, got {other:?}"),
    }
}

#[test]
fn sketch_inputs_are_validated() {
    let mut system = SketchSystem2::new();
    assert!(matches!(
        system.add_point(f64::NAN, 0.0),
        Err(ConstraintError::NonFinite { .. })
    ));
    assert!(matches!(
        system.add_circle(0.0, 0.0, 0.0),
        Err(ConstraintError::InvalidRadius { .. })
    ));
    assert!(matches!(
        system.add_circle(0.0, 0.0, -1.0),
        Err(ConstraintError::InvalidRadius { .. })
    ));
    let a = system.add_point(0.0, 0.0).unwrap();
    let b = system.add_point(1.0, 0.0).unwrap();
    assert!(matches!(
        system.add_line(a, 99),
        Err(ConstraintError::InvalidEntityId { id: 99 })
    ));
    assert!(matches!(
        system.distance(a, b, 0.0),
        Err(ConstraintError::InvalidLength { .. })
    ));
    assert!(matches!(
        system.fixed_point(a, Point2::new(f64::INFINITY, 0.0)),
        Err(ConstraintError::NonFinite { .. })
    ));
    assert!(matches!(
        system.point_on_circle(a, 7),
        Err(ConstraintError::InvalidEntityId { id: 7 })
    ));
}

#[test]
fn signed_jacobian_branches_are_analytical_too() {
    let mut tangent = SketchSystem2::new();
    let a = tangent.add_point(0.0, 0.0).unwrap();
    let b = tangent.add_point(4.0, 0.0).unwrap();
    let line = tangent.add_line(a, b).unwrap();
    let circle = tangent.add_circle(2.0, -1.0, 1.0).unwrap();
    tangent.tangent_line_circle(line, circle).unwrap();
    assert_jacobian_matches_finite_differences(&tangent);

    let mut internal = SketchSystem2::new();
    let first = internal.add_circle(0.0, 0.0, 3.0).unwrap();
    let second = internal.add_circle(1.0, 0.0, 2.0).unwrap();
    internal.tangent_circle_circle(first, second).unwrap();
    assert_jacobian_matches_finite_differences(&internal);

    let mut symmetric = SketchSystem2::new();
    let start = symmetric.add_point(-2.0, 0.0).unwrap();
    let end = symmetric.add_point(2.0, 0.0).unwrap();
    let line = symmetric.add_line(start, end).unwrap();
    let above = symmetric.add_point(-1.0, 2.0).unwrap();
    let below = symmetric.add_point(-1.0, -2.0).unwrap();
    symmetric.symmetric(above, below, line).unwrap();
    assert_jacobian_matches_finite_differences(&symmetric);

    let mut angle = SketchSystem2::new();
    let start = angle.add_point(0.0, 0.0).unwrap();
    let along = angle.add_point(4.0, 0.0).unwrap();
    let below = angle.add_point(2.0, -2.0 * 3.0_f64.sqrt()).unwrap();
    let base = angle.add_line(start, along).unwrap();
    let slanted = angle.add_line(start, below).unwrap();
    angle
        .angle(base, slanted, std::f64::consts::FRAC_PI_3)
        .unwrap();
    assert_jacobian_matches_finite_differences(&angle);
}

#[test]
fn a_four_bar_linkage_keeps_its_mobility() {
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
    assert!(report.residual <= 1e-11, "residual was {}", report.residual);
    assert_eq!(report.dof, 1);
    assert_eq!(report.status, ConstraintStatus::UnderConstrained { dof: 1 });
}

#[test]
fn a_symmetric_bracket_converges() {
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
    assert!(report.residual <= 1e-11, "residual was {}", report.residual);
    let left = system.point(left).unwrap();
    let right = system.point(right).unwrap();
    assert!((left.x + right.x).abs() < 1e-8);
    assert!((left.y - right.y).abs() < 1e-8);
}

#[test]
fn assembly_analytical_jacobians_match_tangent_space_finite_differences() {
    let mut system = AssemblySystem3::new();
    let first = system
        .add_body(Point3::new(0.1, 0.2, 0.3), [0.2, -0.1, 0.3])
        .unwrap();
    let second = system
        .add_body(Point3::new(2.0, 1.0, -0.5), [0.1, 0.2, -0.1])
        .unwrap();
    system
        .fixed_body(first, Point3::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.0])
        .unwrap();
    system
        .coincident_point(
            first,
            Point3::new(1.0, 0.2, 0.1),
            second,
            Point3::new(-1.0, 0.3, 0.4),
        )
        .unwrap();
    system
        .coaxial(
            first,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            second,
            Point3::new(-2.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        )
        .unwrap();
    system
        .coplanar(
            first,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            second,
            Point3::new(0.0, -1.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            0.5,
            None,
        )
        .unwrap();
    system
        .distance(
            first,
            Point3::new(0.0, 0.0, 0.0),
            second,
            Point3::new(0.0, 1.0, 0.0),
            2.0,
        )
        .unwrap();
    system
        .angle(
            first,
            Vector3::new(1.0, 0.0, 0.0),
            second,
            Vector3::new(0.0, 0.0, 1.0),
            0.7,
        )
        .unwrap();
    system
        .parallel_axis(
            first,
            Vector3::new(1.0, 0.0, 0.0),
            second,
            Vector3::new(0.0, 1.0, 0.0),
        )
        .unwrap();
    system
        .perpendicular_axis(
            first,
            Vector3::new(1.0, 0.0, 0.0),
            second,
            Vector3::new(0.0, 0.0, 1.0),
        )
        .unwrap();

    let state = AssemblyState {
        values: system.state(),
    };
    let analytic = system.evaluate_state(&state);
    let step = 1e-6;
    for column in 0..state.values.len() {
        let mut plus = state.clone();
        let mut minus = state.clone();
        let mut increment = vec![0.0; state.values.len()];
        increment[column] = step;
        plus.apply_increment(&increment);
        increment[column] = -step;
        minus.apply_increment(&increment);
        let plus_residuals = system.evaluate_state(&plus).residuals;
        let minus_residuals = system.evaluate_state(&minus).residuals;
        for row in 0..analytic.residuals.len() {
            let finite = (plus_residuals[row] - minus_residuals[row]) / (2.0 * step);
            let analytical = analytic.jacobian.get(row, column);
            assert!(
                (finite - analytical).abs() <= 1e-4 * (1.0 + finite.abs()),
                "row {row}, column {column}: analytical {analytical}, finite {finite}"
            );
        }
    }
}

#[test]
fn sketch_state_keeps_circle_radius_positive() {
    let mut state = SketchState {
        values: vec![0.0, 0.0, 0.0, 0.0, 1e-12],
        point_count: 1,
    };
    state.apply_increment(&[0.0, 0.0, 0.0, 0.0, -1e-3]);
    assert!(state.values[4] > 0.0);
    assert!(state.values[4].is_finite());
}

#[test]
fn rotation_vector_near_pi_keeps_the_axis_sign() {
    let angle = std::f64::consts::PI - 5e-7;
    let axis = Vector3::new(0.0, 0.0, -1.0);
    let matrix = rotation_increment(axis * angle);
    let vector = rotation_vector_from_matrix(matrix);
    let rebuilt = rotation_increment(Vector3::new(vector[0], vector[1], vector[2]));
    let mut largest = 0.0_f64;
    for (left_row, right_row) in matrix.iter().zip(&rebuilt) {
        for (left, right) in left_row.iter().zip(right_row) {
            largest = largest.max((left - right).abs());
        }
    }
    assert!(largest <= 1e-12, "matrix error was {largest}");
}

#[test]
fn errors_name_the_condition() {
    assert_eq!(
        ConstraintError::check_entity_id(3, 3),
        Err(ConstraintError::InvalidEntityId { id: 3 })
    );
    assert_eq!(
        ConstraintError::check_length(0.0),
        Err(ConstraintError::InvalidLength { value: 0.0 })
    );
    assert_eq!(
        ConstraintError::check_radius(-2.0),
        Err(ConstraintError::InvalidRadius { value: -2.0 })
    );
    assert!(matches!(
        ConstraintError::check_finite("distance", f64::NAN),
        Err(ConstraintError::NonFinite { .. })
    ));
    assert_eq!(ConstraintError::check_length(2.0), Ok(2.0));
}
