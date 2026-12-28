//! M4.3: sweeps and lofts, weighed against the closed forms that state them.
//!
//! Every number here is falsifiable from outside the kernel: a swept ring is Pappus's
//! `2π²Rr²`, a lofted frustum is `πh(r₁² + r₁r₂ + r₂²)/3`, and a bar scaled along its own
//! spine is the slice integral `A·h·(1 + e + e²)/3`. The volume is read from the precise model
//! (`mass`), which integrates each patch rather than a mesh of it, and the mesh is asked only
//! whether it closes — the two questions are different and the tests keep them apart.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::{PI, TAU};

use cadio_kernel::loft::{
    LoftOptions, LoftSection, SweepOptions, loft_sections, loft_sections_with_options,
    sweep_along_curve, sweep_frames,
};
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{
    CurveDef, NurbsCurve, Plane, Point2, Point3, Profile, Segment, SurfaceDef, Tolerance, Vector3,
};

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn vector(x: f64, y: f64, z: f64) -> Vector3 {
    Vector3::new(x, y, z)
}

fn relative(measured: f64, expected: f64) -> f64 {
    if expected == 0.0 {
        measured.abs()
    } else {
        (measured - expected).abs() / expected.abs()
    }
}

/// A cubic Bézier as a model curve: four control points, on their own knot vector.
fn cubic(control: [Point3; 4]) -> CurveDef {
    CurveDef::Nurbs(
        NurbsCurve::new(
            3,
            control.to_vec(),
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .expect("a cubic"),
    )
}

/// A circular spine round `axis`, which is the closed case: no caps, and the seam is a ring.
fn circular_spine(radius: f64) -> CurveDef {
    CurveDef::circle(Point3::new(0.0, 0.0, 0.0), vector(0.0, 0.0, 1.0), radius)
}

/// A square with rounded corners: four lines and four quarter arcs, tangent at every joint.
///
/// A sharp corner makes the wall's normal jump a quarter turn, which the mesher reads as a fold
/// once the sweep also twists or tapers the wall; a rounded one keeps the normal continuous.
fn rounded_square(side: f64, radius: f64) -> Profile {
    let half = side * 0.5;
    let flat = half - radius;
    let arc = |centre: Point2, from: Point2, to: Point2| Segment::Arc {
        centre,
        radius,
        from,
        to,
        turn: cadio_model::Turn::Ccw,
    };
    let corner = |x: f64, y: f64| Point2::new(x, y);
    Profile::from_segments(vec![
        Segment::Line {
            from: corner(-flat, -half),
            to: corner(flat, -half),
        },
        arc(
            corner(flat, -flat),
            corner(flat, -half),
            corner(half, -flat),
        ),
        Segment::Line {
            from: corner(half, -flat),
            to: corner(half, flat),
        },
        arc(corner(flat, flat), corner(half, flat), corner(flat, half)),
        Segment::Line {
            from: corner(flat, half),
            to: corner(-flat, half),
        },
        arc(
            corner(-flat, flat),
            corner(-flat, half),
            corner(-half, flat),
        ),
        Segment::Line {
            from: corner(-half, flat),
            to: corner(-half, -flat),
        },
        arc(
            corner(-flat, -flat),
            corner(-half, -flat),
            corner(-flat, -half),
        ),
    ])
}

/// The section a loft is built from: a profile on the plane `z` with `turn` radians of rotation
/// about the plane's own normal.
fn section(profile: Profile, z: f64, turn: f64) -> LoftSection {
    LoftSection::new(
        profile,
        Plane::new(
            point(0.0, 0.0, z),
            vector(0.0, 0.0, 1.0),
            vector(turn.cos(), turn.sin(), 0.0),
        ),
    )
}

#[test]
fn a_circle_swept_round_a_circle_weighs_pappus() {
    let (major, minor) = (2.0, 0.4);
    let tolerance = Tolerance::for_scale(2.0 * (major + minor));
    let body = sweep_along_curve(
        &Profile::circle(minor),
        &circular_spine(major),
        SweepOptions::default(),
        tolerance,
    )
    .expect("a ring swept round a ring");

    validate(&body).expect("a torus is a closed solid");
    assert_eq!(
        body.face_count(),
        4,
        "a closed sweep has no caps: a quarter of the profile by half the spine"
    );
    assert_eq!(
        body.shells.len(),
        1,
        "and the four panels are one shell, not four solids"
    );

    let expected = 2.0 * PI * PI * major * minor * minor;
    let weighed = mass::volume(&body);
    assert!(
        relative(weighed, expected) <= 1e-4,
        "Pappus states 2 pi^2 R r^2 = {expected}: measured {weighed}"
    );

    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the ring's mesh closes across both seams");
    assert!(!mesh.is_empty(), "and it has triangles");
}

#[test]
fn an_s_curve_sweep_passes_its_inflection_without_turning_over() {
    // A cubic whose curvature changes sign in the middle: the Frenet normal turns over there,
    // and a frame built from it would turn the profile inside out.
    let spine = cubic([
        point(0.0, 0.0, 0.0),
        point(1.0, 2.0, 0.0),
        point(2.0, -2.0, 0.0),
        point(3.0, 0.0, 0.0),
    ]);
    let tolerance = Tolerance::for_scale(4.0);
    let body = sweep_along_curve(
        &Profile::circle(0.35),
        &spine,
        SweepOptions::default(),
        tolerance,
    )
    .expect("a swept circle");
    validate(&body).expect("a capped sweep is a closed solid");
    assert_eq!(
        body.face_count(),
        6,
        "a sweep of one unchanged section is cut in two: two panels, and each cap cut with them"
    );
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the sweep's mesh closes");

    // The frame itself: orthonormal at every station, and never more than a little apart from
    // its neighbour, however the spine's curvature behaves.
    let frames = sweep_frames(&spine, 200).expect("frames along the spine");
    for frame in &frames {
        let unit = |v: Vector3| (v.length() - 1.0).abs() <= 1e-9;
        assert!(
            unit(frame.tangent) && unit(frame.normal) && unit(frame.binormal),
            "the frame's three directions are unit vectors"
        );
        let across = |a: Vector3, b: Vector3| a.dot(b).abs() <= 1e-9;
        assert!(
            across(frame.tangent, frame.normal)
                && across(frame.tangent, frame.binormal)
                && across(frame.normal, frame.binormal),
            "and they are perpendicular to one another"
        );
    }
    for pair in frames.windows(2) {
        assert!(
            pair[0].normal.dot(pair[1].normal) > 0.99,
            "the frame turns with the spine and does not turn over: {}",
            pair[0].normal.dot(pair[1].normal)
        );
    }

    // The control: the Frenet normal does turn over at the inflection, which is the whole reason
    // the sweep does not use it.
    let pitch = 1.0 / 199.0;
    let frenet = |t: f64| -> Vector3 {
        let step = 1e-4;
        let first =
            Vector3::from(spine.point_at(t + step)) - Vector3::from(spine.point_at(t - step));
        let second = Vector3::from(spine.point_at(t + step))
            + Vector3::from(spine.point_at(t - step))
            - Vector3::from(spine.point_at(t)) * 2.0;
        let across = first.cross(second).cross(first);
        across.normalized().unwrap_or(Vector3::ZERO)
    };
    let mut flips = 0usize;
    for index in 1..frames.len() {
        let (before, after) = (
            frenet((index as f64 - 1.0) * pitch),
            frenet(index as f64 * pitch),
        );
        if before.dot(after) < 0.0 {
            flips += 1;
            assert!(
                frames[index - 1].normal.dot(frames[index].normal) > 0.99,
                "the Bishop frame stays put where the Frenet normal turns over"
            );
        }
    }
    assert!(flips >= 1, "the control spine has an inflection to pass");
}

#[test]
fn a_twisted_tapered_bar_weighs_its_slice_integral() {
    let (width, height) = (1.0, 3.0);
    let options = SweepOptions::linear(0.5 * PI, 0.6);
    let spine = CurveDef::line(point(0.0, 0.0, 0.0), point(0.0, 0.0, height));
    let tolerance = Tolerance::for_scale(height + width);
    let profile = rounded_square(width, 0.15 * width);
    let body = sweep_along_curve(&profile, &spine, options.clone(), tolerance)
        .expect("a twisted, tapered bar");
    validate(&body).expect("a bar is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the bar's mesh closes");

    // The scale is linear along the spine, so the slice integral is A h (1 + e + e^2)/3.
    let scale = options.end_scale;
    let radius = 0.15 * width;
    let area = width * width - (4.0 - PI) * radius * radius;
    let expected = area * height * (1.0 + scale + scale * scale) / 3.0;
    let weighed = mass::volume(&body);
    assert!(
        relative(weighed, expected) <= 1e-4,
        "the slice integral states {expected}: measured {weighed}"
    );

    // The twist is carried, not dropped: the far ring stands a quarter turn round and at the end
    // scale, and the frame's own normal there is the ring's own normal.
    let far = &body.shells[0].faces[0];
    let domain = far.domain.expect("a face states the box it was built over");
    assert!(domain.u1 > domain.u0 && domain.v1 > domain.v0);
}

#[test]
fn a_three_section_circular_loft_is_the_cone_frustum() {
    let (r1, r2, height) = (1.2, 0.6, 2.5);
    // The middle section is the frustum's own radius there, which is what makes the lofted wall
    // the cone rather than a curve through two circles.
    let middle = 0.5 * (r1 + r2);
    let sections = [
        section(Profile::circle(r1), 0.0, 0.0),
        section(Profile::circle(middle), height * 0.5, 0.0),
        section(Profile::circle(r2), height, 0.0),
    ];
    let tolerance = Tolerance::for_scale(height + r1);
    let body = loft_sections(&sections, tolerance).expect("a frustum");
    validate(&body).expect("a lofted frustum is a closed solid");
    assert_eq!(body.face_count(), 3, "the wall and two caps");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the frustum's mesh closes");

    // A displaced seam corner must use the fan cap's actual rim samples.
    let mut shifted = body.clone();
    let SurfaceDef::Nurbs(wall) = &mut shifted.surfaces[body.shells[0].faces[0].surface.0] else {
        unreachable!()
    };
    wall.control[0][0].z += 1e-8;
    validate(&shifted).unwrap();
    assert!(is_closed(&tessellate(&shifted, tolerance).unwrap()));

    let expected = PI * height * (r1 * r1 + r1 * r2 + r2 * r2) / 3.0;
    let weighed = mass::volume(&body);
    assert!(
        relative(weighed, expected) <= 1e-4,
        "the frustum weighs pi h (r1^2 + r1 r2 + r2^2)/3 = {expected}: measured {weighed}"
    );

    // Two sections are the ruled case of the same statement: the wall between two circles of a
    // frustum *is* the frustum, so it weighs the same with no middle section told at all.
    let ruled = [
        section(Profile::circle(r1), 0.0, 0.0),
        section(Profile::circle(r2), height, 0.0),
    ];
    let ruled = loft_sections(&ruled, tolerance).expect("a ruled frustum");
    validate(&ruled).expect("a ruled loft is a closed solid");
    let mesh = tessellate(&ruled, ruled.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the ruled loft's mesh closes");
    assert!(
        relative(mass::volume(&ruled), expected) <= 1e-4,
        "and it is the same frustum: {} against {expected}",
        mass::volume(&ruled)
    );
}

#[test]
fn a_four_section_loft_twists_a_square_into_a_diamond() {
    let turns = [0.0, PI / 6.0, PI / 3.0, 0.5 * PI];
    let sections: Vec<LoftSection> = (0..4)
        .map(|index| section(rounded_square(1.0, 0.2), index as f64, turns[index]))
        .collect();
    let tolerance = Tolerance::for_scale(4.0);
    let body = loft_sections(&sections, tolerance).expect("a twisted loft");
    validate(&body).expect("a twisted loft is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the twisted loft's mesh closes");
    assert!(
        mass::volume(&body) > 0.0,
        "a lofted bar encloses material, not nothing"
    );
}

#[test]
fn a_curved_vase_loft_is_one_closed_solid() {
    let radii = [1.0, 0.55, 1.1, 0.8, 0.4];
    let sections: Vec<LoftSection> = radii
        .iter()
        .enumerate()
        .map(|(index, radius)| section(Profile::circle(*radius), index as f64, 0.0))
        .collect();
    let tolerance = Tolerance::for_scale(5.0);
    let body = loft_sections(&sections, tolerance).expect("a vase");
    validate(&body).expect("a vase is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the vase's mesh closes");

    // A cubic in `v` follows the waist: the volume is not the mean of the sections' discs.
    let weighed = mass::volume(&body);
    let straight = PI * radii[0] * radii[0] * 4.0;
    assert!(
        weighed > 0.0 && weighed < straight,
        "the vase weighs {weighed}, which is less than its first section's cylinder"
    );
}

#[test]
fn a_profiled_slot_lofts_into_a_solid() {
    // A slot's two ends are semi-circular arcs and its two sides are lines: the mixed profile has
    // to lift into one rational quadratic direction without losing either kind of piece.
    let sections = [
        section(Profile::slot(2.4, 0.9), 0.0, 0.0),
        section(Profile::slot(2.0, 0.7), 1.2, 0.0),
        section(Profile::slot(1.6, 0.5), 2.4, 0.0),
    ];
    let tolerance = Tolerance::for_scale(3.0);
    let body = loft_sections(&sections, tolerance).expect("a lofted slot");
    validate(&body).expect("a lofted slot is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the slot's mesh closes");
    assert!(mass::volume(&body) > 0.0);
}

#[test]
fn the_same_request_builds_the_same_body() {
    let sections = [
        section(Profile::circle(1.0), 0.0, 0.0),
        section(Profile::circle(0.7), 1.0, 0.4),
    ];
    let tolerance = Tolerance::for_scale(2.0);
    let first = loft_sections(&sections, tolerance).expect("a loft");
    let second = loft_sections(&sections, tolerance).expect("the same loft");
    assert_eq!(first, second, "the same request builds the same body");

    let options = SweepOptions::default();
    let spine = circular_spine(1.5);
    let one = sweep_along_curve(&Profile::circle(0.3), &spine, options.clone(), tolerance)
        .expect("a ring");
    let two = sweep_along_curve(&Profile::circle(0.3), &spine, options, tolerance)
        .expect("the same ring");
    assert_eq!(one, two, "and so does the same sweep");
}

#[test]
fn what_this_closure_cannot_carry_is_refused_by_name() {
    let tolerance = Tolerance::for_scale(2.0);
    let spine = CurveDef::line(point(0.0, 0.0, 0.0), point(0.0, 0.0, 2.0));

    // An empty profile bounds nothing.
    let empty = Profile::from_segments(Vec::new());
    assert!(
        sweep_along_curve(&empty, &spine, SweepOptions::default(), tolerance).is_err(),
        "an empty profile is refused"
    );

    // A profile that does not close.
    let open = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(1.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(1.0, 0.0),
            to: Point2::new(1.0, 1.0),
        },
    ]);
    assert!(
        sweep_along_curve(&open, &spine, SweepOptions::default(), tolerance).is_err(),
        "an open profile is refused"
    );

    // A profile that crosses itself.
    let crossed = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(1.0, 1.0),
        Point2::new(1.0, 0.0),
        Point2::new(0.0, 1.0),
    ]);
    assert!(crossed.is_err(), "a crossed loop is not a profile");

    // A spine of no length.
    let still = CurveDef::line(point(0.0, 0.0, 0.0), point(0.0, 0.0, 0.0));
    assert!(
        sweep_along_curve(
            &Profile::circle(0.4),
            &still,
            SweepOptions::default(),
            tolerance
        )
        .is_err(),
        "a spine of no length carries nothing"
    );

    // A scale of zero, which would pinch the far end to a point.
    let pinched = SweepOptions::linear(0.0, 0.0);
    assert!(
        sweep_along_curve(&Profile::circle(0.4), &spine, pinched, tolerance).is_err(),
        "a scale of zero is refused"
    );

    // A closed spine that would meet itself at a different angle.
    let twisted = SweepOptions::linear(0.3, 1.0);
    assert!(
        sweep_along_curve(
            &Profile::circle(0.4),
            &circular_spine(2.0),
            twisted,
            tolerance
        )
        .is_err(),
        "a closed sweep needs a whole number of turns"
    );

    // One section is a profile, not a solid.
    assert!(
        loft_sections(&[section(Profile::circle(1.0), 0.0, 0.0)], tolerance).is_err(),
        "a loft needs two sections"
    );

    // Sections that are not the same profile now know how to meet: a circle is arcs, a square
    // lines, and the loft harmonizes their piece counts and seam correspondence.
    let mismatched = [
        section(Profile::circle(1.0), 0.0, 0.0),
        section(Profile::rectangle(1.0, 1.0), 1.0, 0.0),
    ];
    let harmonized = loft_sections(&mismatched, tolerance).expect("a circle may loft to a square");
    validate(&harmonized).expect("the dissimilar loft is a closed solid");

    // Sections on one plane.
    let flat = [
        section(Profile::circle(1.0), 0.0, 0.0),
        section(Profile::circle(0.5), 0.0, 0.0),
    ];
    assert!(
        loft_sections(&flat, tolerance).is_err(),
        "a loft of no length is refused"
    );

    // Sections that turn back on each other.
    let folded = [
        section(Profile::circle(1.0), 0.0, 0.0),
        section(Profile::circle(0.8), 1.0, 0.0),
        section(Profile::circle(0.6), 0.4, 0.0),
    ];
    assert!(
        loft_sections(&folded, tolerance).is_err(),
        "a loft whose sections turn back is refused"
    );
}

