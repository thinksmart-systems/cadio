//! Rim orientation and closure across periodic charts.
use super::*;

/// A solid with an explicit shared rim and no stored chart on that rim.
fn shared_rim_ball(centre: Point3, r: f64) -> Body {
    let mut body = sphere_ball(centre, r);
    body.surfaces = [true, false]
        .map(|up| SurfaceDef::Nurbs(Box::new(hemisphere_at(r, up, centre))))
        .into();
    let faces = &mut body.shells[0].faces;
    faces[1].surface = SurfaceRef(1);
    faces[1].sense = Sense::Reversed;
    for face in faces {
        face.domain = Some(Domain::new(0.0, 1.0, 0.0, 1.0));
    }
    validate(&body).expect("one edge shared by both hemispheres");
    body
}

#[test]
fn a_reversed_spherical_cap_subtracts_along_the_polar_axis() {
    let stock = sphere_ball(Point3::new(0., 0., 0.), 1.);
    let tool = sphere_ball(Point3::new(0., 0., 1.), 1.);
    let solid = general_fuse(
        &stock,
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a spherical recess")
    .body;
    assert_solid(&solid, "axial removal");
    assert!((weigh(&solid) - 11. * PI / 12.).abs() < 1e-6);
    assert!((mass::area(&solid) - 4. * PI).abs() < 1e-6);
}

#[test]
fn split_circular_rims_and_polar_trims_preserve_material_in_either_order() {
    let a = sphere_ball(Point3::new(0., 0., 0.), 1.);
    let b = nurbs_ball(Point3::new(1., 0., 0.), 1.);
    let c = nurbs_ball(Point3::new(0., 0., 0.), 1.);
    for (left, right) in [(&a, &b), (&b, &a), (&c, &b)] {
        for (op, volume, area) in [
            (BooleanOperation::Removal, 11. * PI / 12., 4. * PI),
            (BooleanOperation::Union, 9. * PI / 4., 6. * PI),
        ] {
            let solid = general_fuse(left, right, op, Tolerance::default())
                .expect("crossing solids")
                .body;
            assert_solid(&solid, "polar trim");
            let value = weigh(&solid);
            assert!((value - volume).abs() < 1e-4, "{op:?}: {value} vs {volume}");
            let measured = mass::area(&solid);
            assert!(
                (measured - area).abs() < 1e-3,
                "{op:?}: {measured} vs {area}"
            );
        }
    }
}

#[test]
fn an_intersection_at_a_patch_seam_has_no_gap() {
    use cadio_kernel::ssi::{SsiOutcome, intersect_surfaces};
    let patch = SurfaceDef::Nurbs(Box::new(hemisphere_at(1., false, Point3::new(0., 0., 1.))));
    let sphere = SurfaceDef::sphere(Point3::new(0., 0., 0.), 1.);
    let tol = Tolerance::default();
    let SsiOutcome::Transverse { branches } = intersect_surfaces(
        &sphere,
        Domain::new(0., TAU, 0., FRAC_PI_2),
        &patch,
        Domain::new(0., 1., 0., 1.),
        tol,
    )
    .expect("the intersection circle") else {
        panic!("missing transverse cut")
    };
    assert_eq!(branches.len(), 1);
    let rim = &branches[0].curve_3d;
    let gap = rim.point_at(0.).distance(rim.point_at(1.));
    assert!(gap <= tol.linear(), "seam gap {gap}");
}

#[test]
fn oblique_cuts_across_polar_charts_preserve_the_enclosed_region() {
    let a = sphere_ball(Point3::new(0., 0., 0.), 1.);
    let centre = Point3::new(0.8, 0., 0.6);
    let b = sphere_ball(centre, 1.);
    let n = shared_rim_ball(centre, 1.);
    let o = shared_rim_ball(Point3::new(0., 0., 0.), 1.);
    let top = shared_rim_ball(Point3::new(0., 0., 1.), 1.);
    for (left, right, op, expected) in [
        (&a, &b, BooleanOperation::Intersection, 5. * PI / 12.),
        (&a, &n, BooleanOperation::Removal, 11. * PI / 12.),
        (&o, &n, BooleanOperation::Union, 9. * PI / 4.),
        (&o, &top, BooleanOperation::Removal, 11. * PI / 12.),
    ] {
        let solid = general_fuse(left, right, op, Tolerance::default())
            .expect("intersecting trims")
            .body;
        assert_solid(&solid, "polar boundaries");
        let value = weigh(&solid);
        assert!(
            (value - expected).abs() < 1e-4,
            "{op:?} {value} vs {expected}"
        );
    }
}

#[test]
fn a_loose_equator_vertex_does_not_erase_a_distinct_cut() {
    let mut a = sphere_ball(Point3::new(0., 0., 0.), 1.);
    assert!(a.vertices[0].tolerance.set_linear(1e-5));
    validate(&a).expect("the rim is exact despite the local allowance");
    for distance in [0.001, 0.01] {
        let b = sphere_ball(Point3::new(0., 0., distance), 1.);
        // Two equal spherical caps, each of height 1 - distance / 2.
        let h = 1. - distance / 2.;
        let lens = 2. * PI * h * h * (1. - h / 3.);
        for (op, expected) in [
            (BooleanOperation::Intersection, lens),
            (BooleanOperation::Removal, 4. * PI / 3. - lens),
        ] {
            let solid = general_fuse(&a, &b, op, Tolerance::default())
                .expect("the section lies well clear of the equator")
                .body;
            assert_solid(&solid, "near-equator section");
            assert!((weigh(&solid) - expected).abs() < 1e-7);
        }
    }
}
