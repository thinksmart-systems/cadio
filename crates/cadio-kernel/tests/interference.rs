//! Whether two bodies share space, and how much of it.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::interference::{exact_interference, interference, interference_with};
use cadio_kernel::loft::{LoftSection, loft_sections};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{Body, Plane, Point3, Profile, Tolerance, Vector3};

/// A box of the stated size, centred at the origin.
fn box_of(width: f64, depth: f64, thickness: f64) -> Body {
    extrude_on(
        &Profile::rectangle(width, depth),
        Plane::xy(),
        Limit::offset(thickness / 2.0),
        Limit::offset(thickness / 2.0),
        Tolerance::default(),
    )
    .expect("a box")
}

/// A 10 x 10 x 10 box whose centre sits at `x`, `y`.
fn box_at_xy(x: f64, y: f64) -> Body {
    let plane = Plane::new(
        Point3::new(x, y, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::rectangle(10.0, 10.0),
        plane,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box")
}

/// A 10 x 10 x 10 box whose centre sits at `x`.
fn box_at(x: f64) -> Body {
    let plane = Plane::new(
        Point3::new(x, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::rectangle(10.0, 10.0),
        plane,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box")
}

#[test]
fn two_boxes_that_share_two_millimetres_report_two_hundred_cubic_millimetres() {
    let hit = interference(&box_at(0.0), &box_at(8.0), Tolerance::default())
        .expect("a measurement")
        .expect("they overlap");
    assert!(
        (hit.overlap - 200.0).abs() < 20.0,
        "2 x 10 x 10 is 200, measured {}",
        hit.overlap
    );
    assert!(hit.samples > 0);
    assert!(hit.resolution > 0.0);
}

#[test]
fn two_boxes_with_space_between_them_report_nothing() {
    assert!(
        interference(&box_at(0.0), &box_at(20.0), Tolerance::default())
            .expect("a measurement")
            .is_none()
    );
}

#[test]
fn two_boxes_that_touch_report_nothing() {
    // Faces meet at x = 5 with no shared interior: abutting parts are not interference.
    assert!(
        interference(&box_at(0.0), &box_at(10.0), Tolerance::default())
            .expect("a measurement")
            .is_none()
    );
}

#[test]
fn a_body_with_itself_reports_its_own_volume() {
    let hit = interference(&box_at(0.0), &box_at(0.0), Tolerance::default())
        .expect("a measurement")
        .expect("a body shares its own space");
    assert!((hit.overlap - 1000.0).abs() < 60.0, "{}", hit.overlap);
}

/// An overlap thinner than a millimetre is still an overlap: the sampling box is the shared
/// space itself, so its steps follow that space rather than the bodies' size.
#[test]
fn a_half_millimetre_overlap_is_found() {
    let hit = interference(&box_at(0.0), &box_at(9.5), Tolerance::default())
        .expect("a measurement")
        .expect("half a millimetre of shared material");
    assert!(
        (hit.overlap - 50.0).abs() < 10.0,
        "0.5 x 10 x 10 is 50, measured {}",
        hit.overlap
    );
}

/// Two boxes meeting along an edge cross at no triangle and share no interior.
#[test]
fn two_boxes_touching_at_an_edge_report_nothing() {
    assert!(
        interference(
            &box_at_xy(0.0, 0.0),
            &box_at_xy(10.0, 10.0),
            Tolerance::default()
        )
        .expect("a measurement")
        .is_none()
    );
}

/// A part entirely inside another shares material with no triangle crossing at all: the
/// smaller body's own box is what gets sampled.
#[test]
fn a_part_entirely_inside_another_is_found() {
    let outer = box_of(20.0, 20.0, 2.0);
    let inner = box_of(4.0, 4.0, 0.5);
    let hit = interference(&outer, &inner, Tolerance::default())
        .expect("a measurement")
        .expect("a nested part shares material");
    assert!(
        (hit.overlap - 8.0).abs() < 1.0,
        "4 x 4 x 0.5 is 8, measured {}",
        hit.overlap
    );
}

#[test]
fn exact_overlapping_boxes_match_closed_form_and_validate() {
    let hit = exact_interference(&box_at(0.0), &box_at(8.0), Tolerance::default())
        .expect("exact interference")
        .expect("boxes overlap by 2 x 10 x 10");
    assert!(!hit.fallback_used);
    assert_eq!(hit.resolution, None);
    assert!(
        (hit.overlap_volume - 200.0).abs() < 1e-9,
        "expected 200.0, got {}",
        hit.overlap_volume
    );
    let shared = hit.shared_body.expect("exact intersection body");
    assert_eq!(validate(&shared), Ok(()));
}

#[test]
fn exact_touching_boxes_return_none() {
    assert!(
        exact_interference(&box_at(0.0), &box_at(10.0), Tolerance::default())
            .expect("face-touching boxes")
            .is_none()
    );
    assert!(
        exact_interference(
            &box_at_xy(0.0, 0.0),
            &box_at_xy(10.0, 10.0),
            Tolerance::default()
        )
        .expect("edge-touching boxes")
        .is_none()
    );
}

#[test]
fn exact_non_overlapping_boxes_return_none() {
    assert!(
        exact_interference(&box_at(0.0), &box_at(20.0), Tolerance::default())
            .expect("separated boxes")
            .is_none()
    );
}

#[test]
fn exact_nested_box_matches_inner_volume_and_validates() {
    let outer = box_of(20.0, 20.0, 2.0);
    let inner = box_of(4.0, 4.0, 0.5);
    let hit = exact_interference(&outer, &inner, Tolerance::default())
        .expect("nested boxes")
        .expect("inner box is inside outer");
    assert!(!hit.fallback_used);
    assert_eq!(hit.resolution, None);
    assert!(
        (hit.overlap_volume - 8.0).abs() < 1e-9,
        "expected 8.0, got {}",
        hit.overlap_volume
    );
    let shared = hit.shared_body.expect("exact intersection body");
    assert_eq!(validate(&shared), Ok(()));
}

#[test]
fn exact_crossing_cylinders_match_steinmetz_solid_and_validate() {
    let radius = 5.0;
    let tolerance = Tolerance::default();
    let about_z = extrude_on(
        &Profile::circle(radius),
        Plane::xy(),
        Limit::offset(6.0),
        Limit::offset(6.0),
        tolerance,
    )
    .expect("z-cylinder");
    let about_x = extrude_on(
        &Profile::circle(radius),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        ),
        Limit::offset(6.0),
        Limit::offset(6.0),
        tolerance,
    )
    .expect("x-cylinder");

    let hit = exact_interference(&about_z, &about_x, tolerance)
        .expect("exact cylinder-cylinder")
        .expect("crossing cylinders share Steinmetz solid");
    let closed = 16.0 / 3.0 * radius.powi(3);
    assert!(!hit.fallback_used);
    assert_eq!(hit.resolution, None);
    assert!(
        (hit.overlap_volume - closed).abs() <= closed * 1e-9,
        "expected {closed}, got {}",
        hit.overlap_volume
    );
    let shared = hit.shared_body.expect("exact intersection body");
    assert_eq!(validate(&shared), Ok(()));
}

#[test]
fn exact_curved_cylinder_and_box_match_closed_form_and_validate() {
    let radius = 3.0;
    let tolerance = Tolerance::default();
    let cyl = extrude_on(
        &Profile::circle(radius),
        Plane::xy(),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tolerance,
    )
    .expect("cylinder");
    let half_slab = extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::new(
            Point3::new(10.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.0),
        Limit::offset(2.0),
        tolerance,
    )
    .expect("half-space slab x >= 0, |z| <= 2");

    // Intersection is a half-cylinder of radius 3 and height 4: volume = 0.5 * pi * 9 * 4 = 18*pi.
    let hit = exact_interference(&cyl, &half_slab, tolerance)
        .expect("exact cylinder-box")
        .expect("half-cylinder overlap");
    let closed = 0.5 * std::f64::consts::PI * radius * radius * 4.0;
    assert!(!hit.fallback_used);
    assert_eq!(hit.resolution, None);
    assert!(
        (hit.overlap_volume - closed).abs() <= closed * 1e-9,
        "expected {closed}, got {}",
        hit.overlap_volume
    );
    let shared = hit.shared_body.expect("exact intersection body");
    assert_eq!(validate(&shared), Ok(()));
}

#[test]
fn stage3_fallback_measures_overlapping_freeform_nurbs_and_skips_touching_or_separated() {
    let tolerance = Tolerance::for_scale(5.0);
    let radii = [1.0, 0.55, 1.1, 0.8, 0.4];
    let sections: Vec<LoftSection> = radii
        .iter()
        .enumerate()
        .map(|(index, radius)| {
            LoftSection::new(
                Profile::circle(*radius),
                Plane::new(
                    Point3::new(0.0, 0.0, index as f64),
                    Vector3::new(0.0, 0.0, 1.0),
                    Vector3::new(1.0, 0.0, 0.0),
                ),
            )
        })
        .collect();
    let vase = loft_sections(&sections, tolerance).expect("free-form NURBS vase");

    // Half-box x >= 0, |y| <= 2, z in [0, 4]: overlaps the +x half of the vase.
    let overlapping_box = extrude_on(
        &Profile::rectangle(4.0, 4.0),
        Plane::new(
            Point3::new(2.0, 0.0, 2.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.0),
        Limit::offset(2.0),
        tolerance,
    )
    .expect("overlapping box");

    let hit = exact_interference(&vase, &overlapping_box, tolerance)
        .expect("stage-3 fallback")
        .expect("overlapping NURBS vase and box");
    let ray_estimate = interference_with(&vase, &overlapping_box, tolerance, 64)
        .expect("ray estimate")
        .expect("ray estimate overlap");
    assert!(hit.fallback_used, "expected Stage-3 fallback for NURBS-box");
    assert!(hit.shared_body.is_none());
    assert!(hit.resolution.is_some());
    assert!(hit.overlap_volume > 0.0);
    assert!(
        (hit.overlap_volume - ray_estimate.overlap).abs() < 1e-9,
        "expected {}, got {}",
        ray_estimate.overlap,
        hit.overlap_volume
    );

    // Touching at z = 0 (box occupies z in [-4, 0]) must return None.
    let touching_box = extrude_on(
        &Profile::rectangle(4.0, 4.0),
        Plane::new(
            Point3::new(0.0, 0.0, -2.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.0),
        Limit::offset(2.0),
        tolerance,
    )
    .expect("touching box");
    assert!(
        exact_interference(&vase, &touching_box, tolerance)
            .expect("touching NURBS-box")
            .is_none()
    );

    // Separated along x must return None.
    let separated_box = extrude_on(
        &Profile::rectangle(4.0, 4.0),
        Plane::new(
            Point3::new(10.0, 0.0, 2.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.0),
        Limit::offset(2.0),
        tolerance,
    )
    .expect("separated box");
    assert!(
        exact_interference(&vase, &separated_box, tolerance)
            .expect("separated NURBS-box")
            .is_none()
    );
}

#[test]
fn a_batch_preserves_pair_order_containment_and_local_refusals() {
    use cadio_kernel::interference::exact_interferences;

    let mut missing = box_at(0.);
    missing.shells.clear();
    let members = [
        box_at(0.),
        missing,
        box_at(8.),
        box_at(36.),
        box_of(2., 2., 2.),
    ];
    let tol = Tolerance::default();
    let mut batch = exact_interferences(&members, tol);
    for (i, one) in members.iter().enumerate() {
        for (j, other) in members.iter().enumerate().skip(i + 1) {
            assert_eq!(
                batch.next(),
                Some((i, j, exact_interference(one, other, tol)))
            );
        }
    }
    assert!(batch.next().is_none());
}

#[test]
fn thin_overlap_is_never_cleared() {
    let tolerance = Tolerance::default();
    let inner = cadio_kernel::torus(20., 2., tolerance).expect("inner ring");
    // The meridian disks intersect for centre distance < 4. Revolving the
    // 0.005 mm lens gives 0.092126 mm³, even when no grid ray samples it.
    for depth in [0.01, 0.005, 0.001, 0., -0.1] {
        let outer = cadio_kernel::torus(24. - depth, 2., tolerance).expect("outer ring");
        for (a, b) in [(&inner, &outer), (&outer, &inner)] {
            let result = exact_interference(a, b, tolerance);
            if depth <= 0. {
                assert!(result.expect("tangent or clear").is_none());
            } else {
                match result {
                    Ok(Some(hit)) => assert!(hit.overlap_volume > 0.),
                    Err(err) => assert!(err.to_string().contains("interior overlap")),
                    Ok(None) => panic!("cleared {depth} mm of penetration"),
                }
            }
        }
    }
}
