use super::*;

// ---------------------------------------------------------------------------------------------
// Exact extrema.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_box_reports_the_closed_form_distance() {
    let body = box_body(20.0, 20.0, 2.0, Tolerance::default());
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(0.0, 0.0, 0.0), 2.0),
        (Point3::new(0.0, 0.0, 10.0), 8.0),
        (Point3::new(15.0, 3.0, 0.0), 5.0),
        (Point3::new(0.0, 15.0, 1.0), 5.0),
        (Point3::new(15.0, 15.0, 10.0), 114f64.sqrt()),
        (Point3::new(10.0, 10.0, 2.0), 0.0),
    ] {
        let extrema = point_body_distance(&body, point, tolerance).expect("the box answers");
        assert!(
            (extrema.distance - expected).abs() <= 1e-9,
            "{point:?}: {} against {expected}",
            extrema.distance
        );
        assert!(
            extrema.point.distance(point) - extrema.distance <= 1e-9,
            "{point:?}: the reported point is the distance away"
        );
    }
}

#[test]
fn a_cylinder_reports_the_closed_form_distance() {
    let body = cylinder_body(5.0, 5.0, Tolerance::default());
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(3.0, 0.0, 0.0), 2.0),
        (Point3::new(0.0, 0.0, 0.0), 5.0),
        (Point3::new(0.0, 0.0, 9.0), 4.0),
        (Point3::new(6.0, 0.0, 3.0), 1.0),
        (Point3::new(6.0, 0.0, 7.0), 5f64.sqrt()),
        (Point3::new(5.0, 0.0, -5.0), 0.0),
    ] {
        let extrema = point_body_distance(&body, point, tolerance).expect("the cylinder answers");
        assert!(
            (extrema.distance - expected).abs() <= 1e-9,
            "{point:?}: {} against {expected}",
            extrema.distance
        );
    }
}

#[test]
fn a_sphere_reports_the_closed_form_distance() {
    let body = ball(Point3::new(0.0, 0.0, 0.0), 2.0);
    let tolerance = Tolerance::default();
    for (point, expected) in [
        (Point3::new(0.0, 0.0, 0.0), 2.0),
        (Point3::new(0.0, 0.0, 0.5), 1.5),
        (Point3::new(5.0, 0.0, 0.0), 3.0),
        (Point3::new(0.0, 0.0, 3.0), 1.0),
        (Point3::new(0.0, 0.0, 2.0), 0.0),
    ] {
        let extrema = point_body_distance(&body, point, tolerance).expect("the ball answers");
        assert!(
            (extrema.distance - expected).abs() <= 1e-9,
            "{point:?}: {} against {expected}",
            extrema.distance
        );
    }
}

#[test]
fn a_two_sphere_lens_reports_the_closed_form_distance() {
    let body = lens(Tolerance::default());
    let tolerance = Tolerance::default();
    for (point, expected) in [
        // The lens's middle is half a radius from either cap.
        (Point3::new(0.5, 0.0, 0.0), 0.5),
        // Off the axis, the nearer cap is its own sphere's radial projection.
        (Point3::new(0.5, 0.0, 0.5), 1.0 - 0.5f64.sqrt()),
        (Point3::new(-1.0, 0.0, 0.0), 1.0),
        (Point3::new(2.0, 0.0, 0.0), 1.0),
        (Point3::new(0.0, 0.0, 0.0), 0.0),
    ] {
        let extrema = point_body_distance(&body, point, tolerance).expect("the lens answers");
        assert!(
            (extrema.distance - expected).abs() <= 1e-9,
            "{point:?}: {} against {expected}",
            extrema.distance
        );
    }
}