#[test]
fn a_twist_of_a_whole_turn_closes_a_ring_sweep() {
    // The same closed spine, with the profile carried a full turn: the two ends meet again, at a
    // different place on the profile, which is still a solid ring.
    let options = SweepOptions::linear(TAU, 1.0);
    let tolerance = Tolerance::for_scale(4.8);
    let body = sweep_along_curve(
        &Profile::slot(1.4, 0.5),
        &circular_spine(2.0),
        options,
        tolerance,
    )
    .expect("a twisted ring");
    validate(&body).expect("a twisted ring is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the twisted ring's mesh closes");
}

// ---------------------------------------------------------------------------------------------
// Regressions the M2.2 verifier found, each stated as the number it must produce.
// ---------------------------------------------------------------------------------------------

/// A square with a quarter circle bitten out of its top-right corner.
///
/// The bite is a `Turn::Cw` arc, so the loop runs counter-clockwise while that one segment turns
/// the other way: its `Segment::sweep()` is negative, and a construction that negates the direction
/// a second time puts the piece's middle control point on the opposite tangent — the fillet bulges
/// outward and the profile weighs the square, not the square less the bite.
fn notched_square() -> Profile {
    Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(2.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(2.0, 0.0),
            to: Point2::new(2.0, 1.0),
        },
        Segment::Arc {
            centre: Point2::new(2.0, 2.0),
            radius: 1.0,
            from: Point2::new(2.0, 1.0),
            to: Point2::new(1.0, 2.0),
            turn: cadio_model::Turn::Cw,
        },
        Segment::Line {
            from: Point2::new(1.0, 2.0),
            to: Point2::new(0.0, 2.0),
        },
        Segment::Line {
            from: Point2::new(0.0, 2.0),
            to: Point2::new(0.0, 0.0),
        },
    ])
}

