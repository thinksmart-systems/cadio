//! A profile swept along a polyline, mitred where the path turns.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::mass;
use cadio_kernel::sweep::{sweep_along, sweep_with_guides};
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{CurveDef, NurbsCurve, Point3, Profile, Tolerance, Vector3};

fn z_path() -> Vec<Point3> {
    vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(10.0, 0.0, 0.0),
        Point3::new(10.0, 10.0, 0.0),
        Point3::new(20.0, 10.0, 0.0),
    ]
}

/// A 2 × 2 square carried along a Z: three ten-long segments, less what the mitre takes at each
/// joint. A joint's plane cuts back a wedge from each side, and for a section `w × h` at a turn `θ`
/// the pair loses `h·w²/4·tan(θ/2)` — two per square joint here, so 120 less four.
#[test]
fn a_square_swept_along_a_z_is_three_mitred_prisms() {
    let tolerance = Tolerance::default();
    let body = sweep_along(
        &Profile::rectangle(2.0, 2.0),
        &z_path(),
        Vector3::new(0.0, 0.0, 1.0),
        tolerance,
    )
    .expect("a Z sweep");
    let volume = mass::volume(&body);
    // Four square millimetres carried ten along each of three segments, less two squares per joint.
    let expected = 4.0 * 30.0 - 2.0 * 2.0;
    assert!(
        (volume - expected).abs() <= expected * 1e-2,
        "the sweep reads {volume} against {expected}"
    );
    let mesh = tessellate(&body, tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the sweep closes");
}

/// A joint that doubles back has no plane to mitre on, and is refused with the turn it names.
#[test]
fn a_joint_that_doubles_back_is_refused() {
    let path = vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(10.0, 0.0, 0.0),
        Point3::new(0.5, 0.0, 0.0),
    ];
    match sweep_along(
        &Profile::rectangle(2.0, 2.0),
        &path,
        Vector3::new(0.0, 0.0, 1.0),
        Tolerance::default(),
    ) {
        Err(cadio_kernel::KernelError::Unsupported { reason, .. }) => {
            assert!(reason.contains("sharper than a mitre"), "{reason}");
        }
        other => panic!("expected the sharp-joint refusal, got {other:?}"),
    }
}

#[test]
fn sweep_with_guides_single_guide_twists_profile() {
    let tolerance = Tolerance::for_scale(10.0);
    let spine = CurveDef::Line {
        origin: Point3::new(0.0, 0.0, 0.0),
        direction: Vector3::new(0.0, 0.0, 1.0),
        length: 10.0,
    };
    // Single guide twisting 90 degrees around Z from (2, 0, 0) to (0, 2, 10).
    let guide = CurveDef::Nurbs(
        NurbsCurve::new(
            2,
            vec![
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(2.0, 2.0, 5.0),
                Point3::new(0.0, 2.0, 10.0),
            ],
            vec![1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap(),
    );
    let body = sweep_with_guides(&Profile::circle(1.0), &spine, &[guide], tolerance)
        .expect("single-guide sweep");
    validate(&body).expect("single-guide sweep is valid");
    let mesh = tessellate(&body, tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "single-guide sweep closes");
}

#[test]
fn sweep_with_guides_two_guides_scales_and_orients_profile() {
    let tolerance = Tolerance::for_scale(10.0);
    let h = 10.0;
    let spine = CurveDef::Line {
        origin: Point3::new(0.0, 0.0, 0.0),
        direction: Vector3::new(0.0, 0.0, 1.0),
        length: h,
    };
    // Two diverging straight guides: r goes from 1.0 to 2.0 linearly.
    let d1 = Vector3::new(1.0, 0.0, h);
    let guide1 = CurveDef::Line {
        origin: Point3::new(1.0, 0.0, 0.0),
        direction: d1.normalized().unwrap(),
        length: d1.length(),
    };
    let d2 = Vector3::new(0.0, 1.0, h);
    let guide2 = CurveDef::Line {
        origin: Point3::new(0.0, 1.0, 0.0),
        direction: d2.normalized().unwrap(),
        length: d2.length(),
    };
    let body = sweep_with_guides(&Profile::circle(1.0), &spine, &[guide1, guide2], tolerance)
        .expect("two-guide sweep");
    validate(&body).expect("two-guide sweep is valid");
    let mesh = tessellate(&body, tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "two-guide sweep closes");

    let expected = std::f64::consts::PI * h * (1.0 + 2.0 + 4.0) / 3.0;
    let vol = mass::volume(&body);
    assert!(
        (vol - expected).abs() / expected <= 1e-3,
        "two-guide frustum volume {vol} vs expected {expected}"
    );
}

#[test]
fn sweep_with_guides_tracks_curved_guide_extending_beyond_spine() {
    let tolerance = Tolerance::for_scale(20.0);
    let spine = CurveDef::Line {
        origin: Point3::new(0.0, 0.0, 0.0),
        direction: Vector3::new(0.0, 0.0, 1.0),
        length: 10.0,
    };
    // Curved guide spanning z in [-5, 15], extending well beyond the spine z in [0, 10].
    let guide = CurveDef::Nurbs(
        NurbsCurve::new(
            2,
            vec![
                Point3::new(2.0, -1.0, -5.0),
                Point3::new(2.5, 2.0, 5.0),
                Point3::new(0.0, 2.5, 15.0),
            ],
            vec![1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap(),
    );
    let body = sweep_with_guides(&Profile::circle(1.0), &spine, &[guide], tolerance)
        .expect("extended curved guide sweep");
    validate(&body).expect("extended curved guide sweep is valid");
    let mesh = tessellate(&body, tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "extended curved guide sweep closes");
}