#[test]
fn a_sheet_is_measured_and_a_wire_is_refused() {
    let mut sheet = box_body(4.0, 4.0, 1.0, Tolerance::default());
    sheet.kind = BodyKind::Sheet;
    let tolerance = Tolerance::default();
    let extrema = point_body_distance(&sheet, Point3::new(0.0, 0.0, 5.0), tolerance)
        .expect("a sheet has faces to measure against");
    assert!(
        (extrema.distance - 4.0).abs() <= 1e-9,
        "{}",
        extrema.distance
    );

    let mut wire = box_body(4.0, 4.0, 1.0, tolerance);
    wire.kind = BodyKind::Wire;
    wire.shells.clear();
    assert!(matches!(
        point_body_distance(&wire, Point3::new(0.0, 0.0, 0.0), tolerance),
        Err(KernelError::Unsupported { .. })
    ));
}

#[test]
fn a_plane_ahead_of_a_filleted_body_is_measured_exactly() {
    // The one body in the set whose faces are neither a plane, a sphere nor a cylinder in the large:
    // a box's four top edges rounded by a fixed radius. A point off its own top face is measured
    // against the face itself, so the distance is the plane's own.
    let body = cadio_kernel::fillet_four_body::body(20.0, 10.0, 10.0, 2.0).expect("a fillet");
    let tolerance = Tolerance::default();
    // The body's own box, so the query stands over the middle of its top face wherever that is.
    let (low, high) = body
        .vertices
        .iter()
        .map(|vertex| (vertex.point, vertex.point))
        .reduce(|(low, high), (point, _)| {
            (
                Point3::new(low.x.min(point.x), low.y.min(point.y), low.z.min(point.z)),
                Point3::new(
                    high.x.max(point.x),
                    high.y.max(point.y),
                    high.z.max(point.z),
                ),
            )
        })
        .expect("a body has vertices");
    let query = Point3::new((low.x + high.x) * 0.5, (low.y + high.y) * 0.5, high.z + 3.0);
    let extrema = point_body_distance(&body, query, tolerance).expect("the filleted body answers");
    assert!(
        (extrema.distance - 3.0).abs() <= 1e-9,
        "{}",
        extrema.distance
    );
}

/// A plate with a cylindrical tool removed through it at 45°: the hole's rim is an ellipse.
fn obliquely_bored_plate(tolerance: Tolerance) -> Body {
    let plate = box_body(20.0, 20.0, 2.0, tolerance);
    let axis = Vector3::new(1.0, 0.0, 1.0).normalized().expect("an axis");
    let plane = cadio_model::Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        axis,
        Vector3::new(0.0, 1.0, 0.0),
    );
    let tool = cadio_kernel::extrude_on(
        &Profile::circle(2.0),
        plane,
        Limit::offset(10.0),
        Limit::offset(10.0),
        tolerance,
    )
    .expect("a slanted cylinder");
    cadio_kernel::cut(&plate, &tool).expect("the cut is in the closure")
}

/// The free-form ball with a plate removed below `z = 1`: the disc that closes it is a plane trimmed
/// by a sampled spline, and the cap above it is a rational patch trimmed by the same rim.
fn free_form_cap(tolerance: Tolerance) -> Body {
    let plate = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(9.0),
        Limit::offset(1.0),
        tolerance,
    )
    .expect("a plate below the ball's middle");
    cadio_kernel::solid_boolean::combine_bodies(
        &nurbs_ball(2.0),
        &plate,
        BooleanOperation::Removal,
        tolerance,
    )
    .expect("a ball less a plate below z = 1")
}

/// The trim's own curve in the chart, by kind, so a case can say which kind it exercised.
fn pcurve_kinds(body: &Body) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    for face in faces(body) {
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                kinds.push(match &coedge.pcurve {
                    Some(cadio_model::PCurve::Line2 { .. }) => "line",
                    Some(cadio_model::PCurve::Circle2 { .. }) => "circle",
                    Some(cadio_model::PCurve::Ellipse2 { .. }) => "ellipse",
                    Some(cadio_model::PCurve::Nurbs2(_)) => "nurbs",
                    None => "none",
                });
            }
        }
    }
    kinds
}

