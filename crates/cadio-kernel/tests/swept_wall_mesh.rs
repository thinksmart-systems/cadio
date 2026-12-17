//! A swept face is meshed from the body: the extent comes from the face's own vertices.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::tessellate::tessellate;
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

fn prism_wall() -> Body {
    let generator = CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius: 3.0,
        start: 0.0,
        span: std::f64::consts::TAU,
    };
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    coedges: vec![Coedge {
                        pcurve: None,
                        edge: EntityId::new(3),
                        sense: Sense::Forward,
                    }],
                    split: None,
                }],
                domain: None,
                tolerance: cadio_model::Tolerance::default(),
            }],
        }],
        edges: vec![Edge {
            id: EntityId::new(3),
            curve: CurveRef(0),
            vertices: [EntityId::new(4), EntityId::new(5)],
            tolerance: cadio_model::Tolerance::default(),
        }],
        vertices: vec![
            Vertex {
                id: EntityId::new(4),
                point: Point3::new(0.0, 0.0, 0.0),
                tolerance: cadio_model::Tolerance::default(),
            },
            Vertex {
                id: EntityId::new(5),
                point: Point3::new(0.0, 0.0, 10.0),
                tolerance: cadio_model::Tolerance::default(),
            },
        ],
        surfaces: vec![SurfaceDef::Extrusion {
            generator: Box::new(generator.clone()),
            direction: Vector3::new(0.0, 0.0, 1.0),
        }],
        curves: vec![generator],
        tolerance: Tolerance::default(),
    }
}

#[test]
fn the_wall_of_a_swept_face_is_meshed_with_the_area_of_a_cylinder() {
    let body = prism_wall();
    let triangles = tessellate(&body, Tolerance::default()).expect("a wall is meshed");
    // Two triangles per chord, and the chord count is the ring's own: the wall is the cap's sampler
    // carried along, so the number follows the tolerance (`steps_for` at radius 3) rather than a fixed
    // 64. The claim worth holding is that the quads are pairs and that the area is the cylinder's.
    assert_eq!(triangles.len() % 2, 0, "two triangles per chord");
    assert!(
        triangles.len() >= 128,
        "at least the chords a 1 % area needs"
    );
    let area: f64 = triangles
        .iter()
        .map(|t| (t.b - t.a).cross(t.c - t.a).length() / 2.0)
        .sum();
    let closed_form = 2.0 * std::f64::consts::PI * 3.0 * 10.0;
    assert!(
        (area - closed_form).abs() / closed_form < 0.01,
        "the wall is {area} against {closed_form}"
    );
    let low = triangles
        .iter()
        .flat_map(|t| [t.a.z, t.b.z, t.c.z])
        .fold(f64::INFINITY, f64::min);
    let high = triangles
        .iter()
        .flat_map(|t| [t.a.z, t.b.z, t.c.z])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        low.abs() < 1e-9 && (high - 10.0).abs() < 1e-9,
        "{low}..{high}"
    );
}
