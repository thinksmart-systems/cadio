//! A plane taking a cap off a ball: the sphere's own seam survives and the circle becomes a hole.

use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Plane, Point2, Point3, Profile,
    Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

/// A ball of two hemispheres over one seam.
fn ball(radius: f64) -> Body {
    let quarter = std::f64::consts::FRAC_PI_2;
    let curves: Vec<CurveDef> = (0..4)
        .map(|step| CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius,
            start: step as f64 * quarter,
            span: quarter,
        })
        .collect();
    let edges: Vec<Edge> = (0..4)
        .map(|step| Edge {
            id: id(20 + step as u64),
            curve: CurveRef(step),
            vertices: [id(10 + step as u64), id(10 + ((step + 1) % 4) as u64)],
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    let vertices: Vec<Vertex> = (0..4)
        .map(|step| Vertex {
            id: id(10 + step as u64),
            point: Point3::new(
                radius * (step as f64 * quarter).cos(),
                radius * (step as f64 * quarter).sin(),
                0.0,
            ),
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    let walk = |sense: Sense| Loop {
        internal: false,
        split: None,
        coedges: (0..4)
            .map(|step| Coedge {
                pcurve: None,
                edge: id(20 + step as u64),
                sense,
            })
            .collect(),
    };
    Body {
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
                    sense: Sense::Reversed,
                    loops: vec![walk(Sense::Forward)],
                    tolerance: cadio_model::Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::Sphere {
            centre: Point3::new(0.0, 0.0, 0.0),
            radius,
        }],
        curves,
        tolerance: Tolerance::default(),
    }
}

/// A box above `z = z0`, used as a half-space tool.
fn above(z0: f64) -> Body {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, z0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::polyline(&[
            Point2::new(-10.0, -10.0),
            Point2::new(10.0, -10.0),
            Point2::new(10.0, 10.0),
            Point2::new(-10.0, 10.0),
        ])
        .expect("a square"),
        plane,
        Limit::offset(0.001),
        Limit::offset(20.0),
        Tolerance::default(),
    )
    .expect("a box above")
}

/// The three faces of what is left are the southern hemisphere, the band between the seam and the circle,
/// and the disc that closes it: `(2/3)πR³ = 261.799`, `(2/3)πR²h = 52.360` and
/// `(1/3)·z0·π(R² − z0²) = 25.133`, which sum to `4πR³/3 − πh²(3R − h)/3 = 339.292`.
#[test]
fn a_plane_takes_a_cap_off_a_ball() {
    let (radius, z0): (f64, f64) = (5.0, 1.0);
    let height = radius - z0;
    let cap = std::f64::consts::PI * height * height * (3.0 * radius - height) / 3.0;
    let expected = 4.0 / 3.0 * std::f64::consts::PI * radius.powi(3) - cap;
    let kept = combine_bodies(
        &ball(radius),
        &above(z0),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a plane cuts a ball");
    let mesh = tessellate(&kept, Tolerance::default()).expect("a mesh");
    let from_mesh = mesh_volume(&mesh);
    let from_faces = cadio_kernel::mass::volume(&kept);
    let faces: usize = kept.shells.iter().map(|shell| shell.faces.len()).sum();
    assert_eq!(faces, 3, "the southern hemisphere, the band and the disc");
    assert!(
        (from_faces - expected).abs() <= expected * 1e-2,
        "the cut ball's faces weigh {from_faces} against {expected}"
    );
    assert!(
        (from_mesh - expected).abs() <= expected * 1e-2,
        "the cut ball's mesh weighs {from_mesh} against {expected}"
    );
    assert!(is_closed(&mesh), "the cut ball's mesh closes");
}