#[test]
fn an_elliptical_rim_is_carried_by_the_cap_it_trims() {
    let body = obliquely_bored_plate(Tolerance::default());
    let tolerance = Tolerance::default();
    assert!(
        pcurve_kinds(&body).contains(&"ellipse"),
        "the oblique rim is stated as an ellipse: {:?}",
        pcurve_kinds(&body)
    );
    let face = cap_at(&body, 2.0);
    for (point, inside) in [
        // The hole's own middle: not the face.
        (Point3::new(0.0, 0.0, 2.0), false),
        // On the ellipse's major axis, inside it.
        (Point3::new(2.0, 0.0, 2.0), false),
        // Outside the rim: material.
        (Point3::new(8.0, 0.0, 2.0), true),
        (Point3::new(0.0, -7.0, 2.0), true),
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
fn a_free_form_cap_states_its_own_disc_and_its_own_pole() {
    let body = free_form_cap(Tolerance::default());
    let tolerance = Tolerance::default();
    // The disc that closes the cap is a plane trimmed by the rim the boolean marched, and the cap
    // above it is a rational patch trimmed by the same rim stated as a spline.
    assert!(
        pcurve_kinds(&body).contains(&"nurbs") && pcurve_kinds(&body).contains(&"circle"),
        "the rim is stated both ways: {:?}",
        pcurve_kinds(&body)
    );
    let disc = faces(&body)
        .into_iter()
        .find(|face| pcurve_kinds_of(face) == ["circle"])
        .expect("the disc states one circular rim");
    for (point, inside) in [
        (Point3::new(0.0, 0.0, 1.0), true),
        (Point3::new(1.0, 0.0, 1.0), true),
        // The rim stands at 3/4 of a radius of the ball's own axis... and the ball is two wide, so
        // this stands past the rim.
        (Point3::new(2.5, 0.0, 1.0), false),
        (Point3::new(0.0, -2.5, 1.0), false),
    ] {
        let uv = uv_of(&body, disc, point, tolerance);
        assert_eq!(
            point_in_face_uv(&body, disc, uv, tolerance),
            inside,
            "{point:?}"
        );
    }
    // A point above the disc is material; the ball below it was removed.
    assert_eq!(
        classify_point(&body, Point3::new(0.0, 0.0, 1.5), tolerance),
        Ok(PointLocation::Inside)
    );
    assert_eq!(
        classify_point(&body, Point3::new(0.0, 0.0, 0.5), tolerance),
        Ok(PointLocation::Outside)
    );
    assert_boundary(&body, Point3::new(0.0, 0.0, 1.0), tolerance);
    assert_boundary(&body, Point3::new(0.0, 0.0, 2.0), tolerance);
}

#[test]
fn a_rim_stated_as_a_spline_is_carried_as_accurately_as_a_line() {
    let line = holed_plate(Tolerance::default());
    let tolerance = Tolerance::default();
    // Restate every rim of the cap's hole as one degree-one spline per coedge: the same trim, said
    // as a spline instead of a line, and the region must be the same region.
    let mut spline = line.clone();
    for face in spline.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        if face.loops.len() < 2 {
            continue;
        }
        for loop_ in face.loops.iter_mut().filter(|loop_| loop_.internal) {
            for coedge in &mut loop_.coedges {
                let Some(cadio_model::PCurve::Line2 { from, to }) = coedge.pcurve.clone() else {
                    continue;
                };
                coedge.pcurve = Some(cadio_model::PCurve::Nurbs2(
                    cadio_model::NurbsCurve2::new(
                        1,
                        vec![from, to],
                        vec![1.0, 1.0],
                        vec![0.0, 0.0, 1.0, 1.0],
                    )
                    .expect("a straight spline"),
                ));
            }
        }
    }
    assert!(
        pcurve_kinds(&spline).contains(&"nurbs"),
        "the hole is now stated as a spline: {:?}",
        pcurve_kinds(&spline)
    );
    let line_cap = cap_at(&line, 2.0).id;
    for (point, inside) in [
        (Point3::new(8.0, 0.0, 2.0), true),
        (Point3::new(0.0, 0.0, 2.0), false),
        (Point3::new(3.0, 0.0, 2.0), false),
        (Point3::new(0.0, 7.0, 2.0), true),
    ] {
        let line_face = cap_at(&line, 2.0);
        assert_eq!(line_face.id, line_cap);
        let uv = uv_of(&line, line_face, point, tolerance);
        let stated = faces(&spline)
            .into_iter()
            .find(|face| face.id == line_cap)
            .expect("the same cap");
        assert_eq!(
            point_in_face_uv(&line, line_face, uv, tolerance),
            inside,
            "{point:?} on the line trim"
        );
        assert_eq!(
            point_in_face_uv(&spline, stated, uv, tolerance),
            inside,
            "{point:?} on the spline trim"
        );
    }
}

/// The kinds of one face's trim, in the order its coedges run.
fn pcurve_kinds_of(face: &Face) -> Vec<&'static str> {
    face.loops
        .iter()
        .flat_map(|loop_| &loop_.coedges)
        .map(|coedge| match &coedge.pcurve {
            Some(cadio_model::PCurve::Line2 { .. }) => "line",
            Some(cadio_model::PCurve::Circle2 { .. }) => "circle",
            Some(cadio_model::PCurve::Ellipse2 { .. }) => "ellipse",
            Some(cadio_model::PCurve::Nurbs2(_)) => "nurbs",
            None => "none",
        })
        .collect()
}

