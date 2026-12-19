use super::*;

#[test]
fn a_box_with_its_vertical_edges_filleted_measures_its_closed_form() {
    // The reference measured this case (10 faces, 24 edges, 16 vertices, volume
    // 1965.66367133, area 958.796328713); the closed form is what our kernel has to hit.
    let body = box_body(20.0, 10.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&body);
    assert_eq!(edges.len(), 4, "a box has four vertical edges");
    let filleted = cadio_kernel::fillet::fillet_vertical_edges(&body, &edges, 2.0)
        .expect("the four edges fillet");
    validate::validate(&filleted).expect("the filleted box is a valid body");

    let (w, d, h, r) = (20.0, 10.0, 10.0, 2.0);
    let expected_volume = w * d * h - (4.0 - std::f64::consts::PI) * r * r * h;
    // each corner replaces two r-wide strips with a quarter cylinder: (π/2 − 2)·r·h
    let walls = 2.0 * (w + d) * h + (2.0 * std::f64::consts::PI - 8.0) * r * h;
    let caps = 2.0 * (w * d - (4.0 - std::f64::consts::PI) * r * r);
    assert!(
        (mass::volume(&filleted) - expected_volume).abs() < 1e-9,
        "{:?} vs {expected_volume:?}",
        mass::volume(&filleted)
    );
    assert!(
        (mass::area(&filleted) - (walls + caps)).abs() < 1e-9,
        "{:?} vs {:?}",
        mass::area(&filleted),
        walls + caps
    );
    // four flats, four fillets, two caps
    assert_eq!(filleted.face_count(), 10);
}

#[test]
fn two_edges_fillet_and_the_rest_of_the_box_keeps_its_shape() {
    let body = box_body(20.0, 10.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&body);
    let two = &edges[..2];
    let filleted =
        cadio_kernel::fillet::fillet_vertical_edges(&body, two, 2.0).expect("two edges fillet");
    validate::validate(&filleted).expect("valid");
    let (w, d, h, r) = (20.0, 10.0, 10.0, 2.0);
    let corner = 1.0 - std::f64::consts::FRAC_PI_4;
    let expected = w * d * h - 2.0 * corner * r * r * h;
    assert!(
        (mass::volume(&filleted) - expected).abs() < 1e-9,
        "{:?} vs {expected:?}",
        mass::volume(&filleted)
    );
    // and the surface: two corners each replace two r-wide strips with a quarter cylinder
    let walls = 2.0 * (w + d) * h + 2.0 * (std::f64::consts::FRAC_PI_2 - 2.0) * r * h;
    let caps = 2.0 * (w * d - 2.0 * corner * r * r);
    assert!(
        (mass::area(&filleted) - (walls + caps)).abs() < 1e-9,
        "{:?} vs {:?}",
        mass::area(&filleted),
        walls + caps
    );
    assert_eq!(filleted.face_count(), 8, "two fillets, so eight faces");
}

#[test]
fn a_fillet_outside_its_closure_is_refused_in_words() {
    let body = box_body(20.0, 10.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&body);

    // A radius that would eat both faces it has to trim.
    let too_big = cadio_kernel::fillet::fillet_vertical_edges(&body, &edges[..1], 40.0);
    let message = too_big
        .expect_err("a radius that large cannot fit")
        .to_string();
    assert!(message.contains("too large"), "{message}");

    // An edge that does not run along the sweep.
    let horizontal = body
        .edges
        .iter()
        .map(|edge| edge.id)
        .find(|id| !edges.contains(id))
        .expect("a horizontal edge");
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&body, &[horizontal], 1.0);
    let message = refused
        .expect_err("a horizontal edge is outside the closure")
        .to_string();
    assert!(message.contains("along the sweep"), "{message}");

    // A body with no bottom cap at all is not a prism.
    let mut orphan = body.clone();
    orphan.shells.clear();
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&orphan, &edges[..1], 1.0);
    assert!(
        refused.is_err(),
        "a body with no shell has nothing to fillet"
    );
}

