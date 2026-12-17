//! A wall is placed by the face's trims, not by where the generator happens to sit.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::tessellate::tessellate;
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

/// The same wall with its generator written at `generator_z` — as files do, where the generator is the rim
/// the surface was built from — and its trims at 0 and 10.
fn wall_at(generator_z: f64) -> Body {
    let generator = CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, generator_z),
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

fn span(triangles: &[cadio_kernel::tessellate::Triangle]) -> (f64, f64) {
    let low = triangles
        .iter()
        .flat_map(|t| [t.a.z, t.b.z, t.c.z])
        .fold(f64::INFINITY, f64::min);
    let high = triangles
        .iter()
        .flat_map(|t| [t.a.z, t.b.z, t.c.z])
        .fold(f64::NEG_INFINITY, f64::max);
    (low, high)
}

#[test]
fn the_wall_lands_on_the_trims_wherever_the_generator_was_written() {
    for generator_z in [0.0, -5.0, 2.5] {
        let triangles = tessellate(&wall_at(generator_z), Tolerance::default()).expect("a wall");
        let (low, high) = span(&triangles);
        assert!(
            low.abs() < 1e-9 && (high - 10.0).abs() < 1e-9,
            "a generator at {generator_z} puts the wall at {low}..{high}, and the trims say 0..10"
        );
    }
}
