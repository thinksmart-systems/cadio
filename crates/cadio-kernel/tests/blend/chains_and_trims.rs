use super::*;

#[test]
fn a_rim_is_blended_by_the_torus_the_ball_sweeps() {
    let body = boss(5.0, 10.0);
    let exact = std::f64::consts::PI * 25.0 * 10.0 - rim_removed(5.0, 1.0, false);
    for height in [5.0, -5.0] {
        let edge = rim(&body, 5.0, height);
        let blended = fillet_edges(&body, &[edge], 1.0, Tolerance::default()).expect("a rim");
        validate::validate(&blended.body).expect("one closed manifold");
        let tori = blended
            .body
            .surfaces
            .iter()
            .filter(|surface| matches!(surface, cadio_model::SurfaceDef::Torus { .. }))
            .count();
        assert_eq!(tori, 1, "the blend is one quarter torus");
        // The blend's own share of the volume is the parameter integral of the torus the ball
        // sweeps, a 128-step midpoint rule over the quarter the face states, so the residual is
        // the quadrature's and not a chord error: measured at 7e-7 of the body's volume.
        let measured = mass::volume(&blended.body);
        assert!(
            (measured - exact).abs() < 1e-5 * exact,
            "volume {measured} against {exact} (residual {})",
            (measured - exact).abs() / exact
        );
        // The mesh is the same shape to its own chord error. It is **not** one watertight surface
        // here: the blend's parameter box is sampled by the patch grid's step count and the two rims
        // it lands on by the circle's, and those two counts are not the same points — a property of
        // the tessellator's two samplers, which this module does not own.
        let mesh = tessellate::tessellate(&blended.body, blended.body.tolerance).expect("a mesh");
        let meshed = tessellate::mesh_volume(&mesh);
        assert!(
            (meshed - exact).abs() < 1e-4 * exact,
            "mesh volume {meshed} against {exact}"
        );
    }
}