#[test]
fn the_closures_edges_are_refused_where_they_end() {
    // an edge next to a curved face: a cylinder's cap has a circular boundary
    let cylinder = extrude(
        &Profile::circle(5.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a cylinder");
    let any = cylinder.edges[0].id;
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&cylinder, &[any], 1.0);
    let message = refused
        .expect_err("a cylinder's edge is outside the closure")
        .to_string();
    assert!(message.contains("curved boundary"), "{message}");

    // a concave corner: the L profile has one, and it is refused rather than rounded
    use cadio_model::{Point2, Segment};
    let line = |a: (f64, f64), b: (f64, f64)| Segment::Line {
        from: Point2::new(a.0, a.1),
        to: Point2::new(b.0, b.1),
    };
    let l = Profile::from_segments(vec![
        line((0.0, 0.0), (20.0, 0.0)),
        line((20.0, 0.0), (20.0, 5.0)),
        line((20.0, 5.0), (10.0, 5.0)),
        line((10.0, 5.0), (10.0, 10.0)),
        line((10.0, 10.0), (0.0, 10.0)),
        line((0.0, 10.0), (0.0, 0.0)),
    ]);
    let body = extrude(
        &l,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("the L extrudes");
    let vertical = cadio_kernel::fillet::vertical_edges(&body);
    assert_eq!(
        vertical.len(),
        6,
        "every corner of the L is a vertical edge"
    );
    // the corner at (10, 5) is the one that bites inwards
    let concave = vertical
        .iter()
        .copied()
        .find(|id| {
            body.edge(*id).is_some_and(|edge| {
                body.vertex(edge.vertices[0]).is_some_and(|vertex| {
                    (vertex.point.x - 10.0).abs() < 1e-9 && (vertex.point.y - 5.0).abs() < 1e-9
                })
            })
        })
        .expect("the concave corner");
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&body, &[concave], 1.0);
    let message = refused
        .expect_err("a concave corner is refused")
        .to_string();
    assert!(message.contains("concave"), "{message}");

    // two fillets that would meet on one short segment
    let narrow = box_body(20.0, 4.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&narrow);
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&narrow, &edges, 2.5);
    let message = refused.expect_err("two fillets cannot meet").to_string();
    assert!(message.contains("meet"), "{message}");

    // the exact fit - a fully rounded end, r = half the width - is the same refusal, not
    // an internal complaint about a zero-length segment
    let exact = box_body(4.0, 10.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&exact);
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&exact, &edges, 2.0);
    let message = refused
        .expect_err("two fillets that touch cannot both be built")
        .to_string();
    assert!(
        message.contains("too large") && message.contains("meet"),
        "{message}"
    );

    // and a hair under it still builds: the boundary is the refusal, not the arithmetic
    let almost = cadio_kernel::fillet::fillet_vertical_edges(&exact, &edges, 1.99)
        .expect("a fillet that fits");
    assert_eq!(
        almost.face_count(),
        10,
        "four flats, four fillets, two caps"
    );
}

