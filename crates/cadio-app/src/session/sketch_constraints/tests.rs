use super::project::all_finite;
use super::*;

fn profile_from(points: &[Point2], arcs: &[(usize, Point2)]) -> Profile {
    let segments = segments_from_loop(points, arcs).expect("valid loop segments");
    let profile = Profile::from_segments(segments);
    profile.check().expect("profile passes check()");
    profile
}

fn circle_fixture(center: Point2, radius: f64) -> (Vec<Point2>, Vec<(usize, Point2)>) {
    let d = radius * std::f64::consts::FRAC_1_SQRT_2;
    let pts = vec![
        Point2::new(center.x + d, center.y + d),
        Point2::new(center.x - d, center.y - d),
    ];
    let arcs = vec![
        (0, Point2::new(center.x - d, center.y + d)),
        (1, Point2::new(center.x + d, center.y - d)),
    ];
    (pts, arcs)
}

#[test]
fn center_rect_points_builds_ccw_and_rejects_degenerate() {
    let pts = center_rect_points(Point2::new(3.0, -2.0), 4.0, 2.5).expect("valid center rect");
    assert_eq!(pts.len(), 4);
    assert_eq!(pts[0], Point2::new(-1.0, -4.5));
    assert_eq!(pts[1], Point2::new(7.0, -4.5));
    assert_eq!(pts[2], Point2::new(7.0, 0.5));
    assert_eq!(pts[3], Point2::new(-1.0, 0.5));
    let profile = profile_from(&pts, &[]);
    assert!((profile.area() - 40.0).abs() < 1e-9);

    assert!(center_rect_points(Point2::new(0.0, 0.0), 0.049, 1.0).is_err());
    assert!(center_rect_points(Point2::new(0.0, 0.0), 1.0, 0.049).is_err());
    assert!(center_rect_points(Point2::new(f64::NAN, 0.0), 1.0, 1.0).is_err());
    assert!(center_rect_points(Point2::new(0.0, 0.0), f64::INFINITY, 1.0).is_err());
}

#[test]
fn slot_profile_matches_model_topology_and_checks() {
    let (pts, arcs) =
        slot_profile(Point2::new(-4.0, 0.0), Point2::new(4.0, 0.0), 2.0).expect("valid slot");
    assert_eq!(pts.len(), 4);
    assert_eq!(arcs.len(), 2);
    let profile = profile_from(&pts, &arcs);
    let expected_area = 8.0 * 4.0 + std::f64::consts::PI * 4.0;
    assert!((profile.area() - expected_area).abs() < 1e-9);

    // Tilted slot also passes Profile::check() cleanly.
    let (t_pts, t_arcs) = slot_profile(Point2::new(-3.0, 1.0), Point2::new(5.0, 7.0), 1.5)
        .expect("valid tilted slot");
    let t_profile = profile_from(&t_pts, &t_arcs);
    let expected_tilted = 10.0 * 3.0 + std::f64::consts::PI * 2.25;
    assert!((t_profile.area() - expected_tilted).abs() < 1e-9);

    assert!(slot_profile(Point2::new(0.0, 0.0), Point2::new(0.01, 0.0), 1.0).is_err());
    assert!(slot_profile(Point2::new(0.0, 0.0), Point2::new(5.0, 0.0), 0.04).is_err());
    assert!(slot_profile(Point2::new(f64::NAN, 0.0), Point2::new(5.0, 0.0), 1.0).is_err());
}

