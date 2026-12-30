use super::*;
use cadio_kernel::ssi::{SsiOutcome, intersect_surfaces};

#[test]
fn circular_contact_keeps_exactly_the_selected_sheets() {
    use BooleanOperation::*;
    let origin = Point3::new(0., 0., 0.);
    let z = vector(0., 0., 1.);
    let tol = Tolerance::for_scale(20.);
    let ring = torus(origin, 6., 2.);
    let shaft = cylinder(origin, z, 4., 10.);
    let sleeve = cylinder(origin, z, 8., 10.);
    let plate = boxed(Point3::new(0., 0., 3.), vector(20., 20., 2.));
    let above = torus(Point3::new(0., 0., 4.), 6., 2.);
    let nested = torus(origin, 7., 1.);
    let solid = |a, b, op, expected: f64| {
        let result = general_fuse(a, b, op, tol).unwrap();
        assert_solid(&result.body, "retained tangent boundary");
        assert!((mass::try_volume(&result.body).unwrap() - expected).abs() < 1e-8);
    };
    let refused = |a, b, op, why: &str| {
        let err = general_fuse(a, b, op, tol).unwrap_err();
        assert!(err.to_string().contains(why), "{err}");
    };
    // External contact: no common material and no manifold union.
    // The inner equator is also the boundary between two chart rows.
    let volume = 48. * PI * PI;
    for (body, v) in [(&shaft, 160. * PI), (&plate, 800.), (&above, volume)] {
        for (a, b) in [(&ring, body), (body, &ring)] {
            refused(a, b, Intersection, "leaves no boundary");
            refused(a, b, Union, "zero-thickness web");
        }
        solid(&ring, body, Removal, volume);
        solid(body, &ring, Removal, v);
    }
    // A set difference can be the whole ring. A cut feature must remove material.
    let err = cadio_kernel::boolean::cut(&ring, &shaft).unwrap_err();
    assert!(err.to_string().contains("removes nothing"), "{err}");
    // Internal contact: only the difference would leave a zero-thickness wall.
    for (outer, inner, large, small) in [
        (&sleeve, &ring, 640. * PI, volume),
        (&ring, &nested, volume, 14. * PI * PI),
    ] {
        for (a, b) in [(inner, outer), (outer, inner)] {
            solid(a, b, Intersection, small);
            solid(a, b, Union, large);
        }
        refused(inner, outer, Removal, "leaves no boundary");
        refused(outer, inner, Removal, "zero-thickness web");
    }
}

#[test]
fn near_contact_projects_the_arc_without_turning_it_into_a_stored_rim() {
    use BooleanOperation::{Removal, Union};
    let tol = Tolerance::for_scale(20.);
    let delta = tol.linear() / 2.;
    let origin = Point3::default();
    let z = vector(0., 0., 1.);
    let ring = torus(origin, 6., 2.);
    let plate = boxed(Point3::new(0., 0., 3. + delta), vector(20., 20., 2.));
    let shaft = cylinder(origin, z, 4. - delta, 10.);
    let above = torus(Point3::new(0., 0., 4. + delta), 6., 2.);
    // The contact circle is a witness, never an edge of the displaced face.
    let arc = CurveDef::circle(Point3::new(0., 0., 2.), z, 6.);
    let plane = SurfaceDef::plane(Point3::new(0., 0., 2. + delta), z);
    assert!(cadio_kernel::pcurve::curve_on(&plane, &arc).is_none());
    for body in [&plate, &shaft, &above] {
        for (a, b) in [(body, &ring), (&ring, body)] {
            let kept = general_fuse(a, b, Removal, tol).unwrap().body;
            assert_solid(&kept, "near contact");
            assert!((mass::try_volume(&kept).unwrap() - mass::try_volume(a).unwrap()).abs() < 1e-8);
            let err = general_fuse(a, b, Union, tol).unwrap_err();
            assert!(err.to_string().contains("zero-thickness web"), "{err}");
        }
    }
    // The remaining arcs miss the seam and the midpoint of each quadrant.
    let punch = boxed(Point3::new(0., 0., 3.), vector(11.96, 11.96, 4.));
    let frame = general_fuse(&plate, &punch, Removal, tol)
        .unwrap()
        .body
        .rotated(31.);
    for (a, b) in [(&frame, &ring), (&ring, &frame)] {
        let gap = cadio_kernel::gap::bodies_gap(a, b, tol).unwrap();
        assert!(gap.distance <= tol.linear(), "{}", gap.distance);
    }
    let clear = boxed(
        Point3::new(0., 0., 3. + 2. * tol.linear()),
        vector(20., 20., 2.),
    );
    assert_eq!(
        general_fuse(&ring, &clear, Union, tol)
            .unwrap()
            .body
            .shells
            .len(),
        2
    );
}