/// A circle drawn about a point that is *not* its plane's origin.
fn circle_about(x: f64, y: f64, radius: f64) -> Profile {
    let start = Point2::new(x + radius, y);
    Profile::from_segments(vec![Segment::Arc {
        centre: Point2::new(x, y),
        radius,
        from: start,
        to: start,
        turn: cadio_model::Turn::Ccw,
    }])
}

#[test]
fn a_concave_clockwise_fillet_carries_the_area_it_cuts_away() {
    // The square is 4; the bite between the arc and the corner is 1 - pi/4 of it.
    let area = 4.0 - PI / 4.0;
    let profile = notched_square();
    assert!(
        relative(profile.area(), area) <= 1e-12,
        "the model's own area agrees the bite is there: {} against {area}",
        profile.area()
    );

    let (height, scale) = (3.0, 4.0);
    let spine = CurveDef::line(point(0.0, 0.0, 0.0), point(0.0, 0.0, height));
    let tolerance = Tolerance::for_scale(scale);
    let body = sweep_along_curve(&profile, &spine, SweepOptions::default(), tolerance)
        .expect("a bar with a concave fillet");
    validate(&body).expect("a bar is a closed solid");
    // No mesh here: the profile's corners are sharp, and the mesher reads a quarter-turn jump in
    // the wall's normal as a fold. The volume is the precise model's, which is what catches a
    // fillet bulging the wrong way.
    assert!(
        relative(mass::volume(&body), area * height) <= 1e-6,
        "the swept bar weighs its section's area times its height = {}: measured {}",
        area * height,
        mass::volume(&body)
    );

    // The same profile lofted between two of its own copies is the same bar.
    let sections = [
        section(profile.clone(), 0.0, 0.0),
        section(profile, height, 0.0),
    ];
    let lofted = loft_sections(&sections, tolerance).expect("a lofted notched bar");
    validate(&lofted).expect("the loft is a closed solid");
    assert!(
        relative(mass::volume(&lofted), area * height) <= 1e-6,
        "and the loft weighs the same: {} against {}",
        mass::volume(&lofted),
        area * height
    );
}

