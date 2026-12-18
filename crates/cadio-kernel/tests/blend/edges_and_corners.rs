use super::*;

#[test]
fn a_chamfer_removes_the_wedge_its_setback_names() {
    let body = boxed(20.0, 10.0, 10.0);
    assert!((mass::volume(&body) - 2000.0).abs() < 1e-9);
    // The vertical edge at (10, 5), from the bottom to the top.
    let edge = edge_between(
        &body,
        corner(&body, 10.0, 5.0, -5.0),
        corner(&body, 10.0, 5.0, 5.0),
    );
    let blended = chamfer_edges(&body, &[edge], 2.0, Tolerance::default()).expect("a chamfer");
    validate::validate(&blended.body).expect("one closed manifold");
    // A right-angled edge of length 10 loses the triangle d^2/2 along its whole run.
    let removed = 2.0 * 2.0 / 2.0 * 10.0;
    assert!(
        (mass::volume(&blended.body) - (2000.0 - removed)).abs() < 1e-6,
        "volume {} against {}",
        mass::volume(&blended.body),
        2000.0 - removed
    );
    assert!(!blended.journal.is_empty(), "the blend states what it did");
    assert!(tessellate::tessellate(&blended.body, blended.body.tolerance).is_ok());
}

#[test]
fn a_fillet_on_a_convex_edge_removes_the_quarter_the_ball_leaves() {
    let body = boxed(20.0, 10.0, 10.0);
    let edge = edge_between(
        &body,
        corner(&body, 10.0, 5.0, -5.0),
        corner(&body, 10.0, 5.0, 5.0),
    );
    let blended = fillet_edges(&body, &[edge], 2.0, Tolerance::default()).expect("a fillet");
    validate::validate(&blended.body).expect("one closed manifold");
    let removed = 10.0 * 4.0 * (1.0 - std::f64::consts::PI / 4.0);
    assert!(
        (mass::volume(&blended.body) - (2000.0 - removed)).abs() < 1e-6,
        "volume {} against {}",
        mass::volume(&blended.body),
        2000.0 - removed
    );
    // The blend is one quarter cylinder tangent to both faces; its two arcs are quarter turns.
    let cylinders = blended
        .body
        .surfaces
        .iter()
        .filter(|surface| matches!(surface, cadio_model::SurfaceDef::Cylinder { .. }))
        .count();
    assert_eq!(cylinders, 1);
    let arcs: Vec<f64> = blended
        .body
        .curves
        .iter()
        .filter_map(|curve| match curve {
            cadio_model::CurveDef::Circle { span, .. } => Some(span.abs()),
            _ => None,
        })
        .collect();
    assert_eq!(arcs.len(), 2, "one arc at each end of the blend");
    for span in arcs {
        assert!(
            (span - std::f64::consts::FRAC_PI_2).abs() < 1e-9,
            "a quarter turn, not {span}"
        );
    }
    assert!(tessellate::tessellate(&blended.body, blended.body.tolerance).is_ok());
}

#[test]
fn a_fillet_on_a_concave_edge_adds_the_material_the_notch_leaves() {
    let body = l_bracket();
    assert!((mass::volume(&body) - 3000.0).abs() < 1e-9);
    // The inside corner is the profile's reflex vertex at the origin.
    let edge = edge_between(
        &body,
        corner(&body, 0.0, 0.0, -5.0),
        corner(&body, 0.0, 0.0, 5.0),
    );
    let blended = fillet_edges(&body, &[edge], 2.0, Tolerance::default()).expect("a fillet");
    validate::validate(&blended.body).expect("one closed manifold");
    let added = 10.0 * 4.0 * (1.0 - std::f64::consts::PI / 4.0);
    assert!(
        (mass::volume(&blended.body) - (3000.0 + added)).abs() < 1e-6,
        "volume {} against {}",
        mass::volume(&blended.body),
        3000.0 + added
    );
    // The material stands outside the ball, so the blend face's own normal points into it.
    let face = blended
        .body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| {
            matches!(
                blended.body.surface(face.surface),
                Some(cadio_model::SurfaceDef::Cylinder { .. })
            )
        })
        .expect("one blend");
    assert_eq!(face.sense, cadio_model::Sense::Reversed);
    assert!(tessellate::tessellate(&blended.body, blended.body.tolerance).is_ok());

    // The same inside corner chamfered instead: the notch fills with a plane, and the material gains
    // the triangle the two setbacks and their faces bound.
    let chamfered = chamfer_edges(&body, &[edge], 2.0, Tolerance::default()).expect("a chamfer");
    validate::validate(&chamfered.body).expect("one closed manifold");
    let gained = 2.0 * 2.0 / 2.0 * 10.0;
    assert!(
        (mass::volume(&chamfered.body) - (3000.0 + gained)).abs() < 1e-6,
        "volume {} against {}",
        mass::volume(&chamfered.body),
        3000.0 + gained
    );
}

