//! An elliptical boundary contributes its exact vector area.

use cadio_kernel::mass;
use cadio_model::{
    Body, Builder, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell,
    SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};
use std::f64::consts::PI;

/// A single planar face whose one loop is a full ellipse: the flat "washer" whose area the
/// vector-area integral should return.
fn elliptical_disc(major: f64, minor: f64) -> Body {
    let mut builder = Builder::new();
    let normal = Vector3::new(0.0, 0.0, 1.0);
    let x_axis = Vector3::new(1.0, 0.0, 0.0);
    let centre = Point3::new(1.0, 2.0, 0.0);
    let curve = CurveDef::ellipse(centre, normal, x_axis, major, minor);
    let start = curve.point_at(0.0);
    let vertex = Vertex {
        id: builder.id(),
        point: start,
        tolerance: cadio_model::Tolerance::default(),
    };
    let edge = Edge {
        id: builder.id(),
        curve: CurveRef(0),
        vertices: [vertex.id, vertex.id],
        tolerance: cadio_model::Tolerance::default(),
    };
    let face = Face {
        domain: None,
        id: builder.id(),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: vec![Coedge {
                pcurve: None,
                edge: edge.id,
                sense: Sense::Forward,
            }],
        }],
        tolerance: cadio_model::Tolerance::default(),
    };
    let _: EntityId = vertex.id;
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![Shell { faces: vec![face] }],
        edges: vec![edge],
        vertices: vec![vertex],
        surfaces: vec![SurfaceDef::Plane {
            origin: centre,
            normal,
        }],
        curves: vec![curve],
        tolerance: Tolerance::default(),
    }
}

#[test]
fn an_elliptical_boundary_encloses_pi_a_b() {
    let body = elliptical_disc(3.0, 2.0);
    let area = mass::area(&body);
    let expected = PI * 3.0 * 2.0;
    assert!(
        (area - expected).abs() <= 1e-9,
        "the area is {area} against {expected}"
    );
}