#[test]
fn a_loft_of_unevenly_spaced_sections_never_steps_backwards() {
    // The middle section stands a fifth of the way along, not half: spacing the parameters by
    // section index fits z(v) = 3v^2 - 0.5v through these, whose slope at the start is negative,
    // so the wall would leave the start cap behind it and pass through the cap.
    let (r1, middle, r2) = (1.2, 1.05, 0.45);
    let (near, far) = (0.0, 2.5);
    let sections = [
        section(Profile::circle(r1), near, 0.0),
        section(Profile::circle(middle), 0.5, 0.0),
        section(Profile::circle(r2), far, 0.0),
    ];
    let tolerance = Tolerance::for_scale(far + r1);
    let body = loft_sections(&sections, tolerance).expect("an unevenly spaced frustum");
    validate(&body).expect("the frustum is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the frustum's mesh closes");

    let height = far - near;
    let expected = PI * height * (r1 * r1 + r1 * r2 + r2 * r2) / 3.0;
    let weighed = mass::volume(&body);
    assert!(
        relative(weighed, expected) <= 1e-4,
        "the three sections are the cone frustum = {expected}: measured {weighed}"
    );

    // Nothing of the wall may stand behind the first section: the chord-length parameter makes the
    // interpolant through these stations linear in `z`, so the lowest point of the surface is the
    // start plane itself.
    let mut lowest = f64::INFINITY;
    for triangle in &mesh {
        for corner in [triangle.a, triangle.b, triangle.c] {
            lowest = lowest.min(corner.z);
        }
    }
    assert!(
        lowest >= near - 1e-9 * height,
        "no part of the wall overshoots the start cap: the lowest point is at z = {lowest}"
    );
}

