//! A body with a spherical face goes through the mass pipeline: its area and its share of the
//! volume come from the patch's own boundary, not from a tessellation.

use cadio_kernel::mass;
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

/// The octant of a sphere of radius `r` about the origin, as one face bounded by three
/// great-circle arcs.
fn octant(r: f64) -> Body {
    let corners = [
        Point3::new(r, 0.0, 0.0),
        Point3::new(0.0, r, 0.0),
        Point3::new(0.0, 0.0, r),
    ];
    let vertices = vec![
        Vertex {
            id: id(1),
            point: corners[0],
            tolerance: cadio_model::Tolerance::default(),
        },
        Vertex {
            id: id(2),
            point: corners[1],
            tolerance: cadio_model::Tolerance::default(),
        },
        Vertex {
            id: id(3),
            point: corners[2],
            tolerance: cadio_model::Tolerance::default(),
        },
    ];
    // Three arcs: z = 0, x = 0, y = 0, each a quarter turn about the origin.
    let curves = vec![
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: r,
            start: 0.0,
            span: std::f64::consts::FRAC_PI_2,
        },
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(1.0, 0.0, 0.0),
            radius: r,
            start: 0.0,
            span: std::f64::consts::FRAC_PI_2,
        },
        CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 1.0, 0.0),
            radius: r,
            start: 0.0,
            span: std::f64::consts::FRAC_PI_2,
        },
    ];
    let edges = vec![
        Edge {
            id: id(4),
            curve: CurveRef(0),
            vertices: [id(1), id(2)],
            tolerance: cadio_model::Tolerance::default(),
        },
        Edge {
            id: id(5),
            curve: CurveRef(1),
            vertices: [id(2), id(3)],
            tolerance: cadio_model::Tolerance::default(),
        },
        Edge {
            id: id(6),
            curve: CurveRef(2),
            vertices: [id(3), id(1)],
            tolerance: cadio_model::Tolerance::default(),
        },
    ];
    let face = Face {
        domain: None,
        id: id(7),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: vec![
                Coedge {
                    pcurve: None,
                    edge: id(4),
                    sense: Sense::Forward,
                },
                Coedge {
                    pcurve: None,
                    edge: id(5),
                    sense: Sense::Forward,
                },
                Coedge {
                    pcurve: None,
                    edge: id(6),
                    sense: Sense::Forward,
                },
            ],
        }],
        tolerance: cadio_model::Tolerance::default(),
    };
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: id(8),
        sweep: None,
        shells: vec![Shell::new(vec![face])],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), r)],
        curves,
        tolerance: Tolerance::default(),
    }
}

#[test]
fn a_spherical_face_carries_its_own_area_and_volume() {
    let r = 2.0;
    let body = octant(r);
    let area = mass::area(&body);
    let quarter = std::f64::consts::FRAC_PI_2;
    let closed_area = 4.0 * std::f64::consts::PI * r * r / 8.0;
    assert!(
        (area - closed_area).abs() < 1e-12,
        "the octant's area is {area}, and {closed_area} by the sphere's",
    );
    // The three flat faces pass through the origin, so the patch carries the whole volume.
    let volume = mass::volume(&body);
    let closed_volume = std::f64::consts::PI * r * r * r / 6.0;
    assert!(
        (volume - closed_volume).abs() < 1e-12,
        "the octant's volume term is {volume}, and {closed_volume}",
    );
    let _ = quarter;
}

#[test]
fn a_quarter_cap_uses_its_latitude_arc_and_not_the_chord_between_corners() {
    use std::f64::consts::PI;
    let mut patch = octant(5.);
    let a = Point3::new(4., 0., 3.);
    let b = Point3::new(0., 4., 3.);
    let pole = patch.vertices[2].point;
    patch.vertices[0].point = a;
    patch.vertices[1].point = b;
    patch.curves = vec![
        CurveDef::arc_between(
            Point3::new(0., 0., 3.),
            Vector3::new(0., 0., 1.),
            4.,
            a,
            b,
            true,
        ),
        CurveDef::arc_between(
            Point3::default(),
            Vector3::new(1., 0., 0.),
            5.,
            b,
            pole,
            true,
        ),
        CurveDef::arc_between(
            Point3::default(),
            Vector3::new(0., 1., 0.),
            5.,
            pole,
            a,
            true,
        ),
    ];
    // One quarter of a height-2 cap, projecting to a quarter disk of radius 4.
    let area = 5. * PI;
    assert!((mass::area(&patch) - area).abs() < 1e-10);
    let moved = patch.translated([0., 0., 3.]);
    let flux = 5. * area / 3. + 4. * PI;
    assert!((mass::volume(&moved) - flux).abs() < 1e-10);
}
