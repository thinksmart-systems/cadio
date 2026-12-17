//! The collar a bore leaves: the sphere's belt between the rims, and the bore's wall.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

fn ring(
    radius: f64,
    height: f64,
    base: u64,
    curve_base: usize,
) -> (Vec<CurveDef>, Vec<Edge>, Vec<Vertex>) {
    let quarter = std::f64::consts::FRAC_PI_2;
    let curves = (0..4usize)
        .map(|step| CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, height),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius,
            start: step as f64 * quarter,
            span: quarter,
        })
        .collect();
    let edges = (0..4usize)
        .map(|step| Edge {
            id: id(base + 20 + step as u64),
            curve: CurveRef(curve_base + step),
            vertices: [
                id(base + 10 + step as u64),
                id(base + 10 + ((step + 1) % 4) as u64),
            ],
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    let vertices = (0..4usize)
        .map(|step| Vertex {
            id: id(base + 10 + step as u64),
            point: Point3::new(
                radius * (step as f64 * quarter).cos(),
                radius * (step as f64 * quarter).sin(),
                height,
            ),
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    (curves, edges, vertices)
}

/// A bore through a ball leaves its **belt**: the sphere's part between the rims the bore makes, plus
/// the bore's own wall.
fn collar(radius: f64, bore: f64) -> Body {
    let reach = (radius * radius - bore * bore).sqrt();
    let (south_curves, south_edges, south_vertices) = ring(bore, -reach, 0, 0);
    let (north_curves, north_edges, north_vertices) = ring(bore, reach, 100, 4);
    let walk = |base: u64, sense: Sense| Loop {
        internal: false,
        split: None,
        coedges: (0..4)
            .map(|step| Coedge {
                pcurve: None,
                edge: id(base + 20 + step as u64),
                sense,
            })
            .collect(),
    };
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: id(7),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    domain: None,
                    id: id(3),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(0, Sense::Forward), walk(100, Sense::Forward)],
                    tolerance: cadio_model::Tolerance::default(),
                },
                Face {
                    domain: None,
                    id: id(6),
                    surface: SurfaceRef(1),
                    sense: Sense::Reversed,
                    loops: vec![walk(0, Sense::Reversed), walk(100, Sense::Reversed)],
                    tolerance: cadio_model::Tolerance::default(),
                },
            ],
        }],
        edges: [south_edges, north_edges].concat(),
        vertices: [south_vertices, north_vertices].concat(),
        surfaces: vec![
            SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius),
            SurfaceDef::cylinder(
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(0.0, 0.0, 1.0),
                bore,
            ),
        ],
        curves: [south_curves, north_curves].concat(),
        tolerance: Tolerance::default(),
    }
}

/// `(4π/3)(R² − r²)^{3/2} = 36π = 113.0973` for `R = 5, r = 4`.
#[test]
fn a_bored_ball_weighs_thirty_six_pi() {
    let (radius, bore): (f64, f64) = (5.0, 4.0);
    let body = collar(radius, bore);
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    let from_mesh = mesh_volume(&mesh);
    let from_faces = cadio_kernel::mass::volume(&body);
    let closed = 4.0 / 3.0 * std::f64::consts::PI * (radius * radius - bore * bore).powf(1.5);
    eprintln!("collar: mesh {from_mesh:.4}, faces {from_faces:.4}, closed {closed:.4}");
    assert!(is_closed(&mesh), "the collar's mesh closes");
    assert!(
        (from_mesh - closed).abs() <= closed * 1e-2,
        "the mesh weighs {from_mesh} against {closed}"
    );
    assert!(
        (from_faces - closed).abs() <= closed * 1e-2,
        "the faces weigh {from_faces} against {closed}"
    );
}