#[test]
fn a_ray_states_its_own_meeting_and_marks_the_grazes() {
    let body = box_body(20.0, 20.0, 2.0, Tolerance::default());
    let tolerance = Tolerance::default();
    let top = cap_at(&body, 2.0);
    // Straight down through the cap's middle: one crossing, eight units along the ray.
    let down = ray_face_hits(
        &body,
        top,
        Point3::new(0.0, 0.0, 10.0),
        Vector3::new(0.0, 0.0, -1.0),
        tolerance,
    );
    assert_eq!(down.len(), 1, "one crossing: {down:?}");
    assert!((down[0].t - 8.0).abs() <= 1e-12, "{}", down[0].t);
    assert_eq!(down[0].face, top.id);
    assert!(!down[0].grazing);
    assert!(down[0].point.distance(Point3::new(0.0, 0.0, 2.0)) <= 1e-12);
    // Aimed at the cap's own corner, the meeting is on the trim: a graze, not a crossing.
    let corner = ray_face_hits(
        &body,
        top,
        Point3::new(10.0, 10.0, 10.0),
        Vector3::new(0.0, 0.0, -1.0),
        tolerance,
    );
    assert_eq!(corner.len(), 1, "the corner is met once: {corner:?}");
    assert!(corner[0].grazing, "a corner is a graze: {corner:?}");
    // Along the plane instead of into it: the cap is not met at all.
    assert!(
        ray_face_hits(
            &body,
            top,
            Point3::new(0.0, 0.0, 10.0),
            Vector3::new(0.0, 1.0, 0.0),
            tolerance
        )
        .is_empty()
    );
}

#[test]
fn a_ray_enters_and_leaves_a_lens_once_each_way() {
    let body = lens(Tolerance::default());
    let tolerance = Tolerance::default();
    // Down through the lens away from its rim: it is entered at `z = 0.8` and left at `z = -0.8`,
    // both on the same sphere. The other ball's surface is met where the lens is not, so the trim
    // refuses it and the ray reports two crossings rather than four.
    let mut hits: Vec<_> = faces(&body)
        .into_iter()
        .flat_map(|face| {
            ray_face_hits(
                &body,
                face,
                Point3::new(0.6, 0.0, 3.0),
                Vector3::new(0.0, 0.0, -1.0),
                tolerance,
            )
        })
        .collect();
    hits.sort_by(|a, b| a.t.total_cmp(&b.t));
    assert_eq!(hits.len(), 2, "in and out: {hits:?}");
    assert!(hits.iter().all(|hit| !hit.grazing));
    for (hit, at) in hits
        .iter()
        .zip([Point3::new(0.6, 0.0, 0.8), Point3::new(0.6, 0.0, -0.8)])
    {
        assert!(
            hit.point.distance(at) <= 1e-9,
            "{:?} against {at:?}",
            hit.point
        );
        assert!((hit.t - (3.0 - at.z)).abs() <= 1e-9, "{}", hit.t);
    }
}