#[test]
fn the_fillet_closure_names_the_inner_loop_it_refuses() {
    // A profile with holes is a supported sweep, so saying "a prism which rebuilds from its
    // profile" without more would claim reach over bodies the fillet refuses. The stated
    // closure names the inner loop, and the refusal is the same words.
    let reach = Capability::FilletVerticalEdges.closure();
    assert!(reach.contains("single planar loop"), "{reach}");
    assert!(reach.contains("inner loop"), "{reach}");
    // The reach is stated in terms of the body's own sweep, not one axis.
    assert!(reach.contains("recorded sweep"), "{reach}");
    assert!(!reach.contains("along z"), "{reach}");

    // A hole swept in the profile, not cut by a boolean: this body *has* a sweep record,
    // so the refusal that fires is the one about the cap's inner loop.
    // A square hole, written clockwise, which is how a hole is written.
    let hole = vec![
        Segment::Line {
            from: Point2::new(1.0, 1.0),
            to: Point2::new(1.0, -1.0),
        },
        Segment::Line {
            from: Point2::new(1.0, -1.0),
            to: Point2::new(-1.0, -1.0),
        },
        Segment::Line {
            from: Point2::new(-1.0, -1.0),
            to: Point2::new(-1.0, 1.0),
        },
        Segment::Line {
            from: Point2::new(-1.0, 1.0),
            to: Point2::new(1.0, 1.0),
        },
    ];
    let holed = extrude(
        &Profile::rectangle(20.0, 10.0).with_holes(vec![hole]),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate with a swept hole");
    let edges = cadio_kernel::fillet::vertical_edges(&holed);
    assert!(!edges.is_empty(), "the swept plate has vertical edges");
    let message = cadio_kernel::fillet::fillet_vertical_edges(&holed, &edges[..1], 0.5)
        .expect_err("a cap with an inner loop is outside the closure")
        .to_string();
    assert!(message.contains("inner loop"), "{message}");
}

#[test]
fn a_fillet_refuses_a_body_a_boolean_rebuilt() {
    // A boolean rebuilds faces and loops rather than sweeping a profile, so the body has no
    // record of a sweep. That is the refusal, and it is why no edge of it is offered as a
    // vertical edge either.
    let plate = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate");
    let holed = cadio_kernel::cut_through_hole(&plate, cadio_kernel::Hole::at(0.0, 0.0, 2.0))
        .expect("a hole");
    assert!(holed.sweep.is_none(), "a boolean has no sweep to record");
    assert!(
        cadio_kernel::fillet::vertical_edges(&holed).is_empty(),
        "no edge is offered as a vertical edge"
    );
    // Even naming one of its edges by hand is refused, and in words.
    let any = holed.edges[0].id;
    let message = cadio_kernel::fillet::fillet_vertical_edges(&holed, &[any], 0.5)
        .expect_err("a boolean-cut body is outside the closure")
        .to_string();
    assert!(message.contains("not swept from a profile"), "{message}");
}

#[test]
fn one_filleted_corner_matches_its_closed_form() {
    // The panel lets a person round a single picked edge; closed-form geometry is the evidence.
    let body = box_body(20.0, 10.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&body);
    let one = cadio_kernel::fillet::fillet_vertical_edges(&body, &edges[..1], 2.0)
        .expect("one corner fillets");
    validate::validate(&one).expect("valid");

    let (w, d, h, r) = (20.0, 10.0, 10.0, 2.0);
    let corner = 1.0 - std::f64::consts::FRAC_PI_4;
    let volume = w * d * h - corner * r * r * h;
    // one corner loses two r-wide strips of wall and gains a quarter cylinder
    let walls = 2.0 * (w + d) * h + (std::f64::consts::FRAC_PI_2 - 2.0) * r * h;
    let caps = 2.0 * (w * d - corner * r * r);
    assert!(
        (mass::volume(&one) - volume).abs() < 1e-9,
        "{:?} vs {volume:?}",
        mass::volume(&one)
    );
    assert!(
        (mass::area(&one) - (walls + caps)).abs() < 1e-9,
        "{:?} vs {:?}",
        mass::area(&one),
        walls + caps
    );
    assert_eq!(one.face_count(), 7, "four flats, one fillet, two caps");
}

#[test]
fn a_prism_on_another_plane_fillets_its_own_vertical_edges() {
    // The sweep is a fact on the body now, so "vertical" means "along the body's own sweep"
    // and a prism drawn on xz or yz is inside the closure for the same reason a box is.
    let xz = cadio_model::Plane::new(
        cadio_model::Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(0.0, 1.0, 0.0),
        cadio_model::Vector3::new(1.0, 0.0, 0.0),
    );

    // A slot on xz is swept along y, so its vertical edges run along y. It is refused for
    // its curved walls, not for its orientation, and the body is untouched.
    let slot = cadio_kernel::extrude_on(
        &Profile::slot(30.0, 8.0),
        xz,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a slot on xz");
    assert_eq!(
        slot.sweep.map(|sweep| sweep.below),
        Some(5.0),
        "the sweep is recorded"
    );
    let before = (slot.face_count(), slot.edges.len(), slot.vertices.len());
    let edges = cadio_kernel::fillet::vertical_edges(&slot);
    assert!(
        !edges.is_empty(),
        "the slot's own vertical edges are offered"
    );
    let message = cadio_kernel::fillet::fillet_vertical_edges(&slot, &edges, 2.0)
        .expect_err("a curved boundary is outside the closure")
        .to_string();
    assert!(message.contains("curved"), "{message}");
    assert_eq!(
        before,
        (slot.face_count(), slot.edges.len(), slot.vertices.len())
    );

    // A trapezoid on xz: planar walls, non-right-angle corners, one diagonal edge that does
    // not run along the sweep. It fillets, and to the same numbers as its xy twin.
    let line = |a: (f64, f64), b: (f64, f64)| Segment::Line {
        from: Point2::new(a.0, a.1),
        to: Point2::new(b.0, b.1),
    };
    let trapezoid = Profile::from_segments(vec![
        line((-10.0, -3.0), (10.0, -3.0)),
        line((10.0, -3.0), (5.0, 3.0)),
        line((5.0, 3.0), (-5.0, 3.0)),
        line((-5.0, 3.0), (-10.0, -3.0)),
    ]);
    trapezoid.check().expect("a trapezoid");
    let bent = cadio_kernel::extrude_on(
        &trapezoid,
        xz,
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a trapezoid prism on xz");
    let edges = cadio_kernel::fillet::vertical_edges(&bent);
    assert_eq!(edges.len(), 4, "four edges run along the sweep");
    let rounded = cadio_kernel::fillet::fillet_vertical_edges(&bent, &edges, 1.0)
        .expect("a planar prism on xz fillets");
    assert_eq!(rounded.face_count(), 10);
    validate::validate(&rounded).expect("a valid solid");
    assert!(
        (mass::volume(&rounded) - 527.6085572179122).abs() < 1e-9,
        "{}",
        mass::volume(&rounded)
    );
    assert!(
        (mass::area(&rounded) - 424.80962961934154).abs() < 1e-9,
        "{}",
        mass::area(&rounded)
    );

    // One of the trapezoid's cap edges — a diagonal in xz — is not a vertical edge, and
    // naming it is refused by name.
    let diagonal = bent
        .edges
        .iter()
        .find(|edge| {
            let (Some(a), Some(b)) = (bent.vertex(edge.vertices[0]), bent.vertex(edge.vertices[1]))
            else {
                return false;
            };
            (a.point.x - b.point.x).abs() > 1e-9 && (a.point.z - b.point.z).abs() > 1e-9
        })
        .expect("a diagonal cap edge");
    let message = cadio_kernel::fillet::fillet_vertical_edges(&bent, &[diagonal.id], 1.0)
        .expect_err("a diagonal is not a vertical edge")
        .to_string();
    assert!(message.contains("along the sweep"), "{message}");

    // A box on yz: the same closed form as on xy, because the solid is congruent.
    let yz = cadio_model::Plane::new(
        cadio_model::Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(1.0, 0.0, 0.0),
        cadio_model::Vector3::new(0.0, 1.0, 0.0),
    );
    let block = cadio_kernel::extrude_on(
        &Profile::rectangle(20.0, 10.0),
        yz,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a block on yz");
    let edges = cadio_kernel::fillet::vertical_edges(&block);
    assert_eq!(edges.len(), 4);
    let rounded =
        cadio_kernel::fillet::fillet_vertical_edges(&block, &edges, 2.0).expect("yz fillets");
    assert_eq!(
        (
            rounded.face_count(),
            rounded.edges.len(),
            rounded.vertices.len()
        ),
        (10, 24, 16),
        "the same structure as the xy box"
    );
    let volume = 2000.0 - (4.0 - std::f64::consts::PI) * 4.0 * 10.0;
    assert!((mass::volume(&rounded) - volume).abs() < 1e-9);
    let walls = 2.0 * (20.0 + 10.0) * 10.0 + (2.0 * std::f64::consts::PI - 8.0) * 2.0 * 10.0;
    let caps = 2.0 * (200.0 - (4.0 - std::f64::consts::PI) * 4.0);
    assert!((mass::area(&rounded) - (walls + caps)).abs() < 1e-9);
}

#[test]
fn a_trapezoid_prism_fillets_its_slanted_side_too() {
    // A slanted lateral face is a plane, so it is inside the closure — the reach is
    // "planar laterals", not "rectangular ones". The corner angles are not right angles,
    // so the number below is the closed form for a general corner:
    // trim = r^2 (cot(phi/2) - (pi - phi)/2) at each interior angle phi.
    use cadio_model::{Point2, Segment};
    let line = |a: (f64, f64), b: (f64, f64)| Segment::Line {
        from: Point2::new(a.0, a.1),
        to: Point2::new(b.0, b.1),
    };
    let trapezoid = Profile::from_segments(vec![
        line((-10.0, -3.0), (10.0, -3.0)),
        line((10.0, -3.0), (5.0, 3.0)),
        line((5.0, 3.0), (-5.0, 3.0)),
        line((-5.0, 3.0), (-10.0, -3.0)),
    ]);
    trapezoid.check().expect("a trapezoid");
    let body = extrude(
        &trapezoid,
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a trapezoid prism");
    assert!((mass::volume(&body) - 540.0).abs() < 1e-9, "wrong prism");

    let edges = cadio_kernel::fillet::vertical_edges(&body);
    assert_eq!(edges.len(), 4, "four vertical edges");
    let filleted =
        cadio_kernel::fillet::fillet_vertical_edges(&body, &edges, 1.0).expect("slanted walls");
    assert_eq!(
        filleted.face_count(),
        10,
        "four walls, four fillets, two caps"
    );
    validate::validate(&filleted).expect("a valid solid");
    assert!(
        (mass::volume(&filleted) - 527.6085572179122).abs() < 1e-9,
        "{}",
        mass::volume(&filleted)
    );
    assert!(
        (mass::area(&filleted) - 424.80962961934154).abs() < 1e-9,
        "{}",
        mass::area(&filleted)
    );
}

/// The plane whose own (x, y) coordinates are the world's (x, z).
fn xz_profile_plane() -> Plane {
    Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    )
}

fn polygon(points: &[(f64, f64)]) -> Profile {
    let segments = (0..points.len())
        .map(|index| {
            let (from, to) = (points[index], points[(index + 1) % points.len()]);
            Segment::Line {
                from: Point2::new(from.0, from.1),
                to: Point2::new(to.0, to.1),
            }
        })
        .collect();
    let profile = Profile::from_segments(segments);
    profile.check().expect("a simple counter-clockwise polygon");
    profile
}

#[test]
fn a_tube_revolved_about_z_matches_pappus() {
    // A rectangle 2 wide from r = 1 to r = 3, 4 tall, turned about z: four faces (two
    // annuli and two cylinders), and Pappus gives the volume from the profile's moment.
    let profile = polygon(&[(1.0, 0.0), (3.0, 0.0), (3.0, 4.0), (1.0, 4.0)]);
    let body = cadio_kernel::revolve(
        &profile,
        xz_profile_plane(),
        cadio_model::Axis::Z,
        Tolerance::default(),
    )
    .expect("a tube");
    validate::validate(&body).expect("valid");
    assert_eq!(
        (body.face_count(), body.edges.len(), body.vertices.len()),
        (4, 4, 4),
        "two annuli, two cylinders, one circle per profile vertex"
    );
    // Pappus: V = 2π · (first moment of the profile's area about the axis).
    let volume = 2.0 * std::f64::consts::PI * 16.0;
    assert!(
        (mass::volume(&body) - volume).abs() < 1e-9,
        "{}",
        mass::volume(&body)
    );
    let area =
        2.0 * std::f64::consts::PI * (3.0 + 1.0) * 4.0 + 2.0 * std::f64::consts::PI * (9.0 - 1.0);
    assert!(
        (mass::area(&body) - area).abs() < 1e-9,
        "{}",
        mass::area(&body)
    );
}

#[test]
fn a_frustum_revolved_about_z_uses_its_cone_exactly() {
    // A slanted segment turns into a cone. Profile 1..2 on the floor, 1..3 on the ceiling,
    // 4 tall: an inner cylinder, two annuli and a conical outer wall.
    let profile = polygon(&[(1.0, 0.0), (2.0, 0.0), (3.0, 4.0), (1.0, 4.0)]);
    let body = cadio_kernel::revolve(
        &profile,
        xz_profile_plane(),
        cadio_model::Axis::Z,
        Tolerance::default(),
    )
    .expect("a frustum");
    validate::validate(&body).expect("valid");
    assert_eq!(
        (body.face_count(), body.edges.len(), body.vertices.len()),
        (4, 4, 4)
    );
    assert!(
        body.surfaces
            .iter()
            .any(|surface| matches!(surface, cadio_model::SurfaceDef::Cone { .. })),
        "the slanted segment is a cone"
    );
    // Pappus: the profile's area is 6 and its moment about z is 32/3.
    let volume = 2.0 * std::f64::consts::PI * (32.0 / 3.0);
    assert!(
        (mass::volume(&body) - volume).abs() < 1e-9,
        "{}",
        mass::volume(&body)
    );
    let area = std::f64::consts::PI * (4.0 - 1.0)          // floor annulus, r 1..2
        + std::f64::consts::PI * (9.0 - 1.0)               // ceiling annulus, r 1..3
        + 2.0 * std::f64::consts::PI * 1.0 * 4.0           // inner cylinder
        + std::f64::consts::PI * (2.0 + 3.0) * 17.0_f64.sqrt(); // the cone
    assert!(
        (mass::area(&body) - area).abs() < 1e-9,
        "{}",
        mass::area(&body)
    );
}

#[test]
fn an_l_profile_revolves_into_planes_and_cylinders() {
    let profile = polygon(&[
        (1.0, 0.0),
        (2.0, 0.0),
        (2.0, 1.0),
        (3.0, 1.0),
        (3.0, 3.0),
        (1.0, 3.0),
    ]);
    let body = cadio_kernel::revolve(
        &profile,
        xz_profile_plane(),
        cadio_model::Axis::Z,
        Tolerance::default(),
    )
    .expect("a stepped tube");
    validate::validate(&body).expect("valid");
    assert_eq!(
        (body.face_count(), body.edges.len(), body.vertices.len()),
        (6, 6, 6),
        "one face per segment, one circle per vertex"
    );
    assert!(
        !body
            .surfaces
            .iter()
            .any(|surface| matches!(surface, cadio_model::SurfaceDef::Cone { .. })),
        "an L has no slanted segment"
    );
    let volume = 2.0 * std::f64::consts::PI * 9.5;
    assert!((mass::volume(&body) - volume).abs() < 1e-9);
    let area = std::f64::consts::PI * (4.0 - 1.0)
        + 2.0 * std::f64::consts::PI * 2.0 * 1.0
        + std::f64::consts::PI * (9.0 - 4.0)
        + 2.0 * std::f64::consts::PI * 3.0 * 2.0
        + std::f64::consts::PI * (9.0 - 1.0)
        + 2.0 * std::f64::consts::PI * 1.0 * 3.0;
    assert!(
        (mass::area(&body) - area).abs() < 1e-9,
        "{}",
        mass::area(&body)
    );
}

#[test]
fn a_revolve_about_x_is_the_same_solid_as_about_z() {
    // The same tube drawn in the xy plane and turned about x: distances from the axis are
    // the profile's y, so it is the solid the xz case gives, turned.
    let profile = polygon(&[(0.0, 1.0), (4.0, 1.0), (4.0, 3.0), (0.0, 3.0)]);
    let body = cadio_kernel::revolve(
        &profile,
        Plane::xy(),
        cadio_model::Axis::X,
        Tolerance::default(),
    )
    .expect("a tube about x");
    validate::validate(&body).expect("valid");
    let volume = 2.0 * std::f64::consts::PI * 16.0;
    assert!(
        (mass::volume(&body) - volume).abs() < 1e-9,
        "{}",
        mass::volume(&body)
    );
    let area =
        2.0 * std::f64::consts::PI * (3.0 + 1.0) * 4.0 + 2.0 * std::f64::consts::PI * (9.0 - 1.0);
    assert!(
        (mass::area(&body) - area).abs() < 1e-9,
        "{}",
        mass::area(&body)
    );
}

#[test]
fn a_revolve_refuses_what_is_outside_its_closure() {
    let axis = cadio_model::Axis::Z;
    // An arc would sweep a torus.
    let rounded = Profile::slot(4.0, 1.0);
    let message = cadio_kernel::revolve(&rounded, xz_profile_plane(), axis, Tolerance::default())
        .expect_err("an arc sweeps a torus")
        .to_string();
    assert!(message.contains("torus"), "{message}");

    // A hole would be a cavity bounded by a torus.
    let hole = vec![
        Segment::Line {
            from: Point2::new(1.5, 1.5),
            to: Point2::new(1.5, 2.5),
        },
        Segment::Line {
            from: Point2::new(1.5, 2.5),
            to: Point2::new(2.5, 2.5),
        },
        Segment::Line {
            from: Point2::new(2.5, 2.5),
            to: Point2::new(2.5, 1.5),
        },
        Segment::Line {
            from: Point2::new(2.5, 1.5),
            to: Point2::new(1.5, 1.5),
        },
    ];
    let holed = polygon(&[(1.0, 0.0), (4.0, 0.0), (4.0, 4.0), (1.0, 4.0)]).with_holes(vec![hole]);
    let message = cadio_kernel::revolve(&holed, xz_profile_plane(), axis, Tolerance::default())
        .expect_err("a hole is outside the closure")
        .to_string();
    assert!(message.contains("hole"), "{message}");

    // A profile that touches the axis sweeps a solid without a hole: here a solid cylinder,
    // and the profile with one end on the axis at each end gives a cone or frustum.
    let touching = polygon(&[(0.0, 1.0), (2.0, 1.0), (2.0, 3.0), (0.0, 3.0)]);
    let solid = cadio_kernel::revolve(&touching, xz_profile_plane(), axis, Tolerance::default())
        .expect("a profile touching the axis sweeps a solid cylinder");
    validate::validate(&solid).expect("the axis-touching solid validates");
    assert_eq!((solid.face_count(), solid.edges.len()), (3, 2));
    let solid_volume = std::f64::consts::PI * 4.0 * 2.0;
    assert!(
        (mass::volume(&solid) - solid_volume).abs() < 1e-9,
        "{}",
        mass::volume(&solid)
    );

    // Solid cone: a pointed apex on the axis and a disc at the foot.
    let cone = polygon(&[(0.0, 0.0), (2.0, 0.0), (0.0, 3.0)]);
    let cone = cadio_kernel::revolve(&cone, xz_profile_plane(), axis, Tolerance::default())
        .expect("a solid cone revolves");
    validate::validate(&cone).expect("the solid cone validates");
    let cone_volume = std::f64::consts::PI * 4.0 * 3.0 / 3.0;
    assert!(
        (mass::volume(&cone) - cone_volume).abs() < 1e-9,
        "{}",
        mass::volume(&cone)
    );

    // Solid frustum: discs at the foot and the top, joined by one conical wall.
    let frustum = polygon(&[(0.0, 0.0), (3.0, 0.0), (1.0, 4.0), (0.0, 4.0)]);
    let frustum = cadio_kernel::revolve(&frustum, xz_profile_plane(), axis, Tolerance::default())
        .expect("a solid frustum revolves");
    validate::validate(&frustum).expect("the solid frustum validates");
    let frustum_volume = std::f64::consts::PI * 4.0 * (9.0 + 3.0 + 1.0) / 3.0;
    assert!(
        (mass::volume(&frustum) - frustum_volume).abs() < 1e-9,
        "{}",
        mass::volume(&frustum)
    );

    // A profile that crosses it.
    let crossing = polygon(&[(-1.0, 1.0), (1.0, 1.0), (1.0, 3.0), (-1.0, 3.0)]);
    let message = cadio_kernel::revolve(&crossing, xz_profile_plane(), axis, Tolerance::default())
        .expect_err("crossing the axis is refused")
        .to_string();
    assert!(message.contains("crosses the axis"), "{message}");

    // A plane that does not contain the axis.
    let off_plane = polygon(&[(0.0, 1.0), (4.0, 1.0), (4.0, 3.0), (0.0, 3.0)]);
    let message = cadio_kernel::revolve(&off_plane, Plane::xy(), axis, Tolerance::default())
        .expect_err("a plane without the axis is refused")
        .to_string();
    assert!(message.contains("must contain the axis"), "{message}");
}

#[test]
fn a_revolve_refuses_a_plane_parallel_to_the_axis_but_not_through_it() {
    // The auditor's case: a plane at x = 5 with the x axis. The axis is parallel to the
    // plane, but not in it, so a skew segment in that plane sweeps a hyperboloid rather
    // than a plane, cylinder or cone. Refusing it is the whole point of the closure.
    let offset = Plane::new(
        Point3::new(5.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
    );
    let profile = polygon(&[(0.0, 1.0), (4.0, 1.0), (4.0, 3.0), (0.0, 3.0)]);
    let message =
        cadio_kernel::revolve(&profile, offset, cadio_model::Axis::X, Tolerance::default())
            .expect_err("a plane that misses the axis has no analytic surfaces")
            .to_string();
    assert!(message.contains("must contain the axis"), "{message}");

    // A skew segment on that plane is the case that produced a bogus cone before the
    // check: it must not reach the builder at all.
    let skew = polygon(&[(0.0, 1.0), (4.0, 1.0), (6.0, 3.0), (1.0, 3.0)]);
    let message = cadio_kernel::revolve(&skew, offset, cadio_model::Axis::X, Tolerance::default())
        .expect_err("a skew segment on a plane that misses the axis is refused")
        .to_string();
    assert!(message.contains("must contain the axis"), "{message}");
}

/// The plane the polygon tests draw on: the world's (x, y).
fn xy_profile() -> Profile {
    Profile::rectangle(1.0, 1.0)
}

#[test]
fn two_boxes_combine_by_their_profiles_and_stay_exact() {
    use cadio_kernel::capability::BooleanOperation;
    // A 4 x 2 box and a 2 x 1 bar poking into its right side: the bar's edges cross the
    // box's, so nothing is shared and every answer can be checked on paper.
    let a = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]);
    let b = polygon(&[(3.0, 0.5), (5.0, 0.5), (5.0, 1.5), (3.0, 1.5)]);

    let subtracted =
        cadio_kernel::combine_profiles(&a, &b, BooleanOperation::Removal, Tolerance::default())
            .expect("a box with a bite out of it");
    assert!(subtracted.is_valid());
    assert!(
        (subtracted.area() - 7.0).abs() < 1e-9,
        "{}",
        subtracted.area()
    );
    assert_eq!(
        subtracted.segments().len(),
        8,
        "the box with a notch cut into its right side"
    );

    let union =
        cadio_kernel::combine_profiles(&a, &b, BooleanOperation::Union, Tolerance::default())
            .expect("the two boxes together");
    assert!(union.is_valid());
    assert!((union.area() - 9.0).abs() < 1e-9, "{}", union.area());
    assert_eq!(
        union.segments().len(),
        8,
        "the box with a bar sticking out of its right side"
    );

    let intersection = cadio_kernel::combine_profiles(
        &a,
        &b,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("the overlap");
    assert!(intersection.is_valid());
    assert!(
        (intersection.area() - 1.0).abs() < 1e-9,
        "{}",
        intersection.area()
    );
    assert_eq!(
        intersection.segments().len(),
        4,
        "the overlap is a rectangle"
    );

    // All three are swept as well, so each result's faces and Euler characteristic are
    // checked, not only its outline's area: a combined outline that swept into a broken
    // body would pass an area assertion and fail here.
    for (name, profile, volume, faces) in [
        ("union", union, 90.0, 10),
        ("intersection", intersection, 10.0, 6),
    ] {
        let body = extrude(
            &profile,
            Limit::offset(5.0),
            Limit::offset(5.0),
            Tolerance::default(),
        )
        .expect("a combined outline sweeps");
        validate::validate(&body).expect("the combined body is valid");
        assert_eq!(body.face_count(), faces, "{name}: walls plus two caps");
        assert!(
            (mass::volume(&body) - volume).abs() < 1e-9,
            "{name}: {}",
            mass::volume(&body)
        );
    }
}

#[test]
fn a_combined_outline_sweeps_to_the_solid_the_volumes_predict() {
    use cadio_kernel::capability::BooleanOperation;
    // The same subtraction, swept: 7 units of area, ten deep.
    let a = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]);
    let b = polygon(&[(3.0, 0.5), (5.0, 0.5), (5.0, 1.5), (3.0, 1.5)]);
    let profile =
        cadio_kernel::combine_profiles(&a, &b, BooleanOperation::Removal, Tolerance::default())
            .expect("a bite");
    let body = extrude(
        &profile,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("the bitten box");
    validate::validate(&body).expect("valid");
    assert!(
        (mass::volume(&body) - 70.0).abs() < 1e-9,
        "{}",
        mass::volume(&body)
    );
    assert_eq!(body.face_count(), 10, "eight walls and two caps");
    let _ = xy_profile();
}

#[test]
fn combining_outlines_refuses_what_it_cannot_state() {
    use cadio_kernel::capability::BooleanOperation;
    // Two boxes sharing a whole edge: a tolerance would decide the answer.
    let left = polygon(&[(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)]);
    let right = polygon(&[(2.0, 0.0), (4.0, 0.0), (4.0, 2.0), (2.0, 2.0)]);
    let message = cadio_kernel::combine_profiles(
        &left,
        &right,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("a shared edge is refused")
    .to_string();
    assert!(
        message.contains("share part of their boundary"),
        "{message}"
    );

    // An outline with an arc: it would need an arc-to-line intersection.
    let rounded = Profile::slot(6.0, 2.0);
    let boxed = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]);
    let message = cadio_kernel::combine_profiles(
        &rounded,
        &boxed,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect_err("an arc is refused")
    .to_string();
    assert!(message.contains("arc in an outline"), "{message}");

    // Subtracting a region that covers the first leaves nothing.
    let big = polygon(&[(-1.0, -1.0), (9.0, -1.0), (9.0, 9.0), (-1.0, 9.0)]);
    let message = cadio_kernel::combine_profiles(
        &boxed,
        &big,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect_err("nothing left")
    .to_string();
    assert!(message.contains("leaves no region"), "{message}");
}

#[test]
fn an_operation_that_leaves_two_outlines_returns_two_pieces() {
    use cadio_kernel::capability::BooleanOperation;
    // A union of two boxes that do not touch: one arrangement, two regions.
    let left = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]);
    let right = polygon(&[(10.0, 0.0), (14.0, 0.0), (14.0, 2.0), (10.0, 2.0)]);
    let pieces =
        cadio_kernel::combine_pieces(&left, &right, BooleanOperation::Union, Tolerance::default())
            .expect("two separate regions");
    assert_eq!(pieces.len(), 2, "the union of two boxes that do not touch");
    for piece in &pieces {
        assert!(piece.is_valid(), "each piece is a region of its own");
        assert!((piece.area() - 8.0).abs() < 1e-9);
    }
    // `combine` refuses them, by name, because one profile cannot be two regions.
    let message = cadio_kernel::combine_profiles(
        &left,
        &right,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("one profile cannot be two regions")
    .to_string();
    assert!(
        message.contains("more than one separate outline"),
        "{message}"
    );

    // A bar cut clean through a plate leaves two islands, and the same rule applies.
    let plate = polygon(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
    let bar = polygon(&[(-1.0, 4.0), (11.0, 4.0), (11.0, 6.0), (-1.0, 6.0)]);
    let pieces = cadio_kernel::combine_pieces(
        &plate,
        &bar,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a plate cut in two");
    assert_eq!(pieces.len(), 2, "the cut leaves two islands");
    for piece in &pieces {
        assert!(piece.is_valid());
        assert!((piece.area() - 40.0).abs() < 1e-9, "{}", piece.area());
    }
}

#[test]
fn the_named_outline_operations_are_the_combine_with_their_operation() {
    // The capability names its three operations; these wrappers are that contract, not a
    // second implementation.
    let a = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]);
    let b = polygon(&[(3.0, 0.5), (5.0, 0.5), (5.0, 1.5), (3.0, 1.5)]);
    let tolerance = Tolerance::default();
    assert!(
        (cadio_kernel::union_profiles(&a, &b, tolerance)
            .expect("union")
            .area()
            - 9.0)
            .abs()
            < 1e-9
    );
    assert!(
        (cadio_kernel::subtract_profiles(&a, &b, tolerance)
            .expect("subtraction")
            .area()
            - 7.0)
            .abs()
            < 1e-9
    );
    assert!(
        (cadio_kernel::intersect_profiles(&a, &b, tolerance)
            .expect("intersection")
            .area()
            - 1.0)
            .abs()
            < 1e-9
    );
}