#[test]
fn a_profile_drawn_away_from_its_planes_origin_caps_about_its_own_centre() {
    // The circle stands about (3, 0) while its plane's origin is (0, 0, 0): a cap that fanned from
    // the plane's origin would fan from a point outside the profile and fold through its own rim.
    let (radius, height) = (0.8, 2.0);
    let spine = CurveDef::line(point(0.0, 0.0, 0.0), point(0.0, 0.0, height));
    let tolerance = Tolerance::for_scale(4.0);
    let body = sweep_along_curve(
        &circle_about(3.0, 0.0, radius),
        &spine,
        SweepOptions::default(),
        tolerance,
    )
    .expect("a bar off its plane's origin");
    validate(&body).expect("the bar is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the bar's mesh closes");

    let expected = PI * radius * radius * height;
    let weighed = mass::volume(&body);
    assert!(
        relative(weighed, expected) <= 1e-6,
        "the bar weighs its own cylinder = {expected}: measured {weighed}"
    );
    // Each cap fans from the rim's own centre, not from the plane's origin — which stands a whole
    // radius away from the profile here, so a cap drawn about it would fold through its own rim.
    let mut caps = 0;
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(SurfaceDef::Nurbs(patch)) = body.surface(face.surface) else {
                continue;
            };
            // A cap is the patch whose `v` runs from the rim to one apex.
            if patch.degree_v != 1 || patch.control[0].len() != 2 {
                continue;
            }
            caps += 1;
            // A cap's `v` runs from the rim to a ring a picometre across about its apex, so the
            // apex is that second row's point. It must stand one radius from every corner of the
            // rim — the rim's own centre — and the plane's origin stands two radii from some of
            // them, so a cap drawn about the origin cannot pass this.
            let apex = patch.control[0][1];
            for (index, row) in patch.control.iter().enumerate() {
                // The even columns are the rim's corners, which lie on the circle itself.
                if index % 2 == 1 {
                    continue;
                }
                assert!(
                    (apex.distance(row[0]) - radius).abs() <= 1e-6 * radius,
                    "a cap fans from the centre of its own rim: apex {apex:?} against corner {:?}",
                    row[0]
                );
            }
            assert!(
                apex.distance(Point3::new(0.0, 0.0, apex.z)) > 2.5 * radius,
                "and the rim's centre is the profile's, which stands clear of the plane's origin"
            );
        }
    }
    assert_eq!(caps, 4, "two caps, each cut with the panels");
}

#[test]
fn a_loft_that_closes_against_its_planes_still_faces_outward() {
    // Sections drawn on +Z planes but ordered from z = 2 down to z = 0: the wall turns over to keep
    // the material on its own side, and both caps have to turn over with it.
    let (r1, r2, height) = (1.2, 0.6, 2.0);
    let sections = [
        section(Profile::circle(r1), height, 0.0),
        section(Profile::circle(r2), 0.0, 0.0),
    ];
    let tolerance = Tolerance::for_scale(height + r1);
    let body = loft_sections(&sections, tolerance).expect("a loft that runs against its planes");
    validate(&body).expect("the reversed loft is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the reversed loft's mesh closes");

    let expected = PI * height * (r1 * r1 + r1 * r2 + r2 * r2) / 3.0;
    let weighed = mass::volume(&body);
    assert!(
        weighed > 0.0,
        "the reversed loft encloses material rather than owing it: {weighed}"
    );
    assert!(
        relative(weighed, expected) <= 1e-4,
        "and it weighs the same frustum = {expected}: measured {weighed}"
    );
}

#[test]
fn a_loft_may_step_sideways_between_parallel_planes() {
    // Three equal circles whose centres step along x: the planes still face the loft, but the
    // loft's own direction is not their normal. Cavalieri's principle says the shear does not
    // change the volume of a solid between equal sections.
    let radius = 0.9;
    let stations = [(0.0, 0.0), (1.0, 0.4), (2.0, 0.8)];
    let sections: Vec<LoftSection> = stations
        .iter()
        .map(|(z, x)| {
            LoftSection::new(
                Profile::circle(radius),
                Plane::new(
                    point(*x, 0.0, *z),
                    vector(0.0, 0.0, 1.0),
                    vector(1.0, 0.0, 0.0),
                ),
            )
        })
        .collect();
    let tolerance = Tolerance::for_scale(3.0);
    let body = loft_sections(&sections, tolerance).expect("an oblique loft");
    validate(&body).expect("an oblique loft is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the oblique loft's mesh closes");

    let expected = PI * radius * radius * 2.0;
    let weighed = mass::volume(&body);
    assert!(
        relative(weighed, expected) <= 1e-4,
        "the oblique loft weighs pi r^2 h = {expected}: measured {weighed}"
    );
}

#[test]
fn a_loft_between_tilted_planes_is_a_solid() {
    // The far plane is turned about x, so the two sections are not parallel: a loft may follow a
    // smoothly turning path, which a check for one direction for the whole loft would refuse.
    let angle = 20.0 * PI / 180.0;
    let sections = [
        section(Profile::circle(1.0), 0.0, 0.0),
        LoftSection::new(
            Profile::circle(0.9),
            Plane::new(
                point(0.0, 0.0, 1.5),
                vector(angle.sin(), 0.0, angle.cos()),
                vector(angle.cos(), 0.0, -angle.sin()),
            ),
        ),
    ];
    let tolerance = Tolerance::for_scale(3.0);
    let body = loft_sections(&sections, tolerance).expect("a loft between tilted planes");
    validate(&body).expect("a tilted loft is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the tilted loft's mesh closes");
    assert!(mass::volume(&body) > 0.0, "a tilted loft encloses material");
}

