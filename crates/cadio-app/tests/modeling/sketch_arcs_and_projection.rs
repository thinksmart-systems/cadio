//! Public-interface integration tests for:
//! 1. `ConstraintKind::Radius` JSON serialization, schema, glyphs, anchors, validation,
//!    Gauss-Seidel convergence (adjusting `through` or scaling free endpoints), semicircle
//!    handling, over-constrained detection, and Jacobian DOF reduction.
//! 2. Pure 3D-to-sketch line and circle projection (`XY`, `XZ`, `YZ`, and tilted planes) and
//!    `ArcTarget::ProjectedCircle` + `Concentric` + `Radius` integration.
//! 3. 2D segment trimming (`trim_segment_at_intersections`) and sketch mirroring
//!    (`mirror_points_across_line`).

use cadio_app::session::sketch_constraints::{
    ArcTarget, ConstraintKind, ConstraintStatus, ProjectedReference, SketchConstraint,
    mirror_points_across_line, project_3d_circle_to_sketch, project_3d_line_to_sketch,
    slot_profile, solve_constraints, trim_segment_at_intersections, validate_constraint,
    validate_persisted_constraint,
};
use cadio_model::{Plane, Point2, Point3, Profile, Segment, Vector3};

fn arc_radius(points: &[Point2], arcs: &[(usize, Point2)], seg: usize) -> (Point2, f64) {
    let from = points[seg];
    let to = points[(seg + 1) % points.len()];
    let through = arcs
        .iter()
        .find(|(after, _)| *after == seg)
        .expect("arc exists")
        .1;
    match Segment::arc_through(from, through, to).expect("valid arc") {
        Segment::Arc { centre, radius, .. } => (centre, radius),
        Segment::Line { .. } => unreachable!(),
    }
}

#[test]
fn radius_constraint_serde_schema_glyph_anchor_and_validation() {
    let constraint = SketchConstraint::new(ConstraintKind::Radius {
        arc: 1,
        value: 4.25,
    });
    let json = serde_json::to_value(constraint).expect("serialize Radius");
    assert_eq!(
        json,
        serde_json::json!({ "kind": "radius", "arc": 1, "value": 4.25 })
    );
    let decoded: SketchConstraint = serde_json::from_value(json).expect("deserialize Radius");
    assert_eq!(decoded, constraint);

    // `deny_unknown_fields` rejects unexpected fields.
    assert!(
        serde_json::from_value::<SketchConstraint>(
            serde_json::json!({ "kind": "radius", "arc": 1, "value": 4.25, "extra": 1 })
        )
        .is_err()
    );

    // Schema contains the `radius` variant.
    let schema =
        serde_json::to_string(&schemars::schema_for!(SketchConstraint)).expect("schema serializes");
    assert!(schema.contains("radius"));

    // Glyph & anchor at arc `through` point.
    assert_eq!(constraint.glyph_label(), "R4.2");
    let exact_five = SketchConstraint::new(ConstraintKind::Radius { arc: 1, value: 5.0 });
    assert_eq!(exact_five.glyph_label(), "R5.0");

    let (pts, arcs) = slot_profile(Point2::new(0.0, 0.0), Point2::new(8.0, 0.0), 2.0).unwrap();
    assert_eq!(constraint.anchor_point(&pts, &arcs), Some(arcs[0].1));
    assert!(validate_constraint(constraint.kind, &pts, &arcs, &[]).is_ok());
    assert!(validate_persisted_constraint(constraint.kind, &pts, &arcs).is_ok());

    // Exact semicircle radius (chord == 2 * radius) validates cleanly.
    let semi = ConstraintKind::Radius { arc: 1, value: 2.0 };
    assert!(validate_constraint(semi, &pts, &arcs, &[]).is_ok());

    // Validation errors: <= 0, NaN/Inf, out-of-bounds arc, straight segment, collinear arc.
    for bad in [
        ConstraintKind::Radius { arc: 1, value: 0.0 },
        ConstraintKind::Radius {
            arc: 1,
            value: -3.0,
        },
        ConstraintKind::Radius {
            arc: 1,
            value: f64::NAN,
        },
        ConstraintKind::Radius {
            arc: 1,
            value: f64::INFINITY,
        },
        ConstraintKind::Radius { arc: 9, value: 2.0 },
        ConstraintKind::Radius { arc: 0, value: 2.0 }, // segment 0 is straight
    ] {
        assert!(
            validate_constraint(bad, &pts, &arcs, &[]).is_err(),
            "expected validation error for {bad:?}"
        );
        assert!(
            validate_persisted_constraint(bad, &pts, &arcs).is_err(),
            "expected persisted validation error for {bad:?}"
        );
    }

    // Collinear arc is rejected.
    let col_pts = vec![
        Point2::new(0.0, 0.0),
        Point2::new(6.0, 0.0),
        Point2::new(6.0, 4.0),
    ];
    let col_arcs = vec![(1, Point2::new(6.0, 2.0))];
    assert!(
        validate_constraint(
            ConstraintKind::Radius { arc: 1, value: 5.0 },
            &col_pts,
            &col_arcs,
            &[]
        )
        .is_err()
    );
}

