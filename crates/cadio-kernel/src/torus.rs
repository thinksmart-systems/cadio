//! A solid ring torus centred at the origin about the world Z axis.
//!
//! The ring is one analytic `SurfaceDef::Torus` face with equator and meridian seams, so
//! its volume `2 π² R r²` and area `4 π² R r` are the surface's own closed forms and its mesh
//! wraps both parameter directions without a seam. A spindle torus (`R <= r`) crosses its own
//! axis and bounds no single solid, so it is refused by name.

use std::f64::consts::TAU;

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, Face, Loop, PCurve, Point2,
    Point3, Sense, Shell, SolidBoundary, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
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
    let mut builder = Builder::new();
    let mut edges = Vec::with_capacity(2);
    let mut vertices = Vec::with_capacity(1);
    let mut surfaces = Vec::with_capacity(1);
    let mut curves = Vec::with_capacity(2);
    let outer_shell = build_torus_shell(
        &mut builder,
        origin,
        axis,
        major_radius,
        minor_radius,
        Sense::Forward,
        tolerance,
        &mut edges,
        &mut vertices,
        &mut surfaces,
        &mut curves,
    );
    let body = Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![outer_shell],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance,
    };
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

/// Build a closed, manifold hollow torus (toroidal tube) centred at the origin in the XY plane
/// with its axis along Z.
///
/// Consists of an outward-facing outer `SurfaceDef::Torus` shell at `outer_minor_radius` and an
/// inward-facing inner `SurfaceDef::Torus` cavity shell at `inner_minor_radius`.
pub fn torus_tube(
    major_radius: f64,
    outer_minor_radius: f64,
    inner_minor_radius: f64,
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
        || !outer_minor_radius.is_finite()
        || !inner_minor_radius.is_finite()
        || major_radius <= 0.0
        || outer_minor_radius <= 0.0
        || inner_minor_radius <= 0.0
    {
        return Err(KernelError::Degenerate {
            what: "a hollow torus needs positive, finite major, outer minor, and inner minor radii",
        });
    }
    if major_radius <= outer_minor_radius {
        return Err(KernelError::Degenerate {
            what: "a hollow torus needs a major radius greater than its outer minor radius; a ring \
                   that reaches its own axis bounds no solid",
        });
    }
    if inner_minor_radius >= outer_minor_radius {
        return Err(KernelError::Degenerate {
            what: "a hollow torus needs an inner minor radius strictly smaller than its outer minor \
                   radius",
        });
    }

    let origin = Point3::new(0.0, 0.0, 0.0);
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let mut builder = Builder::new();
    let mut edges = Vec::with_capacity(4);
    let mut vertices = Vec::with_capacity(2);
    let mut surfaces = Vec::with_capacity(2);
    let mut curves = Vec::with_capacity(4);
    let owner = builder.id();
    let mut outer_shell = build_torus_shell(
        &mut builder,
        origin,
        axis,
        major_radius,
        outer_minor_radius,
        Sense::Forward,
        tolerance,
        &mut edges,
        &mut vertices,
        &mut surfaces,
        &mut curves,
    );
    outer_shell.boundary = Some(SolidBoundary::Outer(owner));
    let mut inner_shell = build_torus_shell(
        &mut builder,
        origin,
        axis,
        major_radius,
        inner_minor_radius,
        Sense::Reversed,
        tolerance,
        &mut edges,
        &mut vertices,
        &mut surfaces,
        &mut curves,
    );
    inner_shell.boundary = Some(SolidBoundary::Void(owner));
    let body = Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![outer_shell, inner_shell],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance,
    };
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

#[allow(clippy::too_many_arguments)]
fn build_torus_shell(
    builder: &mut Builder,
    origin: Point3,
    axis: Vector3,
    major_radius: f64,
    minor_radius: f64,
    sense: Sense,
    tolerance: Tolerance,
    edges: &mut Vec<Edge>,
    vertices: &mut Vec<Vertex>,
    surfaces: &mut Vec<SurfaceDef>,
    curves: &mut Vec<CurveDef>,
) -> Shell {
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

    let equator_ref = CurveRef(curves.len());
    curves.push(equator);
    let meridian_ref = CurveRef(curves.len());
    curves.push(meridian);
    let surface_ref = SurfaceRef(surfaces.len());
    surfaces.push(SurfaceDef::torus(origin, axis, major_radius, minor_radius));

    let vertex = builder.id();
    vertices.push(Vertex {
        id: vertex,
        point: outer_point,
        tolerance,
    });
    let along_u = Edge {
        id: builder.id(),
        curve: equator_ref,
        vertices: [vertex, vertex],
        tolerance,
    };
    let along_v = Edge {
        id: builder.id(),
        curve: meridian_ref,
        vertices: [vertex, vertex],
        tolerance,
    };
    let along_u_id = along_u.id;
    let along_v_id = along_v.id;
    edges.push(along_u);
    edges.push(along_v);

    // Each seam has two distinct images on opposite sides of the unwrapped
    // parameter rectangle. PCurves follow the edge, even on the return leg.
    let side = |edge, edge_sense, from, to| Coedge {
        edge,
        sense: edge_sense,
        pcurve: Some(PCurve::Line2 { from, to }),
    };
    let p00 = Point2::new(0., 0.);
    let p10 = Point2::new(TAU, 0.);
    let p11 = Point2::new(TAU, TAU);
    let p01 = Point2::new(0., TAU);
    let face = Face {
        id: builder.id(),
        surface: surface_ref,
        sense,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: vec![
                side(along_u_id, Sense::Forward, p00, p10),
                side(along_v_id, Sense::Forward, p10, p11),
                side(along_u_id, Sense::Reversed, p01, p11),
                side(along_v_id, Sense::Reversed, p00, p01),
            ],
        }],
        domain: Some(Domain::new(0., TAU, 0., TAU)),
        tolerance,
    };
    Shell::new(vec![face])
}