#[test]
fn offset_profile_loop_handles_rect_circle_slot_and_collapsing_controls() {
    // 1. Rectangle outward and inward
    let rect = center_rect_points(Point2::new(2.0, -1.0), 4.0, 3.0).unwrap();
    let (out_pts, out_arcs) = offset_profile_loop(&rect, &[], 1.5).expect("rect outward");
    assert!(out_arcs.is_empty());
    let out_prof = profile_from(&out_pts, &out_arcs);
    assert!((out_prof.area() - 11.0 * 9.0).abs() < 1e-9);

    let (in_pts, in_arcs) = offset_profile_loop(&rect, &[], -1.0).expect("rect inward");
    let in_prof = profile_from(&in_pts, &in_arcs);
    assert!((in_prof.area() - 6.0 * 4.0).abs() < 1e-9);

    // Collapse / double-inversion negative controls on rectangle
    assert!(offset_profile_loop(&rect, &[], -3.0).is_err());
    assert!(offset_profile_loop(&rect, &[], -4.5).is_err());

    // 2. Circle outward and inward
    let (c_pts, c_arcs) = circle_fixture(Point2::new(3.0, -2.0), 4.5);
    let (c_out_pts, c_out_arcs) =
        offset_profile_loop(&c_pts, &c_arcs, 1.5).expect("circle outward");
    let c_out_prof = profile_from(&c_out_pts, &c_out_arcs);
    assert!((c_out_prof.area() - std::f64::consts::PI * 36.0).abs() < 1e-9);

    let (c_in_pts, c_in_arcs) = offset_profile_loop(&c_pts, &c_arcs, -4.0).expect("circle inward");
    let c_in_prof = profile_from(&c_in_pts, &c_in_arcs);
    assert!((c_in_prof.area() - std::f64::consts::PI * 0.25).abs() < 1e-9);

    // Collapsing circle radius (< 0.05) refuses cleanly
    assert!(offset_profile_loop(&c_pts, &c_arcs, -4.46).is_err());
    assert!(offset_profile_loop(&c_pts, &c_arcs, -5.0).is_err());

    // 3. Slot outward and inward
    let (s_pts, s_arcs) = slot_profile(Point2::new(-3.0, 1.0), Point2::new(5.0, 7.0), 2.0).unwrap();
    let (s_out_pts, s_out_arcs) = offset_profile_loop(&s_pts, &s_arcs, 1.0).expect("slot outward");
    let s_out_prof = profile_from(&s_out_pts, &s_out_arcs);
    let expected_s_out = 10.0 * 6.0 + std::f64::consts::PI * 9.0;
    assert!((s_out_prof.area() - expected_s_out).abs() < 1e-9);

    let (s_in_pts, s_in_arcs) = offset_profile_loop(&s_pts, &s_arcs, -1.5).expect("slot inward");
    let s_in_prof = profile_from(&s_in_pts, &s_in_arcs);
    let expected_s_in = 10.0 * 1.0 + std::f64::consts::PI * 0.25;
    assert!((s_in_prof.area() - expected_s_in).abs() < 1e-9);

    // Collapsing slot radius (< 0.05) refuses cleanly
    assert!(offset_profile_loop(&s_pts, &s_arcs, -1.96).is_err());

    // Zero / non-finite / unclosed negative controls
    assert!(offset_profile_loop(&rect, &[], 0.0).is_err());
    assert!(offset_profile_loop(&rect, &[], f64::NAN).is_err());
    assert!(offset_profile_loop(&rect[..2], &[], 1.0).is_err());
}

#[test]
fn offset_profile_loop_refuses_self_crossing_non_convex_inward_offset() {
    // L-shape with arm width 2.0: inward offset of -1.5 overlaps and self-crosses.
    let l_shape = vec![
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 0.0),
        Point2::new(10.0, 2.0),
        Point2::new(2.0, 2.0),
        Point2::new(2.0, 10.0),
        Point2::new(0.0, 10.0),
    ];
    assert!(offset_profile_loop(&l_shape, &[], -1.5).is_err());
    let (out_pts, _) = offset_profile_loop(&l_shape, &[], 1.0).expect("L outward");
    profile_from(&out_pts, &[]);
}