// ---------------------------------------------------------------------------------------------
// The audited cases: each one is the geometry that named the defect.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_periodic_band_with_a_hole_subtracts_the_hole() {
    // The wall is one band: its own boundary wraps the surface (a latitude circle read over the whole
    // turn), so the face's box states the face, and the hole is the only loop that closes inside it.
    let body = band_with_hole(5.0, 10.0, (PI, 5.0, 1.0));
    let tolerance = Tolerance::default();
    let wall = faces(&body)[0];
    for (uv, inside) in [
        // The hole's own middle: not the wall.
        ((PI, 5.0), false),
        ((PI, 5.4), false),
        // The wall around the hole: material.
        ((PI + 3.0, 5.0), true),
        ((PI, 5.0 + 3.0), true),
        ((0.2, 5.0), true),
        ((TAU - 0.2, 1.0), true),
        // On the hole's own rim: the face's boundary.
        ((PI + 1.0, 5.0), true),
        ((PI, 5.0 - 1.0), true),
    ] {
        assert_eq!(
            point_in_face_uv(&body, wall, uv, tolerance),
            inside,
            "{uv:?}"
        );
    }
    // The interior point stands on the wall and not in the hole.
    let (point, uv) =
        sample_interior_point(&body, wall, tolerance).expect("the band has an interior");
    assert!(
        point_in_face_uv(&body, wall, uv, tolerance),
        "{uv:?} is on the band"
    );
    let to_hole = ((uv.0 - PI).powi(2) + (uv.1 - 5.0).powi(2)).sqrt();
    assert!(to_hole > 1.0, "{uv:?} stands {to_hole} from the hole");
    assert!(
        point.distance(cylinder_surface(5.0).eval(uv.0, uv.1).point) <= tolerance.linear(),
        "the point is on the wall"
    );
}

