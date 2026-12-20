//! The distance between two bodies' surfaces.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use cadio_kernel::gap::bodies_gap;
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

/// A 20 x 20 x 2 plate whose centre sits at `x`.
fn plate_at(x: f64) -> Body {
    let plane = Plane::new(
        Point3::new(x, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::rectangle(20.0, 20.0),
        plane,
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

#[test]
fn two_plates_apart_report_the_gap_between_them() {
    // 20 wide, centres 30 apart: the surfaces are 30 - 20 = 10 apart.
    let gap =
        bodies_gap(&plate_at(0.0), &plate_at(30.0), Tolerance::default()).expect("a measurement");
    assert!(
        (gap.distance - 10.0).abs() < 1e-9,
        "measured {}",
        gap.distance
    );
}

#[test]
fn two_plates_that_share_material_have_no_gap() {
    let gap =
        bodies_gap(&plate_at(0.0), &plate_at(10.0), Tolerance::default()).expect("a measurement");
    assert_eq!(gap.distance, 0.0, "overlap is interference, not a gap");
}

#[test]
fn a_plate_moved_by_its_placement_is_measured_where_it_sits() {
    let placed = plate_at(0.0).translated([30.0, 0.0, 0.0]);
    let gap = bodies_gap(&plate_at(0.0), &placed, Tolerance::default()).expect("a measurement");
    assert!(
        (gap.distance - 10.0).abs() < 1e-9,
        "measured {}",
        gap.distance
    );
}

#[test]
fn a_body_without_faces_has_no_distance() {
    let hollow = Body {
        kind: cadio_model::BodyKind::Solid,
        shells: Vec::new(),
        ..box_of(10.0, 10.0, 2.0)
    };
    assert!(bodies_gap(&hollow, &box_of(10.0, 10.0, 2.0), Tolerance::default()).is_err());
}

// ---------------------------------------------------------------------------------------------
// Exact extrema on curved bodies: the answer is the surfaces', not a chord's
// ---------------------------------------------------------------------------------------------

/// A cylinder of `radius` and half-length `half` about the line through `centre` along `normal`.
fn cylinder(centre: Point3, normal: Vector3, radius: f64, half: f64) -> Body {
    let x_axis = if normal.x.abs() < 0.9 {
        Vector3::new(1.0, 0.0, 0.0)
    } else {
        Vector3::new(0.0, 1.0, 0.0)
    };
    extrude_on(
        &Profile::circle(radius),
        Plane::new(centre, normal, x_axis),
        Limit::offset(half),
        Limit::offset(half),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

/// A ball as this kernel can state one: two hemispheres over one sphere.
fn ball(centre: Point3, radius: f64) -> Body {
    use cadio_model::{
        BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Sense, Shell, SurfaceDef,
        SurfaceRef, Vertex,
    };
    let tolerance = Tolerance::for_scale(radius);
    let vertex = EntityId::new(2);
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: vec![Vertex {
            id: vertex,
            point: Point3::new(centre.x + radius, centre.y, centre.z),
            tolerance,
        }],
        surfaces: vec![SurfaceDef::Sphere { centre, radius }],
        curves: vec![CurveDef::circle(
            centre,
            Vector3::new(0.0, 0.0, 1.0),
            radius,
        )],
        tolerance,
    };
    let edge = EntityId::new(3);
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [vertex, vertex],
        tolerance,
    });
    // The two hemispheres each state the half of the sphere they are, because the surface closes over
    // its longitude only: a face that states no box states no latitude either.
    let quarters = [
        cadio_model::Domain::new(0.0, std::f64::consts::TAU, 0.0, std::f64::consts::FRAC_PI_2),
        cadio_model::Domain::new(
            0.0,
            std::f64::consts::TAU,
            -std::f64::consts::FRAC_PI_2,
            0.0,
        ),
    ];
    for (index, sense) in [Sense::Forward, Sense::Reversed].into_iter().enumerate() {
        body.shells[0].faces.push(Face {
            id: EntityId::new(10 + index as u64),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: None,
                    edge,
                    sense,
                }],
            }],
            domain: Some(quarters[index]),
            tolerance,
        });
    }
    body
}

/// A whole ring: one torus face, both of its seams closed by one curve.
fn ring(centre: Point3, major: f64, minor: f64) -> Body {
    use cadio_model::{
        BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Sense, Shell,
        SurfaceDef, SurfaceRef, Vertex,
    };
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let tolerance = Tolerance::for_scale(major + minor);
    let seam = major + minor;
    let vertex = EntityId::new(4);
    Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                domain: Some(Domain::new(
                    0.0,
                    std::f64::consts::TAU,
                    0.0,
                    std::f64::consts::TAU,
                )),
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: EntityId::new(3),
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: EntityId::new(3),
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                tolerance,
            }],
        }],
        edges: vec![Edge {
            id: EntityId::new(3),
            curve: CurveRef(0),
            vertices: [vertex, vertex],
            tolerance,
        }],
        vertices: vec![Vertex {
            id: vertex,
            point: Point3::new(centre.x + seam, centre.y, centre.z),
            tolerance,
        }],
        surfaces: vec![SurfaceDef::torus(centre, axis, major, minor)],
        curves: vec![CurveDef::circle(centre, axis, seam)],
        tolerance,
    }
}

/// The gap is the surfaces' own distance, so it is exact to the last digit rather than to a chord.
fn assert_gap(a: &Body, b: &Body, expected: f64, what: &str) {
    let gap = bodies_gap(a, b, Tolerance::default()).expect("a measurement");
    assert!(
        (gap.distance - expected).abs() <= 1e-9,
        "{what}: measured {} against {expected}",
        gap.distance
    );
}

