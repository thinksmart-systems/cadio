//! Integration tests for continuous 3D RMF sweep twist and scale laws (`loft::laws`).

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "integration test fixtures fail fast"
)]

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use cadio_kernel::loft::{SweepLaw, SweepOptions, sweep_along_curve, sweep_frames};
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{KernelError, mass};
use cadio_model::{CurveDef, NurbsCurve, Point2, Point3, Profile, Segment, Tolerance, Vector3};

fn rounded_rectangle(width: f64, height: f64, r: f64) -> Profile {
    let hw = 0.5 * width;
    let hh = 0.5 * height;
    let d = r * std::f64::consts::FRAC_1_SQRT_2;
    let segments = vec![
        Segment::Line {
            from: Point2::new(-hw + r, -hh),
            to: Point2::new(hw - r, -hh),
        },
        Segment::arc_through(
            Point2::new(hw - r, -hh),
            Point2::new(hw - r + d, -hh + r - d),
            Point2::new(hw, -hh + r),
        )
        .expect("br corner"),
        Segment::Line {
            from: Point2::new(hw, -hh + r),
            to: Point2::new(hw, hh - r),
        },
        Segment::arc_through(
            Point2::new(hw, hh - r),
            Point2::new(hw - r + d, hh - r + d),
            Point2::new(hw - r, hh),
        )
        .expect("tr corner"),
        Segment::Line {
            from: Point2::new(hw - r, hh),
            to: Point2::new(-hw + r, hh),
        },
        Segment::arc_through(
            Point2::new(-hw + r, hh),
            Point2::new(-hw + r - d, hh - r + d),
            Point2::new(-hw, hh - r),
        )
        .expect("tl corner"),
        Segment::Line {
            from: Point2::new(-hw, hh - r),
            to: Point2::new(-hw, -hh + r),
        },
        Segment::arc_through(
            Point2::new(-hw, -hh + r),
            Point2::new(-hw + r - d, -hh + r - d),
            Point2::new(-hw + r, -hh),
        )
        .expect("bl corner"),
    ];
    Profile::from_segments(segments)
}

fn spline_3d_spine() -> CurveDef {
    let ctrl = vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(15.0, 10.0, 20.0),
        Point3::new(-10.0, 25.0, 40.0),
        Point3::new(5.0, 15.0, 60.0),
    ];
    let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    CurveDef::Nurbs(NurbsCurve::new(3, ctrl, vec![1.0; 4], knots).expect("valid 3D spline"))
}

/// Measure principal-axis orientation angle and radial extent of the vertices lying on a planar end cap.
fn cap_orientation_and_max_radius(
    body: &cadio_model::Body,
    centre: Point3,
    x_ref: Vector3,
    y_ref: Vector3,
    normal: Vector3,
    tol: f64,
) -> (f64, f64) {
    let mut ring_pts = Vec::new();
    for v in &body.vertices {
        let delta = v.point - centre;
        if delta.dot(normal).abs() <= tol * 100.0 && delta.length() > tol * 10.0 {
            ring_pts.push((delta.dot(x_ref), delta.dot(y_ref)));
        }
    }
    assert!(!ring_pts.is_empty(), "expected vertices on end cap");
    // Longest diagonal vector of a rectangular profile gives its orientation robustly;
    // use the moment tensor principal axis for the elongated rounded rectangle (width > height).
    let (mut sxx, mut sxy, mut syy, mut max_r) = (0.0, 0.0, 0.0, 0.0_f64);
    for &(x, y) in &ring_pts {
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
        max_r = max_r.max(x.hypot(y));
    }
    let angle = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    (angle, max_r)
}

