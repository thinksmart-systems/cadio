//! Behavior-driven integration tests for structural weldment trimming, saddle coping,
//! and deterministic cut-length / end-treatment measurement.

#![allow(clippy::expect_used)]

use cadio_kernel::contact::assembly_connectivity_fast;
use cadio_kernel::extrude::extrude_on;
use cadio_kernel::gap::bodies_gap;
use cadio_kernel::interference::exact_interference;
use cadio_kernel::validate::validate;
use cadio_kernel::weldment::{
    EndTreatment, cope_member_to_body, measure_cut_member, trim_member_butt, trim_member_miter,
    trim_miter_pair,
};
use cadio_kernel::{Limit, torus_tube};
use cadio_model::{Body, Plane, Point2, Point3, Profile, Segment, Tolerance, Vector3};

/// Build a hollow rectangular/square tube centered on `plane` from `-below` to `+above`.
fn hollow_rect_tube(
    w: f64,
    h: f64,
    wall: f64,
    plane: Plane,
    below: f64,
    above: f64,
    tol: Tolerance,
) -> Body {
    let hw = 0.5 * w;
    let hh = 0.5 * h;
    let outer = vec![
        Segment::Line {
            from: Point2::new(-hw, -hh),
            to: Point2::new(hw, -hh),
        },
        Segment::Line {
            from: Point2::new(hw, -hh),
            to: Point2::new(hw, hh),
        },
        Segment::Line {
            from: Point2::new(hw, hh),
            to: Point2::new(-hw, hh),
        },
        Segment::Line {
            from: Point2::new(-hw, hh),
            to: Point2::new(-hw, -hh),
        },
    ];
    let iw = hw - wall;
    let ih = hh - wall;
    let hole = vec![
        Segment::Line {
            from: Point2::new(-iw, -ih),
            to: Point2::new(-iw, ih),
        },
        Segment::Line {
            from: Point2::new(-iw, ih),
            to: Point2::new(iw, ih),
        },
        Segment::Line {
            from: Point2::new(iw, ih),
            to: Point2::new(iw, -ih),
        },
        Segment::Line {
            from: Point2::new(iw, -ih),
            to: Point2::new(-iw, -ih),
        },
    ];
    let profile = Profile::from_segments(outer).with_holes(vec![hole]);
    extrude_on(
        &profile,
        plane,
        Limit::offset(below),
        Limit::offset(above),
        tol,
    )
    .expect("hollow rect tube extrusion must succeed")
}

/// Build a hollow round tube centered on `plane` from `-below` to `+above`.
fn hollow_round_tube(
    od: f64,
    wall: f64,
    plane: Plane,
    below: f64,
    above: f64,
    tol: Tolerance,
) -> Body {
    let ro = 0.5 * od;
    let ri = ro - wall;
    let outer = Profile::circle(ro);
    let inner_pts = [
        Point2::new(ri, 0.0),
        Point2::new(0.0, -ri),
        Point2::new(-ri, 0.0),
        Point2::new(0.0, ri),
    ];
    let d = ri * std::f64::consts::FRAC_1_SQRT_2;
    let inner_mids = [
        Point2::new(d, -d),
        Point2::new(-d, -d),
        Point2::new(-d, d),
        Point2::new(d, d),
    ];
    let hole: Vec<Segment> = (0..4)
        .map(|i| {
            Segment::arc_through(inner_pts[i], inner_mids[i], inner_pts[(i + 1) % 4])
                .expect("valid inner arc")
        })
        .collect();
    let profile = outer.with_holes(vec![hole]);
    extrude_on(
        &profile,
        plane,
        Limit::offset(below),
        Limit::offset(above),
        tol,
    )
    .expect("hollow round tube extrusion must succeed")
}