#[test]
fn horizontal_vertical_equal_distance_and_concentric_converge() {
    // 1. Horizontal + Vertical + Distance on a skew quad -> rectangle
    let mut pts = vec![
        Point2::new(0.0, 0.0),
        Point2::new(7.0, 2.0),
        Point2::new(9.0, 6.0),
        Point2::new(-1.0, 4.0),
    ];
    let mut arcs = Vec::new();
    let constraints = vec![
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 10.0,
        }),
        SketchConstraint::new(ConstraintKind::Equal { a: 0, b: 1 }),
    ];
    let report = solve_constraints(&mut pts, &mut arcs, &constraints, &[0], None);
    assert!(
        report.residual < 1e-6,
        "expected < 1e-6 residual, got {}",
        report.residual
    );
    assert!((pts[0].distance(pts[1]) - 10.0).abs() < 1e-6);
    assert!((pts[1].distance(pts[2]) - 10.0).abs() < 1e-6);
    assert!((pts[0].y - pts[1].y).abs() < 1e-6);
    assert!((pts[1].x - pts[2].x).abs() < 1e-6);

    // 2. Concentric (SketchArc + ProjectedCircle) + Equal arc radii
    let (mut c_pts, mut c_arcs) = circle_fixture(Point2::new(0.0, 0.0), 2.5);
    let proj_center = Point2::new(5.0, -3.0);
    let c_constraints = vec![SketchConstraint::new(ConstraintKind::Concentric {
        a: 0,
        b: ArcTarget::ProjectedCircle {
            index: 0,
            center: proj_center,
        },
    })];
    let c_report = solve_constraints(&mut c_pts, &mut c_arcs, &c_constraints, &[], None);
    assert!(c_report.residual < 1e-6);
    let (c0, r0) = arc_circle(0, &c_pts, &c_arcs).unwrap();
    let (c1, r1) = arc_circle(1, &c_pts, &c_arcs).unwrap();
    assert!(c0.distance(proj_center) < 1e-6);
    assert!(c1.distance(proj_center) < 1e-6);
    assert!((r0 - 2.5).abs() < 1e-6);
    assert!((r1 - 2.5).abs() < 1e-6);

    // 3. Concentric + Equal between two slot arc ends (segments 1 and 3)
    let (mut s_pts, mut s_arcs) =
        slot_profile(Point2::new(0.0, 0.0), Point2::new(8.0, 0.0), 1.5).unwrap();
    // Perturb arc 3 radius/center slightly
    s_pts[3].y += 1.0;
    s_pts[0].y -= 1.0;
    s_arcs[1].1.x -= 1.0;
    let s_constraints = vec![
        SketchConstraint::new(ConstraintKind::Concentric {
            a: 1,
            b: ArcTarget::SketchArc(3),
        }),
        SketchConstraint::new(ConstraintKind::Equal { a: 1, b: 3 }),
    ];
    let s_report = solve_constraints(&mut s_pts, &mut s_arcs, &s_constraints, &[], None);
    assert!(s_report.residual < 1e-6);
    let (ca, ra) = arc_circle(1, &s_pts, &s_arcs).unwrap();
    let (cb, rb) = arc_circle(3, &s_pts, &s_arcs).unwrap();
    assert!(ca.distance(cb) < 1e-6);
    assert!((ra - rb).abs() < 1e-6);
}

#[test]
fn conflicting_constraints_report_over_constrained_with_finite_coords() {
    let mut pts = vec![Point2::new(0.0, 0.0), Point2::new(6.0, 2.0)];
    let mut arcs = Vec::new();
    let constraints = vec![
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 10.0,
        }),
    ];
    let report = solve_constraints(&mut pts, &mut arcs, &constraints, &[0], None);
    assert_eq!(report.status, ConstraintStatus::Inconsistent);
    assert!(report.residual > 1e-3);
    assert!(all_finite(&pts, &arcs));
    assert!(report.residual.is_finite());
}

#[test]
fn anchored_hv_distance_rectangle_has_zero_dof_and_is_fully_constrained() {
    let mut pts = center_rect_points(Point2::new(5.0, 3.0), 5.0, 3.0).unwrap();
    let mut arcs = Vec::new();
    let constraints = vec![
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 10.0,
        }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 1,
            b: 2,
            value: 6.0,
        }),
    ];
    let report = solve_constraints(&mut pts, &mut arcs, &constraints, &[0], None);
    assert_eq!(report.dof, 0);
    assert_eq!(report.status, ConstraintStatus::FullyConstrained);
    assert!(report.residual < 1e-6);

    // Dropping one Distance leaves 1 DOF (UnderConstrained(1)).
    let partial = solve_constraints(&mut pts, &mut arcs, &constraints[..5], &[0], None);
    assert_eq!(partial.dof, 1);
    assert_eq!(partial.status, ConstraintStatus::UnderConstrained(1));
}