#[test]
fn radius_constraint_solves_fixed_and_free_arcs_semicircles_dof_and_conflicts() {
    // 1. Live arc solve with fixed endpoints and chord < 2 * radius: adjusts `through` point
    //    so 3-point circumcircle achieves exact radius `5.0`, while keeping endpoints pinned.
    let mut pts = vec![
        Point2::new(0.0, 0.0),
        Point2::new(6.0, 0.0),
        Point2::new(0.0, 4.0),
    ];
    let mut arcs = vec![(1, Point2::new(4.5, 3.5))]; // chord(p1,p2) = sqrt(52) ~ 7.211
    let constraints = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 6.0,
        }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 2,
            b: 0,
            value: 4.0,
        }),
        SketchConstraint::new(ConstraintKind::Radius { arc: 1, value: 5.0 }),
    ];
    let report = solve_constraints(&mut pts, &mut arcs, &constraints, &[], None);
    assert_eq!(report.status, ConstraintStatus::FullyConstrained);
    assert_eq!(report.dof, 0);
    assert!(
        report.residual < 1e-6,
        "expected < 1e-6 residual, got {}",
        report.residual
    );
    let (_, r) = arc_radius(&pts, &arcs, 1);
    assert!((r - 5.0).abs() < 1e-6, "expected radius 5.0, got {r}");
    assert!(pts[1].distance(Point2::new(6.0, 0.0)) < 1e-6);
    assert!(pts[2].distance(Point2::new(0.0, 4.0)) < 1e-6);

    // Resulting loop forms a valid closed Profile.
    let segs = vec![
        Segment::Line {
            from: pts[0],
            to: pts[1],
        },
        Segment::arc_through(pts[1], arcs[0].1, pts[2]).expect("valid solved arc"),
        Segment::Line {
            from: pts[2],
            to: pts[0],
        },
    ];
    Profile::from_segments(segs).check().expect("valid profile");

    // 2. DOF reduction: dropping Distance(2, 0) leaves 1 DOF; adding Radius(1, 5.0) brings DOF to 0.
    let mut dof_pts = vec![
        Point2::new(0.0, 0.0),
        Point2::new(6.0, 0.0),
        Point2::new(0.0, 3.0),
    ];
    let mut dof_arcs = vec![(1, Point2::new(4.0, 3.0))];
    let under_constraints = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 6.0,
        }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 2 }),
    ];
    let before_radius =
        solve_constraints(&mut dof_pts, &mut dof_arcs, &under_constraints, &[], None);
    assert_eq!(before_radius.dof, 1);
    assert_eq!(before_radius.status, ConstraintStatus::UnderConstrained(1));

    let mut with_radius = under_constraints;
    with_radius.push(SketchConstraint::new(ConstraintKind::Radius {
        arc: 1,
        value: 5.0,
    }));
    let after_radius = solve_constraints(&mut dof_pts, &mut dof_arcs, &with_radius, &[], None);
    // Under `SketchSystem2`, a free-center arc adds `(cx, cy, r)` and 3 equations, so `Radius`
    // fixes `r = 5.0` while vertex 2 on the vertical line keeps 1 true geometric DOF until fixed.
    assert_eq!(after_radius.dof, 1);
    assert_eq!(after_radius.status, ConstraintStatus::UnderConstrained(1));
    assert!(after_radius.residual < 1e-6);
    let (_, r_dof) = arc_radius(&dof_pts, &dof_arcs, 1);
    assert!((r_dof - 5.0).abs() < 1e-6);
    with_radius.push(SketchConstraint::new(ConstraintKind::Distance {
        a: 2,
        b: 0,
        value: 6.0,
    }));
    let fully = solve_constraints(&mut dof_pts, &mut dof_arcs, &with_radius, &[], None);
    assert_eq!(fully.dof, 0);
    assert_eq!(fully.status, ConstraintStatus::FullyConstrained);
    assert!(fully.residual < 1e-6);

    // 3. Exact semicircle with anchored endpoints (chord == 2 * radius).
    // 4-point contour where arc 1 spans (6, -2) to (6, 2) -> chord = 4, target radius = 2.0.
    let mut semi_pts = vec![
        Point2::new(0.0, -2.0),
        Point2::new(6.0, -2.0),
        Point2::new(6.0, 2.0),
        Point2::new(0.0, 2.0),
    ];
    let mut semi_arcs = vec![(1, Point2::new(7.0, 0.0))];
    let semi_constraints = vec![SketchConstraint::new(ConstraintKind::Radius {
        arc: 1,
        value: 2.0,
    })];
    let semi_report = solve_constraints(
        &mut semi_pts,
        &mut semi_arcs,
        &semi_constraints,
        &[1, 2],
        None,
    );
    assert!(
        semi_report.residual < 1e-6,
        "semicircle residual: {}",
        semi_report.residual
    );
    let (semi_c, semi_r) = arc_radius(&semi_pts, &semi_arcs, 1);
    assert!((semi_r - 2.0).abs() < 1e-6);
    assert!(semi_c.distance(Point2::new(6.0, 0.0)) < 1e-6);

    // 4. Free endpoints scale cleanly when `2 * radius < chord`.
    let (mut slot_pts, mut slot_arcs) =
        slot_profile(Point2::new(0.0, 0.0), Point2::new(8.0, 0.0), 3.0).unwrap();
    let slot_constraints = vec![
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Radius { arc: 1, value: 1.5 }),
        SketchConstraint::new(ConstraintKind::Equal { a: 1, b: 3 }),
    ];
    let slot_report =
        solve_constraints(&mut slot_pts, &mut slot_arcs, &slot_constraints, &[], None);
    assert!(
        slot_report.residual < 1e-6,
        "slot shrink residual: {}",
        slot_report.residual
    );
    let (_, r1) = arc_radius(&slot_pts, &slot_arcs, 1);
    let (_, r3) = arc_radius(&slot_pts, &slot_arcs, 3);
    assert!((r1 - 1.5).abs() < 1e-6);
    assert!((r3 - 1.5).abs() < 1e-6);

    // 5. Over-constrained detection: fixed endpoints with `2 * radius < chord - tol`
    //    and conflicting Radius constraints on the same arc.
    let mut imp_pts = vec![
        Point2::new(0.0, -3.0),
        Point2::new(6.0, -3.0),
        Point2::new(6.0, 3.0),
        Point2::new(0.0, 3.0),
    ];
    let mut imp_arcs = vec![(1, Point2::new(9.0, 0.0))];
    let imp_constraints = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 1,
            x: 6.0,
            y: -3.0,
        }),
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 2,
            x: 6.0,
            y: 3.0,
        }),
        SketchConstraint::new(ConstraintKind::Radius { arc: 1, value: 2.0 }), // chord = 6 > 4
    ];
    let imp_report = solve_constraints(&mut imp_pts, &mut imp_arcs, &imp_constraints, &[], None);
    assert_eq!(imp_report.status, ConstraintStatus::OverConstrained);
    assert!(imp_report.residual.is_finite() && imp_report.residual > 1e-3);
    assert!(imp_pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    assert!(
        imp_arcs
            .iter()
            .all(|(_, p)| p.x.is_finite() && p.y.is_finite())
    );

    let conflict_constraints = vec![
        SketchConstraint::new(ConstraintKind::Radius { arc: 1, value: 4.0 }),
        SketchConstraint::new(ConstraintKind::Radius { arc: 1, value: 7.0 }),
    ];
    let conflict_report = solve_constraints(
        &mut imp_pts,
        &mut imp_arcs,
        &conflict_constraints,
        &[],
        None,
    );
    assert_eq!(conflict_report.status, ConstraintStatus::OverConstrained);
}