#[test]
fn two_spheres_apart_report_the_distance_between_their_surfaces() {
    // Radii 3 and 2 with centres 10 apart: the surfaces stand 10 - 3 - 2 = 5 apart, and a chord
    // approximation would answer a number that moves with the display tolerance.
    assert_gap(
        &ball(Point3::new(0.0, 0.0, 0.0), 3.0),
        &ball(Point3::new(10.0, 0.0, 0.0), 2.0),
        5.0,
        "two spheres",
    );
}

#[test]
fn two_parallel_cylinders_report_the_distance_between_their_walls() {
    // Two walls about parallel axes 10 apart, radii 2 and 3: 10 - 2 - 3 = 5.
    assert_gap(
        &cylinder(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            2.0,
            5.0,
        ),
        &cylinder(
            Point3::new(10.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            3.0,
            5.0,
        ),
        5.0,
        "parallel cylinders",
    );
}

#[test]
fn two_skew_cylinders_report_the_distance_between_their_walls() {
    // The z axis and the x line through (0, 10, 0) are perpendicular and 10 apart at (0, 0, 0), so the
    // walls of radii 2 and 3 stand 10 - 2 - 3 = 5 apart. A skew pair is exactly where a triangle-to-
    // triangle scan reports the chord of the nearest tessellation rather than the wall.
    assert_gap(
        &cylinder(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            2.0,
            5.0,
        ),
        &cylinder(
            Point3::new(0.0, 10.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            3.0,
            5.0,
        ),
        5.0,
        "skew cylinders",
    );
}

#[test]
fn a_sphere_holds_its_distance_from_a_box_face() {
    // A radius-2 ball at the origin and a 10-cube centred at x = 10: the cube's near face is x = 5, so
    // the surfaces stand 5 - 2 = 3 apart, measured to a point in the middle of that face.
    let cube = box_of(10.0, 10.0, 10.0).translated([10.0, 0.0, 0.0]);
    assert_gap(
        &ball(Point3::new(0.0, 0.0, 0.0), 2.0),
        &cube,
        3.0,
        "a sphere and a box",
    );
}

#[test]
fn a_ring_holds_its_distance_from_a_plate() {
    // A ring of major radius 3 and tube 1 reaches z = 1; a 1-thick plate centred at z = 5 has its
    // underside at 4.5, so the surfaces stand 3.5 apart at the ring's own top.
    let plate = box_of(20.0, 20.0, 1.0).translated([0.0, 0.0, 5.0]);
    assert_gap(
        &ring(Point3::new(0.0, 0.0, 0.0), 3.0, 1.0),
        &plate,
        3.5,
        "a ring and a plate",
    );
}

#[test]
fn bodies_that_touch_have_no_gap() {
    // Radii 3 and 2 with centres 5 apart touch at exactly one point: touching is no distance at all.
    let touching = bodies_gap(
        &ball(Point3::new(0.0, 0.0, 0.0), 3.0),
        &ball(Point3::new(5.0, 0.0, 0.0), 2.0),
        Tolerance::default(),
    )
    .expect("a measurement");
    assert_eq!(touching.distance, 0.0, "touching bodies are not apart");
}

#[test]
fn a_body_inside_another_has_no_gap() {
    // Concentric spheres share material without crossing anywhere, and the pair of surfaces is a
    // positive distance apart — which is not the question a gap asks.
    let inside = bodies_gap(
        &ball(Point3::new(0.0, 0.0, 0.0), 1.0),
        &ball(Point3::new(0.0, 0.0, 0.0), 3.0),
        Tolerance::default(),
    )
    .expect("a measurement");
    assert_eq!(
        inside.distance, 0.0,
        "a body inside another is not apart from it"
    );
}

#[test]
fn the_gap_is_the_same_answer_twice() {
    // K0: the seeds, the projection order and the tie-breaking are all fixed, so the same pair of
    // bodies answers the same pair of points every time.
    let one = ring(Point3::new(1.0, -2.0, 0.0), 3.0, 1.0);
    let other = box_of(20.0, 20.0, 1.0).translated([0.0, 0.0, 6.0]);
    let first = bodies_gap(&one, &other, Tolerance::default()).expect("a measurement");
    let again = bodies_gap(&one, &other, Tolerance::default()).expect("a measurement");
    assert_eq!(first, again, "the same bodies answer the same gap");
}

/// A rod standing inside a bored plate's opening, three millimetres clear of its wall.
///
/// The rod's cylinder and the plate's cap planes cross *as surfaces* — every ray of the cap's plane meets
/// the rod's wall somewhere — but they cross where the cap has a hole in it, which is nowhere on either
/// face. A gap that answered that crossing with zero would call a clearance a fit.
#[test]
fn a_rod_inside_a_bore_keeps_its_clearance() {
    use cadio_kernel::boolean::{Hole, cut_through_hole};

    let plate = box_of(40.0, 40.0, 4.0);
    let bored = cut_through_hole(&plate, Hole::at(0.0, 0.0, 5.0)).expect("the bore is cut");
    let rod = cylinder(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        2.0,
        20.0,
    );
    assert_gap(&bored, &rod, 3.0, "a rod in a bore");
    // The facing trim moves to the other side while the bodies retain their
    // local face IDs. A new placement must use a fresh projection domain.
    for x in [-2.875, 3.0, 2.875] {
        let moved = rod.translated([x, 0.0, 0.0]);
        let expected = 3.0 - x.abs();
        assert_gap(&bored, &moved, expected, "eccentric rod");
        assert_gap(&moved, &bored, expected, "eccentric rod in reverse");
    }
}