#[test]
fn miter_90_degree_square_tubes_are_watertight_touching_and_measured_exactly() {
    let tol = Tolerance::default();
    // Horizontal tube along +X from x = -20..120 (cross-section 20x20, wall 2).
    let plane_x = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let member_x = hollow_rect_tube(20.0, 20.0, 2.0, plane_x, 20.0, 120.0, tol);
    // Vertical tube along +Y from y = -20..120.
    let plane_y = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
    );
    let member_y = hollow_rect_tube(20.0, 20.0, 2.0, plane_y, 20.0, 120.0, tol);

    let (trim_x, trim_y) = trim_miter_pair(
        &member_x,
        &member_y,
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Point3::new(100.0, 9.0, 0.0),
        Point3::new(9.0, 100.0, 0.0),
        tol,
    )
    .expect("90-degree miter trim pair must succeed");

    assert!(
        validate(&trim_x).is_ok(),
        "trim_x must be valid: {:?}",
        validate(&trim_x)
    );
    assert!(
        validate(&trim_y).is_ok(),
        "trim_y must be valid: {:?}",
        validate(&trim_y)
    );

    let clash = exact_interference(&trim_x, &trim_y, tol).expect("interference check");
    assert!(
        clash.is_none(),
        "mitered tubes must have zero interference: {clash:?}"
    );

    let gap = bodies_gap(&trim_x, &trim_y, tol).expect("gap check");
    assert!(
        gap.distance <= 1e-3,
        "mitered tubes must touch flush, gap={}",
        gap.distance
    );

    let conn = assembly_connectivity_fast(
        &[("x".to_owned(), &trim_x), ("y".to_owned(), &trim_y)],
        &[],
        tol,
        1e-2,
    );
    assert_eq!(
        conn.component_count, 1,
        "mitered pair must form 1 connected component"
    );

    // Member X runs from x = -10 (outer corner of 45° miter on 20mm tube) to x = 120 -> length 130mm!
    let meas_x =
        measure_cut_member(&trim_x, Vector3::new(1.0, 0.0, 0.0), tol).expect("measure trim_x");
    assert!(
        (meas_x.cut_length_mm - 130.0).abs() < 0.05,
        "expected 130.0mm cut length, got {}",
        meas_x.cut_length_mm
    );
    match meas_x.start_treatment {
        EndTreatment::Miter { angle_deg, .. } => {
            assert!(
                (angle_deg - 45.0).abs() < 0.5,
                "expected 45° miter angle, got {angle_deg}"
            );
        }
        other => panic!("expected Miter start treatment, got {other:?}"),
    }
    assert_eq!(meas_x.end_treatment, EndTreatment::Square);
}

#[test]
fn miter_45_degree_single_member_trim_and_measurement() {
    let tol = Tolerance::default();
    let plane_x = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let member = hollow_rect_tube(20.0, 20.0, 2.0, plane_x, 0.01, 100.0, tol);
    // Cut at x = 80 with a 45° miter plane (normal = (-cos45, sin45, 0) pointing toward kept side).
    let n = Vector3::new(-1.0, 1.0, 0.0).normalized().expect("unit");
    let trimmed = trim_member_miter(
        &member,
        Point3::new(80.0, 0.0, 0.0),
        n,
        Point3::new(10.0, 9.0, 0.0),
        tol,
    )
    .expect("45° miter trim must succeed");

    assert!(validate(&trimmed).is_ok());
    let meas = measure_cut_member(&trimmed, Vector3::new(1.0, 0.0, 0.0), tol).expect("measure");
    // Longest point at x = 90.0 (y = +10), start at x = -0.01 -> length ≈ 90.01mm.
    assert!(
        (meas.cut_length_mm - 90.01).abs() < 0.1,
        "expected ~90.01mm cut length, got {}",
        meas.cut_length_mm
    );
    assert_eq!(meas.start_treatment, EndTreatment::Square);
    match meas.end_treatment {
        EndTreatment::Miter { angle_deg, .. } => {
            assert!(
                (angle_deg - 45.0).abs() < 0.5,
                "expected 45° miter angle, got {angle_deg}"
            );
        }
        other => panic!("expected Miter end treatment, got {other:?}"),
    }
}

