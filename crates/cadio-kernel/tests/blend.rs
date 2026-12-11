//! General B-Rep edge blends: chamfers and fillets on the body's own topology.
//!
//! Every body these tests blend has `sweep` cleared first: a blend that leaned on the profile a
//! body was swept from would refuse every solid a boolean rebuilt, and the measurements below would
//! then be measurements of the sweep rather than of the boundary the blend was given.

use cadio_kernel::blend::{chamfer_edges, fillet_edges, fillet_faces, propagate_tangent_chain};
use cadio_kernel::capability::{BooleanOperation, Limit};
use cadio_kernel::fuse::general_fuse;
use cadio_kernel::{extrude, mass, tessellate, validate};
use cadio_model::{Body, EntityId, Point3, Profile, SurfaceDef, Tolerance};

fn boxed(width: f64, depth: f64, height: f64) -> Body {
    let mut body = extrude(
        &Profile::rectangle(width, depth),
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("a box");
    body.sweep = None;
    body
}

fn corner(body: &Body, x: f64, y: f64, z: f64) -> Point3 {
    let want = Point3::new(x, y, z);
    body.vertices
        .iter()
        .find(|vertex| vertex.point.distance(want) < 1e-9)
        .map(|vertex| vertex.point)
        .unwrap_or_else(|| panic!("no corner at {want:?}"))
}

fn edge_between(body: &Body, from: Point3, to: Point3) -> EntityId {
    body.edges
        .iter()
        .find(|edge| {
            let a = body.vertex(edge.vertices[0]).map(|v| v.point);
            let b = body.vertex(edge.vertices[1]).map(|v| v.point);
            matches!((a, b), (Some(a), Some(b))
                if (a.distance(from) < 1e-9 && b.distance(to) < 1e-9)
                    || (a.distance(to) < 1e-9 && b.distance(from) < 1e-9))
        })
        .map(|edge| edge.id)
        .expect("an edge between the two corners")
}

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

/// An L-shaped prism: the box `[-10, 10]^2` with the third quadrant cut out, `10` deep.
fn l_bracket() -> Body {
    let corners = [
        (-10.0, 0.0),
        (0.0, 0.0),
        (0.0, -10.0),
        (10.0, -10.0),
        (10.0, 10.0),
        (-10.0, 10.0),
    ]
    .map(|(x, y)| cadio_model::Point2::new(x, y));
    let mut body = extrude(
        &Profile::polyline(&corners).expect("an L"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("an L-bracket");
    body.sweep = None;
    body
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

/// A cylinder of `radius` standing `height` tall about the z axis.
fn boss(radius: f64, height: f64) -> Body {
    let mut body = extrude(
        &Profile::circle(radius),
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("a cylinder");
    body.sweep = None;
    body
}

/// The whole circle of `radius` at `height` about the z axis.
fn rim(body: &Body, radius: f64, height: f64) -> EntityId {
    body.edges
        .iter()
        .find(|edge| {
            matches!(
                body.curve(edge.curve),
                Some(cadio_model::CurveDef::Circle { centre, radius: found, .. })
                    if (*found - radius).abs() < 1e-5
                        && (centre.x).abs() < 1e-5
                        && (centre.y).abs() < 1e-5
                        && (centre.z - height).abs() < 1e-5
            )
        })
        .map(|edge| edge.id)
        .expect("a rim at that height")
}

/// What a rolling ball of `radius` sweeps off a right-angled rim, by Pappus: the corner region's
/// own area, carried round the circle through its own centroid.
///
/// `material_outside` says which side of the wall the material is: a boss keeps its material inside
/// the wall, so the corner it loses stands inside the rim; a hole keeps it outside, so the corner
/// stands outside the rim and further from the axis.
fn rim_removed(rim_radius: f64, radius: f64, material_outside: bool) -> f64 {
    let quarter = std::f64::consts::PI / 4.0;
    let area = radius * radius * (1.0 - quarter);
    // The corner square's centroid and the quarter disc's, each times its own area.
    let centroid = (radius * radius * (radius * 0.5)
        - (std::f64::consts::PI * radius * radius / 4.0)
            * (radius - 4.0 * radius / (3.0 * std::f64::consts::PI)))
        / area;
    let reach = if material_outside {
        rim_radius + centroid
    } else {
        rim_radius - centroid
    };
    std::f64::consts::TAU * reach * area
}

/// Every edge a body states ends at corners the body still has. A blend retires corners; an edge
/// that kept naming one would be a record of a point that is no longer there.
fn edges_reference_live_vertices(body: &Body) {
    for edge in &body.edges {
        for vertex in edge.vertices {
            assert!(
                body.vertex(vertex).is_some(),
                "edge {} names the retired corner {vertex}",
                edge.id
            );
        }
    }
}

/// A square plate of side `width` pierced by a hole of `hole` radius, `thickness` thick about z.
fn holed_plate(hole: f64, width: f64, thickness: f64) -> Body {
    let start = cadio_model::Point2::new(hole, 0.0);
    let outer = Profile::rectangle(width, width);
    let profile = outer.with_holes(vec![vec![cadio_model::Segment::Arc {
        centre: cadio_model::Point2::new(0.0, 0.0),
        radius: hole,
        from: start,
        to: start,
        // A hole runs the way round its own material does not.
        turn: cadio_model::Turn::Cw,
    }]]);
    let mut body = extrude(
        &profile,
        Limit::offset(thickness * 0.5),
        Limit::offset(thickness * 0.5),
        Tolerance::default(),
    )
    .expect("a plate with a hole");
    body.sweep = None;
    body
}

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

fn face_with<F: Fn(&Body, &cadio_model::Face) -> bool>(body: &Body, pred: F) -> EntityId {
    body.shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| pred(body, face))
        .map(|face| face.id)
        .expect("matching face")
}

#[test]
fn post_boolean_boss_on_box_curved_rim_fillet_and_chamfer() {
    let mut plate = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate")
    .translated([0.0, 0.0, -2.0]);
    plate.sweep = None;

    let mut cyl = extrude(
        &Profile::circle(4.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("a boss cylinder")
    .translated([0.0, 0.0, 2.0]);
    cyl.sweep = None;

    let fused = general_fuse(&plate, &cyl, BooleanOperation::Union, Tolerance::default())
        .expect("Union(Box, Cylinder)");
    assert!(fused.body.sweep.is_none(), "boolean clears sweep");
    validate::validate(&fused.body).expect("fused solid is valid");

    let plate_vol = 20.0 * 20.0 * 4.0;
    let boss_vol = std::f64::consts::PI * 16.0 * 6.0;
    let base_vol = plate_vol + boss_vol;
    assert!(
        (mass::volume(&fused.body) - base_vol).abs() < 1e-4 * base_vol,
        "fused volume {} against {base_vol}",
        mass::volume(&fused.body)
    );

    let boss_rim = rim(&fused.body, 4.0, 0.0);

    // 1. Fillet the concave boss-on-plate rim.
    let filleted = fillet_edges(&fused.body, &[boss_rim], 1.0, Tolerance::default())
        .expect("fillet post-boolean boss rim");
    let twice =
        fillet_edges(&fused.body, &[boss_rim], 1.0, Tolerance::default()).expect("K0 determinism");
    assert_eq!(filleted.body, twice.body, "K0: identical body");
    assert_eq!(filleted.journal, twice.journal, "K0: identical journal");
    validate::validate(&filleted.body).expect("filleted boss rim is valid");
    edges_reference_live_vertices(&filleted.body);
    assert!(filleted.journal.changes().iter().any(|c| matches!(
        c,
        cadio_model::TopologyChange::Deleted { id } if *id == boss_rim
    )));
    assert!(
        filleted
            .journal
            .changes()
            .iter()
            .any(|c| matches!(c, cadio_model::TopologyChange::Created { .. }))
    );

    let expected_fillet = base_vol + rim_removed(4.0, 1.0, true);
    let measured_fillet = mass::volume(&filleted.body);
    assert!(
        (measured_fillet - expected_fillet).abs() < 1e-4 * expected_fillet,
        "fillet volume {measured_fillet} against {expected_fillet}"
    );
    let mesh = tessellate::tessellate(&filleted.body, filleted.body.tolerance).expect("a mesh");
    assert!(
        (tessellate::mesh_volume(&mesh) - expected_fillet).abs() < 1e-2 * expected_fillet,
        "mesh volume {} against {expected_fillet}",
        tessellate::mesh_volume(&mesh)
    );

    // 2. Chamfer the concave boss-on-plate rim (exact Cone).
    let chamfered = chamfer_edges(&fused.body, &[boss_rim], 1.0, Tolerance::default())
        .expect("chamfer post-boolean boss rim");
    validate::validate(&chamfered.body).expect("chamfered boss rim is valid");
    edges_reference_live_vertices(&chamfered.body);
    let cones = chamfered
        .body
        .surfaces
        .iter()
        .filter(|s| matches!(s, SurfaceDef::Cone { .. }))
        .count();
    assert_eq!(cones, 1, "chamfer on circular rim produces a Cone");
    let chamfer_added = std::f64::consts::TAU * (4.0 + 1.0 / 3.0) * 0.5;
    let expected_chamfer = base_vol + chamfer_added;
    let measured_chamfer = mass::volume(&chamfered.body);
    assert!(
        (measured_chamfer - expected_chamfer).abs() < 1e-4 * expected_chamfer,
        "chamfer volume {measured_chamfer} against {expected_chamfer}"
    );
}

#[test]
fn post_boolean_hole_in_plate_curved_rim_fillet_and_chamfer() {
    let plate = boxed(20.0, 20.0, 10.0);
    let cyl = boss(3.0, 12.0);
    let holed = general_fuse(
        &plate,
        &cyl,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("Removal(Box, Cylinder)");
    assert!(holed.body.sweep.is_none());
    validate::validate(&holed.body).expect("holed plate is valid");

    let base_vol = (400.0 - std::f64::consts::PI * 9.0) * 10.0;
    let top_rim = rim(&holed.body, 3.0, 5.0);

    let filleted =
        fillet_edges(&holed.body, &[top_rim], 1.0, Tolerance::default()).expect("fillet hole rim");
    validate::validate(&filleted.body).expect("filleted hole rim is valid");
    let expected_fillet = base_vol - rim_removed(3.0, 1.0, true);
    let measured = mass::volume(&filleted.body);
    assert!(
        (measured - expected_fillet).abs() < 1e-4 * expected_fillet,
        "hole fillet volume {measured} against {expected_fillet}"
    );

    let chamfered = chamfer_edges(&holed.body, &[top_rim], 1.0, Tolerance::default())
        .expect("chamfer hole rim");
    validate::validate(&chamfered.body).expect("chamfered hole rim is valid");
    let chamfer_removed = std::f64::consts::TAU * (3.0 + 1.0 / 3.0) * 0.5;
    let expected_chamfer = base_vol - chamfer_removed;
    let measured_chamfer = mass::volume(&chamfered.body);
    assert!(
        (measured_chamfer - expected_chamfer).abs() < 1e-4 * expected_chamfer,
        "hole chamfer volume {measured_chamfer} against {expected_chamfer}"
    );
}

#[test]
fn fillet_faces_across_plane_plane_oblique_and_plane_cylinder_rings() {
    // 1. Plane-Plane oblique (60-degree equilateral triangle prism, height 10).
    let s = 10.0;
    let h = s * 3.0_f64.sqrt() * 0.5;
    let tri = [
        cadio_model::Point2::new(0.0, 0.0),
        cadio_model::Point2::new(s, 0.0),
        cadio_model::Point2::new(0.5 * s, h),
    ];
    let mut prism = extrude(
        &Profile::polyline(&tri).expect("triangle"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("triangular prism");
    prism.sweep = None;
    let prism_vol = 0.5 * s * h * 10.0;

    let face_bottom_wall = face_with(
        &prism,
        |b, f| matches!(b.surface(f.surface), Some(SurfaceDef::Plane { normal, .. }) if normal.y.abs() > 0.9),
    );
    let face_slanted_wall = face_with(
        &prism,
        |b, f| matches!(b.surface(f.surface), Some(SurfaceDef::Plane { normal, .. }) if normal.x > 0.5 && normal.y > 0.2),
    );
    let oblique = fillet_faces(
        &prism,
        face_bottom_wall,
        face_slanted_wall,
        1.0,
        Tolerance::default(),
    )
    .expect("oblique plane-plane fillet_faces");
    validate::validate(&oblique.body).expect("oblique fillet is valid");
    let mesh = tessellate::tessellate(&oblique.body, oblique.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh),
        "oblique fillet mesh is closed"
    );
    // 60-degree corner: interior angle = PI/3, half-angle = PI/6, setback = r / tan(PI/6) = r*sqrt(3).
    // Removed area = r * setback - r^2 * (PI - PI/3) / 2 = r^2 * (sqrt(3) - PI/3).
    let removed_oblique = 10.0 * (3.0_f64.sqrt() - std::f64::consts::PI / 3.0);
    let expected_oblique = prism_vol - removed_oblique;
    assert!(
        (mass::volume(&oblique.body) - expected_oblique).abs() < 1e-4 * expected_oblique,
        "oblique volume {} against {expected_oblique}",
        mass::volume(&oblique.body)
    );

    // 2. Plane-Cylinder convex boss via fillet_faces.
    let cyl = boss(5.0, 10.0);
    let top_plane = face_with(&cyl, |b, f| {
        matches!(
            b.surface(f.surface),
            Some(SurfaceDef::Plane { origin, normal }) if origin.z > 4.0 && normal.z.abs() > 0.9
        )
    });
    let wall = face_with(&cyl, |b, f| {
        matches!(b.surface(f.surface), Some(SurfaceDef::Cylinder { .. }))
    });
    let convex_ring = fillet_faces(&cyl, top_plane, wall, 1.0, Tolerance::default())
        .expect("Plane-Cylinder convex fillet_faces");
    validate::validate(&convex_ring.body).expect("convex ring is valid");
    let expected_convex = std::f64::consts::PI * 25.0 * 10.0 - rim_removed(5.0, 1.0, false);
    assert!(
        (mass::volume(&convex_ring.body) - expected_convex).abs() < 1e-4 * expected_convex,
        "convex ring volume {} against {expected_convex}",
        mass::volume(&convex_ring.body)
    );

    // 3. Plane-Cylinder concave boss-on-plate via fillet_faces.
    let mut plate = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("plate")
    .translated([0.0, 0.0, -2.0]);
    plate.sweep = None;
    let mut boss_cyl = extrude(
        &Profile::circle(4.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("boss")
    .translated([0.0, 0.0, 2.0]);
    boss_cyl.sweep = None;
    let fused = general_fuse(
        &plate,
        &boss_cyl,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("Union");
    let plate_top = face_with(&fused.body, |b, f| {
        matches!(
            b.surface(f.surface),
            Some(SurfaceDef::Plane { origin, normal }) if origin.z.abs() < 1e-6 && normal.z.abs() > 0.9
        )
    });
    let boss_wall = face_with(&fused.body, |b, f| {
        matches!(b.surface(f.surface), Some(SurfaceDef::Cylinder { .. }))
    });
    let concave_ring = fillet_faces(&fused.body, plate_top, boss_wall, 1.0, Tolerance::default())
        .expect("Plane-Cylinder concave fillet_faces");
    validate::validate(&concave_ring.body).expect("concave ring is valid");
    let expected_concave =
        20.0 * 20.0 * 4.0 + std::f64::consts::PI * 16.0 * 6.0 + rim_removed(4.0, 1.0, true);
    assert!(
        (mass::volume(&concave_ring.body) - expected_concave).abs() < 1e-4 * expected_concave,
        "concave ring volume {} against {expected_concave}",
        mass::volume(&concave_ring.body)
    );

    // 4. Typed refusals for fillet_faces.
    let err_same = fillet_faces(
        &prism,
        face_bottom_wall,
        face_bottom_wall,
        1.0,
        Tolerance::default(),
    )
    .unwrap_err();
    assert!(matches!(
        err_same,
        cadio_kernel::KernelError::Degenerate { .. }
    ));

    let err_missing = fillet_faces(
        &prism,
        face_bottom_wall,
        EntityId::new(999_999),
        1.0,
        Tolerance::default(),
    )
    .unwrap_err();
    assert!(matches!(
        err_missing,
        cadio_kernel::KernelError::Degenerate { .. }
    ));

    let box_body = boxed(10.0, 10.0, 10.0);
    let top = face_with(
        &box_body,
        |b, f| matches!(b.surface(f.surface), Some(SurfaceDef::Plane { origin, normal }) if origin.z > 4.0 && normal.z.abs() > 0.9),
    );
    let bottom = face_with(
        &box_body,
        |b, f| matches!(b.surface(f.surface), Some(SurfaceDef::Plane { origin, normal }) if origin.z < -4.0 && normal.z.abs() > 0.9),
    );
    let err_disjoint = fillet_faces(&box_body, top, bottom, 1.0, Tolerance::default()).unwrap_err();
    assert!(matches!(
        err_disjoint,
        cadio_kernel::KernelError::Unsupported { .. }
    ));
}

#[test]
fn mixed_convex_concave_three_edge_corner_chamfer_closes_cleanly() {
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
    let chamfered = chamfer_edges(
        &body,
        &[vertical, walls[0], walls[1]],
        2.0,
        Tolerance::default(),
    )
    .expect("mixed convex/concave 3-edge corner chamfer closes cleanly");
    let twice = chamfer_edges(
        &body,
        &[vertical, walls[0], walls[1]],
        2.0,
        Tolerance::default(),
    )
    .expect("K0");
    assert_eq!(chamfered.body, twice.body, "K0 determinism");
    assert_eq!(chamfered.journal, twice.journal, "K0 journal");
    validate::validate(&chamfered.body).expect("one closed manifold");
    edges_reference_live_vertices(&chamfered.body);
    let mesh = tessellate::tessellate(&chamfered.body, chamfered.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh), "mixed chamfer mesh is closed");
    // Volume check: base 3000 + gained along vertical (10 * 2) - removed along 2 convex walls (2 * 10 * 2) + corner adjustment.
    // Let's verify mass::volume agrees with tessellate::mesh_volume to < 1e-4!
    let vol = mass::volume(&chamfered.body);
    let mesh_vol = tessellate::mesh_volume(&mesh);
    assert!(
        (vol - mesh_vol).abs() < 1e-4 * vol,
        "analytic volume {vol} against mesh volume {mesh_vol}"
    );
}

fn tilted_cap_cylinder(radius: f64, tilt_deg: f64) -> (Body, EntityId) {
    use cadio_model::{
        BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, Face, Loop, Sense, Shell,
        SurfaceRef, Vertex,
    };
    use std::f64::consts::TAU;

    let tol = Tolerance::default();
    let tilt = tilt_deg.to_radians();
    let (sin_t, cos_t) = tilt.sin_cos();
    let plane_normal = cadio_model::Vector3::new(0.0, -sin_t, cos_t);
    let plane_origin = Point3::new(0.0, 0.0, 5.0);
    let z_bottom = -5.0;

    // Ellipse on cylinder x^2 + y^2 = r^2 and plane (P - plane_origin).plane_normal = 0:
    // -y * sin_t + (z - 5) * cos_t = 0 => z = 5 + y * tan_t.
    let major = radius / cos_t;
    let minor = radius;
    let x_axis = cadio_model::Vector3::new(0.0, cos_t, sin_t);

    let mut b = Builder::starting_at(1);
    let v_bot = b.id();
    let v_top = b.id();
    let p_bot = Point3::new(radius, 0.0, z_bottom);
    let p_top = Point3::new(radius, 0.0, 5.0);

    let e_bot = b.id();
    let e_top = b.id();
    let e_seam = b.id();

    let c_bot = CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, z_bottom),
        normal: cadio_model::Vector3::new(0.0, 0.0, 1.0),
        radius,
        start: 0.0,
        span: TAU,
    };
    let c_top = CurveDef::Ellipse {
        centre: plane_origin,
        normal: plane_normal,
        x_axis,
        major,
        minor,
        start: -std::f64::consts::FRAC_PI_2,
        span: TAU,
    };
    let c_seam = CurveDef::line(p_bot, p_top);

    let s_bot = SurfaceDef::plane(
        Point3::new(0.0, 0.0, z_bottom),
        cadio_model::Vector3::new(0.0, 0.0, -1.0),
    );
    let s_wall = SurfaceDef::cylinder(
        Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(0.0, 0.0, 1.0),
        radius,
    );
    let s_top = SurfaceDef::plane(plane_origin, plane_normal);

    let f_bot = Face {
        id: b.id(),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: vec![Coedge {
                edge: e_bot,
                sense: Sense::Reversed,
                pcurve: None,
            }],
            split: None,
            internal: false,
        }],
        domain: None,
        tolerance: tol,
    };
    let f_wall = Face {
        id: b.id(),
        surface: SurfaceRef(1),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: vec![
                Coedge {
                    edge: e_bot,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: e_seam,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: e_top,
                    sense: Sense::Reversed,
                    pcurve: None,
                },
                Coedge {
                    edge: e_seam,
                    sense: Sense::Reversed,
                    pcurve: None,
                },
            ],
            split: None,
            internal: false,
        }],
        domain: Some(Domain::new(0.0, TAU, z_bottom, 5.0 + radius * tilt.tan())),
        tolerance: tol,
    };
    let f_top = Face {
        id: b.id(),
        surface: SurfaceRef(2),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: vec![Coedge {
                edge: e_top,
                sense: Sense::Forward,
                pcurve: None,
            }],
            split: None,
            internal: false,
        }],
        domain: None,
        tolerance: tol,
    };

    let mut body = Body {
        id: b.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            faces: vec![f_bot, f_wall, f_top],
        }],
        edges: vec![
            Edge {
                id: e_bot,
                curve: CurveRef(0),
                vertices: [v_bot, v_bot],
                tolerance: tol,
            },
            Edge {
                id: e_top,
                curve: CurveRef(1),
                vertices: [v_top, v_top],
                tolerance: tol,
            },
            Edge {
                id: e_seam,
                curve: CurveRef(2),
                vertices: [v_bot, v_top],
                tolerance: tol,
            },
        ],
        vertices: vec![
            Vertex {
                id: v_bot,
                point: p_bot,
                tolerance: tol,
            },
            Vertex {
                id: v_top,
                point: p_top,
                tolerance: tol,
            },
        ],
        surfaces: vec![s_bot, s_wall, s_top],
        curves: vec![c_bot, c_top, c_seam],
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    (body, e_top)
}

#[test]
fn tilted_cap_ellipse_rim_fillet_and_chamfer() {
    let (body, edge) = tilted_cap_cylinder(4.0, 20.0);
    validate::validate(&body).expect("tilted-cap cylinder is valid");

    let filleted =
        fillet_edges(&body, &[edge], 0.8, Tolerance::default()).expect("fillet tilted ellipse rim");
    validate::validate(&filleted.body).expect("filleted ellipse rim is valid");
    let nurbs_surface = filleted
        .body
        .surfaces
        .iter()
        .find_map(|s| match s {
            SurfaceDef::Nurbs(nurbs) => Some(nurbs),
            _ => None,
        })
        .expect("tilted-cap fillet uses NurbsSurface");
    let nurbs_face = filleted
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| matches!(filleted.body.surface(f.surface), Some(SurfaceDef::Nurbs(_))))
        .expect("nurbs face");
    let tilt_rad = 20.0_f64.to_radians();
    let plane_n = cadio_model::Vector3::new(0.0, -tilt_rad.sin(), tilt_rad.cos());
    let sign = if nurbs_face.sense == cadio_model::Sense::Forward {
        1.0
    } else {
        -1.0
    };
    for u in [0.0, 0.25, 0.5, 0.75] {
        // v = 0.0: cylinder contact rail -> G1 tangent to cylinder radial normal & |W - C| == 0.8
        let (p_w, _, _) = cadio_kernel::nurbs::evaluate(nurbs_surface, u, 0.0);
        let n_w = cadio_kernel::nurbs::normal(nurbs_surface, u, 0.0).expect("normal at v=0") * sign;
        let cyl_n = cadio_model::Vector3::new(p_w.x, p_w.y, 0.0)
            .normalized()
            .expect("radial");
        assert!(
            n_w.dot(cyl_n) >= 1.0 - 1e-6,
            "G1 cylinder tangency at u={u}: dot={}",
            n_w.dot(cyl_n)
        );
        // v = 1.0: tilted plane contact rail -> G1 tangent to plane normal & |W - Q| check via ball centre
        let (p_q, _, _) = cadio_kernel::nurbs::evaluate(nurbs_surface, u, 1.0);
        let n_q = cadio_kernel::nurbs::normal(nurbs_surface, u, 1.0).expect("normal at v=1") * sign;
        assert!(
            n_q.dot(plane_n) >= 1.0 - 1e-6,
            "G1 plane tangency at u={u}: dot={}",
            n_q.dot(plane_n)
        );
        let c_from_w = p_w + cyl_n * (-0.8);
        let c_from_q = p_q + plane_n * (-0.8);
        assert!(
            c_from_w.distance(c_from_q) <= 1e-6,
            "rolling ball centre agreement at u={u}: {}",
            c_from_w.distance(c_from_q)
        );
    }
    let vol = mass::volume(&filleted.body);
    let mesh = tessellate::tessellate(&filleted.body, filleted.body.tolerance).expect("mesh");
    let mesh_vol = tessellate::mesh_volume(&mesh);
    assert!(
        (vol - mesh_vol).abs() < 1e-2 * vol,
        "tilted-cap fillet volume {vol} against mesh {mesh_vol}"
    );

    let chamfered = chamfer_edges(&body, &[edge], 0.8, Tolerance::default())
        .expect("chamfer tilted ellipse rim");
    validate::validate(&chamfered.body).expect("chamfered ellipse rim is valid");
    let chamfer_mesh =
        tessellate::tessellate(&chamfered.body, chamfered.body.tolerance).expect("chamfer mesh");
    let chamfer_vol = mass::volume(&chamfered.body);
    let chamfer_mesh_vol = tessellate::mesh_volume(&chamfer_mesh);
    assert!(
        (chamfer_vol - chamfer_mesh_vol).abs() < 1e-2 * chamfer_vol,
        "tilted-cap chamfer volume {chamfer_vol} against mesh {chamfer_mesh_vol}"
    );
}