#[test]
fn three_edges_at_a_corner_are_closed_by_the_balls_own_octant() {
    let body = boxed(10.0, 10.0, 10.0);
    let at = corner(&body, 5.0, 5.0, 5.0);
    let edges: Vec<EntityId> = [
        corner(&body, -5.0, 5.0, 5.0),
        corner(&body, 5.0, -5.0, 5.0),
        corner(&body, 5.0, 5.0, -5.0),
    ]
    .into_iter()
    .map(|far| edge_between(&body, at, far))
    .collect();
    let blended = fillet_edges(&body, &edges, 2.0, Tolerance::default()).expect("a corner");
    validate::validate(&blended.body).expect("one closed manifold");
    // Each strip runs one radius short of the corner and takes a quarter-cylinder's worth; the
    // corner itself is the whole octant of the ball that rolls into it: the cube's corner piece
    // minus the eighth of the sphere is what stays.
    let strips = 3.0 * (10.0 - 2.0) * 4.0 * (1.0 - std::f64::consts::PI / 4.0);
    let corner_piece = 8.0 * (1.0 - std::f64::consts::PI / 6.0);
    let expected = 1000.0 - strips - corner_piece;
    assert!(
        (mass::volume(&blended.body) - expected).abs() < 1e-6,
        "volume {} against {expected}",
        mass::volume(&blended.body)
    );
    let spheres = blended
        .body
        .surfaces
        .iter()
        .filter(|surface| matches!(surface, cadio_model::SurfaceDef::Sphere { .. }))
        .count();
    assert_eq!(spheres, 1, "one corner patch");
    assert!(tessellate::tessellate(&blended.body, blended.body.tolerance).is_ok());
}

#[test]
fn three_chamfers_at_a_corner_leave_the_setback_the_planes_meet_at() {
    let body = boxed(10.0, 10.0, 10.0);
    let at = corner(&body, 5.0, 5.0, 5.0);
    let edges: Vec<EntityId> = [
        corner(&body, -5.0, 5.0, 5.0),
        corner(&body, 5.0, -5.0, 5.0),
        corner(&body, 5.0, 5.0, -5.0),
    ]
    .into_iter()
    .map(|far| edge_between(&body, at, far))
    .collect();
    let blended = chamfer_edges(&body, &edges, 2.0, Tolerance::default()).expect("a corner");
    validate::validate(&blended.body).expect("one closed manifold");
    // Three strips of `d^2 L / 2` overlap inside the corner cube, and what the three planes cut
    // away there is `d^3/4` more than one strip alone would: `3 d^2 L / 2 - 3 d^3 / 4`.
    let removed = 3.0 * 2.0 * 2.0 * 10.0 / 2.0 - 3.0 * 8.0 / 4.0;
    assert!(
        (mass::volume(&blended.body) - (1000.0 - removed)).abs() < 1e-6,
        "volume {} against {}",
        mass::volume(&blended.body),
        1000.0 - removed
    );
    // The corner is closed by the three planes meeting at one point, so the corner's rays are its
    // three edges and there is no patch face of its own.
    let spheres = blended
        .body
        .surfaces
        .iter()
        .filter(|surface| matches!(surface, cadio_model::SurfaceDef::Sphere { .. }))
        .count();
    assert_eq!(spheres, 0);
    let mesh = tessellate::tessellate(&blended.body, blended.body.tolerance).expect("a mesh");
    assert!(tessellate::is_closed(&mesh));
}
