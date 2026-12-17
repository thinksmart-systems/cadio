//! A wall is the material behind a face, measured along that face's inward normal.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::wall::min_wall;
use cadio_kernel::{Limit, extrude};
use cadio_model::{Profile, Tolerance};

fn box_body(width: f64, height: f64, below: f64, above: f64) -> cadio_model::Body {
    extrude(
        &Profile::rectangle(width, height),
        Limit::offset(below),
        Limit::offset(above),
        Tolerance::default(),
    )
    .expect("a box extrudes")
}

#[test]
fn a_box_reports_its_smallest_dimension() {
    let wall = min_wall(&box_body(40.0, 30.0, 5.0, 5.0), Tolerance::default()).expect("a wall");
    assert!(
        (wall.thickness - 10.0).abs() < 1e-6,
        "a 40x30x10 box has a 10 mm wall, not {}",
        wall.thickness
    );
}

#[test]
fn a_plate_reports_its_thickness() {
    let wall = min_wall(&box_body(20.0, 20.0, 1.0, 1.0), Tolerance::default()).expect("a wall");
    assert!((wall.thickness - 2.0).abs() < 1e-6, "{}", wall.thickness);
}

#[test]
fn the_two_faces_of_a_wall_are_named() {
    let wall = min_wall(&box_body(40.0, 30.0, 5.0, 5.0), Tolerance::default()).expect("a wall");
    assert_ne!(wall.between[0], wall.between[1]);
}

/// A hole leaves material around it, and the thinnest material stays the plate's thickness.
#[test]
fn a_plate_with_a_hole_still_reports_the_plate_thickness() {
    let profile = Profile::rectangle(20.0, 20.0).with_holes(vec![vec![
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(-2.0, -2.0),
            to: cadio_model::Point2::new(-2.0, 2.0),
        },
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(-2.0, 2.0),
            to: cadio_model::Point2::new(2.0, 2.0),
        },
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(2.0, 2.0),
            to: cadio_model::Point2::new(2.0, -2.0),
        },
        cadio_model::Segment::Line {
            from: cadio_model::Point2::new(2.0, -2.0),
            to: cadio_model::Point2::new(-2.0, -2.0),
        },
    ]]);
    let body = extrude(
        &profile,
        Limit::offset(0.5),
        Limit::offset(0.5),
        Tolerance::default(),
    )
    .expect("a plate extrudes");
    let wall = min_wall(&body, Tolerance::default()).expect("a wall");
    assert!((wall.thickness - 1.0).abs() < 1e-6, "{}", wall.thickness);
}