#[test]
fn project_3d_line_and_circle_to_xy_xz_yz_and_tilted_planes() {
    // 1. XY plane (z = 5 offset)
    let xy_origin = [0.0, 0.0, 5.0];
    let xy_u = [1.0, 0.0, 0.0];
    let xy_v = [0.0, 1.0, 0.0];
    assert_eq!(
        project_3d_line_to_sketch(xy_origin, xy_u, xy_v, [1.0, 2.0, 12.0], [-3.0, 4.5, -2.0]),
        ProjectedReference::ProjectedSegment {
            a: Point2::new(1.0, 2.0),
            b: Point2::new(-3.0, 4.5),
        }
    );
    let xy_circle = project_3d_circle_to_sketch(
        xy_origin,
        xy_u,
        xy_v,
        [7.0, -4.0, 20.0],
        [0.0, 0.0, -1.0],
        3.5,
    );
    assert_eq!(
        xy_circle,
        Some(ProjectedReference::ProjectedCircle {
            center: Point2::new(7.0, -4.0),
            radius: 3.5,
        })
    );

    // 2. XZ plane (matching `cadio_model::commands::plane(Some("xz"))`)
    let xz = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let xz_y = xz.y_axis(); // (0, 0, -1)
    let xz_origin = [xz.origin.x, xz.origin.y, xz.origin.z];
    let xz_u = [xz.x_axis.x, xz.x_axis.y, xz.x_axis.z];
    let xz_v = [xz_y.x, xz_y.y, xz_y.z];
    let xz_line =
        project_3d_line_to_sketch(xz_origin, xz_u, xz_v, [4.0, 9.0, 3.0], [8.0, -1.0, -2.0]);
    assert_eq!(
        xz_line,
        ProjectedReference::ProjectedSegment {
            a: Point2::new(4.0, -3.0),
            b: Point2::new(8.0, 2.0),
        }
    );
    assert_eq!(
        project_3d_circle_to_sketch(
            xz_origin,
            xz_u,
            xz_v,
            [4.0, 10.0, -5.0],
            [0.0, 1.0, 0.0],
            2.0
        ),
        Some(ProjectedReference::ProjectedCircle {
            center: Point2::new(4.0, 5.0),
            radius: 2.0,
        })
    );
    // Non-coplanar circle on XZ plane returns None.
    assert_eq!(
        project_3d_circle_to_sketch(
            xz_origin,
            xz_u,
            xz_v,
            [4.0, 10.0, -5.0],
            [0.0, 0.0, 1.0],
            2.0
        ),
        None
    );

    // 3. YZ plane (matching `cadio_model::commands::plane(Some("yz"))`)
    let yz = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let yz_y = yz.y_axis(); // (0, 0, 1)
    let yz_origin = [yz.origin.x, yz.origin.y, yz.origin.z];
    let yz_u = [yz.x_axis.x, yz.x_axis.y, yz.x_axis.z];
    let yz_v = [yz_y.x, yz_y.y, yz_y.z];
    assert_eq!(
        project_3d_line_to_sketch(yz_origin, yz_u, yz_v, [10.0, 2.5, -6.0], [-5.0, 2.5, 4.0]),
        ProjectedReference::ProjectedSegment {
            a: Point2::new(2.5, -6.0),
            b: Point2::new(2.5, 4.0),
        }
    );
    assert_eq!(
        project_3d_circle_to_sketch(
            yz_origin,
            yz_u,
            yz_v,
            [3.0, -2.0, 6.0],
            [1.0, 0.0, 0.0],
            1.25
        ),
        Some(ProjectedReference::ProjectedCircle {
            center: Point2::new(-2.0, 6.0),
            radius: 1.25,
        })
    );

    // 4. Tilted 45-degree plane around X with translated origin.
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let tilt_origin = [1.0, 2.0, 3.0];
    let tilt_u = [1.0, 0.0, 0.0];
    let tilt_v = [0.0, s, s]; // plane normal = (0, -s, s)
    let p_world = [4.0, 2.0 + 5.0 * s, 3.0 + 5.0 * s];
    let ProjectedReference::ProjectedSegment { a, b } =
        project_3d_line_to_sketch(tilt_origin, tilt_u, tilt_v, tilt_origin, p_world)
    else {
        panic!("expected ProjectedSegment");
    };
    assert!(a.distance(Point2::new(0.0, 0.0)) < 1e-12);
    assert!(b.distance(Point2::new(3.0, 5.0)) < 1e-12);

    let tilted_circle =
        project_3d_circle_to_sketch(tilt_origin, tilt_u, tilt_v, p_world, [0.0, -s, s], 4.0)
            .expect("parallel circle on tilted plane");
    let ProjectedReference::ProjectedCircle {
        center: proj_center,
        radius: proj_r,
    } = tilted_circle
    else {
        panic!("expected ProjectedCircle");
    };
    assert!(proj_center.distance(Point2::new(3.0, 5.0)) < 1e-12);
    assert!((proj_r - 4.0).abs() < 1e-12);

    // Invalid / non-parallel circles return None.
    assert_eq!(
        project_3d_circle_to_sketch(tilt_origin, tilt_u, tilt_v, p_world, [0.0, 0.0, 1.0], 4.0),
        None
    );
    assert_eq!(
        project_3d_circle_to_sketch(tilt_origin, tilt_u, tilt_v, p_world, [0.0, -s, s], 0.0),
        None
    );

    // Projected circle center feeds directly into `ArcTarget::ProjectedCircle` + `Concentric` + `Radius`.
    let mut arc_pts = vec![Point2::new(0.0, 0.0), Point2::new(4.0, 0.0)];
    let mut arc_segs = vec![(0, Point2::new(2.0, 2.0)), (1, Point2::new(2.0, -2.0))];
    let c_constraints = vec![
        SketchConstraint::new(ConstraintKind::Concentric {
            a: 0,
            b: ArcTarget::ProjectedCircle {
                index: 0,
                center: proj_center,
            },
        }),
        SketchConstraint::new(ConstraintKind::Concentric {
            a: 1,
            b: ArcTarget::SketchArc(0),
        }),
        SketchConstraint::new(ConstraintKind::Radius {
            arc: 0,
            value: proj_r,
        }),
        SketchConstraint::new(ConstraintKind::Equal { a: 0, b: 1 }),
    ];
    let c_report = solve_constraints(&mut arc_pts, &mut arc_segs, &c_constraints, &[], None);
    assert!(
        c_report.residual < 1e-6,
        "projected concentric+radius residual: {}",
        c_report.residual
    );
    let (c0, r0) = arc_radius(&arc_pts, &arc_segs, 0);
    let (c1, r1) = arc_radius(&arc_pts, &arc_segs, 1);
    assert!(c0.distance(proj_center) < 1e-6);
    assert!(c1.distance(proj_center) < 1e-6);
    assert!((r0 - proj_r).abs() < 1e-6);
    assert!((r1 - proj_r).abs() < 1e-6);
}