#[test]
fn validation_glyphs_and_anchors_cover_valid_and_invalid_inputs() {
    let (s_pts, s_arcs) = slot_profile(Point2::new(0.0, 0.0), Point2::new(6.0, 0.0), 2.0).unwrap();
    let proj = vec![Point2::new(10.0, 10.0)];

    // Valid constraints + glyph labels + anchors
    let h = SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 });
    let v = SketchConstraint::new(ConstraintKind::Vertical { segment: 1 });
    let eq = SketchConstraint::new(ConstraintKind::Equal { a: 0, b: 2 });
    let conc = SketchConstraint::new(ConstraintKind::Concentric {
        a: 1,
        b: ArcTarget::ProjectedCircle {
            index: 0,
            center: proj[0],
        },
    });
    let dist = SketchConstraint::new(ConstraintKind::Distance {
        a: 0,
        b: 1,
        value: 6.0,
    });

    for c in [h, v, eq, conc, dist] {
        assert!(validate_constraint(c.kind, &s_pts, &s_arcs, &proj).is_ok());
        assert!(c.anchor_point(&s_pts, &s_arcs).is_some());
    }
    assert_eq!(h.glyph_label(), "H");
    assert_eq!(v.glyph_label(), "V");
    assert_eq!(eq.glyph_label(), "=");
    assert_eq!(conc.glyph_label(), "◎");
    assert_eq!(dist.glyph_label(), "6.0");

    // Invalid refusals
    assert!(
        validate_constraint(
            ConstraintKind::Horizontal { segment: 9 },
            &s_pts,
            &s_arcs,
            &proj
        )
        .is_err()
    );
    assert!(
        validate_constraint(ConstraintKind::Equal { a: 0, b: 0 }, &s_pts, &s_arcs, &proj).is_err()
    );
    assert!(
        validate_constraint(ConstraintKind::Equal { a: 0, b: 1 }, &s_pts, &s_arcs, &proj).is_err()
    );
    assert!(
        validate_constraint(
            ConstraintKind::Concentric {
                a: 0,
                b: ArcTarget::SketchArc(1),
            },
            &s_pts,
            &s_arcs,
            &proj
        )
        .is_err()
    );
    assert!(
        validate_constraint(
            ConstraintKind::Concentric {
                a: 1,
                b: ArcTarget::SketchArc(1),
            },
            &s_pts,
            &s_arcs,
            &proj
        )
        .is_err()
    );
    assert!(
        validate_constraint(
            ConstraintKind::Concentric {
                a: 1,
                b: ArcTarget::ProjectedCircle {
                    index: 2,
                    center: proj[0],
                },
            },
            &s_pts,
            &s_arcs,
            &proj
        )
        .is_err()
    );
    assert!(
        validate_constraint(
            ConstraintKind::Distance {
                a: 0,
                b: 0,
                value: 5.0,
            },
            &s_pts,
            &s_arcs,
            &proj
        )
        .is_err()
    );
    assert!(
        validate_constraint(
            ConstraintKind::Distance {
                a: 0,
                b: 1,
                value: 0.0,
            },
            &s_pts,
            &s_arcs,
            &proj
        )
        .is_err()
    );
    assert!(
        validate_constraint(
            ConstraintKind::Distance {
                a: 0,
                b: 1,
                value: f64::NAN,
            },
            &s_pts,
            &s_arcs,
            &proj
        )
        .is_err()
    );
}