#[test]
fn open_straight_and_3d_spline_smooth_step_twist_and_linear_taper_match_invariants() {
    let tol = Tolerance::default();
    let (w, h, r) = (10.0, 4.0, 1.0);
    let profile = rounded_rectangle(w, h, r);
    let area_0 = w * h - (4.0 - PI) * r * r;

    let options = SweepOptions::with_laws(
        SweepLaw::SmoothStep {
            start: 0.0,
            end: FRAC_PI_2,
        },
        SweepLaw::Linear {
            start: 1.0,
            end: 0.5,
        },
    );

    // 1. Straight spine L = 60.0 mm
    let length = 60.0;
    let straight = CurveDef::line(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, length));
    let straight_body =
        sweep_along_curve(&profile, &straight, options.clone(), tol).expect("straight law sweep");
    validate(&straight_body).expect("straight law sweep validates");
    let straight_mesh = tessellate(&straight_body, straight_body.tolerance).expect("mesh");
    assert!(
        is_closed(&straight_mesh),
        "straight law sweep mesh must close"
    );

    // Exact frustum volume: (L / 3) * A_0 * (1 + 0.5 + 0.25)
    let expected_vol = (length / 3.0) * area_0 * (1.0 + 0.5 + 0.25);
    let actual_vol = mass::volume(&straight_body);
    let rel_err = (actual_vol - expected_vol).abs() / expected_vol;
    assert!(
        rel_err < 1e-4,
        "straight tapered sweep volume {actual_vol} vs exact frustum {expected_vol} (rel_err={rel_err:.2e})"
    );

    let frames = sweep_frames(&straight, 2).expect("straight frames");
    let (ang0, r0) = cap_orientation_and_max_radius(
        &straight_body,
        frames[0].point,
        frames[0].normal,
        frames[0].binormal,
        frames[0].tangent,
        tol.linear(),
    );
    let (ang1, r1) = cap_orientation_and_max_radius(
        &straight_body,
        frames[1].point,
        frames[1].normal,
        frames[1].binormal,
        frames[1].tangent,
        tol.linear(),
    );
    assert!(
        ang0.abs() < 1e-4,
        "start cap angle should be 0.0 rad, got {ang0}"
    );
    let end_delta = ((ang1 - FRAC_PI_2).rem_euclid(PI)).min((FRAC_PI_2 - ang1).rem_euclid(PI));
    assert!(
        end_delta < 1e-4,
        "end cap angle should be pi/2 rad, got {ang1}"
    );
    assert!(
        ((r1 / r0) - 0.5).abs() < 1e-4,
        "end cross-section scale should be 0.500 +/- 1e-4, got {}",
        r1 / r0
    );

    // 2. Curved 3D spline spine with the same laws
    let spline = spline_3d_spine();
    let spline_body =
        sweep_along_curve(&profile, &spline, options.clone(), tol).expect("3D spline law sweep");
    validate(&spline_body).expect("3D spline law sweep validates");
    let spline_mesh = tessellate(&spline_body, spline_body.tolerance).expect("spline mesh");
    assert!(
        is_closed(&spline_mesh),
        "3D spline law sweep mesh must close"
    );

    let s_frames = sweep_frames(&spline, 65).expect("spline frames");
    let f0 = s_frames[0];
    let f1 = s_frames[s_frames.len() - 1];
    let (s_ang0, sr0) = cap_orientation_and_max_radius(
        &spline_body,
        f0.point,
        f0.normal,
        f0.binormal,
        f0.tangent,
        tol.linear(),
    );
    let (s_ang1, sr1) = cap_orientation_and_max_radius(
        &spline_body,
        f1.point,
        f1.normal,
        f1.binormal,
        f1.tangent,
        tol.linear(),
    );
    assert!(
        s_ang0.abs() < 1e-4,
        "3D spline start cap angle should be 0.0 rad, got {s_ang0}"
    );
    let s_end_delta =
        ((s_ang1 - FRAC_PI_2).rem_euclid(PI)).min((FRAC_PI_2 - s_ang1).rem_euclid(PI));
    assert!(
        s_end_delta < 1e-3,
        "3D spline end cap angle should match pi/2 rad within 1e-3, got {s_ang1}"
    );
    assert!(
        ((sr1 / sr0) - 0.5).abs() < 1e-4,
        "3D spline end cross-section scale should be 0.500 +/- 1e-4, got {}",
        sr1 / sr0
    );

    // K0 bit-identical determinism check
    let spline_body_2 =
        sweep_along_curve(&profile, &spline, options, tol).expect("deterministic rebuild");
    assert_eq!(
        spline_body.vertices.len(),
        spline_body_2.vertices.len(),
        "vertex counts deterministic"
    );
    assert_eq!(
        mass::volume(&spline_body).to_bits(),
        mass::volume(&spline_body_2).to_bits(),
        "volume must be bit-identical"
    );
}

#[test]
fn closed_spine_with_periodic_cubic_spline_scale_and_full_turn_twist_closes_seamlessly() {
    let tol = Tolerance::default();
    let profile = Profile::slot(4.0, 2.0);
    let spine = CurveDef::circle(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        15.0,
    );
    let options = SweepOptions::with_laws(
        SweepLaw::Linear {
            start: 0.0,
            end: TAU,
        },
        SweepLaw::CubicSpline {
            knots: vec![(0.0, 1.0), (0.25, 1.3), (0.5, 0.8), (0.75, 1.3), (1.0, 1.0)],
        },
    );

    let body = sweep_along_curve(&profile, &spine, options, tol)
        .expect("closed spine periodic cubic scale + 2pi twist");
    validate(&body).expect("closed periodic sweep validates");
    let mesh = tessellate(&body, body.tolerance).expect("closed periodic mesh");
    assert!(
        is_closed(&mesh),
        "closed periodic sweep mesh must be watertight"
    );
    assert!(mass::volume(&body) > 0.0, "positive volume");
}