#[test]
fn contact_is_clipped_to_the_shared_arc_in_either_order() {
    let tol = Tolerance::for_scale(20.);
    let origin = Point3::new(0., 0., 0.);
    let z = vector(0., 0., 1.);
    let ring = SurfaceDef::torus(origin, z, 6., 2.);
    let shaft = SurfaceDef::cylinder(origin, z * -1., 4.);
    let d = Domain::new(0.31, 0.3101, PI - 0.2, PI + 0.2);
    let full = Domain::new(0., TAU, -1., 1.);
    for (a, da, b, db) in [(&ring, d, &shaft, full), (&shaft, full, &ring, d)] {
        let SsiOutcome::TangentCircle { arcs } = intersect_surfaces(a, da, b, db, tol).unwrap()
        else {
            panic!("lost a narrow interval");
        };
        let [CurveDef::Circle { span, .. }] = &arcs[..] else {
            panic!("{arcs:?}")
        };
        assert!((*span - 0.0001).abs() < 1e-10);
    }
    let away = Domain::new(0., TAU, 0.5, 1.);
    assert!(matches!(
        intersect_surfaces(&ring, d, &shaft, away, tol).unwrap(),
        SsiOutcome::Disjoint
    ));
}

#[test]
fn a_planar_patch_only_reports_the_part_of_the_contact_it_carries() {
    let tol = Tolerance::for_scale(20.);
    let z = vector(0., 0., 1.);
    let ring = SurfaceDef::torus(Point3::new(0., 0., 0.), z, 6., 2.);
    let d = Domain::new(0., TAU, 0., TAU);
    let at = |height, bound| {
        let plane = SurfaceDef::plane(Point3::new(0., 0., height), z);
        intersect_surfaces(&plane, Domain::new(bound, 7., -7., 7.), &ring, d, tol).unwrap()
    };
    let SsiOutcome::TangentCircle { arcs } = at(2., 3.) else {
        panic!("clipped cap")
    };
    let span: f64 = arcs
        .iter()
        .map(|arc| match arc {
            CurveDef::Circle { span, .. } => span.abs(),
            _ => panic!("expected circular arc"),
        })
        .sum();
    assert!((span - TAU / 3.).abs() < 1e-12);
    assert!(matches!(at(2., 6.), SsiOutcome::TangentPoint { .. }));
    assert!(matches!(at(2., 6.01), SsiOutcome::Disjoint));
    assert!(matches!(
        at(2. + 10. * tol.linear(), 3.),
        SsiOutcome::Disjoint
    ));
}

#[test]
fn a_third_solid_may_cover_but_cannot_hide_an_exposed_circular_pinch() {
    use cadio_kernel::fuse::{FuseOptions, general_fuse_many};
    let tol = Tolerance::for_scale(20.);
    let z = vector(0., 0., 1.);
    let origin = Point3::default();
    let ring = torus(origin, 6., 2.);
    let shaft = cylinder(origin, z, 4., 10.);
    let join = |third: &Body| {
        general_fuse_many(
            &[&ring, third, &shaft],
            BooleanOperation::Union,
            FuseOptions::default(),
            tol,
        )
    };
    // The boss is inside the shaft. It cannot repair the contact at its outer wall.
    let boss = cylinder(origin, z, 2., 6.);
    let Err(error) = join(&boss) else {
        panic!("buried boss left the circular pinch exposed")
    };
    assert!(error.to_string().contains("zero-thickness web"), "{error}");
    let cover = cylinder(origin, z, 9., 12.);
    let result = join(&cover).unwrap();
    assert_solid(&result.body, "buried tangent contact");
    assert!((mass::try_volume(&result.body).unwrap() - 972. * PI).abs() < 1e-8);
}