#[test]
fn a_tangent_ray_off_the_trim_is_no_hit_and_on_it_is_a_graze() {
    let body = band_with_hole(5.0, 10.0, (PI, 5.0, 1.0));
    let tolerance = Tolerance::default();
    let wall = faces(&body)[0];
    // Straight at the hole's own middle: the ray is tangent to the cylinder exactly there, which is
    // the surface the wall was cut from and not the wall.
    let hole = cylinder_surface(5.0).eval(PI, 5.0).point;
    let through_hole = ray_face_hits(
        &body,
        wall,
        hole + Vector3::new(-2.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        tolerance,
    );
    assert!(
        through_hole.is_empty(),
        "a tangent meeting off the trim is no hit: {through_hole:?}"
    );
    // The same touch a quarter turn away is on the wall, and it is a graze rather than a crossing.
    let on_wall = ray_face_hits(
        &body,
        wall,
        Point3::new(-2.0, 5.0, 5.0),
        Vector3::new(1.0, 0.0, 0.0),
        tolerance,
    );
    assert_eq!(on_wall.len(), 1, "the wall is touched once: {on_wall:?}");
    assert!(
        on_wall[0].grazing,
        "a tangent meeting is a graze: {on_wall:?}"
    );
    // A tangency is only located to the solver's own resolution of it: the two points it settles
    // between were merged into one, and the one kept stands within that resolution of the touch.
    assert!(
        on_wall[0].point.distance(Point3::new(0.0, 5.0, 5.0)) <= 1e-3,
        "{:?}",
        on_wall[0].point
    );
    // A phantom graze on a trimmed surface would have thrown away clean probe rays, so a solid's
    // material is still material.
    let cylinder = cylinder_body(5.0, 5.0, tolerance);
    for point in [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(3.0, 0.0, 4.0),
        Point3::new(-4.0, 2.0, -3.0),
    ] {
        assert_eq!(
            classify_point(&cylinder, point, tolerance),
            Ok(PointLocation::Inside),
            "{point:?}"
        );
    }
}

#[test]
fn a_distance_far_beyond_the_body_is_still_exact() {
    let tolerance = Tolerance::default();
    let box_body_ = box_body(20.0, 20.0, 2.0, tolerance);
    let extrema = point_body_distance(&box_body_, Point3::new(1000.0, 0.0, 0.0), tolerance)
        .expect("a box answers from any distance");
    assert!(
        (extrema.distance - 990.0).abs() <= 1e-9,
        "{}",
        extrema.distance
    );
    assert!(
        extrema.point.distance(Point3::new(10.0, 0.0, 0.0)) <= 1e-9,
        "{:?}",
        extrema.point
    );
    // A body whose extent is small against the query, and a query off its axis.
    let ball_body = ball(Point3::new(0.0, 0.0, 0.0), 2.0);
    let extrema = point_body_distance(&ball_body, Point3::new(0.0, -1000.0, 0.0), tolerance)
        .expect("a ball answers from any distance");
    assert!(
        (extrema.distance - 998.0).abs() <= 1e-9,
        "{}",
        extrema.distance
    );
}

#[test]
fn a_single_nappe_cone_measures_its_own_frustum() {
    // The frustum of `r = 2 v` between `v = 1` and `v = 10`: the nearest point of the *frustum* is at
    // `v = 3.8`, where the other nappe's unconstrained projection would put the answer at `v = -4.2`.
    let body = cone_frustum(2.0, 1.0, 10.0);
    let tolerance = Tolerance::default();
    let query = Point3::new(10.0, 0.0, -1.0);
    let extrema = point_body_distance(&body, query, tolerance).expect("the frustum answers");
    assert!(
        (extrema.distance - 28.8f64.sqrt()).abs() <= 1e-9,
        "{} against {}",
        extrema.distance,
        28.8f64.sqrt()
    );
    assert!(
        extrema.point.distance(Point3::new(7.6, 0.0, 3.8)) <= 1e-9,
        "{:?}",
        extrema.point
    );
    let (_, v) = extrema.uv.expect("the frustum states its parameters");
    assert!((v - 3.8).abs() <= 1e-9, "the extremum stands at v = {v}");
}

#[test]
fn a_thin_face_is_refined_in_both_of_its_own_directions() {
    // A thousand long and one wide. The trim's own middle is `v = 0.35`, which is nowhere near a row
    // of the grid the search starts on: a refinement that reuses the long side's step for the short
    // one leaves the face at once and never reaches it, while one that keeps the two apart does.
    let body = wide_thin_face();
    let tolerance = Tolerance::default();
    let face = faces(&body)[0];
    let (point, uv) =
        sample_interior_point(&body, face, tolerance).expect("the thin band has an interior");
    assert!(
        point_in_face_uv(&body, face, uv, tolerance),
        "{uv:?} is on the band"
    );
    assert!(
        (0.0..=1000.0).contains(&uv.0) && (0.0..=1.0).contains(&uv.1),
        "{uv:?} stands in the face's own box"
    );
    // The point asked for is the one farthest from all four sides, which stands `0.2` from them.
    let clearance = thin_trim_clearance(uv);
    assert!(
        clearance >= 0.19,
        "{uv:?} stands {clearance} from the trim's sides"
    );
    assert!(point.z.abs() <= 1e-12, "{point:?} is on the plane");
}