#[test]
fn piecewise_linear_scale_and_twist_laws_build_valid_closed_solid() {
    let tol = Tolerance::default();
    let profile = Profile::circle(3.0);
    let spine = CurveDef::line(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 40.0));
    let options = SweepOptions::with_laws(
        SweepLaw::PiecewiseLinear {
            knots: vec![(0.0, 0.0), (0.5, FRAC_PI_2), (1.0, PI)],
        },
        SweepLaw::PiecewiseLinear {
            knots: vec![(0.0, 1.0), (0.5, 1.5), (1.0, 0.75)],
        },
    );
    let body = sweep_along_curve(&profile, &spine, options, tol).expect("piecewise linear sweep");
    validate(&body).expect("piecewise linear sweep validates");
    let mesh = tessellate(&body, body.tolerance).expect("piecewise mesh");
    assert!(is_closed(&mesh));
    // Two frustums of height 20 mm each: [1.0 -> 1.5] and [1.5 -> 0.75]
    let a0 = PI * 9.0;
    let v1 = (20.0 / 3.0) * a0 * (1.0 + 1.5 + 2.25);
    let v2 = (20.0 / 3.0) * a0 * (2.25 + 1.125 + 0.5625);
    let expected = v1 + v2;
    let actual = mass::volume(&body);
    let rel = (actual - expected).abs() / expected;
    assert!(
        rel < 2e-3,
        "piecewise frustum volume {actual} vs {expected} (rel={rel:.2e})"
    );
}

#[test]
fn sweep_laws_refuse_non_positive_scale_bad_knots_closed_mismatch_and_foldback() {
    let tol = Tolerance::default();
    let profile = Profile::circle(4.0);
    let straight = CurveDef::line(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 20.0));
    let closed_ring = CurveDef::circle(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        10.0,
    );

    // 1. Scale law reaching <= 0.0 (explicit endpoint and interior cubic undershoot)
    let err_zero = sweep_along_curve(
        &profile,
        &straight,
        SweepOptions::default().with_scale_law(SweepLaw::Linear {
            start: 1.0,
            end: 0.0,
        }),
        tol,
    )
    .expect_err("zero scale must refuse");
    assert!(
        matches!(err_zero, KernelError::Degenerate { .. }),
        "{err_zero}"
    );

    let err_undershoot = sweep_along_curve(
        &profile,
        &straight,
        SweepOptions::default().with_scale_law(SweepLaw::CubicSpline {
            knots: vec![
                (0.0, 2.0),
                (0.25, 0.05),
                (0.5, 0.05),
                (0.75, 2.0),
                (1.0, 2.0),
            ],
        }),
        tol,
    )
    .expect_err("cubic undershoot <= 0 must refuse");
    assert!(
        matches!(err_undershoot, KernelError::Degenerate { .. }),
        "{err_undershoot}"
    );

    // 2. Non-monotone and non-finite piecewise knots
    let err_knots = sweep_along_curve(
        &profile,
        &straight,
        SweepOptions::default().with_scale_law(SweepLaw::PiecewiseLinear {
            knots: vec![(0.0, 1.0), (0.6, 1.2), (0.4, 1.1), (1.0, 1.0)],
        }),
        tol,
    )
    .expect_err("non-monotone knots must refuse");
    assert!(
        matches!(err_knots, KernelError::Degenerate { .. }),
        "{err_knots}"
    );

    let err_nan = sweep_along_curve(
        &profile,
        &straight,
        SweepOptions::default().with_twist_law(SweepLaw::Constant { value: f64::NAN }),
        tol,
    )
    .expect_err("NaN law must refuse");
    assert!(
        matches!(err_nan, KernelError::Degenerate { .. }),
        "{err_nan}"
    );

    // 3. Closed spine with sigma(0) != sigma(1)
    let err_closed_scale = sweep_along_curve(
        &profile,
        &closed_ring,
        SweepOptions::default().with_scale_law(SweepLaw::Linear {
            start: 1.0,
            end: 1.2,
        }),
        tol,
    )
    .expect_err("closed spine mismatched scale must refuse");
    assert!(
        matches!(err_closed_scale, KernelError::Unsupported { .. }),
        "{err_closed_scale}"
    );

    // 4. Closed spine with non-integer-turn twist
    let err_closed_twist = sweep_along_curve(
        &profile,
        &closed_ring,
        SweepOptions::default().with_twist_law(SweepLaw::SmoothStep {
            start: 0.0,
            end: PI,
        }),
        tol,
    )
    .expect_err("closed spine non-integer twist must refuse");
    assert!(
        matches!(err_closed_twist, KernelError::Unsupported { .. }),
        "{err_closed_twist}"
    );

    // 5. Curvature fold-back: scaled profile radius (4.0 * 3.0 = 12.0) exceeds ring radius (10.0)
    let err_foldback = sweep_along_curve(
        &profile,
        &closed_ring,
        SweepOptions::default().with_scale_law(SweepLaw::CubicSpline {
            knots: vec![(0.0, 1.0), (0.5, 3.0), (1.0, 1.0)],
        }),
        tol,
    )
    .expect_err("curvature fold-back must refuse");
    assert!(
        matches!(err_foldback, KernelError::Degenerate { .. }),
        "{err_foldback}"
    );
    assert!(
        err_foldback.to_string().contains("curvature"),
        "error should name curvature fold-back: {err_foldback}"
    );
}