#[test]
fn butt_joined_rectangular_tube_frame_has_zero_interference_and_single_component() {
    let tol = Tolerance::default();
    // Primary rail along Y: x in [-15, 15], z in [-10, 10], y in [-60, 60].
    let plane_y = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let primary = hollow_rect_tube(30.0, 20.0, 2.5, plane_y, 60.0, 60.0, tol);

    // Secondary cross-member along +X initially protruding into primary: x in [-5, 105].
    let plane_x = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let raw_secondary = hollow_rect_tube(20.0, 20.0, 2.5, plane_x, 5.0, 105.0, tol);

    // Trim flush against primary's +X outer face at x = +15.0.
    let secondary = trim_member_butt(
        &raw_secondary,
        Point3::new(15.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Point3::new(80.0, 9.0, 0.0),
        tol,
    )
    .expect("butt trim must succeed");

    assert!(validate(&secondary).is_ok());
    let clash = exact_interference(&primary, &secondary, tol).expect("interference check");
    assert!(
        clash.is_none(),
        "butt joint must have zero interference: {clash:?}"
    );

    let gap = bodies_gap(&primary, &secondary, tol).expect("gap check");
    assert!(
        gap.distance <= 1e-3,
        "butt joint must touch flush, gap={}",
        gap.distance
    );

    let conn = assembly_connectivity_fast(
        &[
            ("primary".to_owned(), &primary),
            ("secondary".to_owned(), &secondary),
        ],
        &[],
        tol,
        1e-2,
    );
    assert_eq!(conn.component_count, 1);

    let meas = measure_cut_member(&secondary, Vector3::new(1.0, 0.0, 0.0), tol)
        .expect("measure butt member");
    assert!(
        (meas.cut_length_mm - 90.0).abs() < 0.05,
        "expected 90.0mm cut length (15..105), got {}",
        meas.cut_length_mm
    );
    assert_eq!(meas.start_treatment, EndTreatment::Square);
    assert_eq!(meas.end_treatment, EndTreatment::Square);
}

#[test]
fn cope_round_tube_to_larger_hollow_round_tube_90_deg() {
    let tol = Tolerance::default();
    // Primary hollow round tube along Z: OD = 40mm (R=20), wall = 3mm.
    let primary = hollow_round_tube(40.0, 3.0, Plane::xy(), 60.0, 60.0, tol);
    // Secondary hollow round tube along +X: OD = 24mm (R=12), wall = 2mm, extending from x = 0..80
    // (poking well inside primary's bore!).
    let plane_x = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let raw_secondary = hollow_round_tube(24.0, 2.0, plane_x, 0.01, 80.0, tol);

    let coped = cope_member_to_body(&raw_secondary, &primary, Point3::new(70.0, 11.0, 0.0), tol)
        .expect("round-tube-to-larger-round-tube saddle coping must succeed");

    assert!(
        validate(&coped).is_ok(),
        "coped tube must validate: {:?}",
        validate(&coped)
    );
    assert_eq!(
        coped.shells.len(),
        1,
        "coped tube must have exactly 1 shell (no bore island)"
    );

    let clash = exact_interference(&primary, &coped, tol).expect("interference check");
    assert!(
        clash.is_none(),
        "coped joint must have zero interference: {clash:?}"
    );

    let gap = bodies_gap(&primary, &coped, tol).expect("gap check");
    assert!(
        gap.distance <= 1e-2,
        "coped tube must contact primary, gap={}",
        gap.distance
    );

    let conn = assembly_connectivity_fast(
        &[
            ("primary".to_owned(), &primary),
            ("coped".to_owned(), &coped),
        ],
        &[],
        tol,
        1e-2,
    );
    assert_eq!(conn.component_count, 1);

    let meas =
        measure_cut_member(&coped, Vector3::new(1.0, 0.0, 0.0), tol).expect("measure coped tube");
    // Saddle deepest point at x = sqrt(20^2 - 12^2) = 16.0mm, far end at x = 80.0mm -> cut_length = 64.0mm!
    assert!(
        (meas.cut_length_mm - 64.0).abs() < 0.25,
        "expected ~64.0mm cut length, got {}",
        meas.cut_length_mm
    );
    match meas.start_treatment {
        EndTreatment::Cope {
            target_radius_mm,
            intersection_angle_deg,
            ..
        } => {
            assert!(
                (target_radius_mm - 20.0).abs() < 0.1,
                "got R={target_radius_mm}"
            );
            assert!(
                (intersection_angle_deg - 90.0).abs() < 1.0,
                "got angle={intersection_angle_deg}"
            );
        }
        other => panic!("expected Cope start treatment, got {other:?}"),
    }
    assert_eq!(meas.end_treatment, EndTreatment::Square);
}

#[test]
fn cope_equal_od_round_tubes_90_and_60_deg() {
    let tol = Tolerance::default();
    // Primary hollow round tube along Z: OD = 30mm (R=15), wall = 2.5mm.
    let primary = hollow_round_tube(30.0, 2.5, Plane::xy(), 60.0, 60.0, tol);

    // 90° equal-OD branch along +X (OD = 30mm, wall = 2.5mm).
    let plane_90 = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let branch_90 = hollow_round_tube(30.0, 2.5, plane_90, 0.01, 80.0, tol);
    let coped_90 = cope_member_to_body(&branch_90, &primary, Point3::new(70.0, 13.75, 0.0), tol)
        .expect("equal-OD 90° coping must succeed");
    assert!(validate(&coped_90).is_ok());
    assert_eq!(coped_90.shells.len(), 1);
    assert!(
        exact_interference(&primary, &coped_90, tol)
            .expect("interference")
            .is_none(),
        "equal-OD 90° cope must have zero interference"
    );
    let conn_90 = assembly_connectivity_fast(
        &[
            ("primary".to_owned(), &primary),
            ("coped_90".to_owned(), &coped_90),
        ],
        &[],
        tol,
        1e-2,
    );
    assert_eq!(conn_90.component_count, 1);

    // 60° equal-OD branch in XZ plane (60° from Z axis).
    let dir_60 = Vector3::new(
        60.0_f64.to_radians().sin(),
        0.0,
        60.0_f64.to_radians().cos(),
    );
    let plane_60 = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        dir_60,
        Vector3::new(0.0, 1.0, 0.0),
    );
    let branch_60 = hollow_round_tube(30.0, 2.5, plane_60, 0.01, 85.0, tol);
    let anchor_60 = Point3::new(dir_60.x * 75.0, 13.75, dir_60.z * 75.0);
    let coped_60 = cope_member_to_body(&branch_60, &primary, anchor_60, tol)
        .expect("equal-OD 60° coping must succeed");
    assert!(validate(&coped_60).is_ok());
    assert_eq!(coped_60.shells.len(), 1);
    assert!(
        exact_interference(&primary, &coped_60, tol)
            .expect("interference")
            .is_none(),
        "equal-OD 60° cope must have zero interference"
    );
    let conn_60 = assembly_connectivity_fast(
        &[
            ("primary".to_owned(), &primary),
            ("coped_60".to_owned(), &coped_60),
        ],
        &[],
        tol,
        1e-2,
    );
    assert_eq!(conn_60.component_count, 1);

    let meas_60 = measure_cut_member(&coped_60, dir_60, tol).expect("measure 60° coped tube");
    match meas_60.start_treatment {
        EndTreatment::Cope {
            target_radius_mm,
            intersection_angle_deg,
            ..
        } => {
            assert!(
                (target_radius_mm - 15.0).abs() < 0.1,
                "got R={target_radius_mm}"
            );
            assert!(
                (intersection_angle_deg - 60.0).abs() < 1.5,
                "expected ~60° cope angle, got {intersection_angle_deg}"
            );
        }
        other => panic!("expected Cope start treatment, got {other:?}"),
    }
}