/// A body rebuilt by a boolean has one face per cell, and cells meet at a corner as readily as
/// along an edge: the thickness is the material behind a face, not the gap between two.
#[test]
fn a_body_with_a_pocket_reports_the_floor_rather_than_a_corner() {
    use cadio_kernel::capability::BooleanOperation;
    use cadio_kernel::solid_boolean::combine_bodies;
    let plate = extrude(
        &Profile::rectangle(120.0, 160.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("a plate");
    let tool = extrude(
        &Profile::rectangle(40.0, 40.0),
        Limit::offset(6.0),
        Limit::offset(12.0),
        Tolerance::default(),
    )
    .expect("a tool");
    let body = combine_bodies(
        &plate,
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a pocket");
    let wall = min_wall(&body, Tolerance::default()).expect("a wall");
    assert!(
        (wall.thickness - 4.0).abs() < 1e-6,
        "the floor is 4 thick, measured {} between {:?}",
        wall.thickness,
        wall.between
    );
}

// ---------------------------------------------------------------------------------------------
// A wall that is not the same everywhere: the thinnest place is not the middle of a face
// ---------------------------------------------------------------------------------------------

/// A bore six units off a 20-wide plate's middle: the wall is 1 thick on the +x side and 15 on the
/// other, and a single ray from the middle of the bore's own wall measures neither.
#[test]
fn an_eccentric_bore_is_as_thin_as_its_narrowest_side() {
    use cadio_kernel::boolean::{Hole, cut_through_hole};
    use cadio_kernel::extrude_on;
    use cadio_model::{Body, Plane};

    let plate: Body = extrude_on(
        &Profile::rectangle(20.0, 30.0),
        Plane::xy(),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("a plate");
    // The bore's wall runs from x = 1 to x = 9, so the +x wall is 20/2 - 9 = 1 thick.
    let bored = cut_through_hole(&plate, Hole::at(5.0, 0.0, 4.0)).expect("the bore is cut");
    let wall = min_wall(&bored, Tolerance::default()).expect("a wall");
    assert!(
        (wall.thickness - 1.0).abs() < 1e-6,
        "the bore is 1 from the +x face, measured {} between {:?}",
        wall.thickness,
        wall.between
    );
}

/// A whole ring as one torus face, stated without loops: the face **is** the surface it is drawn on,
/// which is what a closed ring is. A seam loop would be read as a trim by the chart a ray is followed
/// through, and a trim that wraps the surface bounds no region of it.
fn ring(minor: f64, major: f64) -> cadio_model::Body {
    use cadio_model::{
        Body, BodyKind, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Sense, Shell, SurfaceDef,
        SurfaceRef, Vector3, Vertex,
    };
    let centre = cadio_model::Point3::new(0.0, 0.0, 0.0);
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let tolerance = Tolerance::for_scale(major + minor);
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
                loops: Vec::new(),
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
            point: cadio_model::Point3::new(major + minor, 0.0, 0.0),
            tolerance,
        }],
        surfaces: vec![SurfaceDef::torus(centre, axis, major, minor)],
        curves: vec![CurveDef::circle(centre, axis, major + minor)],
        tolerance,
    }
}

/// A box 40 x 30 x 10 has a 10 mm wall, which is where a chord's answer used to move with the display.
#[test]
fn a_measured_box_wall_does_not_move_with_the_tessellation() {
    let body = box_body(40.0, 30.0, 5.0, 5.0);
    let coarse = min_wall(&body, Tolerance::for_scale(10.0)).expect("a wall");
    let fine = min_wall(&body, Tolerance::for_scale(0.001)).expect("a wall");
    assert!(
        (coarse.thickness - 10.0).abs() < 1e-9 && (fine.thickness - 10.0).abs() < 1e-9,
        "a box wall is its own geometry, not its chords: {} and {}",
        coarse.thickness,
        fine.thickness
    );
}

/// A curved wall: the material behind a ring's own face is the tube's diameter, and every probe
/// agrees on it.
#[test]
fn a_whole_ring_reports_its_tube_diameter() {
    let wall = min_wall(&ring(1.5, 4.0), Tolerance::default()).expect("a wall");
    assert!(
        (wall.thickness - 3.0).abs() < 1e-6,
        "a tube of radius 1.5 is 3 thick across, measured {}",
        wall.thickness
    );
}

#[test]
fn the_wall_is_the_same_answer_twice() {
    // K0: the probes, the ray order and the tie-breaking are fixed, so the same body answers the
    // same wall every time.
    let body = box_body(40.0, 30.0, 5.0, 5.0);
    assert_eq!(
        min_wall(&body, Tolerance::default()).expect("a wall"),
        min_wall(&body, Tolerance::default()).expect("a wall"),
        "the same box answers the same wall"
    );
}

/// A ball as two hemispheres over one sphere: the material behind any of its points is the diameter.
fn ball(radius: f64) -> cadio_model::Body {
    use cadio_model::{
        Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Sense,
        Shell, SurfaceDef, SurfaceRef, Vector3, Vertex,
    };
    let centre = cadio_model::Point3::new(0.0, 0.0, 0.0);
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
            point: cadio_model::Point3::new(radius, 0.0, 0.0),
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
    // Each hemisphere states the half of the sphere it is: the surface closes over its longitude only.
    let halves = [
        Domain::new(0.0, std::f64::consts::TAU, 0.0, std::f64::consts::FRAC_PI_2),
        Domain::new(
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
            domain: Some(halves[index]),
            tolerance,
        });
    }
    body
}

