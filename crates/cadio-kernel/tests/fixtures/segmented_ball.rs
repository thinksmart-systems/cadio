use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

/// The seam at `z = 0` on a circle of `radius`, drawn as four quarter arcs.
fn seam(radius: f64) -> (Vec<CurveDef>, Vec<Edge>, Vec<Vertex>) {
    let quarter = std::f64::consts::FRAC_PI_2;
    let curves: Vec<_> = (0..4usize)
        .map(|step| CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius,
            start: step as f64 * quarter,
            span: quarter,
        })
        .collect();
    let edges = (0..4usize)
        .map(|step| Edge {
            id: id(20 + step as u64),
            curve: CurveRef(step),
            vertices: [id(10 + step as u64), id(10 + ((step + 1) % 4) as u64)],
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    let vertices = (0..4usize)
        .map(|step| Vertex {
            id: id(10 + step as u64),
            point: curves[step].point_at(0.),
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    (curves, edges, vertices)
}

/// Two outward hemispheres traverse the same segmented seam in opposite directions.
pub fn ball(radius: f64) -> Body {
    let (curves, edges, vertices) = seam(radius);
    let walk = |sense: Sense| Loop {
        internal: false,
        split: None,
        coedges: (0..4)
            .map(|step| Coedge {
                pcurve: None,
                edge: id(20
                    + if sense == Sense::Forward {
                        step
                    } else {
                        3 - step
                    }),
                sense,
            })
            .collect(),
    };
    let body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: id(5),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    domain: None,
                    id: id(3),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Forward)],
                    tolerance: cadio_model::Tolerance::default(),
                },
                Face {
                    domain: None,
                    id: id(4),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Reversed)],
                    tolerance: cadio_model::Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius)],
        curves,
        tolerance: Tolerance::default(),
    };
    cadio_kernel::validate::validate(&body).expect("the seam closes a valid solid");
    body
}