/// The same box, with one wall's profile side split at the origin: two coplanar wall faces share a
/// seam, and the two bottom edges under them meet at one corner with one cross-section.
fn split_box() -> Body {
    let corners = [
        (-10.0, -5.0),
        (0.0, -5.0),
        (10.0, -5.0),
        (10.0, 5.0),
        (-10.0, 5.0),
    ]
    .map(|(x, y)| cadio_model::Point2::new(x, y));
    let mut body = extrude(
        &Profile::polyline(&corners).expect("a split-sided box"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box");
    body.sweep = None;
    body
}

#[test]
fn a_chain_of_two_edges_shares_one_cross_section() {
    let body = split_box();
    assert!((mass::volume(&body) - 2000.0).abs() < 1e-9);
    let edges = vec![
        edge_between(
            &body,
            corner(&body, -10.0, -5.0, -5.0),
            corner(&body, 0.0, -5.0, -5.0),
        ),
        edge_between(
            &body,
            corner(&body, 0.0, -5.0, -5.0),
            corner(&body, 10.0, -5.0, -5.0),
        ),
    ];
    for shape in ["chamfer", "fillet"] {
        let blended = if shape == "chamfer" {
            chamfer_edges(&body, &edges, 2.0, Tolerance::default()).expect("a chain")
        } else {
            fillet_edges(&body, &edges, 2.0, Tolerance::default()).expect("a chain")
        };
        validate::validate(&blended.body).expect("one closed manifold");
        // The run is 20 long and its cross-section is one shape, so the two strips weigh exactly
        // what one strip twenty long would.
        let removed = if shape == "chamfer" {
            2.0 * 2.0 / 2.0 * 20.0
        } else {
            20.0 * 4.0 * (1.0 - std::f64::consts::PI / 4.0)
        };
        assert!(
            (mass::volume(&blended.body) - (2000.0 - removed)).abs() < 1e-6,
            "{shape}: volume {} against {}",
            mass::volume(&blended.body),
            2000.0 - removed
        );
        let blends = blended
            .body
            .surfaces
            .iter()
            .filter(|surface| match (shape, surface) {
                ("chamfer", cadio_model::SurfaceDef::Plane { normal, .. }) => {
                    (normal.z.abs() - 1.0).abs() < 1e-9
                }
                ("fillet", cadio_model::SurfaceDef::Cylinder { .. }) => true,
                _ => false,
            })
            .count();
        assert!(blends >= 2, "{shape}: one strip per selected edge");
    }
}

#[test]
fn tangent_propagation_finds_a_closed_loop_and_stops_at_a_corner() {
    // A slot's bottom rim: two lines and two semicircles, every junction tangent, so the rim is one
    // closed tangent loop of four edges.
    let mut slot = extrude(
        &Profile::slot(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a slot");
    slot.sweep = None;
    let seed = slot
        .edges
        .iter()
        .find(|edge| {
            matches!(
                slot.curve(edge.curve),
                Some(cadio_model::CurveDef::Line { .. })
            ) && edge.vertices.iter().all(|vertex| {
                slot.vertex(*vertex)
                    .is_some_and(|found| (found.point.z + 5.0).abs() < 1e-9)
            })
        })
        .map(|edge| edge.id)
        .expect("a bottom edge");
    let chain = propagate_tangent_chain(&slot, seed, 1e-6);
    assert_eq!(chain.len(), 4, "the whole rim: {chain:?}");
    assert!(chain.contains(&seed));
    assert_eq!(chain, propagate_tangent_chain(&slot, seed, 1e-6), "K0");

    // Two collinear edges are a chain, and the right-angled corner past them is not.
    let body = split_box();
    let first = edge_between(
        &body,
        corner(&body, -10.0, -5.0, -5.0),
        corner(&body, 0.0, -5.0, -5.0),
    );
    let second = edge_between(
        &body,
        corner(&body, 0.0, -5.0, -5.0),
        corner(&body, 10.0, -5.0, -5.0),
    );
    assert_eq!(
        propagate_tangent_chain(&body, first, 1e-6),
        vec![first, second]
    );

    // A closed edge is its own chain, and an edge the body does not have has none at all.
    let cylinder = boss(5.0, 10.0);
    let circle = rim(&cylinder, 5.0, 5.0);
    assert_eq!(
        propagate_tangent_chain(&cylinder, circle, 1e-6),
        vec![circle]
    );
    assert!(propagate_tangent_chain(&body, EntityId::new(999_999), 1e-6).is_empty());
}

#[test]
fn a_blend_refuses_what_it_cannot_state_by_name() {
    let body = boxed(20.0, 10.0, 10.0);
    let edge = edge_between(
        &body,
        corner(&body, 10.0, 5.0, -5.0),
        corner(&body, 10.0, 5.0, 5.0),
    );

    // Not a solid: a blend rebuilds a closed boundary, and a sheet has none.
    let mut sheet = boxed(20.0, 10.0, 10.0);
    sheet.kind = cadio_model::BodyKind::Sheet;
    let reason = fillet_edges(&sheet, &[edge], 2.0, Tolerance::default()).unwrap_err();
    assert!(reason.to_string().contains("solid"), "{reason}");

    // A radius or a distance that is not a positive, finite number.
    for distance in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        for failure in [
            chamfer_edges(&body, &[edge], distance, Tolerance::default()).unwrap_err(),
            fillet_edges(&body, &[edge], distance, Tolerance::default()).unwrap_err(),
        ] {
            assert!(
                matches!(failure, cadio_kernel::KernelError::Degenerate { .. }),
                "{failure}"
            );
        }
    }

    // No edge at all, and an edge this body does not have.
    let reason = fillet_edges(&body, &[], 2.0, Tolerance::default()).unwrap_err();
    assert!(matches!(
        reason,
        cadio_kernel::KernelError::Degenerate { .. }
    ));
    let reason =
        fillet_edges(&body, &[EntityId::new(999_999)], 2.0, Tolerance::default()).unwrap_err();
    assert!(reason.to_string().contains("does not have"), "{reason}");

    // A setback longer than the faces it would trim.
    let reason = chamfer_edges(&body, &[edge], 12.0, Tolerance::default()).unwrap_err();
    assert!(
        reason.to_string().contains("longer than the face"),
        "{reason}"
    );

    // Two blends that meet at a corner with different cross-sections: two top edges of a box whose
    // third edge at that corner is left sharp.
    let at = corner(&body, 10.0, 5.0, 5.0);
    let pair = vec![
        edge_between(&body, at, corner(&body, -10.0, 5.0, 5.0)),
        edge_between(&body, at, corner(&body, 10.0, -5.0, 5.0)),
    ];
    let reason = fillet_edges(&body, &pair, 2.0, Tolerance::default()).unwrap_err();
    assert!(
        reason.to_string().contains("different cross-sections"),
        "{reason}"
    );

    // An edge between two coplanar faces has no corner to blend: the seam of an extruded cylinder's
    // wall is one face used twice.
    let cylinder = boss(5.0, 10.0);
    let seam = cylinder
        .edges
        .iter()
        .find(|edge| {
            matches!(
                cylinder.curve(edge.curve),
                Some(cadio_model::CurveDef::Line { .. })
            ) && edge.vertices.iter().all(|vertex| {
                cylinder.vertex(*vertex).is_some_and(|found| {
                    (found.point.x * found.point.x + found.point.y * found.point.y - 25.0).abs()
                        < 1e-9
                })
            })
        })
        .map(|edge| edge.id)
        .expect("the wall's seam");
    let reason = fillet_edges(&cylinder, &[seam], 1.0, Tolerance::default()).unwrap_err();
    assert!(reason.to_string().contains("exactly two faces"), "{reason}");
}

#[test]
fn a_blend_states_its_pcurves_and_the_same_body_twice() {
    let body = boxed(20.0, 10.0, 10.0);
    let edge = edge_between(
        &body,
        corner(&body, 10.0, 5.0, -5.0),
        corner(&body, 10.0, 5.0, 5.0),
    );
    let once = fillet_edges(&body, &[edge], 2.0, Tolerance::default()).expect("a fillet");
    let twice = fillet_edges(&body, &[edge], 2.0, Tolerance::default()).expect("a fillet");
    assert_eq!(once.body, twice.body, "K0: the same request, the same body");
    assert_eq!(once.journal, twice.journal, "K0: and the same history");

    // Every rim states its curve in its own face's parameter plane: the trims on the planes, the
    // cross-sections, and both arcs and both tangent lines of the blend itself.
    let mut coedges = 0;
    for face in once.body.shells.iter().flat_map(|shell| &shell.faces) {
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                coedges += 1;
                assert!(
                    coedge.pcurve.is_some(),
                    "face {} coedge {} states no pcurve",
                    face.id,
                    coedge.edge
                );
            }
        }
    }
    assert!(coedges >= 24, "the box's edges and the blend's, both ways");

    // The journal names the edge that left and the identities that arrived.
    let changes = once.journal.changes();
    assert!(changes.iter().any(|change| matches!(
        change,
        cadio_model::TopologyChange::Deleted { id } if *id == edge
    )));
    assert!(
        changes
            .iter()
            .any(|change| matches!(change, cadio_model::TopologyChange::Created { .. }))
    );
    assert!(once.journal.len() > 8, "{} entries", once.journal.len());
}

#[test]
fn a_through_holes_two_rims_each_get_their_own_quarter_torus() {
    let body = holed_plate(3.0, 20.0, 10.0);
    let plate = (400.0 - std::f64::consts::PI * 9.0) * 10.0;
    assert!((mass::volume(&body) - plate).abs() < 1e-9);
    // Both rims of one bore in one request: the bottom rim's wall tangency sits at `+PI` and its
    // plane tangency at `-PI/2`, which read as they stand spans three quarters of the tube.
    let tops = rim(&body, 3.0, 5.0);
    let bottoms = rim(&body, 3.0, -5.0);
    let blended =
        fillet_edges(&body, &[tops, bottoms], 1.0, Tolerance::default()).expect("both rims");
    validate::validate(&blended.body).expect("one closed manifold");
    let tori = blended
        .body
        .surfaces
        .iter()
        .filter(|surface| matches!(surface, cadio_model::SurfaceDef::Torus { .. }))
        .count();
    assert_eq!(tori, 2, "one quarter torus per rim");
    let exact = plate - 2.0 * rim_removed(3.0, 1.0, true);
    let measured = mass::volume(&blended.body);
    assert!(
        (measured - exact).abs() < 1e-5 * exact,
        "volume {measured} against {exact} (residual {})",
        (measured - exact).abs() / exact
    );
    edges_reference_live_vertices(&blended.body);
}

#[test]
fn no_blend_leaves_a_record_of_a_corner_it_retired() {
    let body = boxed(20.0, 10.0, 10.0);
    let vertical = edge_between(
        &body,
        corner(&body, 10.0, 5.0, -5.0),
        corner(&body, 10.0, 5.0, 5.0),
    );
    let at = corner(&body, 10.0, 5.0, 5.0);
    let cornered: Vec<EntityId> = [
        corner(&body, -10.0, 5.0, 5.0),
        corner(&body, 10.0, -5.0, 5.0),
        corner(&body, 10.0, 5.0, -5.0),
    ]
    .into_iter()
    .map(|far| edge_between(&body, at, far))
    .collect();
    let chain = split_box();
    let chained = vec![
        edge_between(
            &chain,
            corner(&chain, -10.0, -5.0, -5.0),
            corner(&chain, 0.0, -5.0, -5.0),
        ),
        edge_between(
            &chain,
            corner(&chain, 0.0, -5.0, -5.0),
            corner(&chain, 10.0, -5.0, -5.0),
        ),
    ];
    let made = [
        fillet_edges(&body, &[vertical], 2.0, Tolerance::default()).expect("a fillet"),
        chamfer_edges(&body, &[vertical], 2.0, Tolerance::default()).expect("a chamfer"),
        fillet_edges(&body, &cornered, 2.0, Tolerance::default()).expect("a corner"),
        fillet_edges(&chain, &chained, 2.0, Tolerance::default()).expect("a chain"),
    ];
    for blended in &made {
        validate::validate(&blended.body).expect("one closed manifold");
        edges_reference_live_vertices(&blended.body);
    }
}

/// The same L, but lopsided: the leg reaches `y = -15` while the foot reaches only `y = +10`. The
/// non-convex face beside the top edge of the notch's ceiling therefore reaches much further on the
/// **outer** side of that edge's own line than on its inner one.
fn lopsided_l() -> Body {
    let corners = [
        (0.0, 0.0),
        (0.0, -15.0),
        (10.0, -15.0),
        (10.0, 0.0),
        (10.0, 10.0),
        (-10.0, 10.0),
        (-10.0, 0.0),
    ]
    .map(|(x, y)| cadio_model::Point2::new(x, y));
    let mut body = extrude(
        &Profile::polyline(&corners).expect("a lopsided L"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a lopsided L-bracket");
    body.sweep = None;
    body
}

#[test]
fn a_trim_into_a_non_convex_face_reads_the_face_locally() {
    let body = lopsided_l();
    assert!(
        (mass::volume(&body) - 3500.0).abs() < 1e-9,
        "350 square, ten deep"
    );
    // The inside corner is the lopsided profile's reflex vertex. Both of its side faces are walls;
    // the caps it ends against are the non-convex face, whose own boundary reaches further on the
    // outer side of the notch's ceiling line than on the inner one.
    let edge = edge_between(
        &body,
        corner(&body, 0.0, 0.0, -5.0),
        corner(&body, 0.0, 0.0, 5.0),
    );
    let blended = fillet_edges(&body, &[edge], 2.0, Tolerance::default()).expect("a fillet");
    validate::validate(&blended.body).expect("one closed manifold");
    let added = 10.0 * 4.0 * (1.0 - std::f64::consts::PI / 4.0);
    assert!(
        (mass::volume(&blended.body) - (3500.0 + added)).abs() < 1e-6,
        "volume {} against {}",
        mass::volume(&blended.body),
        3500.0 + added
    );
    edges_reference_live_vertices(&blended.body);

    // The same face read *locally* also says where a blend may not go. The notch's ceiling top edge
    // runs into that reflex corner, where the material carries on past the face it would end
    // against: a convex blend there stops inside a face and needs a corner patch this closure does
    // not build, and it is refused rather than built with a trim on the wrong side of its edge.
    let ceiling = edge_between(
        &body,
        corner(&body, -10.0, 0.0, 5.0),
        corner(&body, 0.0, 0.0, 5.0),
    );
    let reason = fillet_edges(&body, &[ceiling], 2.0, Tolerance::default()).unwrap_err();
    assert!(
        reason.to_string().contains("material carries on"),
        "{reason}"
    );
}

/// A cap whose boundary crosses its own edge's line on a far limb: the edge from `(-1, 0)` to
/// `(1, 0)` has the face reaching 6 below it and 8 above it, through a neck far to the right, and
/// both of the edge's ends are ordinary convex corners of the profile.
fn folded_cap() -> Body {
    let corners = [
        (-1.0, 0.0),
        (-1.0, -6.0),
        (12.0, -6.0),
        (12.0, 8.0),
        (6.0, 8.0),
        (6.0, -2.0),
        (1.0, -2.0),
        (1.0, 0.0),
    ]
    .map(|(x, y)| cadio_model::Point2::new(x, y));
    let mut body = extrude(
        &Profile::polyline(&corners).expect("a folded cap"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a body with a folded cap");
    body.sweep = None;
    body
}

#[test]
fn a_trim_reads_the_side_of_the_edge_it_stands_on_and_not_the_far_limb() {
    let body = folded_cap();
    assert!(
        (mass::volume(&body) - 1160.0).abs() < 1e-9,
        "116 square, ten deep"
    );
    // The face beside this edge reaches further on the **outer** side of the edge's line than on
    // its inner one, and the far limb is material too: reading the side off the furthest vertex
    // sends the trim into it, and only reading the face where the edge actually is keeps the trim
    // on the side the material stands on.
    let edge = edge_between(
        &body,
        corner(&body, -1.0, 0.0, 5.0),
        corner(&body, 1.0, 0.0, 5.0),
    );
    let blended = fillet_edges(&body, &[edge], 2.0, Tolerance::default()).expect("a fillet");
    validate::validate(&blended.body).expect("one closed manifold");
    let removed = 2.0 * 4.0 * (1.0 - std::f64::consts::PI / 4.0);
    assert!(
        (mass::volume(&blended.body) - (1160.0 - removed)).abs() < 1e-6,
        "volume {} against {}",
        mass::volume(&blended.body),
        1160.0 - removed
    );
    edges_reference_live_vertices(&blended.body);

    let chamfered = chamfer_edges(&body, &[edge], 2.0, Tolerance::default()).expect("a chamfer");
    validate::validate(&chamfered.body).expect("one closed manifold");
    assert!(
        (mass::volume(&chamfered.body) - (1160.0 - 4.0)).abs() < 1e-6,
        "volume {} against 1156",
        mass::volume(&chamfered.body)
    );
}

#[test]
fn a_rim_refuses_a_radius_the_faces_cannot_carry() {
    // A wall shorter than the ball: the trimmed wall would pass its own far rim.
    let stub = boss(5.0, 1.0);
    let edge = rim(&stub, 5.0, 0.5);
    let reason = fillet_edges(&stub, &[edge], 2.0, Tolerance::default()).unwrap_err();
    assert!(
        reason.to_string().contains("far end of the wall"),
        "{reason}"
    );

    // A hole whose blend would grow its rim past the plate's own boundary.
    let thin = holed_plate(8.0, 20.0, 10.0);
    let edge = rim(&thin, 8.0, 5.0);
    let reason = fillet_edges(&thin, &[edge], 4.0, Tolerance::default()).unwrap_err();
    assert!(reason.to_string().contains("past the boundary"), "{reason}");
}

#[test]
fn a_three_edge_corner_with_a_concave_edge_closes_with_mixed_patch() {
    let body = l_bracket();
    let vertical = edge_between(
        &body,
        corner(&body, 0.0, 0.0, -5.0),
        corner(&body, 0.0, 0.0, 5.0),
    );
    let walls = [
        edge_between(
            &body,
            corner(&body, 0.0, 0.0, 5.0),
            corner(&body, -10.0, 0.0, 5.0),
        ),
        edge_between(
            &body,
            corner(&body, 0.0, 0.0, 5.0),
            corner(&body, 0.0, -10.0, 5.0),
        ),
    ];
    let blended = fillet_edges(
        &body,
        &[vertical, walls[0], walls[1]],
        2.0,
        Tolerance::default(),
    )
    .expect("mixed convex/concave 3-edge corner fillet closes cleanly");
    validate::validate(&blended.body).expect("mixed 3-edge corner is valid");
    let mesh = tessellate::tessellate(&blended.body, blended.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh),
        "mixed 3-edge corner mesh is closed"
    );
}

#[test]
fn a_tangent_tolerance_wider_than_a_half_turn_is_the_half_turn() {
    let body = split_box();
    let first = edge_between(
        &body,
        corner(&body, -10.0, -5.0, -5.0),
        corner(&body, 0.0, -5.0, -5.0),
    );
    let half = propagate_tangent_chain(&body, first, std::f64::consts::PI);
    // `cos` is even, so an unclamped tolerance past a half turn would wrap back round and report a
    // narrower chain than a half turn does; clamped, "anything goes" is what a half turn means.
    assert_eq!(propagate_tangent_chain(&body, first, 100.0), half);
    assert_eq!(propagate_tangent_chain(&body, first, 1e9), half);
    assert!(half.contains(&first));
    // A negative tolerance is no tolerance, not a trigger-happy one.
    assert_eq!(
        propagate_tangent_chain(&body, first, -1.0),
        propagate_tangent_chain(&body, first, 0.0)
    );
}

/// The split box with its faces relabelled so the two coplanar walls of the split side **bracket**
/// the face they share: `5` and `15` around `10`. A boolean mints faces in its own order, and a
/// chain must read nothing into that order.
fn bracketed(mut body: Body) -> Body {
    let mut labels: Vec<(EntityId, u64)> = Vec::new();
    let (mut wall, mut other) = (5u64, 1_000u64);
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        let normal = match body.surface(face.surface) {
            Some(cadio_model::SurfaceDef::Plane { normal, .. }) => *normal,
            _ => cadio_model::Vector3::new(1.0, 0.0, 0.0),
        };
        let label = if normal.z < -0.5 {
            10
        } else if normal.y < -0.5 {
            wall += 10;
            wall - 10
        } else {
            other += 1;
            other
        };
        labels.push((face.id, label));
    }
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            if let Some((_, label)) = labels.iter().find(|(id, _)| *id == face.id) {
                face.id = EntityId::new(*label);
            }
        }
    }
    body
}

#[test]
fn a_chain_does_not_read_anything_into_face_order() {
    let body = bracketed(split_box());
    let edges = vec![
        edge_between(
            &body,
            corner(&body, -10.0, -5.0, -5.0),
            corner(&body, 0.0, -5.0, -5.0),
        ),
        edge_between(
            &body,
            corner(&body, 0.0, -5.0, -5.0),
            corner(&body, 10.0, -5.0, -5.0),
        ),
    ];
    // The shared cap is now labelled between the two walls, so one plan names it first and the
    // other second — and the cross-section they share is still one and the same pair of points.
    for shape in ["chamfer", "fillet"] {
        let blended = if shape == "chamfer" {
            chamfer_edges(&body, &edges, 2.0, Tolerance::default()).expect("a chain")
        } else {
            fillet_edges(&body, &edges, 2.0, Tolerance::default()).expect("a chain")
        };
        validate::validate(&blended.body).expect("one closed manifold");
        let removed = if shape == "chamfer" {
            2.0 * 2.0 / 2.0 * 20.0
        } else {
            20.0 * 4.0 * (1.0 - std::f64::consts::PI / 4.0)
        };
        assert!(
            (mass::volume(&blended.body) - (2000.0 - removed)).abs() < 1e-6,
            "{shape}: volume {} against {}",
            mass::volume(&blended.body),
            2000.0 - removed
        );
        edges_reference_live_vertices(&blended.body);
    }
}
