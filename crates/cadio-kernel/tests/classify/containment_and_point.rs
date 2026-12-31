use super::*;

// ---------------------------------------------------------------------------------------------
// Containment in a face's own parameters.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_plane_face_carries_its_own_rectangle_and_its_own_rim() {
    let body = box_body(20.0, 20.0, 2.0, Tolerance::default());
    let tolerance = Tolerance::default();
    let face = cap_at(&body, 2.0);
    assert!(point_in_face_uv(
        &body,
        face,
        uv_of(&body, face, Point3::new(0.0, 0.0, 2.0), tolerance),
        tolerance
    ));
    assert!(!point_in_face_uv(
        &body,
        face,
        uv_of(&body, face, Point3::new(11.0, 0.0, 2.0), tolerance),
        tolerance
    ));
    // The rim is part of a closed region, so a point exactly on it is on the face.
    for point in [
        Point3::new(10.0, 0.0, 2.0),
        Point3::new(10.0, 10.0, 2.0),
        Point3::new(-10.0, 10.0, 2.0),
    ] {
        assert!(
            point_in_face_uv(&body, face, uv_of(&body, face, point, tolerance), tolerance),
            "{point:?} is on the cap's boundary"
        );
    }
}

#[test]
fn a_concave_face_excludes_the_region_its_trim_cuts_away() {
    // An L-shaped plate: its cap is one concave loop, and the notch is not the face.
    let l_shape = Profile::polyline(&[
        Point2::new(-5.0, -5.0),
        Point2::new(5.0, -5.0),
        Point2::new(5.0, -1.0),
        Point2::new(-1.0, -1.0),
        Point2::new(-1.0, 5.0),
        Point2::new(-5.0, 5.0),
    ])
    .expect("an L is a profile");
    let body = extrude(
        &l_shape,
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("an L extrudes");
    let tolerance = Tolerance::default();
    let face = cap_at(&body, 1.0);
    for (point, inside) in [
        (Point3::new(-3.0, 3.0, 1.0), true),
        (Point3::new(0.0, -3.0, 1.0), true),
        (Point3::new(3.0, 3.0, 1.0), false),
        (Point3::new(3.0, -3.0, 1.0), true),
        (Point3::new(3.0, 0.0, 1.0), false),
        // Exactly on the notch's own walls: a boundary point of the face.
        (Point3::new(-1.0, 3.0, 1.0), true),
        (Point3::new(3.0, -1.0, 1.0), true),
        // The reflex corner itself.
        (Point3::new(-1.0, -1.0, 1.0), true),
    ] {
        let uv = uv_of(&body, face, point, tolerance);
        assert_eq!(
            point_in_face_uv(&body, face, uv, tolerance),
            inside,
            "{point:?} at {uv:?}"
        );
    }
}

#[test]
fn a_plate_cap_keeps_its_hole_out_of_the_face() {
    let body = holed_plate(Tolerance::default());
    let tolerance = Tolerance::default();
    let face = cap_at(&body, 2.0);
    assert!(face.states_holes(), "the cap says which loop is the hole");
    for (point, inside) in [
        // Between the hole and the border: material.
        (Point3::new(8.0, 0.0, 2.0), true),
        (Point3::new(0.0, -8.0, 2.0), true),
        // Inside the hole: not the face.
        (Point3::new(0.0, 0.0, 2.0), false),
        (Point3::new(3.0, 0.0, 2.0), false),
        // On the hole's own rim: the face's boundary.
        (Point3::new(5.0, 0.0, 2.0), true),
        (Point3::new(0.0, 5.0, 2.0), true),
        // Outside the plate altogether.
        (Point3::new(12.0, 0.0, 2.0), false),
    ] {
        let uv = uv_of(&body, face, point, tolerance);
        assert_eq!(
            point_in_face_uv(&body, face, uv, tolerance),
            inside,
            "{point:?}"
        );
    }
}

#[test]
fn a_cylinder_band_and_its_caps_read_their_own_parameters() {
    let body = cylinder_body(5.0, 5.0, Tolerance::default());
    let tolerance = Tolerance::default();
    let wall = faces(&body)
        .into_iter()
        .find(|face| {
            body.surface(face.surface)
                .map(|surface| surface.period().0.is_some())
                .unwrap_or(false)
        })
        .expect("the cylinder has a wall");
    let (u, v) = uv_of(&body, wall, Point3::new(5.0, 0.0, 0.0), tolerance);
    assert!(point_in_face_uv(&body, wall, (u, v), tolerance));
    // A whole turn of the same parameter is the same place on the surface.
    assert!(point_in_face_uv(&body, wall, (u + TAU, v), tolerance));
    assert!(point_in_face_uv(&body, wall, (u - TAU, v), tolerance));
    // Past the band's own end: off the face.
    assert!(!point_in_face_uv(&body, wall, (u, v + 10.0), tolerance));
    assert!(!point_in_face_uv(&body, wall, (u, v - 10.0), tolerance));

    // The caps name their plane with a single parameter per direction — a placeholder rather than a
    // piece — and the trim is what says the disc belongs to the face.
    let cap = cap_at(&body, 5.0);
    for (point, inside) in [
        (Point3::new(2.0, 0.0, 5.0), true),
        (Point3::new(0.0, -4.0, 5.0), true),
        (Point3::new(5.0, 0.0, 5.0), true),
        (Point3::new(6.0, 0.0, 5.0), false),
    ] {
        let uv = uv_of(&body, cap, point, tolerance);
        assert_eq!(
            point_in_face_uv(&body, cap, uv, tolerance),
            inside,
            "{point:?}"
        );
    }
}

#[test]
fn a_spherical_cap_carries_one_side_of_its_rim_and_not_the_other() {
    let body = lens(Tolerance::default());
    let tolerance = Tolerance::default();
    let face = faces(&body)[0];
    // The face is the cap of its own sphere that is inside the other ball, so the near pole is on
    // it and the far pole is not.
    for (point, inside) in [
        (Point3::new(1.0, 0.0, 0.0), true),
        (Point3::new(0.0, 1.0, 0.0), false),
        (Point3::new(0.0, 0.0, 1.0), false),
        (Point3::new(-1.0, 0.0, 0.0), false),
    ] {
        let uv = uv_of(&body, face, point, tolerance);
        assert_eq!(
            point_in_face_uv(&body, face, uv, tolerance),
            inside,
            "{point:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Classification of a point.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_box_classifies_material_void_and_its_own_wall() {
    let body = box_body(20.0, 20.0, 2.0, Tolerance::default());
    let tolerance = Tolerance::default();
    assert_eq!(
        classify_point(&body, Point3::new(0.0, 0.0, 0.0), tolerance),
        Ok(PointLocation::Inside)
    );
    assert_eq!(
        classify_point(&body, Point3::new(0.0, 0.0, 5.0), tolerance),
        Ok(PointLocation::Outside)
    );
    assert_eq!(
        classify_point(&body, Point3::new(-9.5, 0.0, 0.0), tolerance),
        Ok(PointLocation::Inside)
    );
    // Points on a wall, on an edge and on a corner are boundary, not a parity question.
    for point in [
        Point3::new(0.0, 0.0, 2.0),
        Point3::new(10.0, 0.0, 0.0),
        Point3::new(10.0, 10.0, 0.0),
        Point3::new(10.0, 10.0, 2.0),
    ] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn a_concave_body_classifies_its_notch_as_void() {
    let l_shape = Profile::polyline(&[
        Point2::new(-5.0, -5.0),
        Point2::new(5.0, -5.0),
        Point2::new(5.0, -1.0),
        Point2::new(-1.0, -1.0),
        Point2::new(-1.0, 5.0),
        Point2::new(-5.0, 5.0),
    ])
    .expect("an L is a profile");
    let body = extrude(
        &l_shape,
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("an L extrudes");
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(-3.0, 3.0, 0.0), PointLocation::Inside),
        (Point3::new(0.0, -3.0, 0.0), PointLocation::Inside),
        (Point3::new(3.0, 3.0, 0.0), PointLocation::Outside),
        (Point3::new(3.0, 3.0, 3.0), PointLocation::Outside),
    ] {
        assert_eq!(
            classify_point(&body, point, tolerance),
            Ok(expected),
            "{point:?}"
        );
    }
    // On the notch's own wall, and on the reflex corner's two lines.
    for point in [
        Point3::new(-1.0, 3.0, 0.0),
        Point3::new(3.0, -1.0, 0.0),
        Point3::new(-1.0, -1.0, 0.0),
    ] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn a_cylinder_classifies_its_material_its_void_and_its_wall() {
    let body = cylinder_body(5.0, 5.0, Tolerance::default());
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(0.0, 0.0, 0.0), PointLocation::Inside),
        (Point3::new(3.0, 0.0, 4.0), PointLocation::Inside),
        (Point3::new(0.0, 0.0, 6.0), PointLocation::Outside),
        (Point3::new(6.0, 0.0, 0.0), PointLocation::Outside),
        (Point3::new(0.0, 0.0, -7.0), PointLocation::Outside),
    ] {
        assert_eq!(
            classify_point(&body, point, tolerance),
            Ok(expected),
            "{point:?}"
        );
    }
    for point in [
        Point3::new(5.0, 0.0, 0.0),
        Point3::new(0.0, 5.0, 3.0),
        Point3::new(0.0, 0.0, 5.0),
        Point3::new(5.0, 0.0, -5.0),
    ] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn a_plate_bored_through_separates_material_its_bore_and_its_wall() {
    let plate = box_body(20.0, 20.0, 2.0, Tolerance::default());
    let body = boolean::cut_through_hole(&plate, boolean::Hole::at(0.0, 0.0, 4.0))
        .expect("a hole through a plate");
    let tolerance = Tolerance::default();
    for (point, expected) in [
        // Material between the bore and the plate's own wall.
        (Point3::new(8.0, 0.0, 0.0), PointLocation::Inside),
        (Point3::new(0.0, -7.0, 1.5), PointLocation::Inside),
        // The bore itself: the plate is not there.
        (Point3::new(0.0, 0.0, 0.0), PointLocation::Outside),
        (Point3::new(2.0, 0.0, 0.0), PointLocation::Outside),
        (Point3::new(0.0, 0.0, 3.0), PointLocation::Outside),
    ] {
        assert_eq!(
            classify_point(&body, point, tolerance),
            Ok(expected),
            "{point:?}"
        );
    }
    for point in [
        Point3::new(4.0, 0.0, 0.0),
        Point3::new(0.0, 4.0, 1.0),
        Point3::new(-4.0, 0.0, -2.0),
    ] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn a_two_sphere_lens_classifies_its_own_material() {
    let body = lens(Tolerance::default());
    let tolerance = Tolerance::default();
    for (point, expected) in [
        // The lens's own middle: inside both balls.
        (Point3::new(0.5, 0.0, 0.0), PointLocation::Inside),
        (Point3::new(0.5, 0.0, 0.4), PointLocation::Inside),
        // Inside one ball and outside the other, on each side.
        (Point3::new(-0.5, 0.0, 0.0), PointLocation::Outside),
        (Point3::new(1.5, 0.0, 0.0), PointLocation::Outside),
        (Point3::new(0.5, 0.0, 0.9), PointLocation::Outside),
        (Point3::new(0.5, 0.0, -0.9), PointLocation::Outside),
    ] {
        assert_eq!(
            classify_point(&body, point, tolerance),
            Ok(expected),
            "{point:?}"
        );
    }
    // A point on the rim, which both caps share, and one on each cap's own middle.
    for point in [
        Point3::new(0.5, (0.75f64).sqrt(), 0.0),
        Point3::new(0.5, 0.0, (0.75f64).sqrt()),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 0.0, 0.0),
    ] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn a_free_form_ball_classifies_against_its_two_patches() {
    let body = nurbs_ball(2.0);
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(0.0, 0.0, 0.0), PointLocation::Inside),
        (Point3::new(0.5, -0.5, 0.5), PointLocation::Inside),
        (Point3::new(0.0, 0.0, 3.0), PointLocation::Outside),
        (Point3::new(-3.0, 0.0, 0.0), PointLocation::Outside),
    ] {
        assert_eq!(
            classify_point(&body, point, tolerance),
            Ok(expected),
            "{point:?}"
        );
    }
    for point in [Point3::new(2.0, 0.0, 0.0), Point3::new(0.0, 0.0, 2.0)] {
        assert_boundary(&body, point, tolerance);
    }
}

#[test]
fn classification_does_not_change_with_the_model_scale() {
    for scale in [1e-3, 1.0, 1e4] {
        let tolerance = Tolerance::for_scale(scale);
        let body = box_body(20.0 * scale, 20.0 * scale, 2.0 * scale, tolerance);
        for (offset, expected) in [
            (0.0, PointLocation::Inside),
            (1.0, PointLocation::Inside),
            (3.0, PointLocation::Outside),
        ] {
            let point = Point3::new(0.3 * scale, -0.4 * scale, offset * scale);
            assert_eq!(
                classify_point(&body, point, tolerance),
                Ok(expected),
                "scale {scale} at {point:?}"
            );
        }
        // The wall of the model, whichever scale it is drawn at.
        assert_boundary(
            &body,
            Point3::new(0.3 * scale, -0.4 * scale, 2.0 * scale),
            tolerance,
        );
    }
}

#[test]
fn a_sheet_and_a_wire_are_refused_by_name() {
    let solid = box_body(4.0, 4.0, 1.0, Tolerance::default());
    for (kind, words) in [
        (BodyKind::Sheet, "encloses nothing"),
        (BodyKind::Wire, "no faces"),
    ] {
        let mut body = solid.clone();
        body.kind = kind;
        match classify_point(&body, Point3::new(0.0, 0.0, 0.0), Tolerance::default()) {
            Err(KernelError::Unsupported { reason, .. }) => {
                assert!(
                    reason.contains(words),
                    "{kind:?} is refused in words that say why: {reason}"
                );
            }
            other => panic!("{kind:?} encloses nothing and is refused: {other:?}"),
        }
    }
}

#[test]
fn classification_is_a_function_of_the_body_alone() {
    let body = lens(Tolerance::default());
    let tolerance = Tolerance::default();
    let point = Point3::new(0.5, 0.1, 0.1);
    let first = classify_point(&body, point, tolerance);
    for _ in 0..3 {
        assert_eq!(classify_point(&body, point, tolerance), first);
    }
    let face = faces(&body)[0];
    let interior = sample_interior_point(&body, face, tolerance);
    assert!(interior.is_some(), "the first cap has an interior point");
    for _ in 0..3 {
        assert_eq!(sample_interior_point(&body, face, tolerance), interior);
    }
    let nearest = point_body_distance(&body, point, tolerance);
    for _ in 0..3 {
        assert_eq!(point_body_distance(&body, point, tolerance), nearest);
    }
    // The rays are reported in an order, too: a ray's hits depend only on its own geometry.
    let ray = ray_face_hits(&body, face, point, Vector3::new(1.0, 0.3, 0.2), tolerance);
    for _ in 0..3 {
        assert_eq!(
            ray_face_hits(&body, face, point, Vector3::new(1.0, 0.3, 0.2), tolerance),
            ray
        );
    }
}

// ---------------------------------------------------------------------------------------------
// A point inside every face.
// ---------------------------------------------------------------------------------------------

#[test]
fn every_face_of_a_body_offers_an_interior_point() {
    let tolerance = Tolerance::default();
    let filleted = cadio_kernel::fillet_four_body::body(20.0, 10.0, 10.0, 2.0).expect("a fillet");
    for (name, body) in [
        ("a box", box_body(20.0, 20.0, 2.0, tolerance)),
        ("a holed plate", holed_plate(tolerance)),
        ("a cylinder", cylinder_body(5.0, 5.0, tolerance)),
        ("a lens", lens(tolerance)),
        ("a four-edge fillet", filleted),
    ] {
        for face in faces(&body) {
            let Some((point, uv)) = sample_interior_point(&body, face, tolerance) else {
                panic!("{name}: face {:?} has no interior point", face.id);
            };
            assert!(
                point_in_face_uv(&body, face, uv, tolerance),
                "{name}: {uv:?} on face {:?} is inside the trim",
                face.id
            );
            let surface = body.surface(face.surface).expect("a surface");
            let projection = surface
                .closest_point(point, None, tolerance.linear())
                .expect("the surface answers");
            assert!(
                projection.distance <= tolerance.linear(),
                "{name}: {point:?} stands {} off face {:?}",
                projection.distance,
                face.id
            );
            // The point is on the face's own surface at the parameters it was asked at.
            let at = surface.eval(uv.0, uv.1).point;
            assert!(at.distance(point) <= tolerance.linear(), "{name}: {at:?}");
        }
    }
}

#[test]
fn a_narrow_band_on_a_closed_spline_keeps_an_interior_sample() {
    // Lift the same rational circle to two oblique planes on a unit cylinder.
    let circle = hemisphere(1., true);
    let mut ring: Vec<_> = circle.control.iter().map(|row| row[0]).collect();
    *ring.last_mut().unwrap() = ring[0];
    let weights: Vec<_> = circle.weights.iter().map(|row| row[0]).collect();
    let wall = NurbsSurface::new(
        2,
        1,
        ring.iter()
            .map(|p| vec![*p, Point3::new(p.x, p.y, 1.)])
            .collect(),
        weights.iter().map(|w| vec![*w, *w]).collect(),
        circle.knots_u.clone(),
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let rim = |z: f64, slope: f64, sense| {
        let points = ring
            .iter()
            .map(|p| Point3::new(p.x, p.y, z + slope * p.x))
            .collect();
        let c = NurbsCurve::new(2, points, weights.clone(), circle.knots_u.clone()).unwrap();
        (false, vec![(CurveDef::Nurbs(c), None, sense)])
    };
    let body = one_face_body(
        SurfaceDef::nurbs(wall),
        None,
        vec![
            rim(0.30, -0.003, Sense::Forward),
            rim(0.33, 0.003, Sense::Reversed),
        ],
    );
    let (p, _) = sample_interior_point(&body, &body.shells[0].faces[0], body.tolerance)
        .expect("between both winding trims");
    assert!(0.30 - 0.003 * p.x < p.z && p.z < 0.33 + 0.003 * p.x);
}

#[test]
fn a_small_spline_cap_keeps_seeds_between_its_latitude_and_pole() {
    let r = 0.02_f64;
    let z = (1. - r * r).sqrt();
    for domain in [None, Some(Domain::new(0., 1., 0., 1.))] {
        let body = one_face_body(
            SurfaceDef::nurbs(hemisphere(1., true)),
            domain,
            vec![(false, vec![(latitude(r, z), None, Sense::Forward)])],
        );
        let (p, _) = sample_interior_point(&body, &body.shells[0].faces[0], body.tolerance)
            .expect("inside the cap");
        assert!(p.z > z + body.tolerance.linear() && p.z <= 1., "{p:?}");
    }
}
