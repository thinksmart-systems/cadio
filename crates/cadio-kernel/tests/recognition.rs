//! M5: recognising the features a B-Rep states, and removing them again.
//!
//! Every body here is built by a kernel operation — an extrusion, a boolean, a revolve or a blend —
//! or, where no kernel operation builds the shape yet, as an explicit B-Rep of planar faces. That
//! last form is the shape a boolean's cells are joined into, and it is what recognition promises to
//! read: a boundary, not a history. Each defeature test then compares the healed body's volume with
//! the body the feature was cut from.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeMap;

use cadio_kernel::Limit;
use cadio_kernel::blend::{chamfer_edges, fillet_edges};
use cadio_kernel::boolean::{Hole, cut_through_hole};
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::error::KernelError;
use cadio_kernel::extrude::extrude;
use cadio_kernel::extrude_on;
use cadio_kernel::fillet_four_body;
use cadio_kernel::mass::volume;
use cadio_kernel::recognition::{
    CircularHoleKind, FilletKind, defeature_boss, defeature_chamfers, defeature_circular_boss,
    defeature_fillet, defeature_hole, defeature_holes, defeature_pocket, defeature_pockets,
    recognize_features,
};
use cadio_kernel::revolve::revolve;
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::validate::validate;
use cadio_model::{
    Axis, Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Plane,
    Point2, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

const TOLERANCE: Tolerance = Tolerance {
    linear: 1e-7,
    angular: 1e-9,
    resolution: 1e-4,
};

/// A rectangle on the xy plane, swept equally either side of it.
fn plate(width: f64, depth: f64, thickness: f64) -> Body {
    extrude(
        &Profile::rectangle(width, depth),
        Limit::offset(thickness * 0.5),
        Limit::offset(thickness * 0.5),
        TOLERANCE,
    )
    .expect("a plate")
}

/// A cylinder of `radius` about the vertical line through (`x`, `y`), from `z0` to `z1`.
fn cylinder_at(x: f64, y: f64, radius: f64, z0: f64, z1: f64) -> Body {
    extrude_on(
        &Profile::circle(radius),
        Plane::new(
            Point3::new(x, y, (z0 + z1) * 0.5),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset((z1 - z0) * 0.5),
        Limit::offset((z1 - z0) * 0.5),
        TOLERANCE,
    )
    .expect("a cylinder")
}

fn combine(a: &Body, b: &Body, operation: BooleanOperation) -> Body {
    combine_bodies(a, b, operation, TOLERANCE).expect("a boolean")
}

/// A corner of the body, by where it stands.
fn corner(body: &Body, point: Point3) -> Point3 {
    body.vertices
        .iter()
        .find(|vertex| vertex.point.distance(point) < 1e-9)
        .map(|vertex| vertex.point)
        .unwrap_or_else(|| panic!("no corner at {point:?}"))
}

/// The edge between two corners.
fn edge_between(body: &Body, from: Point3, to: Point3) -> EntityId {
    body.edges
        .iter()
        .find(|edge| {
            let a = body.vertex(edge.vertices[0]).map(|vertex| vertex.point);
            let b = body.vertex(edge.vertices[1]).map(|vertex| vertex.point);
            matches!((a, b), (Some(a), Some(b))
                if (a.distance(from) < 1e-9 && b.distance(to) < 1e-9)
                    || (a.distance(to) < 1e-9 && b.distance(from) < 1e-9))
        })
        .map(|edge| edge.id)
        .expect("an edge between the two corners")
}

fn assert_volume(body: &Body, expected: f64, what: &str) {
    validate(body).unwrap_or_else(|error| panic!("{what}: {error:?}"));
    let measured = volume(body);
    assert!(
        (measured - expected).abs() < 1e-9,
        "{what}: volume {measured}, expected {expected}"
    );
}

// -------------------------------------------------------------------------------------------------
// An explicit B-Rep of planar faces
// -------------------------------------------------------------------------------------------------

/// One planar face: its outward normal, its outer boundary, and its holes.
struct PlanarFace {
    normal: Vector3,
    outer: Vec<Point3>,
    holes: Vec<Vec<Point3>>,
}

fn plane_basis(normal: Vector3) -> (Vector3, Vector3) {
    let helper = if normal.x.abs() < 0.9 {
        Vector3::new(1.0, 0.0, 0.0)
    } else {
        Vector3::new(0.0, 1.0, 0.0)
    };
    let u = normal.cross(helper).normalized().expect("a plane basis");
    let v = normal.cross(u);
    (u, v)
}

/// The same ring run counter-clockwise seen from the outward normal's side of the plane.
fn oriented(points: &[Point3], normal: Vector3, counter_clockwise: bool) -> Vec<Point3> {
    let (u, v) = plane_basis(normal);
    let mut doubled_area = 0.0;
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        doubled_area += Vector3::from(a).dot(u) * Vector3::from(b).dot(v)
            - Vector3::from(b).dot(u) * Vector3::from(a).dot(v);
    }
    let mut ring = points.to_vec();
    if (doubled_area > 0.0) != counter_clockwise {
        ring.reverse();
    }
    ring
}

fn vertex_at(builder: &mut Builder, vertices: &mut Vec<Vertex>, point: Point3) -> EntityId {
    for vertex in vertices.iter() {
        if vertex.point.distance(point) <= 1e-9 {
            return vertex.id;
        }
    }
    let id = builder.id();
    vertices.push(Vertex {
        id,
        point,
        tolerance: TOLERANCE,
    });
    id
}

/// The edge between two vertices, shared: one edge per pair, whatever face asks first.
fn edge_at(
    builder: &mut Builder,
    vertices: &[Vertex],
    edges: &mut Vec<Edge>,
    curves: &mut Vec<CurveDef>,
    edges_by_pair: &mut BTreeMap<(u64, u64), EntityId>,
    one: EntityId,
    other: EntityId,
) -> EntityId {
    let key = (
        one.value().min(other.value()),
        one.value().max(other.value()),
    );
    if let Some(found) = edges_by_pair.get(&key) {
        return *found;
    }
    let point = |id: EntityId| {
        vertices
            .iter()
            .find(|vertex| vertex.id == id)
            .expect("a vertex was just made")
            .point
    };
    let reference = CurveRef(curves.len());
    curves.push(CurveDef::line(point(one), point(other)));
    let id = builder.id();
    edges.push(Edge {
        id,
        curve: reference,
        vertices: [one, other],
        tolerance: TOLERANCE,
    });
    edges_by_pair.insert(key, id);
    id
}

/// A closed solid from planar faces, welded on shared vertices and edges.
fn planar_body(defs: &[PlanarFace]) -> Body {
    let mut builder = Builder::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut edges_by_pair: BTreeMap<(u64, u64), EntityId> = BTreeMap::new();
    let mut faces: Vec<Face> = Vec::new();

    for def in defs {
        let normal = def.normal.normalized().expect("a normal");
        surfaces.push(SurfaceDef::plane(def.outer[0], normal));
        let mut loops = Vec::new();
        for (index, ring) in std::iter::once(&def.outer)
            .chain(def.holes.iter())
            .enumerate()
        {
            let ring = oriented(ring, normal, index == 0);
            let ids: Vec<EntityId> = ring
                .iter()
                .map(|point| vertex_at(&mut builder, &mut vertices, *point))
                .collect();
            let mut coedges = Vec::new();
            for at in 0..ids.len() {
                let one = ids[at];
                let other = ids[(at + 1) % ids.len()];
                let edge = edge_at(
                    &mut builder,
                    &vertices,
                    &mut edges,
                    &mut curves,
                    &mut edges_by_pair,
                    one,
                    other,
                );
                let forward = edges
                    .iter()
                    .find(|found| found.id == edge)
                    .is_some_and(|found| found.vertices == [one, other]);
                coedges.push(Coedge {
                    edge,
                    sense: if forward {
                        Sense::Forward
                    } else {
                        Sense::Reversed
                    },
                    pcurve: None,
                });
            }
            loops.push(Loop {
                coedges,
                split: None,
                internal: index > 0,
            });
        }
        faces.push(Face {
            id: builder.id(),
            surface: SurfaceRef(surfaces.len() - 1),
            sense: Sense::Forward,
            loops,
            domain: None,
            tolerance: TOLERANCE,
        });
    }

    let mut body = Body {
        id: builder.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: TOLERANCE,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    validate(&body).expect("an explicit B-Rep is closed");
    body
}

fn rectangle(z: f64, half: f64) -> Vec<Point3> {
    vec![
        Point3::new(-half, -half, z),
        Point3::new(half, -half, z),
        Point3::new(half, half, z),
        Point3::new(-half, half, z),
    ]
}

/// A 20 x 20 x 4 plate with a 8 x 8 pocket, 1 deep, sunk into its top face.
fn pocketed_plate() -> Body {
    planar_body(&[
        PlanarFace {
            normal: Vector3::new(0.0, 0.0, -1.0),
            outer: rectangle(-2.0, 10.0),
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(0.0, 0.0, 1.0),
            outer: rectangle(2.0, 10.0),
            holes: vec![rectangle(2.0, 4.0)],
        },
        PlanarFace {
            normal: Vector3::new(0.0, -1.0, 0.0),
            outer: vec![
                Point3::new(-10.0, -10.0, -2.0),
                Point3::new(10.0, -10.0, -2.0),
                Point3::new(10.0, -10.0, 2.0),
                Point3::new(-10.0, -10.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(1.0, 0.0, 0.0),
            outer: vec![
                Point3::new(10.0, -10.0, -2.0),
                Point3::new(10.0, 10.0, -2.0),
                Point3::new(10.0, 10.0, 2.0),
                Point3::new(10.0, -10.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(0.0, 1.0, 0.0),
            outer: vec![
                Point3::new(10.0, 10.0, -2.0),
                Point3::new(-10.0, 10.0, -2.0),
                Point3::new(-10.0, 10.0, 2.0),
                Point3::new(10.0, 10.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(-1.0, 0.0, 0.0),
            outer: vec![
                Point3::new(-10.0, 10.0, -2.0),
                Point3::new(-10.0, -10.0, -2.0),
                Point3::new(-10.0, -10.0, 2.0),
                Point3::new(-10.0, 10.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(0.0, 1.0, 0.0),
            outer: vec![
                Point3::new(-4.0, -4.0, 1.0),
                Point3::new(4.0, -4.0, 1.0),
                Point3::new(4.0, -4.0, 2.0),
                Point3::new(-4.0, -4.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(-1.0, 0.0, 0.0),
            outer: vec![
                Point3::new(4.0, -4.0, 1.0),
                Point3::new(4.0, 4.0, 1.0),
                Point3::new(4.0, 4.0, 2.0),
                Point3::new(4.0, -4.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(0.0, -1.0, 0.0),
            outer: vec![
                Point3::new(4.0, 4.0, 1.0),
                Point3::new(-4.0, 4.0, 1.0),
                Point3::new(-4.0, 4.0, 2.0),
                Point3::new(4.0, 4.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(1.0, 0.0, 0.0),
            outer: vec![
                Point3::new(-4.0, 4.0, 1.0),
                Point3::new(-4.0, -4.0, 1.0),
                Point3::new(-4.0, -4.0, 2.0),
                Point3::new(-4.0, 4.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(0.0, 0.0, 1.0),
            outer: rectangle(1.0, 4.0),
            holes: Vec::new(),
        },
    ])
}

/// The same plate with an 8 x 8 protrusion, 2 high, standing on its top face.
fn bossed_plate() -> Body {
    planar_body(&[
        PlanarFace {
            normal: Vector3::new(0.0, 0.0, -1.0),
            outer: rectangle(-2.0, 10.0),
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(0.0, 0.0, 1.0),
            outer: rectangle(2.0, 10.0),
            holes: vec![rectangle(2.0, 4.0)],
        },
        PlanarFace {
            normal: Vector3::new(0.0, -1.0, 0.0),
            outer: vec![
                Point3::new(-10.0, -10.0, -2.0),
                Point3::new(10.0, -10.0, -2.0),
                Point3::new(10.0, -10.0, 2.0),
                Point3::new(-10.0, -10.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(1.0, 0.0, 0.0),
            outer: vec![
                Point3::new(10.0, -10.0, -2.0),
                Point3::new(10.0, 10.0, -2.0),
                Point3::new(10.0, 10.0, 2.0),
                Point3::new(10.0, -10.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(0.0, 1.0, 0.0),
            outer: vec![
                Point3::new(10.0, 10.0, -2.0),
                Point3::new(-10.0, 10.0, -2.0),
                Point3::new(-10.0, 10.0, 2.0),
                Point3::new(10.0, 10.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(-1.0, 0.0, 0.0),
            outer: vec![
                Point3::new(-10.0, 10.0, -2.0),
                Point3::new(-10.0, -10.0, -2.0),
                Point3::new(-10.0, -10.0, 2.0),
                Point3::new(-10.0, 10.0, 2.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(0.0, -1.0, 0.0),
            outer: vec![
                Point3::new(-4.0, -4.0, 2.0),
                Point3::new(4.0, -4.0, 2.0),
                Point3::new(4.0, -4.0, 4.0),
                Point3::new(-4.0, -4.0, 4.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(1.0, 0.0, 0.0),
            outer: vec![
                Point3::new(4.0, -4.0, 2.0),
                Point3::new(4.0, 4.0, 2.0),
                Point3::new(4.0, 4.0, 4.0),
                Point3::new(4.0, -4.0, 4.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(0.0, 1.0, 0.0),
            outer: vec![
                Point3::new(4.0, 4.0, 2.0),
                Point3::new(-4.0, 4.0, 2.0),
                Point3::new(-4.0, 4.0, 4.0),
                Point3::new(4.0, 4.0, 4.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(-1.0, 0.0, 0.0),
            outer: vec![
                Point3::new(-4.0, 4.0, 2.0),
                Point3::new(-4.0, -4.0, 2.0),
                Point3::new(-4.0, -4.0, 4.0),
                Point3::new(-4.0, 4.0, 4.0),
            ],
            holes: Vec::new(),
        },
        PlanarFace {
            normal: Vector3::new(0.0, 0.0, 1.0),
            outer: rectangle(4.0, 4.0),
            holes: Vec::new(),
        },
    ])
}

// -------------------------------------------------------------------------------------------------
// The tests
// -------------------------------------------------------------------------------------------------

#[test]
fn a_through_hole_is_recognised_and_removed() {
    let original = plate(20.0, 20.0, 4.0);
    let holed = cut_through_hole(&original, Hole::at(0.0, 0.0, 2.0)).expect("a hole");

    let report = recognize_features(&holed, TOLERANCE).expect("a report");
    assert_eq!(report.holes.len(), 1, "one hole: {report:#?}");
    let hole = &report.holes[0];
    assert_eq!(hole.kind, CircularHoleKind::Through);
    assert!((hole.radius().expect("a radius") - 2.0).abs() < 1e-9);
    assert!((hole.depth - 4.0).abs() < 1e-9, "depth {}", hole.depth);
    assert!(hole.floor_faces.is_empty(), "a through hole has no floor");
    assert!(!hole.side_faces.is_empty(), "the bore states its wall");
    assert_eq!(hole.axis_dir, Vector3::new(0.0, 0.0, 1.0));

    let healed = defeature_holes(&holed, TOLERANCE).expect("the hole is removed");
    assert_volume(&healed, 1600.0, "the plate the hole was cut from");
    assert_eq!(healed.face_count(), 6, "the plate's six faces are back");
}

#[test]
fn a_blind_hole_is_recognised_and_removed() {
    let original = plate(20.0, 20.0, 4.0);
    let pocketed = combine(
        &original,
        &cylinder_at(0.0, 0.0, 5.0, -1.0, 3.0),
        BooleanOperation::Removal,
    );

    let report = recognize_features(&pocketed, TOLERANCE).expect("a report");
    assert_eq!(report.holes.len(), 1, "one blind bore: {report:#?}");
    let hole = &report.holes[0];
    assert_eq!(hole.kind, CircularHoleKind::Blind);
    assert!((hole.radius().expect("a radius") - 5.0).abs() < 1e-9);
    assert!((hole.depth - 3.0).abs() < 1e-9, "depth {}", hole.depth);
    assert_eq!(hole.floor_faces.len(), 1, "the floor closes one end");

    let healed = defeature_hole(&pocketed, hole).expect("the bore is filled");
    assert_volume(&healed, 1600.0, "the plate the bore was sunk into");
}

#[test]
fn a_counterbore_is_recognised_as_one_stepped_hole_and_removed() {
    // A disc 20 across and 4 thick with a radius-2 bore through it and a radius-3 relief 2 deep
    // from the top: the shape a counterbore leaves. The profile is turned about z, so no boolean
    // has to join two coaxial round features.
    let profile = Profile::polyline(&[
        Point2::new(2.0, -2.0),
        Point2::new(10.0, -2.0),
        Point2::new(10.0, 2.0),
        Point2::new(3.0, 2.0),
        Point2::new(3.0, 0.0),
        Point2::new(2.0, 0.0),
    ])
    .expect("a stepped section");
    let counterbored = revolve(
        &profile,
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, -1.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Axis::Z,
        TOLERANCE,
    )
    .expect("a counterbored disc");
    let original = std::f64::consts::PI * 100.0 * 4.0;
    assert_volume(
        &counterbored,
        std::f64::consts::PI * (96.0 + 91.0) * 2.0,
        "the counterbored disc",
    );

    let report = recognize_features(&counterbored, TOLERANCE).expect("a report");
    assert_eq!(report.holes.len(), 1, "one stepped bore: {report:#?}");
    let hole = &report.holes[0];
    assert!(
        matches!(
            hole.kind,
            CircularHoleKind::Counterbore | CircularHoleKind::Stepped
        ),
        "kind {:?}",
        hole.kind
    );
    assert_eq!(hole.radii.len(), 2, "two radii: {:?}", hole.radii);
    assert!((hole.radii[0] - 2.0).abs() < 1e-9, "radii {:?}", hole.radii);
    assert!((hole.radii[1] - 3.0).abs() < 1e-9, "radii {:?}", hole.radii);
    assert!((hole.depth - 4.0).abs() < 1e-9, "depth {}", hole.depth);

    let healed = defeature_holes(&counterbored, TOLERANCE).expect("the bore is removed");
    assert_volume(&healed, original, "the disc the bore was cut from");
}

#[test]
fn a_circular_boss_is_recognised_and_removed() {
    let original = plate(20.0, 20.0, 4.0);
    let with_boss = combine(
        &original,
        &cylinder_at(0.0, 0.0, 5.0, 0.0, 5.0),
        BooleanOperation::Union,
    );

    let report = recognize_features(&with_boss, TOLERANCE).expect("a report");
    assert_eq!(report.circular_bosses.len(), 1, "one boss: {report:#?}");
    let boss = &report.circular_bosses[0];
    assert!((boss.radius - 5.0).abs() < 1e-9);
    assert!((boss.height - 3.0).abs() < 1e-9, "height {}", boss.height);
    assert_eq!(boss.cap_faces.len(), 1, "the cap closes the boss");

    let healed = defeature_circular_boss(&with_boss, boss).expect("the boss is removed");
    assert_volume(&healed, 1600.0, "the plate the boss stood on");
}

#[test]
fn a_convex_edge_fillet_is_recognised_with_its_radius() {
    let mut original = plate(20.0, 10.0, 10.0);
    original.sweep = None;
    let edge = edge_between(
        &original,
        corner(&original, Point3::new(10.0, 5.0, -5.0)),
        corner(&original, Point3::new(10.0, 5.0, 5.0)),
    );
    let blended = fillet_edges(&original, &[edge], 1.5, TOLERANCE).expect("a fillet");

    let report = recognize_features(&blended.body, TOLERANCE).expect("a report");
    assert_eq!(report.fillets.len(), 1, "one blend: {report:#?}");
    let fillet = &report.fillets[0];
    assert_eq!(fillet.kind, FilletKind::Convex);
    assert!((fillet.radius - 1.5).abs() < 1e-9);
    assert_eq!(fillet.support_faces.len(), 2, "tangent to two faces");
}

#[test]
fn a_concave_edge_fillet_is_recognised_with_its_radius() {
    // The box [-10, 10]^2 with the third quadrant taken out, 10 deep.
    let corners = [
        (-10.0, 0.0),
        (0.0, 0.0),
        (0.0, -10.0),
        (10.0, -10.0),
        (10.0, 10.0),
        (-10.0, 10.0),
    ]
    .map(|(x, y)| Point2::new(x, y));
    let mut bracket = extrude(
        &Profile::polyline(&corners).expect("an L"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        TOLERANCE,
    )
    .expect("an L-bracket");
    bracket.sweep = None;
    let edge = edge_between(
        &bracket,
        corner(&bracket, Point3::new(0.0, 0.0, -5.0)),
        corner(&bracket, Point3::new(0.0, 0.0, 5.0)),
    );
    let blended = fillet_edges(&bracket, &[edge], 2.0, TOLERANCE).expect("a fillet");

    let report = recognize_features(&blended.body, TOLERANCE).expect("a report");
    assert_eq!(report.fillets.len(), 1, "one blend: {report:#?}");
    let fillet = &report.fillets[0];
    assert_eq!(fillet.kind, FilletKind::Concave);
    assert!((fillet.radius - 2.0).abs() < 1e-9);
}

#[test]
fn an_edge_chamfer_is_recognised_and_removed() {
    let mut original = plate(20.0, 10.0, 10.0);
    original.sweep = None;
    assert!((volume(&original) - 2000.0).abs() < 1e-9);
    let edge = edge_between(
        &original,
        corner(&original, Point3::new(10.0, 5.0, -5.0)),
        corner(&original, Point3::new(10.0, 5.0, 5.0)),
    );
    let blended = chamfer_edges(&original, &[edge], 2.0, TOLERANCE).expect("a chamfer");

    let report = recognize_features(&blended.body, TOLERANCE).expect("a report");
    assert_eq!(report.chamfers.len(), 1, "one chamfer: {report:#?}");
    let chamfer = &report.chamfers[0];
    assert!(
        (chamfer.angle_rad - std::f64::consts::FRAC_PI_4).abs() < 1e-6,
        "angle {}",
        chamfer.angle_rad
    );
    assert!(
        (chamfer.width - 2.0 * std::f64::consts::SQRT_2).abs() < 1e-6,
        "width {}",
        chamfer.width
    );
    assert_eq!(chamfer.support_faces.len(), 2);

    let healed = defeature_chamfers(&blended.body, TOLERANCE).expect("the chamfer is removed");
    assert_volume(&healed, 2000.0, "the box the chamfer was cut from");
    assert_eq!(healed.face_count(), 6, "the box's six faces are back");
}

#[test]
fn a_planar_pocket_is_recognised_and_removed() {
    let pocketed = pocketed_plate();
    assert_volume(&pocketed, 1600.0 - 64.0, "the plate with its pocket");

    let report = recognize_features(&pocketed, TOLERANCE).expect("a report");
    assert_eq!(report.pockets.len(), 1, "one pocket: {report:#?}");
    let pocket = &report.pockets[0];
    assert!((pocket.depth - 1.0).abs() < 1e-9, "depth {}", pocket.depth);
    assert_eq!(pocket.wall_faces.len(), 4, "four walls");
    assert_eq!(pocket.floor_faces.len(), 1, "one floor");

    let healed = defeature_pocket(&pocketed, pocket).expect("the pocket is filled");
    assert_volume(&healed, 1600.0, "the plate the pocket was cut into");
    assert_eq!(healed.face_count(), 6, "the plate's six faces are back");

    let all = defeature_pockets(&pocketed, TOLERANCE).expect("every pocket is filled");
    assert_volume(&all, 1600.0, "the plate the pocket was cut into");
}

#[test]
fn a_planar_boss_is_recognised_and_removed() {
    let with_boss = bossed_plate();
    assert_volume(&with_boss, 1600.0 + 64.0 * 2.0, "the plate with its boss");

    let report = recognize_features(&with_boss, TOLERANCE).expect("a report");
    assert_eq!(report.bosses.len(), 1, "one boss: {report:#?}");
    let boss = &report.bosses[0];
    assert!((boss.height - 2.0).abs() < 1e-9, "height {}", boss.height);
    assert_eq!(boss.wall_faces.len(), 4, "four walls");
    assert_eq!(boss.cap_faces.len(), 1, "one cap");

    let healed = defeature_boss(&with_boss, boss).expect("the boss is removed");
    assert_volume(&healed, 1600.0, "the plate the boss stood on");
    assert_eq!(healed.face_count(), 6, "the plate's six faces are back");
}

#[test]
fn a_complex_fillet_is_refused_honestly() {
    // Four rounded top edges meeting in corner patches: the strips do not stand alone, so deleting
    // one leaves a boundary the two supports do not close again.
    let body = fillet_four_body::body(20.0, 10.0, 10.0, 2.0).expect("a body");
    let report = recognize_features(&body, TOLERANCE).expect("a report");
    let fillet = report
        .fillets
        .first()
        .unwrap_or_else(|| panic!("a blend is named: {report:#?}"));
    let refused = defeature_fillet(&body, fillet).expect_err("the corner patch is not healed");
    assert!(
        matches!(refused, KernelError::Unsupported { .. }),
        "{refused:?}"
    );
}

#[test]
fn recognition_is_deterministic() {
    let original = plate(20.0, 20.0, 4.0);
    let with_boss = combine(
        &original,
        &cylinder_at(5.0, 0.0, 4.0, 0.0, 5.0),
        BooleanOperation::Union,
    );
    let mixed = combine(
        &with_boss,
        &cylinder_at(-5.0, 0.0, 3.0, -3.0, 3.0),
        BooleanOperation::Removal,
    );
    let first = recognize_features(&mixed, TOLERANCE).expect("a report");
    let second = recognize_features(&mixed, TOLERANCE).expect("the same report");
    assert_eq!(first, second);
    assert!(!first.is_empty());
    assert_eq!(first.feature_count(), first.features().len());
}

#[test]
fn a_plain_box_states_no_feature_at_all() {
    let body = plate(20.0, 10.0, 10.0);
    let report = recognize_features(&body, TOLERANCE).expect("a report");
    assert!(report.is_empty(), "{report:#?}");
    assert_eq!(report.feature_count(), 0);
    assert_eq!(report.features(), Vec::new());
}

#[test]
fn two_disjoint_chamfers_are_each_recognised_and_removed_in_turn() {
    let mut original = plate(20.0, 10.0, 10.0);
    original.sweep = None;
    assert!((volume(&original) - 2000.0).abs() < 1e-9);
    // Two vertical edges that share no corner: the corners (10, 5) and (-10, -5).
    let first = edge_between(
        &original,
        corner(&original, Point3::new(10.0, 5.0, -5.0)),
        corner(&original, Point3::new(10.0, 5.0, 5.0)),
    );
    let second = edge_between(
        &original,
        corner(&original, Point3::new(-10.0, -5.0, -5.0)),
        corner(&original, Point3::new(-10.0, -5.0, 5.0)),
    );
    let blended = chamfer_edges(&original, &[first, second], 2.0, TOLERANCE).expect("chamfers");

    let report = recognize_features(&blended.body, TOLERANCE).expect("a report");
    assert_eq!(report.chamfers.len(), 2, "two chamfers: {report:#?}");

    let healed = defeature_chamfers(&blended.body, TOLERANCE).expect("both chamfers are removed");
    assert_volume(&healed, 2000.0, "the box both chamfers were cut from");
    assert_eq!(healed.face_count(), 6, "the box's six faces are back");
}

#[test]
fn a_standalone_cylinder_is_not_a_circular_boss() {
    let body = cylinder_at(0.0, 0.0, 5.0, 0.0, 10.0);
    let report = recognize_features(&body, TOLERANCE).expect("a report");
    assert!(
        report.is_empty(),
        "a rod closed by two caps is not a protrusion: {report:#?}"
    );
}

#[test]
fn a_pocket_stated_by_the_older_loop_convention_is_read() {
    let mut pocketed = pocketed_plate();
    let mut stated = 0;
    for shell in &mut pocketed.shells {
        for face in &mut shell.faces {
            if face.loops.len() > 1 {
                for loop_ in &mut face.loops {
                    loop_.internal = false;
                }
                stated += 1;
            }
        }
    }
    assert_eq!(
        stated, 1,
        "the support states the pocket as its second loop"
    );
    assert!(
        !pocketed
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .any(|face| face.states_holes()),
        "no face carries the flag at all"
    );

    let report = recognize_features(&pocketed, TOLERANCE).expect("a report");
    assert_eq!(report.pockets.len(), 1, "one pocket: {report:#?}");
    let healed = defeature_pocket(&pocketed, &report.pockets[0]).expect("the pocket is filled");
    assert_volume(&healed, 1600.0, "the plate the pocket was cut into");
}

#[test]
fn recognize_features_refuses_an_unusable_tolerance() {
    let body = plate(20.0, 10.0, 10.0);
    for tolerance in [
        Tolerance {
            linear: 0.0,
            ..TOLERANCE
        },
        Tolerance {
            linear: -1e-7,
            ..TOLERANCE
        },
        Tolerance {
            linear: f64::NAN,
            ..TOLERANCE
        },
    ] {
        let refused = recognize_features(&body, tolerance).expect_err("a zero or unstated length");
        assert!(
            matches!(refused, KernelError::Degenerate { .. }),
            "{refused:?}"
        );
    }
    for tolerance in [
        Tolerance {
            angular: 0.0,
            ..TOLERANCE
        },
        Tolerance {
            angular: -1e-9,
            ..TOLERANCE
        },
        Tolerance {
            angular: f64::NAN,
            ..TOLERANCE
        },
    ] {
        let refused = recognize_features(&body, tolerance).expect_err("a zero or unstated angle");
        assert!(
            matches!(refused, KernelError::Degenerate { .. }),
            "{refused:?}"
        );
    }
}

#[test]
fn recognize_features_refuses_a_sheet_body() {
    let mut body = plate(20.0, 10.0, 10.0);
    body.kind = BodyKind::Sheet;
    let refused = recognize_features(&body, TOLERANCE).expect_err("a sheet is not a solid");
    assert!(
        matches!(refused, KernelError::Unsupported { .. }),
        "{refused:?}"
    );
}