#[test]
fn pinned_drag_and_cw_or_arch_offset_and_nan_input_behave_cleanly() {
    // Pinned vertex drag preserves anchor and snaps back onto Distance + H/V rectangle.
    let mut pts = center_rect_points(Point2::new(5.0, 3.0), 5.0, 3.0).unwrap();
    let mut arcs = Vec::new();
    let constraints = vec![
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 10.0,
        }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 1,
            b: 2,
            value: 6.0,
        }),
    ];
    // Simulate dragging vertex 2 away from (10, 6)
    pts[2] = Point2::new(14.0, 9.0);
    let report = solve_constraints(&mut pts, &mut arcs, &constraints, &[0], Some(2));
    assert_eq!(report.status, ConstraintStatus::FullyConstrained);
    assert!(report.residual < 1e-6);
    assert_eq!(pts[0], Point2::new(0.0, 0.0));
    assert!(pts[2].distance(Point2::new(10.0, 6.0)) < 1e-6);

    // Clockwise rectangle offset normalizes orientation and expands outward cleanly.
    let cw_rect = vec![
        Point2::new(0.0, 0.0),
        Point2::new(0.0, 4.0),
        Point2::new(4.0, 4.0),
        Point2::new(4.0, 0.0),
    ];
    let (cw_out_pts, cw_out_arcs) =
        offset_profile_loop(&cw_rect, &[], 1.0).expect("cw rect outward offset");
    let cw_prof = profile_from(&cw_out_pts, &cw_out_arcs);
    assert!((cw_prof.area() - 36.0).abs() < 1e-9);

    // Incomplete 2-point + 1-arc contour refuses as unclosed per spec (`points.len() < 3 && arcs.len() < 2`).
    assert!(
        offset_profile_loop(
            &[Point2::new(0.0, 0.0), Point2::new(4.0, 0.0)],
            &[(1, Point2::new(2.0, 1.0))],
            1.0
        )
        .is_err()
    );

    // Non-tangent 3-point line+arc contour offset preserves valid profile.
    let arch_pts = vec![
        Point2::new(0.0, 0.0),
        Point2::new(4.0, 0.0),
        Point2::new(4.0, 2.0),
    ];
    let arch_arcs = vec![(2, Point2::new(1.5, 2.0))];
    let (arch_out_pts, arch_out_arcs) =
        offset_profile_loop(&arch_pts, &arch_arcs, 1.0).expect("arch outward offset");
    profile_from(&arch_out_pts, &arch_out_arcs);

    // NaN coordinate input is sanitized and reported OverConstrained without panic.
    let mut bad_pts = vec![Point2::new(f64::NAN, 0.0), Point2::new(5.0, 0.0)];
    let mut bad_arcs = Vec::new();
    let bad_report = solve_constraints(&mut bad_pts, &mut bad_arcs, &[], &[], None);
    assert_eq!(bad_report.status, ConstraintStatus::Inconsistent);
    assert!(all_finite(&bad_pts, &bad_arcs));
}

#[test]
fn tagged_json_serde_and_schema_round_trip_for_all_nine_constraints() {
    let cases = [
        (
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
            serde_json::json!({"kind":"horizontal","segment":0}),
        ),
        (
            SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
            serde_json::json!({"kind":"vertical","segment":1}),
        ),
        (
            SketchConstraint::new(ConstraintKind::Equal { a: 0, b: 2 }),
            serde_json::json!({"kind":"equal","a":0,"b":2}),
        ),
        (
            SketchConstraint::new(ConstraintKind::Concentric {
                a: 1,
                b: ArcTarget::SketchArc(3),
            }),
            serde_json::json!({"kind":"concentric","a":1,"b":{"sketch_arc":3}}),
        ),
        (
            SketchConstraint::new(ConstraintKind::Concentric {
                a: 1,
                b: ArcTarget::ProjectedCircle {
                    index: 0,
                    center: Point2::new(5.0, -3.0),
                },
            }),
            serde_json::json!({"kind":"concentric","a":1,"b":{"projected_circle":{"index":0,"center":{"x":5.0,"y":-3.0}}}}),
        ),
        (
            SketchConstraint::new(ConstraintKind::Distance {
                a: 0,
                b: 1,
                value: 40.0,
            }),
            serde_json::json!({"kind":"distance","a":0,"b":1,"value":40.0}),
        ),
        (
            SketchConstraint::new(ConstraintKind::Parallel { a: 0, b: 2 }),
            serde_json::json!({"kind":"parallel","a":0,"b":2}),
        ),
        (
            SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 1 }),
            serde_json::json!({"kind":"perpendicular","a":0,"b":1}),
        ),
        (
            SketchConstraint::new(ConstraintKind::Fixed {
                vertex: 0,
                x: 0.0,
                y: 0.0,
            }),
            serde_json::json!({"kind":"fixed","vertex":0,"x":0.0,"y":0.0}),
        ),
        (
            SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 1 }),
            serde_json::json!({"kind":"tangent","line":0,"arc":1}),
        ),
    ];

    for (constraint, expected_json) in cases {
        let actual_json = serde_json::to_value(constraint).expect("serialize");
        assert_eq!(actual_json, expected_json);
        let decoded: SketchConstraint = serde_json::from_value(actual_json).expect("deserialize");
        assert_eq!(decoded, constraint);
    }

    // Unknown field is rejected cleanly.
    assert!(
        serde_json::from_value::<SketchConstraint>(
            serde_json::json!({"kind":"horizontal","segment":0,"bogus":true})
        )
        .is_err()
    );
    let schema =
        serde_json::to_value(schemars::schema_for!(SketchConstraint)).expect("schema serializes");
    assert!(schema.is_object());
}