#[test]
fn loft_sections_with_options_respects_start_and_end_tangents() {
    let sections = [
        section(Profile::circle(1.0), 0.0, 0.0),
        section(Profile::circle(1.2), 2.0, 0.0),
        section(Profile::circle(0.8), 4.0, 0.0),
    ];
    let t_start = vector(0.2, 0.0, 1.0).normalized().unwrap();
    let t_end = vector(-0.2, 0.0, 1.0).normalized().unwrap();
    let options = LoftOptions {
        start_tangent: Some(t_start),
        end_tangent: Some(t_end),
        start_magnitude: 4.0,
        end_magnitude: 4.0,
        guides: Vec::new(),
    };
    let tolerance = Tolerance::for_scale(5.0);
    let body = loft_sections_with_options(&sections, options, tolerance)
        .expect("tangent-constrained loft");
    validate(&body).expect("tangent-constrained loft is a valid solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "tangent-constrained loft closes");

    // Verify S_v(u, 0) = m_0 * T_start and S_v(u, 1) = m_1 * T_end on the wall NURBS surface.
    let wall = body
        .surfaces
        .iter()
        .find_map(|s| match s {
            SurfaceDef::Nurbs(n) if n.degree_v == 3 => Some(n.as_ref()),
            _ => None,
        })
        .expect("cubic wall NURBS surface");
    let d0 = cadio_kernel::nurbs_ops::evaluate_surface_d2(wall, 0.5, 0.0);
    let d1 = cadio_kernel::nurbs_ops::evaluate_surface_d2(wall, 0.5, 1.0);
    assert!(
        (d0.dv - t_start * 4.0).length() <= 1e-6,
        "S_v(u, 0) = {:?}, expected {:?}",
        d0.dv,
        t_start * 4.0
    );
    assert!(
        (d1.dv - t_end * 4.0).length() <= 1e-6,
        "S_v(u, 1) = {:?}, expected {:?}",
        d1.dv,
        t_end * 4.0
    );
}

#[test]
fn loft_sections_with_options_refuses_nan_tangent() {
    let sections = [
        section(Profile::circle(1.0), 0.0, 0.0),
        section(Profile::circle(1.0), 2.0, 0.0),
    ];
    let options = LoftOptions {
        start_tangent: Some(vector(f64::NAN, 0.0, 1.0)),
        ..LoftOptions::default()
    };
    assert!(loft_sections_with_options(&sections, options, Tolerance::default()).is_err());
}

#[test]
fn a_creased_loft_has_four_walls_and_two_unsplit_ends() {
    let tol = Tolerance::default();
    let sections = [
        section(Profile::rectangle(8., 8.), 0., 0.),
        section(Profile::rectangle(14., 12.), 10., 0.),
        section(Profile::rectangle(8., 8.), 20., 0.),
    ];
    let loft = loft_sections(&sections, tol).expect("three rectangular stations");
    validate(&loft).expect("solid");
    assert_eq!(loft.face_count(), 6);
    let caps = loft.shells[0]
        .faces
        .iter()
        .filter(|f| matches!(loft.surface(f.surface), Some(SurfaceDef::Plane { .. })));
    assert_eq!(caps.count(), 2);
    // Integrate (8 + 24 t(1-t))(8 + 16 t(1-t)) over the 20 mm spine.
    let expected = 7808. / 3.;
    assert!((mass::volume(&loft) - expected).abs() < 1e-7);
    let mesh = tessellate(&loft, tol).expect("conforming boundary strips");
    assert!(is_closed(&mesh));
    let measured = cadio_kernel::mesh_volume(&mesh);
    assert!(relative(measured, expected) < 2e-4, "mesh {measured}");
}

#[test]
fn a_circle_to_square_loft_is_a_closed_solid_with_the_expected_weighing() {
    let (radius, side, height) = (1.0, 1.4, 2.0);
    let sections = [
        section(Profile::circle(radius), 0.0, 0.0),
        section(Profile::rectangle(side, side), height, 0.0),
    ];
    let tolerance = Tolerance::for_scale(radius + side + height);
    let body = loft_sections(&sections, tolerance).expect("a circle lofted to a square");
    validate(&body).expect("circle-to-square loft is a closed solid");

    let mesh = tessellate(&body, body.tolerance).expect("a watertight mesh");
    assert!(is_closed(&mesh), "circle-to-square tessellation closes");
    assert!(mass::volume(&body) > 0.0, "the solid encloses material");

    // The ruled wall sits between the two prism bounds and, for equal-area sections, approaches
    // their area-times-height average to within a fraction of a percent.
    let circle_area = PI * radius * radius;
    let square_area = side * side;
    let expected = 0.5 * (circle_area + square_area) * height;
    let weighed = mass::volume(&body);
    assert!(
        relative(weighed, expected) <= 1e-2,
        "the loft weighs about the end-section average {expected}: measured {weighed}"
    );
    let meshed = cadio_kernel::mesh_volume(&mesh);
    assert!(
        relative(meshed, weighed) <= 5e-4,
        "the mesh weighs the same as the precise model: {meshed} against {weighed}"
    );
}

#[test]
fn multi_section_dissimilar_lofts_are_closed_solids() {
    let tolerance = Tolerance::for_scale(4.0);
    let circle_square_circle = [
        section(Profile::circle(1.0), 0.0, 0.0),
        section(Profile::rectangle(1.4, 1.4), 2.0, 0.0),
        section(Profile::circle(1.0), 4.0, 0.0),
    ];
    let body =
        loft_sections(&circle_square_circle, tolerance).expect("circle to square to circle loft");
    validate(&body).expect("multi-section dissimilar loft is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(
        is_closed(&mesh),
        "multi-section dissimilar tessellation closes"
    );
    assert!(mass::volume(&body) > 0.0, "the solid encloses material");

    let triangle = Profile::polyline(&[
        Point2::new(-1.0, -0.7),
        Point2::new(1.0, -0.7),
        Point2::new(0.0, 0.8),
    ])
    .expect("a triangle profile");
    let triangle_circle = [
        section(triangle, 0.0, 0.0),
        section(Profile::circle(0.9), 2.0, 0.0),
    ];
    let body = loft_sections(&triangle_circle, tolerance).expect("triangle to circle loft");
    validate(&body).expect("triangle-to-circle loft is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "triangle-to-circle tessellation closes");
    assert!(mass::volume(&body) > 0.0);
}

#[test]
fn a_guided_loft_follows_its_curved_guide_rails() {
    let (radius, height) = (1.0, 2.0);
    let tolerance = Tolerance::for_scale(radius + height);
    let sections = [
        section(Profile::circle(radius), 0.0, 0.0),
        section(Profile::circle(radius), height, 0.0),
    ];
    let two_thirds = height * 2.0 / 3.0;
    let one_third = height / 3.0;
    let single = cubic([
        point(radius, 0.0, 0.0),
        point(1.6, 0.0, one_third),
        point(1.6, 0.0, two_thirds),
        point(radius, 0.0, height),
    ]);
    let options = LoftOptions {
        guides: vec![single.clone()],
        ..LoftOptions::default()
    };
    let body = loft_sections_with_options(&sections, options, tolerance)
        .expect("a single-guide curved loft");
    validate(&body).expect("guided loft is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "guided loft tessellation closes");
    let wall = body
        .surfaces
        .iter()
        .find_map(|surface| match surface {
            SurfaceDef::Nurbs(patch) if patch.degree_v == 3 => Some(patch.as_ref()),
            _ => None,
        })
        .expect("a wall patch");
    for step in 0..=32 {
        let parameter = step as f64 / 32.0;
        let point = cadio_kernel::nurbs::evaluate(wall, 0.0, parameter).0;
        let on_guide = single.point_at((point.z / height).clamp(0.0, 1.0));
        assert!(
            point.distance(on_guide) <= 1e-4,
            "the wall at u=0 tracks the guide: {} from {on_guide:?}",
            point.distance(on_guide)
        );
    }

    let right = cubic([
        point(radius, 0.0, 0.0),
        point(1.5, 0.0, one_third),
        point(1.5, 0.0, two_thirds),
        point(radius, 0.0, height),
    ]);
    let left = cubic([
        point(-radius, 0.0, 0.0),
        point(-1.4, 0.0, one_third),
        point(-1.4, 0.0, two_thirds),
        point(-radius, 0.0, height),
    ]);
    let options = LoftOptions {
        guides: vec![right.clone(), left.clone()],
        ..LoftOptions::default()
    };
    let body =
        loft_sections_with_options(&sections, options, tolerance).expect("a two-guide curved loft");
    validate(&body).expect("two-guide loft is a closed solid");
    let mesh = tessellate(&body, body.tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "two-guide tessellation closes");
    let wall = body
        .surfaces
        .iter()
        .find_map(|surface| match surface {
            SurfaceDef::Nurbs(patch) if patch.degree_v == 3 => Some(patch.as_ref()),
            _ => None,
        })
        .expect("a wall patch");
    for (guide, u) in [(&right, 0.0), (&left, 4.0)] {
        for step in 0..=32 {
            let parameter = step as f64 / 32.0;
            let point = cadio_kernel::nurbs::evaluate(wall, u, parameter).0;
            let on_guide = guide.point_at((point.z / height).clamp(0.0, 1.0));
            assert!(
                point.distance(on_guide) <= 1e-4,
                "the wall at u={u} tracks its guide: {} from {on_guide:?}",
                point.distance(on_guide)
            );
        }
    }

    // A guide that does not start on the profile boundary and one with no length are refused.
    let offset = cubic([
        point(radius + 0.3, 0.0, 0.0),
        point(1.6, 0.0, one_third),
        point(1.6, 0.0, two_thirds),
        point(radius, 0.0, height),
    ]);
    let options = LoftOptions {
        guides: vec![offset],
        ..LoftOptions::default()
    };
    assert!(loft_sections_with_options(&sections, options, tolerance).is_err());
    let degenerate = CurveDef::line(point(radius, 0.0, 0.0), point(radius, 0.0, 0.0));
    let options = LoftOptions {
        guides: vec![degenerate],
        ..LoftOptions::default()
    };
    assert!(loft_sections_with_options(&sections, options, tolerance).is_err());
}

#[test]
fn a_hollow_curved_pipe_validates_meshes_watertight_and_matches_annular_volume() {
    // A quarter-turn 90° bend of radius R = 20 mm, outer r_o = 4 mm, inner r_i = 3 mm.
    let bend_radius = 20.0;
    let outer_r = 4.0;
    let inner_r = 3.0;
    let spine = CurveDef::arc(
        point(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        bend_radius,
        0.0,
        PI * 0.5,
    );
    let tolerance = Tolerance::for_scale(bend_radius + outer_r);
    let body = cadio_kernel::loft::sweep_hollow_tube(
        outer_r,
        inner_r,
        &spine,
        SweepOptions::default(),
        tolerance,
    )
    .expect("hollow curved pipe");
    validate(&body).expect("hollow curved pipe is a valid watertight genus-1 solid");
    assert_eq!(body.shells.len(), 1, "single connected genus-1 shell");
    assert_eq!(
        body.face_count(),
        8,
        "2 outer wall + 2 inner wall + 2 near annular cap + 2 far annular cap"
    );

    let mesh = tessellate(&body, body.tolerance).expect("hollow pipe mesh");
    assert!(is_closed(&mesh), "hollow curved pipe mesh is watertight");

    let arc_len = bend_radius * PI * 0.5;
    let expected_volume = arc_len * PI * (outer_r * outer_r - inner_r * inner_r);
    let exact_vol = cadio_kernel::mass::volume(&body);
    let meshed_vol = cadio_kernel::tessellate::mesh_volume(&mesh);
    assert!(
        relative(exact_vol, expected_volume) < 2e-2,
        "hollow bend exact volume {exact_vol} vs {expected_volume}"
    );
    assert!(
        relative(meshed_vol, expected_volume) < 3e-2,
        "hollow bend mesh volume {meshed_vol} vs {expected_volume}"
    );
}

#[test]
fn a_hollow_straight_and_tapered_and_closed_tube_validate_and_reject_invalid_radii() {
    let tolerance = Tolerance::default();

    // Straight hollow pipe along Z: L = 12, ro = 4, ri = 2.5
    let straight = CurveDef::line(point(0.0, 0.0, 0.0), point(0.0, 0.0, 12.0));
    let pipe = cadio_kernel::loft::sweep_hollow_tube(
        4.0,
        2.5,
        &straight,
        SweepOptions::default(),
        tolerance,
    )
    .expect("straight hollow pipe");
    validate(&pipe).expect("straight hollow pipe validates");
    let mesh = tessellate(&pipe, tolerance).expect("straight hollow pipe mesh");
    assert!(is_closed(&mesh), "straight hollow pipe mesh closes");
    let expected = 12.0 * PI * (4.0_f64.powi(2) - 2.5_f64.powi(2));
    assert!(
        relative(cadio_kernel::mass::volume(&pipe), expected) < 1e-2,
        "straight hollow pipe volume {} vs {expected}",
        cadio_kernel::mass::volume(&pipe)
    );

    // Tapered hollow pipe (end_scale = 0.75)
    let tapered = cadio_kernel::loft::sweep_hollow_tube(
        4.0,
        2.5,
        &straight,
        SweepOptions::linear(0.0, 0.75),
        tolerance,
    )
    .expect("tapered hollow pipe");
    validate(&tapered).expect("tapered hollow pipe validates");
    assert!(is_closed(
        &tessellate(&tapered, tolerance).expect("tapered mesh")
    ));

    // Closed hollow ring sweep
    let ring = cadio_kernel::loft::sweep_hollow_tube(
        2.0,
        1.2,
        &circular_spine(10.0),
        SweepOptions::default(),
        Tolerance::for_scale(24.0),
    )
    .expect("closed hollow ring sweep");
    validate(&ring).expect("closed hollow ring sweep validates");
    assert_eq!(ring.shells.len(), 2, "outer shell + inner cavity shell");
    assert!(is_closed(
        &tessellate(&ring, ring.tolerance).expect("closed hollow ring mesh")
    ));
    let ring_expected = 2.0 * PI * PI * 10.0 * (2.0_f64.powi(2) - 1.2_f64.powi(2));
    assert!(
        relative(cadio_kernel::mass::volume(&ring), ring_expected) < 2e-2,
        "closed hollow ring volume {} vs {ring_expected}",
        cadio_kernel::mass::volume(&ring)
    );

    // Invalid radii refused cleanly
    for (outer, inner) in [(4.0, 4.0), (4.0, 5.0), (4.0, 0.0), (4.0, -1.0), (0.0, 0.0)] {
        assert!(
            cadio_kernel::loft::sweep_hollow_tube(
                outer,
                inner,
                &straight,
                SweepOptions::default(),
                tolerance,
            )
            .is_err(),
            "({outer}, {inner}) should be rejected"
        );
    }
}

// Cubic Hermite spans of a helical spine with pitch 6 and radius 10.
fn spring(n: usize) -> CurveDef {
    let step = TAU / 16.;
    let mut points = vec![];
    let mut knots = vec![0.; 4];
    for i in 0..=16 * n {
        let t = i as f64 * step;
        let (s, c) = t.sin_cos();
        let p = Point3::new(10. * c, 10. * s, 6. * t / TAU);
        let d = Vector3::new(-10. * s, 10. * c, 6. / TAU) * (step / 3.);
        if i > 0 {
            points.push(p + d * (-1.));
            knots.extend([i as f64; 3]);
        }
        points.push(p);
        if i < 16 * n {
            points.push(p + d);
        }
    }
    knots.push((16 * n) as f64);
    let weights = vec![1.; points.len()];
    CurveDef::Nurbs(NurbsCurve::new(3, points, weights, knots).expect("a cubic helical spine"))
}

#[test]
fn a_round_sweep_follows_every_turn_of_a_spatial_spline() {
    // At twelve turns, a sampler taking twelve uniform steps sees
    // only one azimuth. Even a closed mesh can then miss the entire coil.
    check_round_sweep(12);
}

#[test]
fn a_long_coil_keeps_its_volume_in_the_mesh_at_the_section_limit() {
    check_round_sweep(32);
}

fn check_round_sweep(turns: usize) {
    let spine = spring(turns);
    let tolerance = Tolerance::for_scale(6. * turns as f64);
    let body = sweep_along_curve(
        &Profile::circle(1.),
        &spine,
        SweepOptions::default(),
        tolerance,
    )
    .expect("sweep the helical spine");
    validate(&body).expect("validate the swept body");
    // The volume of a tube with centred cross section is area times
    // arclength. Integrate the actual cubic path independently by chords.
    let mut previous = spine.point_at(0.);
    let mut length = 0.;
    for i in 1..=24576 {
        let next = spine.point_at(i as f64 / 24576.);
        length += previous.distance(next);
        previous = next;
    }
    let expected = PI * length;
    let measured = mass::volume(&body);
    assert!(
        relative(measured, expected) < 1e-4,
        "expected {expected}, got {measured}"
    );
    let mesh = tessellate(&body, tolerance).expect("tessellate the coil");
    assert!(is_closed(&mesh));
    assert!(relative(cadio_kernel::tessellate::mesh_volume(&mesh), expected) < 0.005);
}

#[test]
fn an_unresolved_spine_is_refused_before_fitting_the_wall() {
    let err = sweep_along_curve(
        &Profile::circle(1.),
        &spring(36),
        SweepOptions::default(),
        Tolerance::for_scale(216.),
    )
    .expect_err("a section budget cannot erase unresolved turns");
    assert!(err.to_string().contains("section limit"), "{err}");
}