#[test]
fn cope_round_tube_to_hollow_torus_is_watertight_and_connected() {
    let tol = Tolerance::default();
    // Hollow torus ring in XY plane: major_radius = 60mm, minor_radius = 15mm, inner_radius = 12mm.
    let ring = torus_tube(60.0, 15.0, 12.0, tol).expect("hollow torus");
    // Secondary hollow tube along +X meeting the torus at x = +60mm, extending outward to x = 130mm.
    let plane_x = Plane::new(
        Point3::new(60.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let raw_spoke = hollow_round_tube(18.0, 2.0, plane_x, 0.01, 70.0, tol);

    let coped = cope_member_to_body(&raw_spoke, &ring, Point3::new(120.0, 8.0, 0.0), tol)
        .expect("round-tube-to-torus coping must succeed");

    assert!(
        validate(&coped).is_ok(),
        "coped spoke must validate: {:?}",
        validate(&coped)
    );
    assert_eq!(coped.shells.len(), 1);
    assert!(
        exact_interference(&ring, &coped, tol)
            .expect("interference")
            .is_none(),
        "tube-to-torus cope must have zero interference"
    );
    let conn = assembly_connectivity_fast(
        &[("ring".to_owned(), &ring), ("spoke".to_owned(), &coped)],
        &[],
        tol,
        1e-2,
    );
    assert_eq!(conn.component_count, 1);

    let meas = measure_cut_member(&coped, Vector3::new(1.0, 0.0, 0.0), tol)
        .expect("measure torus-coped tube");
    match meas.start_treatment {
        EndTreatment::Cope {
            target_radius_mm,
            intersection_angle_deg,
            axis,
            ..
        } => {
            assert!(
                (target_radius_mm - 15.0).abs() < 0.2,
                "expected torus minor radius 15.0mm, got {target_radius_mm}"
            );
            assert!(
                (intersection_angle_deg - 90.0).abs() < 1.5,
                "expected 90° intersection with local torus tangent, got {intersection_angle_deg}"
            );
            assert!(
                axis[1].abs() > 0.95,
                "expected local torus tangent along Y at (60,0,0), got {axis:?}"
            );
        }
        other => panic!("expected Cope start treatment, got {other:?}"),
    }
}

#[test]
fn cope_vertical_z_branch_to_xy_torus_measures_90_deg_against_local_tangent() {
    let tol = Tolerance::default();
    // Hollow torus ring in XY plane (symmetry axis = +Z): major=60, minor=15, inner=12.
    let ring = torus_tube(60.0, 15.0, 12.0, tol).expect("hollow torus");
    // Vertical Z-branch centered at (60, 0, 0), extending upward along +Z from z = 0..70.
    let plane_z = Plane::new(
        Point3::new(60.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let raw_vertical = hollow_round_tube(18.0, 2.0, plane_z, 0.01, 70.0, tol);

    let coped = cope_member_to_body(&raw_vertical, &ring, Point3::new(68.0, 0.0, 60.0), tol)
        .expect("vertical Z-branch coping onto XY torus must succeed");

    assert!(validate(&coped).is_ok());
    assert_eq!(coped.shells.len(), 1);
    assert!(
        exact_interference(&ring, &coped, tol)
            .expect("interference")
            .is_none()
    );

    let meas = measure_cut_member(&coped, Vector3::new(0.0, 0.0, 1.0), tol)
        .expect("measure vertical torus-coped branch");
    match meas.start_treatment {
        EndTreatment::Cope {
            target_radius_mm,
            intersection_angle_deg,
            axis,
            ..
        } => {
            assert!(
                (target_radius_mm - 15.0).abs() < 0.2,
                "expected torus minor radius 15.0mm, got {target_radius_mm}"
            );
            assert!(
                (intersection_angle_deg - 90.0).abs() < 1.5,
                "vertical Z-branch meeting XY torus must measure ~90° against local tangent, got {intersection_angle_deg}"
            );
            assert!(
                axis[1].abs() > 0.95,
                "expected local torus tangent along Y at (60,0,0), got {axis:?}"
            );
        }
        other => panic!("expected Cope start treatment, got {other:?}"),
    }
}

#[test]
fn sweep_along_curve_supports_straight_hollow_structural_profiles() {
    let tol = Tolerance::default();
    let hw = 20.0;
    let wall = 4.0;
    let iw = hw - wall;
    let outer = vec![
        Segment::Line {
            from: Point2::new(-hw, -hw),
            to: Point2::new(hw, -hw),
        },
        Segment::Line {
            from: Point2::new(hw, -hw),
            to: Point2::new(hw, hw),
        },
        Segment::Line {
            from: Point2::new(hw, hw),
            to: Point2::new(-hw, hw),
        },
        Segment::Line {
            from: Point2::new(-hw, hw),
            to: Point2::new(-hw, -hw),
        },
    ];
    let hole = vec![
        Segment::Line {
            from: Point2::new(-iw, -iw),
            to: Point2::new(-iw, iw),
        },
        Segment::Line {
            from: Point2::new(-iw, iw),
            to: Point2::new(iw, iw),
        },
        Segment::Line {
            from: Point2::new(iw, iw),
            to: Point2::new(iw, -iw),
        },
        Segment::Line {
            from: Point2::new(iw, -iw),
            to: Point2::new(-iw, -iw),
        },
    ];
    let profile = Profile::from_segments(outer).with_holes(vec![hole]);
    let spine =
        cadio_model::CurveDef::line(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 100.0));
    let swept = cadio_kernel::loft::sweep_along_curve(
        &profile,
        &spine,
        cadio_kernel::loft::SweepOptions::default(),
        tol,
    )
    .expect("straight untwisted hollow square-tube sweep must succeed in kernel");
    assert!(validate(&swept).is_ok());
    let vol = cadio_kernel::mass::try_volume(&swept).expect("volume");
    // (40^2 - 32^2) * 100 = 57600 mm^3
    assert!(
        (vol - 57_600.0).abs() < 1.0,
        "expected 57600 mm^3, got {vol}"
    );
}

#[test]
fn cope_torus_tube_against_disjoint_primary_preserves_void_cavity_shell() {
    let tol = Tolerance::default();
    // Hollow torus ring in XY plane: major=60, minor=15, inner=12 (2 shells: Outer + Void).
    let member = torus_tube(60.0, 15.0, 12.0, tol).expect("hollow torus");
    let orig_vol = cadio_kernel::mass::try_volume(&member).expect("orig torus_tube volume");

    // Disjoint primary cylinder placed far away at x = 200mm.
    let disjoint_plane = Plane::new(
        Point3::new(200.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let disjoint_primary = hollow_round_tube(20.0, 3.0, disjoint_plane, 40.0, 40.0, tol);

    // Anchor inside the torus wall at (60 + 13.5, 0, 0).
    let result = cope_member_to_body(&member, &disjoint_primary, Point3::new(73.5, 0.0, 0.0), tol)
        .expect("coping torus_tube against disjoint primary must succeed");

    assert!(validate(&result).is_ok());
    assert_eq!(
        result.shells.len(),
        2,
        "torus_tube cavity shell must be preserved (expected 2 shells, got {})",
        result.shells.len()
    );
    let res_vol = cadio_kernel::mass::try_volume(&result).expect("result volume");
    assert!(
        (res_vol - orig_vol).abs() / orig_vol < 1e-3,
        "torus_tube volume must stay hollow ({orig_vol:.2}), got {res_vol:.2}"
    );
}

#[test]
fn steep_88_degree_miter_is_classified_as_miter_not_square() {
    let tol = Tolerance::default();
    let plane_x = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    // Long hollow square tube along +X: x in [0, 800], cross-section 20x20, wall 2.
    let member = hollow_rect_tube(20.0, 20.0, 2.0, plane_x, 0.01, 800.0, tol);
    // 88° miter plane at x = 400: outward cut normal has angle 88° from +X (dot = cos 88° ≈ 0.0349).
    let rad88 = 88.0_f64.to_radians();
    let n = Vector3::new(-rad88.cos(), rad88.sin(), 0.0)
        .normalized()
        .expect("unit");
    let trimmed = trim_member_miter(
        &member,
        Point3::new(400.0, 0.0, 0.0),
        n,
        Point3::new(10.0, 9.0, 0.0),
        tol,
    )
    .expect("88° miter trim must succeed");

    assert!(validate(&trimmed).is_ok());
    let meas = measure_cut_member(&trimmed, Vector3::new(1.0, 0.0, 0.0), tol)
        .expect("measure 88° mitered member");
    assert_eq!(meas.start_treatment, EndTreatment::Square);
    match meas.end_treatment {
        EndTreatment::Miter { angle_deg, .. } => {
            assert!(
                (angle_deg - 88.0).abs() < 0.5,
                "expected 88° steep miter angle, got {angle_deg}"
            );
        }
        other => panic!("expected Miter end treatment for 88° cut, got {other:?}"),
    }
}

#[test]
fn cope_canonical_key_distinguishes_straight_and_torus_curvatures() {
    use cadio_kernel::weldment::canonicalize_cut_treatments;
    use cadio_model::commands::WeldMemberParams;

    let spine = Vector3::new(0.0, 0.0, 1.0);
    let u = Vector3::new(1.0, 0.0, 0.0);
    let v = Vector3::new(0.0, 1.0, 0.0);
    let params = WeldMemberParams {
        profile_spec: "CHS 20x2".to_owned(),
        start: [0.0, 0.0, 0.0],
        end: [0.0, 0.0, 100.0],
        extend_start_mm: 0.0,
        extend_end_mm: 0.0,
        roll_deg: 0.0,
        x_axis: None,
        circle_radius: Some(10.0),
        inner_radius: Some(8.0),
        points: Vec::new(),
        arcs: Vec::new(),
        holes: Vec::new(),
        is_plate: false,
        name: None,
    };

    let straight = EndTreatment::Cope {
        target_radius_mm: 20.0,
        intersection_angle_deg: 90.0,
        axis: [1.0, 0.0, 0.0],
        target_origin: Some([0.0, 0.0, 0.0]),
        target_torus_major_radius_mm: None,
        target_torus_normal: None,
    };
    let torus_r100 = EndTreatment::Cope {
        target_radius_mm: 20.0,
        intersection_angle_deg: 90.0,
        axis: [1.0, 0.0, 0.0],
        target_origin: Some([0.0, 0.0, 0.0]),
        target_torus_major_radius_mm: Some(100.0),
        target_torus_normal: Some([0.0, 0.0, 1.0]),
    };
    let torus_r200 = EndTreatment::Cope {
        target_radius_mm: 20.0,
        intersection_angle_deg: 90.0,
        axis: [1.0, 0.0, 0.0],
        target_origin: Some([0.0, 0.0, 0.0]),
        target_torus_major_radius_mm: Some(200.0),
        target_torus_normal: Some([0.0, 0.0, 1.0]),
    };

    let (k_straight, _) = canonicalize_cut_treatments(
        &params,
        &straight,
        &EndTreatment::Square,
        false,
        false,
        u,
        v,
        spine,
    );
    let (k_r100, _) = canonicalize_cut_treatments(
        &params,
        &torus_r100,
        &EndTreatment::Square,
        false,
        false,
        u,
        v,
        spine,
    );
    let (k_r200, _) = canonicalize_cut_treatments(
        &params,
        &torus_r200,
        &EndTreatment::Square,
        false,
        false,
        u,
        v,
        spine,
    );

    assert_ne!(k_straight, k_r100);
    assert_ne!(k_r100, k_r200);
}

#[test]
fn cope_equal_od_scales_and_angles_pass_watertight_with_zero_interference() {
    let tol = Tolerance::default();
    for (od, wall, angle_deg) in [(20.0_f64, 2.0_f64, 90.0_f64), (30.0, 2.5, 45.0)] {
        let r = od * 0.5;
        let primary = hollow_round_tube(od, wall, Plane::xy(), od * 2.5, od * 2.5, tol);
        let dir = Vector3::new(
            angle_deg.to_radians().sin(),
            0.0,
            angle_deg.to_radians().cos(),
        );
        let plane = Plane::new(Point3::new(0.0, 0.0, 0.0), dir, Vector3::new(0.0, 1.0, 0.0));
        let branch = hollow_round_tube(od, wall, plane, 0.01, od * 3.0, tol);
        let anchor = Point3::new(dir.x * od * 2.5, r - wall * 0.5, dir.z * od * 2.5);

        let coped = cope_member_to_body(&branch, &primary, anchor, tol)
            .unwrap_or_else(|err| panic!("equal-OD {od}mm@{angle_deg}deg cope failed: {err}"));
        assert!(
            validate(&coped).is_ok(),
            "equal-OD {od}mm@{angle_deg}deg cope must validate: {:?}",
            validate(&coped)
        );
        assert_eq!(coped.shells.len(), 1);
        assert!(
            exact_interference(&primary, &coped, tol)
                .expect("interference")
                .is_none(),
            "equal-OD {od}mm@{angle_deg}deg cope must have zero interference"
        );
        let gap = bodies_gap(&primary, &coped, tol).expect("gap check");
        assert!(
            gap.distance <= 1e-3,
            "equal-OD {od}mm@{angle_deg}deg cope must touch primary within 1e-3mm, gap={}",
            gap.distance
        );
        let conn = assembly_connectivity_fast(
            &[
                ("primary".to_owned(), &primary),
                ("coped".to_owned(), &coped),
            ],
            &[],
            tol,
            1e-2,
        );
        assert_eq!(conn.component_count, 1);
    }

    // Unequal-OD coping succeeds directly via native general_fuse without any radial relief.
    let primary_env = extrude_on(
        &Profile::circle(20.0),
        Plane::xy(),
        Limit::offset(60.0),
        Limit::offset(60.0),
        tol,
    )
    .expect("primary envelope");
    let plane_x = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let branch_smaller = hollow_round_tube(24.0, 2.0, plane_x, 0.01, 80.0, tol);
    let direct = cadio_kernel::fuse::general_fuse(
        &branch_smaller,
        &primary_env,
        cadio_kernel::capability::BooleanOperation::Removal,
        tol,
    )
    .expect("unequal-OD saddle coping succeeds natively without radial relief");
    assert!(validate(&direct.body).is_ok());
    assert_eq!(direct.body.shells.len(), 1);
}
