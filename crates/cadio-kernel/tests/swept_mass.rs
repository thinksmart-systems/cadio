//! A support surface can extend beyond the wall it carries.
#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::{Limit, extrude, mass};
use cadio_model::{Body, CurveDef, Point3, Profile, SurfaceDef, Tolerance, Vector3};
use std::f64::consts::PI;

fn swept_cylinder() -> Body {
    let limit = Limit::offset(5.);
    let mut body = extrude(&Profile::circle(3.), limit, limit, Tolerance::default())
        .expect("extrude the cylindrical test solid");
    body.sweep = None;
    for surface in &mut body.surfaces {
        if let SurfaceDef::Cylinder { axis, radius, .. } = *surface {
            *surface = SurfaceDef::Extrusion {
                generator: Box::new(CurveDef::circle(Point3::default(), axis, radius)),
                direction: axis,
            };
        }
    }
    assert!(
        body.surfaces
            .iter()
            .any(|s| matches!(s, SurfaceDef::Extrusion { .. }))
    );
    body
}

#[test]
fn a_circular_wall_supplies_two_thirds_of_the_cylinders_flux() {
    let body = swept_cylinder();
    for body in [&body, &body.translated([15000., -5000., -9700.])] {
        let volume = mass::try_volume(body).unwrap();
        let area = mass::try_area(body).unwrap();
        assert!((volume - 90. * PI).abs() < 1e-8, "{volume}");
        assert!((area - 78. * PI).abs() < 1e-8, "{area}");
    }
}

#[test]
fn a_wall_is_measured_between_its_trims_even_with_a_skew_generator() {
    let limit = Limit::offset(2.);
    let mut body = extrude(
        &Profile::rectangle(10., 6.),
        limit,
        limit,
        Tolerance::default(),
    )
    .unwrap();
    let mut replaced = 0;
    for surface in &mut body.surfaces {
        if let SurfaceDef::Plane { normal, .. } = *surface
            && normal.y < -0.99
        {
            *surface = SurfaceDef::Extrusion {
                generator: Box::new(CurveDef::line(
                    Point3::new(-9., -3., -7.),
                    Point3::new(12., -3., 4.),
                )),
                direction: Vector3::new(0., 0., 2.),
            };
            replaced += 1;
        }
    }
    assert_eq!(replaced, 1);
    assert!((mass::try_volume(&body).unwrap() - 240.).abs() < 1e-9);
    assert!((mass::try_area(&body).unwrap() - 248.).abs() < 1e-9);
}

#[test]
fn a_direction_that_does_not_carry_the_rims_is_refused() {
    let mut body = swept_cylinder();
    for surface in &mut body.surfaces {
        if let SurfaceDef::Extrusion { direction, .. } = surface {
            *direction = Vector3::new(1., 0., 1.);
        }
    }
    assert!(mass::try_volume(&body).is_err());
    assert!(mass::try_area(&body).is_err());
    assert!(mass::moments(&body).is_err());
}

#[test]
fn an_open_body_is_refused_before_its_centroid_is_believed() {
    let mut body = swept_cylinder();
    body.shells[0]
        .faces
        .retain(|f| matches!(body.surfaces[f.surface.0], SurfaceDef::Extrusion { .. }));
    assert!(
        mass::moments(&body)
            .unwrap_err()
            .to_string()
            .contains("closed body")
    );
}
#[test]
fn a_body_without_a_swept_face_still_answers() {
    let body = cadio_kernel::fillet_four_body::body(20.0, 10.0, 10.0, 2.0).expect("a body");
    let volume = mass::volume(&body);
    assert!((volume - 1951.563410).abs() < 1e-5, "{volume}");
}