/// A sphere's own wall is its diameter, measured across the ball rather than across a chord.
#[test]
fn a_ball_reports_its_diameter_through_its_material() {
    let wall = min_wall(&ball(4.0), Tolerance::default()).expect("a wall");
    assert!(
        (wall.thickness - 8.0).abs() < 1e-6,
        "a radius-4 ball is 8 thick through the middle, measured {}",
        wall.thickness
    );
}

/// A bore on the **negative** side of the plate: the thin wall is behind a ray that runs along -x, which
/// is the ray a segment box built from its two corners the wrong way round drops.
#[test]
fn a_bore_off_the_negative_side_is_as_thin_as_its_narrowest_side() {
    use cadio_kernel::boolean::{Hole, cut_through_hole};
    use cadio_kernel::extrude_on;
    use cadio_model::{Body, Plane};

    let plate: Body = extrude_on(
        &Profile::rectangle(20.0, 30.0),
        Plane::xy(),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("a plate");
    // The bore's wall runs from x = -9 to x = -1, so the -x wall is 20/2 - 9 = 1 thick.
    let bored = cut_through_hole(&plate, Hole::at(-5.0, 0.0, 4.0)).expect("the bore is cut");
    let wall = min_wall(&bored, Tolerance::default()).expect("a wall");
    assert!(
        (wall.thickness - 1.0).abs() < 1e-6,
        "the bore is 1 from the -x face, measured {} between {:?}",
        wall.thickness,
        wall.between
    );
}

/// A wedge: a triangular profile extruded. Its bottom face and its hypotenuse are not parallel, so the
/// material between them thins to nothing at the tip — which a probe at the face's own middle, 20 long,
/// never reaches. The thin end is the answer, and only a probe near the rim finds it.
#[test]
fn a_tapered_planar_body_reports_its_thin_end() {
    use cadio_kernel::extrude;
    use cadio_model::{Point2, Segment};

    let corners = [(0.0, 0.0), (40.0, 0.0), (0.0, 10.0)];
    let profile = Profile::from_segments(
        (0..corners.len())
            .map(|index| {
                let (from, to) = (corners[index], corners[(index + 1) % corners.len()]);
                Segment::Line {
                    from: Point2::new(from.0, from.1),
                    to: Point2::new(to.0, to.1),
                }
            })
            .collect(),
    );
    let body = extrude(
        &profile,
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("a wedge extrudes");

    let wall = min_wall(&body, Tolerance::default()).expect("a wall");
    println!("the wedge's thin end measures {}", wall.thickness);
    assert!(
        wall.thickness < 0.02,
        "a wedge is thinnest at its tip, measured {} between {:?}",
        wall.thickness,
        wall.between
    );
}

/// A pocket that stops one millimetre short of the far face: the wall between the pocket's floor and that
/// face is measured along -x, and both faces of it look the same way, so **both** rays that reach it run
/// along -x. It is the one wall in the body that no +x ray can find.
#[test]
fn a_wall_behind_a_pocket_floor_is_measured_along_the_negative_axis() {
    use cadio_kernel::capability::BooleanOperation;
    use cadio_kernel::extrude_on;
    use cadio_kernel::solid_boolean::combine_bodies;
    use cadio_model::{Body, Plane, Point3, Vector3};

    let plate: Body = extrude_on(
        &Profile::rectangle(20.0, 40.0),
        Plane::xy(),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("a plate");
    // The tool runs from x = -11 to x = 9, so the pocket's floor stands 1 short of the plate's +x face.
    let tool: Body = extrude_on(
        &Profile::rectangle(10.0, 10.0),
        Plane::new(
            Point3::new(-1.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            Vector3::new(0.0, 1.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("a tool");
    let pocketed = combine_bodies(
        &plate,
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a pocket");

    let wall = min_wall(&pocketed, Tolerance::default()).expect("a wall");
    assert!(
        (wall.thickness - 1.0).abs() < 1e-6,
        "the floor is 1 from the +x face, measured {} between {:?}",
        wall.thickness,
        wall.between
    );
}