#[test]
fn an_opening_can_hide_the_middle_of_a_tangent_arc_without_removing_the_pinch() {
    use BooleanOperation::{Removal, Union};
    let tol = Tolerance::for_scale(20.);
    let centre = Point3::new(0., 0., 3.);
    let ring = torus(Point3::default(), 6., 2.);
    let plate = boxed(centre, vector(20., 20., 2.));
    // Rotating the opening moves the surviving arcs off the chart seams.
    // At 12 mm only four points remain. A wider opening has positive clearance.
    for (width, degrees) in [
        (11.99, 0.),
        (11.9999, 0.),
        (11.96, 17.),
        (11.999, 17.),
        (11.99998, 17.),
        (12., 17.),
        (12.5, 0.),
        (12.5, 17.),
    ] {
        let punch = boxed(centre, vector(width, width, 4.));
        let frame = general_fuse(&plate, &punch, Removal, tol)
            .unwrap()
            .body
            .rotated(degrees);
        // In a radial section the nearest point on the opening lies 2 mm
        // above the tube centre, with horizontal offset max(width/2 - 6, 0).
        let clearance = 2_f64.hypot((width / 2. - 6.).max(0.)) - 2.;
        for (a, b) in [(&ring, &frame), (&frame, &ring)] {
            let gap = cadio_kernel::gap::bodies_gap(a, b, tol).unwrap();
            assert!(
                (gap.distance - clearance).abs() < tol.linear(),
                "{width} mm at {degrees} degrees: {}",
                gap.distance
            );
            let union = general_fuse(a, b, Union, tol);
            if width < 12. {
                // The window wall has isolated hits at the top of the ring.
                // No volume crosses that rim in either direction.
                let kept = general_fuse(a, b, Removal, tol).unwrap().body;
                assert_eq!(kept.shells.len(), 1);
                let volume = mass::try_volume(a).unwrap();
                assert!((mass::try_volume(&kept).unwrap() - volume).abs() < 1e-8);
                let err = union.unwrap_err();
                assert!(err.to_string().contains("zero-thickness web"), "{err}");
            } else {
                let body = union.unwrap().body;
                let expected = 48. * PI * PI + 2. * (400. - width * width);
                assert_eq!(body.shells.len(), 2);
                assert!((mass::try_volume(&body).unwrap() - expected).abs() < 1e-8);
            }
        }
    }
}

#[test]
fn a_local_contact_within_tolerance_does_not_establish_a_whole_circle() {
    let z = vector(0., 0., 1.);
    let centre = Point3::default();
    let tol = Tolerance::for_scale(20.);
    let full = Domain::new(0., TAU, 0., TAU);
    let ring = SurfaceDef::torus(centre, z, 6., 2.);
    let plane = SurfaceDef::plane(centre + z * 2., z);
    let bound = 6. + tol.linear() / 2.;
    for (lo, hi) in [(-7., -bound), (bound, 7.)] {
        let patch = Domain::new(lo, hi, -7., 7.);
        assert!(matches!(
            intersect_surfaces(&plane, patch, &ring, full, tol).unwrap(),
            SsiOutcome::TangentPoint { .. }
        ));
    }
    let tol = Tolerance::stated(1e-6, 1e-4, 1e-4).unwrap();
    let a = SurfaceDef::torus(centre, z, 100., 1.);
    let b = SurfaceDef::torus(centre, vector(0., 9e-5, 1.), 102., 1.);
    for (a, b) in [(&a, &b), (&b, &a)] {
        assert!(cadio_kernel::overlap::classify_surfaces(a, b, tol).is_none());
    }
}