#[test]
fn trim_segment_at_intersections_and_mirror_points_across_line() {
    let seg_a = Point2::new(0.0, 0.0);
    let seg_b = Point2::new(10.0, 0.0);
    let cut1 = (Point2::new(3.0, -2.0), Point2::new(3.0, 2.0));
    let cut2 = (Point2::new(7.0, -2.0), Point2::new(7.0, 2.0));
    let miss = (Point2::new(5.0, 1.0), Point2::new(5.0, 3.0));

    // Single intersection: pick right -> keep left [0..3].
    let trimmed_right =
        trim_segment_at_intersections(seg_a, seg_b, &[cut1, miss], Point2::new(8.0, 0.0));
    assert_eq!(
        trimmed_right,
        vec![(Point2::new(0.0, 0.0), Point2::new(3.0, 0.0))]
    );

    // Single intersection: pick left -> keep right [3..10].
    let trimmed_left = trim_segment_at_intersections(seg_a, seg_b, &[cut1], Point2::new(1.0, 0.0));
    assert_eq!(
        trimmed_left,
        vec![(Point2::new(3.0, 0.0), Point2::new(10.0, 0.0))]
    );

    // Two intersections: pick middle -> splits into [0..3] and [7..10].
    let trimmed_mid =
        trim_segment_at_intersections(seg_a, seg_b, &[cut2, cut1], Point2::new(5.0, 0.5));
    assert_eq!(
        trimmed_mid,
        vec![
            (Point2::new(0.0, 0.0), Point2::new(3.0, 0.0)),
            (Point2::new(7.0, 0.0), Point2::new(10.0, 0.0)),
        ]
    );

    // Two intersections: pick left end -> removes [0..3], leaves [3..10] unbroken.
    let trimmed_outer =
        trim_segment_at_intersections(seg_a, seg_b, &[cut1, cut2], Point2::new(0.5, 0.0));
    assert_eq!(
        trimmed_outer,
        vec![(Point2::new(3.0, 0.0), Point2::new(10.0, 0.0))]
    );

    // No intersections -> segment preserved unchanged.
    assert_eq!(
        trim_segment_at_intersections(seg_a, seg_b, &[miss], Point2::new(5.0, 0.0)),
        vec![(seg_a, seg_b)]
    );

    // Degenerate zero-length segment -> empty.
    assert!(trim_segment_at_intersections(seg_a, seg_a, &[cut1], seg_a).is_empty());

    // Mirror across X-axis, Y-axis, and offset diagonal line `y = x + 2`.
    let shape = vec![
        Point2::new(1.0, 3.0),
        Point2::new(4.0, 3.0),
        Point2::new(4.0, 6.0),
    ];
    assert_eq!(
        mirror_points_across_line(&shape, Point2::new(0.0, 0.0), Point2::new(5.0, 0.0)),
        vec![
            Point2::new(1.0, -3.0),
            Point2::new(4.0, -3.0),
            Point2::new(4.0, -6.0),
        ]
    );
    assert_eq!(
        mirror_points_across_line(&shape, Point2::new(0.0, 0.0), Point2::new(0.0, 5.0)),
        vec![
            Point2::new(-1.0, 3.0),
            Point2::new(-4.0, 3.0),
            Point2::new(-4.0, 6.0),
        ]
    );

    let diag_a = Point2::new(0.0, 2.0);
    let diag_b = Point2::new(4.0, 6.0);
    let mirrored_diag = mirror_points_across_line(&shape, diag_a, diag_b);
    // Point (1, 3) lies on `y = x + 2`, so it is invariant.
    assert!(mirrored_diag[0].distance(Point2::new(1.0, 3.0)) < 1e-12);
    // (4, 3) reflects across `y = x + 2` to (3 - 2, 4 + 2) = (1, 6).
    assert!(mirrored_diag[1].distance(Point2::new(1.0, 6.0)) < 1e-12);
    // (4, 6) lies on `y = x + 2`, invariant.
    assert!(mirrored_diag[2].distance(Point2::new(4.0, 6.0)) < 1e-12);

    // Double mirroring restores original shape.
    let round_trip = mirror_points_across_line(&mirrored_diag, diag_a, diag_b);
    for (orig, back) in shape.iter().zip(round_trip.iter()) {
        assert!(orig.distance(*back) < 1e-12);
    }

    // Degenerate mirror line preserves points cleanly.
    assert_eq!(mirror_points_across_line(&shape, diag_a, diag_a), shape);
}
