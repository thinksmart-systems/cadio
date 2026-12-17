//! A plate met by a cylinder: the curves are circles, and each face keeps the part inside the other.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{Body, Plane, Point2, Point3, Profile, Tolerance, Vector3};

fn plate(width: f64, depth: f64, thickness: f64) -> Body {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::polyline(&[
            Point2::new(-width / 2.0, -depth / 2.0),
            Point2::new(width / 2.0, -depth / 2.0),
            Point2::new(width / 2.0, depth / 2.0),
            Point2::new(-width / 2.0, depth / 2.0),
        ])
        .expect("a square"),
        plane,
        Limit::offset(thickness / 2.0),
        Limit::offset(thickness / 2.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

fn cylinder(radius: f64, height: f64) -> Body {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::circle(radius),
        plane,
        Limit::offset(height / 2.0),
        Limit::offset(height / 2.0),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

/// A 20 x 20 plate 4 thick, met by a cylinder of radius 3 through it: what both hold is the cylinder's own
/// segment between the plate's faces, `π r² t = π·9·4 = 113.0973`.
#[test]
fn a_plate_and_a_cylinder_intersect_in_the_cylinders_own_segment() {
    let (radius, thickness): (f64, f64) = (3.0, 4.0);
    let expected = std::f64::consts::PI * radius * radius * thickness;
    let body = combine_bodies(
        &plate(20.0, 20.0, thickness),
        &cylinder(radius, 20.0),
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("a plate and a cylinder are assembled");
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    let from_mesh = mesh_volume(&mesh);
    let from_faces = cadio_kernel::mass::volume(&body);
    let faces: usize = body.shells.iter().map(|shell| shell.faces.len()).sum();
    eprintln!(
        "plate and cylinder: {faces} faces, mesh {from_mesh:.4}, faces {from_faces:.4} against {expected:.4}, closed {}",
        is_closed(&mesh)
    );
    assert!(
        (from_faces - expected).abs() <= expected * 1e-2,
        "the faces weigh {from_faces} against {expected}"
    );
    assert!(
        (from_mesh - expected).abs() <= expected * 1e-2,
        "the mesh weighs {from_mesh} against {expected}"
    );
    assert!(is_closed(&mesh), "the segment's mesh closes");
}

#[test]
fn parameterized_through_features_match_the_same_placed_tool() {
    use cadio_kernel::{Hole, Rod, cut_through_hole, mass, union_through_rod};
    let stock = plate(20., 20., 4.);
    let profile = Hole::at(3., -1., 2.);
    let tool = cylinder(2., 12.).translated([3., -1., 0.]);
    for (op, result, length) in [
        (
            BooleanOperation::Removal,
            cut_through_hole(&stock, profile),
            -4.,
        ),
        (
            BooleanOperation::Union,
            union_through_rod(&stock, Rod::new(profile, -6., 6.)),
            8.,
        ),
    ] {
        let solid = result.unwrap();
        let explicit = combine_bodies(&stock, &tool, op, stock.tolerance).unwrap();
        assert_eq!(solid, explicit);
        let exact = 1600. + std::f64::consts::PI * 4. * length;
        assert!((mass::volume(&solid) - exact).abs() < 1e-9);
        let mesh = tessellate(&solid, stock.tolerance).unwrap();
        assert!(is_closed(&mesh));
        assert!((mesh_volume(&mesh) - exact).abs() < 0.01);
    }
}