#[test]
fn unpinned_hv_rect_retains_two_dof_and_fixed_reaches_fully_constrained() {
    let mut pts = center_rect_points(Point2::new(5.0, 3.0), 5.0, 3.0).unwrap();
    let mut arcs = Vec::new();
    let base_constraints = vec![
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 10.0,
        }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 1,
            b: 2,
            value: 6.0,
        }),
    ];

    // Without anchored_vertices or Fixed, rigid translation retains 2 DOF.
    let unpinned = solve_constraints(&mut pts, &mut arcs, &base_constraints, &[], None);
    assert_eq!(unpinned.dof, 2);
    assert_eq!(unpinned.status, ConstraintStatus::UnderConstrained(2));
    assert!(unpinned.residual < 1e-6);

    // Adding Fixed on vertex 0 pins translation -> 0 DOF / FullyConstrained, even when dragged.
    let mut pinned_constraints = base_constraints;
    pinned_constraints.push(SketchConstraint::new(ConstraintKind::Fixed {
        vertex: 0,
        x: 2.0,
        y: -1.0,
    }));
    pts[0] = Point2::new(9.0, 4.0);
    let pinned_report = solve_constraints(&mut pts, &mut arcs, &pinned_constraints, &[], Some(0));
    assert_eq!(pinned_report.dof, 0);
    assert_eq!(pinned_report.status, ConstraintStatus::FullyConstrained);
    assert!(pinned_report.residual < 1e-6);
    assert!(pts[0].distance(Point2::new(2.0, -1.0)) < 1e-6);
    assert!(pts[2].distance(Point2::new(12.0, 5.0)) < 1e-6);

    // Deduplicating Fixed against anchored_vertices preserves exact 0 DOF.
    let dedup_report = solve_constraints(&mut pts, &mut arcs, &pinned_constraints, &[0], None);
    assert_eq!(dedup_report.dof, 0);
    assert_eq!(dedup_report.status, ConstraintStatus::FullyConstrained);
}

