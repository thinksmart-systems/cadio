//! A solid ring torus centred at the origin about the world Z axis.
//!
//! The ring is one analytic `SurfaceDef::Torus` face bounded by its outer equator seam, so
//! its volume `2 π² R r²` and area `4 π² R r` are the surface's own closed forms and its mesh
//! wraps both parameter directions without a seam. A spindle torus (`R <= r`) crosses its own
//! axis and bounds no single solid, so it is refused by name.

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, Face, Loop, Point3, Sense,
    Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

use crate::error::KernelError;

/// Build a closed, manifold torus of `major_radius` and `minor_radius` in the XY plane,
/// centred at the origin with its axis along Z.
pub fn torus(
    major_radius: f64,
    minor_radius: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "tolerance must be positive and finite",
        });
    }
    if !major_radius.is_finite()
        || !minor_radius.is_finite()
        || major_radius <= 0.0
        || minor_radius <= 0.0
    {
        return Err(KernelError::Degenerate {
            what: "a torus needs positive, finite major and minor radii",
        });
    }
    if major_radius <= minor_radius {
        return Err(KernelError::Degenerate {
            what: "a torus needs a major radius greater than its minor radius; a ring that reaches \
                   its own axis bounds no solid",
        });
    }

    let origin = Point3::new(0.0, 0.0, 0.0);
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let outer_point = Point3::new(major_radius + minor_radius, 0.0, 0.0);
    let start = CurveDef::angle_of(origin, axis, outer_point);

    let mut builder = Builder::new();
    let mut body = Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::torus(origin, axis, major_radius, minor_radius)],
        curves: vec![CurveDef::Circle {
            centre: origin,
            normal: axis,
            radius: major_radius + minor_radius,
            start,
            span: std::f64::consts::TAU,
        }],
        tolerance,
    };

    let vertex = builder.id();
    body.vertices.push(Vertex {
        id: vertex,
        point: outer_point,
        tolerance,
    });
    let edge = builder.id();
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [vertex, vertex],
        tolerance,
    });
    let face = builder.id();
    body.shells.push(Shell::new(vec![Face {
        id: face,
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: vec![
                Coedge {
                    pcurve: None,
                    edge,
                    sense: Sense::Forward,
                },
                Coedge {
                    pcurve: None,
                    edge,
                    sense: Sense::Reversed,
                },
            ],
        }],
        domain: Some(Domain::new(
            0.0,
            std::f64::consts::TAU,
            0.0,
            std::f64::consts::TAU,
        )),
        tolerance,
    }]));

    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}
