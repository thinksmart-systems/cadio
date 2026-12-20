//! A solid ring torus centred at the origin about the world Z axis.
//!
//! The ring is one analytic `SurfaceDef::Torus` face with equator and meridian seams, so
//! its volume `2 π² R r²` and area `4 π² R r` are the surface's own closed forms and its mesh
//! wraps both parameter directions without a seam. A spindle torus (`R <= r`) crosses its own
//! axis and bounds no single solid, so it is refused by name.

use std::f64::consts::TAU;

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, Face, Loop, PCurve, Point2,
    Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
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
    let (radial, _) = CurveDef::basis(axis);
    let tube_centre = origin + radial * major_radius;
    let outer_point = origin + radial * (major_radius + minor_radius);
    let normal = radial.cross(axis);
    let equator = CurveDef::circle(origin, axis, major_radius + minor_radius);
    let meridian = CurveDef::arc(
        tube_centre,
        normal,
        minor_radius,
        CurveDef::angle_of(tube_centre, normal, outer_point),
        TAU,
    );

    let mut builder = Builder::new();
    let vertex = builder.id();
    let mut seam = |curve| Edge {
        id: builder.id(),
        curve,
        vertices: [vertex, vertex],
        tolerance,
    };
    let along_u = seam(CurveRef(0));
    let along_v = seam(CurveRef(1));

    // Each seam has two distinct images on opposite sides of the unwrapped
    // parameter rectangle. PCurves follow the edge, even on the return leg.
    let side = |edge, sense, from, to| Coedge {
        edge,
        sense,
        pcurve: Some(PCurve::Line2 { from, to }),
    };
    let p00 = Point2::new(0., 0.);
    let p10 = Point2::new(TAU, 0.);
    let p11 = Point2::new(TAU, TAU);
    let p01 = Point2::new(0., TAU);
    let face = Face {
        id: builder.id(),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: vec![
                side(along_u.id, Sense::Forward, p00, p10),
                side(along_v.id, Sense::Forward, p10, p11),
                side(along_u.id, Sense::Reversed, p01, p11),
                side(along_v.id, Sense::Reversed, p00, p01),
            ],
        }],
        domain: Some(Domain::new(0., TAU, 0., TAU)),
        tolerance,
    };
    let body = Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![Shell::new(vec![face])],
        edges: vec![along_u, along_v],
        vertices: vec![Vertex {
            id: vertex,
            point: outer_point,
            tolerance,
        }],
        surfaces: vec![SurfaceDef::torus(origin, axis, major_radius, minor_radius)],
        curves: vec![equator, meridian],
        tolerance,
    };
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}