#[test]
fn parallel_perpendicular_tangent_and_fixed_conflicts_solve_and_detect_overconstrained() {
    // 1. Parallel + Perpendicular + Fixed + Distance on skewed quad -> exact 12x5 rect.
    let mut pts = vec![
        Point2::new(1.0, 1.0),
        Point2::new(11.0, 2.5),
        Point2::new(13.0, 7.0),
        Point2::new(-1.0, 6.0),
    ];
    let mut arcs = Vec::new();
    let pp_constraints = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Parallel { a: 0, b: 2 }),
        SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 1 }),
        SketchConstraint::new(ConstraintKind::Perpendicular { a: 2, b: 3 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 12.0,
        }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 1,
            b: 2,
            value: 5.0,
        }),
    ];
    let report = solve_constraints(&mut pts, &mut arcs, &pp_constraints, &[], None);
    assert_eq!(report.status, ConstraintStatus::FullyConstrained);
    assert_eq!(report.dof, 0);
    assert!(
        report.residual < 1e-6,
        "expected < 1e-6, got {}",
        report.residual
    );
    assert!(pts[2].distance(Point2::new(12.0, 5.0)) < 1e-6);

    // 2. Conflicting Parallel + Perpendicular reports OverConstrained with finite coords.
    let conflict_pp = vec![
        SketchConstraint::new(ConstraintKind::Parallel { a: 0, b: 1 }),
        SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 1 }),
    ];
    let conflict_report = solve_constraints(&mut pts, &mut arcs, &conflict_pp, &[], None);
    assert_eq!(conflict_report.status, ConstraintStatus::Inconsistent);
    assert!(all_finite(&pts, &arcs));

    // 3. Conflicting Fixed constraints report OverConstrained with finite coords.
    let mut fixed_pts = vec![Point2::new(0.0, 0.0), Point2::new(10.0, 0.0)];
    let mut fixed_arcs = Vec::new();
    let fixed_conflict = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 1,
            x: 5.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 10.0,
        }),
    ];
    let fixed_report =
        solve_constraints(&mut fixed_pts, &mut fixed_arcs, &fixed_conflict, &[], None);
    assert_eq!(fixed_report.status, ConstraintStatus::Inconsistent);
    assert!(all_finite(&fixed_pts, &fixed_arcs));

    // 4. Tangent on line + arc converges < 1e-6 (adjacent and non-adjacent).
    let mut t_pts = vec![
        Point2::new(0.0, 0.0),
        Point2::new(6.0, 0.8),
        Point2::new(6.0, 4.0),
        Point2::new(0.0, 4.0),
    ];
    let mut t_arcs = vec![(1, Point2::new(8.0, 2.0))];
    let t_constraints = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
        SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 1 }),
    ];
    let t_report = solve_constraints(&mut t_pts, &mut t_arcs, &t_constraints, &[], None);
    assert!(
        t_report.residual < 1e-6,
        "tangent must converge < 1e-6, got {}",
        t_report.residual
    );
    assert!(
        point_to_line_signed_clearance(1, 0, &t_pts, &t_arcs)
            .unwrap()
            .abs()
            < 1e-6
    );

    // Over-constrained Tangent when arc endpoints and line are fixed too far apart.
    let mut bad_t_pts = vec![
        Point2::new(0.0, 0.0),
        Point2::new(6.0, 0.0),
        Point2::new(6.0, 6.0),
        Point2::new(0.0, 6.0),
    ];
    let mut bad_t_arcs = vec![(1, Point2::new(7.0, 4.0))];
    let bad_t_constraints = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 1,
            x: 6.0,
            y: 2.0,
        }),
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 2,
            x: 6.0,
            y: 6.0,
        }),
        SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 1 }),
        SketchConstraint::new(ConstraintKind::Radius { arc: 1, value: 8.0 }),
    ];
    let bad_t_report = solve_constraints(
        &mut bad_t_pts,
        &mut bad_t_arcs,
        &bad_t_constraints,
        &[],
        None,
    );
    assert_eq!(bad_t_report.status, ConstraintStatus::Inconsistent);
    assert!(all_finite(&bad_t_pts, &bad_t_arcs));
}

