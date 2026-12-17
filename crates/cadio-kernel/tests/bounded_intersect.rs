//! A plane cut to a face's box, marched against a patch: the seam of a free-form boolean.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::nurbs_intersect::{Analytic, bounded_intersection};
use cadio_model::nurbs::NurbsSurface;
use cadio_model::{Domain, Point3, SurfaceDef, Vector3};

/// The paraboloid `z = (x² + y²) / 2` over `[-2, 2]²`, exactly: `x = 4t - 2`, so `x²` is the quadratic
/// Bézier with controls `(4, -4, 4)`, and a quadratic reproduces a quadratic.
fn paraboloid() -> NurbsSurface {
    let x = [-2.0_f64, 0.0, 2.0];
    let square = [4.0_f64, -4.0, 4.0];
    let control: Vec<Vec<Point3>> = (0..3)
        .map(|i| {
            (0..3)
                .map(|j| Point3::new(x[i], x[j], (square[i] + square[j]) / 2.0))
                .collect()
        })
        .collect();
    NurbsSurface::new(
        2,
        2,
        control,
        vec![vec![1.0; 3]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a paraboloid patch")
}

/// The plane `z = 1` cuts the paraboloid in the circle `x² + y² = 2`: two surfaces of different kinds,
/// neither of them a patch-only pair.
#[test]
fn a_bounded_plane_and_a_paraboloid_meet_in_a_circle() {
    let plane = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 1.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let bounded = Analytic {
        surface: &plane,
        domain: Domain::new(-3.0, 3.0, -3.0, 3.0),
    };
    let patch = paraboloid();
    let curves = bounded_intersection(&bounded, &patch, 1e-10).expect("a plane and a patch meet");
    assert_eq!(curves.len(), 1, "one closed circle, not {}", curves.len());
    assert!(curves[0].closed, "the section closes");
    let mut worst: f64 = 0.0;
    for point in &curves[0].points {
        worst = worst.max((point.z - 1.0).abs());
        worst = worst.max((point.x * point.x + point.y * point.y - 2.0).abs());
    }
    eprintln!(
        "{} points, worst residual {worst:.3e}",
        curves[0].points.len()
    );
    assert!(worst <= 1e-9, "every point is on both surfaces: {worst}");
}

/// A bounded sphere cut by a bounded plane: the circle at `z = 1` of a ball of radius 5 has radius
/// `√(R² − 1) = 4.898979…`.
#[test]
fn a_bounded_sphere_and_a_bounded_plane_meet_in_a_circle() {
    let sphere = SurfaceDef::Sphere {
        centre: Point3::new(0.0, 0.0, 0.0),
        radius: 5.0,
    };
    let ball = Analytic {
        surface: &sphere,
        domain: Domain::new(
            0.0,
            std::f64::consts::TAU,
            -std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2,
        ),
    };
    let plane = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 1.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let slice = Analytic {
        surface: &plane,
        domain: Domain::new(-6.0, 6.0, -6.0, 6.0),
    };
    let curves = bounded_intersection(&ball, &slice, 1e-10).expect("a ball and a plane meet");
    assert_eq!(curves.len(), 1, "one closed circle, not {}", curves.len());
    assert!(curves[0].closed, "the section closes");
    let radius = (25.0_f64 - 1.0).sqrt();
    let mut worst: f64 = 0.0;
    for point in &curves[0].points {
        let radial = (point.x * point.x + point.y * point.y).sqrt();
        worst = worst.max((point.z - 1.0).abs());
        worst = worst.max((radial - radius).abs());
    }
    eprintln!(
        "{} points, worst residual {worst:.3e}",
        curves[0].points.len()
    );
    assert!(worst <= 1e-9, "every point is on both surfaces: {worst}");
}

/// A bounded cone cut by a plane: the 45° cone `r = z` meets `z = 2` in the circle of radius 2.
#[test]
fn a_bounded_cone_and_a_bounded_plane_meet_in_a_circle() {
    let cone = SurfaceDef::Cone {
        apex: Point3::new(0.0, 0.0, 0.0),
        axis: Vector3::new(0.0, 0.0, 1.0),
        slope: 1.0,
    };
    let bounded = Analytic {
        surface: &cone,
        domain: Domain::new(0.0, std::f64::consts::TAU, 0.0, 3.0),
    };
    let plane = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 2.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let slice = Analytic {
        surface: &plane,
        domain: Domain::new(-4.0, 4.0, -4.0, 4.0),
    };
    let curves = bounded_intersection(&bounded, &slice, 1e-10).expect("a cone and a plane meet");
    assert_eq!(curves.len(), 1, "one closed circle, not {}", curves.len());
    assert!(curves[0].closed, "the section closes");
    let mut worst: f64 = 0.0;
    for point in &curves[0].points {
        let radial = (point.x * point.x + point.y * point.y).sqrt();
        worst = worst.max((point.z - 2.0).abs());
        worst = worst.max((radial - 2.0).abs());
    }
    eprintln!(
        "{} points, worst residual {worst:.3e}",
        curves[0].points.len()
    );
    assert!(worst <= 1e-9, "every point is on both surfaces: {worst}");
}

/// The routing: a patch against an analytic surface goes through the box the analytic face states, and
/// a face that states none is refused by name rather than guessed at.
#[test]
fn a_patch_against_an_analytic_surface_is_routed_through_its_box() {
    let plane = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 1.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let patch = SurfaceDef::Nurbs(Box::new(paraboloid()));
    let box_ = Domain::new(-3.0, 3.0, -3.0, 3.0);
    let curves = cadio_kernel::intersect::bounded_surface_intersection(
        &plane,
        Some(box_),
        &patch,
        None,
        1e-10,
    )
    .expect("a bounded plane meets a patch");
    assert_eq!(curves.len(), 1);
    assert!(curves[0].closed);

    let refusal =
        cadio_kernel::intersect::bounded_surface_intersection(&plane, None, &patch, None, 1e-10)
            .expect_err("a plane with no box is refused");
    let words = refusal.to_string();
    assert!(
        words.contains("states no box"),
        "the refusal says what is missing: {words}"
    );
}