#[test]
fn all_concave_three_edge_corner_fillet_closes_cleanly() {
    let outer = boxed(20.0, 20.0, 20.0);
    let notch = boxed(10.0, 10.0, 10.0).translated([5.0, 5.0, 5.0]);
    let body = general_fuse(
        &outer,
        &notch,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("box with 3-concave-edge corner notch")
    .body;
    validate::validate(&body).expect("notch solid is valid");

    let at = corner(&body, 0.0, 0.0, 0.0);
    let edges: Vec<EntityId> = [
        corner(&body, 10.0, 0.0, 0.0),
        corner(&body, 0.0, 10.0, 0.0),
        corner(&body, 0.0, 0.0, 10.0),
    ]
    .into_iter()
    .map(|far| edge_between(&body, at, far))
    .collect();
    let blended = fillet_edges(&body, &edges, 2.0, Tolerance::default())
        .expect("all-3-concave 3-edge corner fillet closes cleanly");
    validate::validate(&blended.body).expect("one closed manifold");
    edges_reference_live_vertices(&blended.body);
    let spheres: Vec<_> = blended
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| {
            matches!(
                blended.body.surface(f.surface),
                Some(SurfaceDef::Sphere { .. })
            )
        })
        .collect();
    assert_eq!(spheres.len(), 1, "one concave spherical octant patch");
    assert_eq!(spheres[0].sense, cadio_model::Sense::Reversed);

    // Base volume: 8000 - 1000 = 7000.
    // All 3 concave strips add 3 * (10 - 2) * 4 * (1 - PI/4); the corner adds 8 * (1 - PI/6).
    let strips = 3.0 * (10.0 - 2.0) * 4.0 * (1.0 - std::f64::consts::PI / 4.0);
    let corner_piece = 8.0 * (1.0 - std::f64::consts::PI / 6.0);
    let expected = 7000.0 + strips + corner_piece;
    let mesh = tessellate::tessellate(&blended.body, blended.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh),
        "all-concave corner mesh is closed"
    );
    let mesh_vol = tessellate::mesh_volume(&mesh);
    assert!(
        (mesh_vol - expected).abs() < 1e-3 * expected,
        "all-concave corner mesh volume {mesh_vol} against {expected}"
    );

    // Verify mixed convex/concave 3-edge fillet corner also closes cleanly and validates.
    let l = l_bracket();
    let vertical = edge_between(&l, corner(&l, 0.0, 0.0, -5.0), corner(&l, 0.0, 0.0, 5.0));
    let w0 = edge_between(&l, corner(&l, 0.0, 0.0, 5.0), corner(&l, -10.0, 0.0, 5.0));
    let w1 = edge_between(&l, corner(&l, 0.0, 0.0, 5.0), corner(&l, 0.0, -10.0, 5.0));
    let mixed = fillet_edges(&l, &[vertical, w0, w1], 2.0, Tolerance::default())
        .expect("mixed convex/concave 3-edge corner fillet");
    validate::validate(&mixed.body).expect("mixed 3-edge corner is valid");
}