#[test]
fn wave13_validation_glyphs_anchors_and_persisted_projected_circle() {
    let (s_pts, s_arcs) = slot_profile(Point2::new(0.0, 0.0), Point2::new(6.0, 0.0), 2.0).unwrap();
    let proj = vec![Point2::new(10.0, 10.0)];

    let par = SketchConstraint::new(ConstraintKind::Parallel { a: 0, b: 2 });
    let perp_adj = SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 2 });
    let fix = SketchConstraint::new(ConstraintKind::Fixed {
        vertex: 0,
        x: 0.0,
        y: -2.0,
    });
    let tan = SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 1 });

    assert_eq!(par.glyph_label(), "∥");
    assert_eq!(perp_adj.glyph_label(), "⊥");
    assert_eq!(fix.glyph_label(), "Fix");
    assert_eq!(tan.glyph_label(), "T");

    // Parallel anchor = midpoint of segment `a`
    assert_eq!(
        par.anchor_point(&s_pts, &s_arcs),
        Some(s_pts[0].midpoint(s_pts[1]))
    );
    // Fixed anchor = vertex 0
    assert_eq!(fix.anchor_point(&s_pts, &s_arcs), Some(s_pts[0]));
    // Adjacent Tangent anchor = shared vertex 1
    assert_eq!(tan.anchor_point(&s_pts, &s_arcs), Some(s_pts[1]));
    // Non-adjacent Tangent anchor = foot of perpendicular from arc 3 centre onto line 0
    let non_adj_tan = SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 3 });
    let non_adj_anchor = non_adj_tan
        .anchor_point(&s_pts, &s_arcs)
        .expect("non-adjacent tangent anchor");
    assert!(non_adj_anchor.distance(Point2::new(0.0, -2.0)) < 1e-6);

    // Adjacent Perpendicular anchor = shared vertex
    let rect = center_rect_points(Point2::new(0.0, 0.0), 3.0, 2.0).unwrap();
    let adj_perp = SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 1 });
    assert_eq!(adj_perp.anchor_point(&rect, &[]), Some(rect[1]));
    let non_adj_perp = SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 2 });
    assert_eq!(
        non_adj_perp.anchor_point(&rect, &[]),
        Some(rect[0].midpoint(rect[1]))
    );

    // Persisted validation skips `projected_circles.len()` check while validating center finiteness.
    let conc_proj = ConstraintKind::Concentric {
        a: 1,
        b: ArcTarget::ProjectedCircle {
            index: 5,
            center: Point2::new(1.0, 2.0),
        },
    };
    assert!(validate_constraint(conc_proj, &s_pts, &s_arcs, &proj).is_err());
    assert!(validate_persisted_constraint(conc_proj, &s_pts, &s_arcs).is_ok());

    // Refusals for new variants.
    for bad in [
        ConstraintKind::Parallel { a: 0, b: 0 },
        ConstraintKind::Parallel { a: 0, b: 1 },
        ConstraintKind::Parallel { a: 0, b: 9 },
        ConstraintKind::Perpendicular { a: 2, b: 2 },
        ConstraintKind::Perpendicular { a: 0, b: 3 },
        ConstraintKind::Fixed {
            vertex: 9,
            x: 0.0,
            y: 0.0,
        },
        ConstraintKind::Fixed {
            vertex: 0,
            x: f64::NAN,
            y: 0.0,
        },
        ConstraintKind::Tangent { line: 0, arc: 0 },
        ConstraintKind::Tangent { line: 1, arc: 3 },
        ConstraintKind::Tangent { line: 0, arc: 2 },
        ConstraintKind::Tangent { line: 0, arc: 9 },
    ] {
        assert!(
            validate_constraint(bad, &s_pts, &s_arcs, &proj).is_err(),
            "expected refusal for {bad:?}"
        );
        assert!(
            validate_persisted_constraint(bad, &s_pts, &s_arcs).is_err(),
            "expected persisted refusal for {bad:?}"
        );
    }
}

#[test]
fn explicit_lines_angle_residual_uses_explicit_endpoints_not_contour_segments() {
    let mut pts = vec![
        Point2::new(0.0, 0.0),
        Point2::new(1.0, 0.0),
        Point2::new(0.0, 1.0),
        Point2::new(0.0, 2.0),
    ];
    let mut arcs = Vec::new();
    let lines = [[0, 1], [2, 3]];
    let constraints = [SketchConstraint::new(ConstraintKind::Angle {
        a: 0,
        b: 1,
        value: 90.0,
    })];
    let report = solve_mixed_system2(
        &mut pts,
        &mut arcs,
        Some(&lines),
        &[],
        &constraints,
        &[],
        None,
        &cadio_kernel::constraint::SolveOptions::default(),
    );
    assert_eq!(report.status, ConstraintStatus::UnderConstrained(7));
    assert!(report.residual < 1e-9, "unexpected residual: {report:?}");
}

#[test]
fn adjacent_tangents_on_both_arc_ends_stay_full_rank_and_reduce_dof() {
    let mut pts = vec![
        Point2::new(0.0, 0.0),
        Point2::new(12.0, 0.0),
        Point2::new(12.0, 6.0),
        Point2::new(2.0, 6.0),
    ];
    let mut arcs = vec![(1, Point2::new(15.0, 3.0))];
    let one_tangent = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 1 }),
    ];
    let before = solve_constraints(&mut pts, &mut arcs, &one_tangent, &[], None);
    assert_eq!(before.status, ConstraintStatus::UnderConstrained(5));
    assert!(before.redundant_constraints.is_empty());

    let mut both_tangents = one_tangent;
    both_tangents.push(SketchConstraint::new(ConstraintKind::Tangent {
        line: 2,
        arc: 1,
    }));
    let after = solve_constraints(&mut pts, &mut arcs, &both_tangents, &[], None);
    assert_eq!(after.status, ConstraintStatus::UnderConstrained(4));
    assert_eq!(after.rank, before.rank + 1);
    assert!(after.redundant_constraints.is_empty());
    assert!(after.residual < 1e-9, "unexpected residual: {after:?}");
}
