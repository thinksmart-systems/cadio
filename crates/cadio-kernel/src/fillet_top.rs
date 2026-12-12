//! A constant-radius fillet on one convex plane-plane edge of a prism.
//!
//! A blend is a surface swept along an edge and then *trimmed* where it lands,
//! and the trimming is the interesting half. Here the trimming is closed form
//! rather than iterative: the edge's two adjoining faces are cut back by the
//! radius, each side face loses its corner to a quarter circle, and the fillet is the quarter
//! cylinder between them.
//!
//! Not covered by this single-edge prism closure: general blend ribbons and parting curves,
//! variable-radius laws, conic sections, tangent propagation, and multi-blend vertex
//! setbacks. One convex edge, one radius, refusals with names for the rest.

use cadio_model::{
    Body, Builder, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point2, Point3, Sense,
    Shell, SurfaceDef, SurfaceRef, Tolerance, Vertex,
};

use crate::capability::Capability;
use crate::error::KernelError;

/// Round one convex edge between the top face of a prism and one of its walls.
///
/// `segment` is the profile segment whose top edge is rounded, counted from zero in the
/// profile's own order. The removed material is a quarter cylinder of radius `radius` along
/// that edge, so the volume falls by `length * radius^2 * (1 - pi/4)`.
pub fn fillet_top_edge(
    body: &Body,
    segment: usize,
    radius: f64,
    _tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let Some(sweep) = body.sweep else {
        return Err(KernelError::unsupported(
            Capability::FilletTopEdge,
            "the body was not swept from a profile, so it has no top edge to round",
        ));
    };
    if !(radius.is_finite() && radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a fillet radius is a positive distance",
        });
    }
    let plane = sweep.plane;
    let (z0, z1) = (-sweep.below, sweep.above);
    if radius >= z1 - z0 {
        return Err(KernelError::unsupported(
            Capability::FilletTopEdge,
            "the radius reaches the bottom of the body: that is a different shape",
        ));
    }

    // A body that already carries a blend is left alone: this slice removes one edge's corner
    // from a prism, and building it again from the outline would drop the first fillet
    // without saying so. Two blends that meet at a vertex require multi-blend vertex
    // geometry (`blend.rs`), which this single-edge prism closure refuses.
    if body.surfaces.iter().any(|surface| {
        matches!(
            surface,
            SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. }
        )
    }) {
        return Err(KernelError::unsupported(
            Capability::FilletTopEdge,
            "the body already carries a blend: two fillets that meet at a vertex need vertex \
             geometry this closure refuses",
        ));
    }

    let points = outline_of(body, plane, z0)?;
    let n = points.len();
    if segment >= n {
        return Err(KernelError::Degenerate {
            what: "the outline has no segment with that index",
        });
    }
    let at_a = points[segment];
    let at_b = points[(segment + 1) % n];
    let previous = points[(segment + n - 1) % n];
    let following = points[(segment + 2) % n];

    for (corner, before, after) in [(at_a, previous, at_b), (at_b, at_a, following)] {
        let turn = (corner.x - before.x) * (after.y - corner.y)
            - (corner.y - before.y) * (after.x - corner.x);
        if turn <= 0.0 {
            return Err(KernelError::unsupported(
                Capability::FilletTopEdge,
                "a fillet beside a concave corner lies inside the notch, which needs the \
                 vertex geometry this closure refuses",
            ));
        }
    }

    let length = at_a.distance(at_b);
    let (dx, dy) = ((at_b.x - at_a.x) / length, (at_b.y - at_a.y) / length);
    let inward = Point2::new(-dy, dx);
    for available in [previous.distance(at_a), at_b.distance(following)] {
        if radius >= available {
            return Err(KernelError::unsupported(
                Capability::FilletTopEdge,
                "the radius is longer than the edge beside the filleted one: the side face \
                 would lose its corner, which is outside this closure",
            ));
        }
    }

    // The top face is the outline cut back by the radius along the filleted edge: two of its
    // corners move, and every curve that meets them has to move with them.
    let mut cap_points = points.clone();
    cap_points[segment] = Point2::new(at_a.x + inward.x * radius, at_a.y + inward.y * radius);
    cap_points[(segment + 1) % n] =
        Point2::new(at_b.x + inward.x * radius, at_b.y + inward.y * radius);
    let corner_a = cap_points[segment];
    let corner_b = cap_points[(segment + 1) % n];
    let axis_a = plane.point_at(corner_a.x, corner_a.y, z1 - radius);
    let axis_b = plane.point_at(corner_b.x, corner_b.y, z1 - radius);
    let up = plane.normal;
    let normal_of_arc = plane
        .direction_at(dx, dy)
        .normalized()
        .unwrap_or(plane.normal);

    let mut builder = Builder::new();
    let mut out = Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(0),
        sweep: body.sweep,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance: body.tolerance,
    };
    out.id = builder.id();
    let lift = |point: Point2, z: f64| plane.point_at(point.x, point.y, z);

    let mut bottom = Vec::with_capacity(n);
    let mut top = Vec::with_capacity(n);
    for index in 0..n {
        bottom.push(vertex(&mut builder, &mut out, lift(points[index], z0)));
        top.push(vertex(&mut builder, &mut out, lift(cap_points[index], z1)));
    }
    let wall_a = vertex(&mut builder, &mut out, lift(at_a, z1 - radius));
    let wall_b = vertex(&mut builder, &mut out, lift(at_b, z1 - radius));

    // Every strut's curve runs between the two vertices it names: a curve that says one thing
    // while its edge says another is a face whose area and volume are somebody else's.
    let mut bottom_edges = Vec::with_capacity(n);
    let mut cap_edges = Vec::with_capacity(n);
    for index in 0..n {
        let next = (index + 1) % n;
        bottom_edges.push(strut(
            &mut builder,
            &mut out,
            CurveDef::line(lift(points[index], z0), lift(points[next], z0)),
            [bottom[index], bottom[next]],
        ));
        cap_edges.push(strut(
            &mut builder,
            &mut out,
            CurveDef::line(lift(cap_points[index], z1), lift(cap_points[next], z1)),
            [top[index], top[next]],
        ));
    }
    let tangent = strut(
        &mut builder,
        &mut out,
        CurveDef::line(lift(at_a, z1 - radius), lift(at_b, z1 - radius)),
        [wall_a, wall_b],
    );
    // Each quarter circle turns from the wall to the cap inside the side face's own plane.
    // Which way round matters: the other way is the long arc, which passes a topology check
    // and doubles the face's contribution to the volume.
    let arc_a = strut(
        &mut builder,
        &mut out,
        CurveDef::arc_between(
            axis_a,
            normal_of_arc,
            radius,
            lift(corner_a, z1),
            lift(at_a, z1 - radius),
            true,
        ),
        [top[segment], wall_a],
    );
    let arc_b = strut(
        &mut builder,
        &mut out,
        CurveDef::arc_between(
            axis_b,
            normal_of_arc,
            radius,
            lift(corner_b, z1),
            lift(at_b, z1 - radius),
            true,
        ),
        [top[(segment + 1) % n], wall_b],
    );
    let cap_front = cap_edges[segment];

    let mut verticals = Vec::with_capacity(n);
    for index in 0..n {
        let stop = if index == segment {
            lift(at_a, z1 - radius)
        } else if index == (segment + 1) % n {
            lift(at_b, z1 - radius)
        } else {
            lift(points[index], z1)
        };
        let upper = if index == segment {
            wall_a
        } else if index == (segment + 1) % n {
            wall_b
        } else {
            top[index]
        };
        verticals.push(strut(
            &mut builder,
            &mut out,
            CurveDef::line(lift(points[index], z0), stop),
            [bottom[index], upper],
        ));
    }

    let mut faces = Vec::with_capacity(n + 3);
    faces.push(loop_face(
        &mut builder,
        &mut out,
        SurfaceDef::plane(lift(Point2::new(0.0, 0.0), z0), up * -1.0),
        bottom_edges
            .iter()
            .map(|edge| (*edge, Sense::Forward))
            .collect(),
    ));
    faces.push(loop_face(
        &mut builder,
        &mut out,
        SurfaceDef::plane(lift(Point2::new(0.0, 0.0), z1), up),
        cap_edges
            .iter()
            .rev()
            .map(|edge| (*edge, Sense::Reversed))
            .collect(),
    ));

    for index in 0..n {
        let next = (index + 1) % n;
        let from = points[index];
        let to = points[next];
        let outward = plane
            .direction_at(to.y - from.y, -(to.x - from.x))
            .normalized()
            .unwrap_or(plane.x_axis);
        let surface = SurfaceDef::plane(lift(from, z0), outward);
        let top_edge = if index == segment {
            tangent
        } else {
            cap_edges[index]
        };
        let mut loop_edges = vec![
            (verticals[index], Sense::Forward),
            (top_edge, Sense::Forward),
            (verticals[next], Sense::Reversed),
            (bottom_edges[index], Sense::Reversed),
        ];
        if index == (segment + n - 1) % n {
            loop_edges.insert(2, (arc_a, Sense::Forward));
        } else if index == (segment + 1) % n {
            loop_edges.insert(1, (arc_b, Sense::Reversed));
        }
        faces.push(loop_face(&mut builder, &mut out, surface, loop_edges));
    }

    let axis = plane
        .direction_at(dx, dy)
        .normalized()
        .unwrap_or(plane.x_axis);
    faces.push(loop_face(
        &mut builder,
        &mut out,
        SurfaceDef::cylinder(axis_a, axis, radius),
        vec![
            (tangent, Sense::Reversed),
            (arc_a, Sense::Reversed),
            (cap_front, Sense::Forward),
            (arc_b, Sense::Forward),
        ],
    ));

    out.shells.push(Shell::new(faces));
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(out)
}

/// The outline the prism was swept from, read back from its bottom cap.
fn outline_of(body: &Body, plane: cadio_model::Plane, z0: f64) -> Result<Vec<Point2>, KernelError> {
    let face = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .find(|face| match body.surface(face.surface) {
            Some(SurfaceDef::Plane { origin, normal }) => {
                normal.dot(plane.normal) < -0.9
                    && (cadio_model::Vector3::from(*origin).dot(plane.normal) - z0).abs() < 1e-9
            }
            _ => false,
        })
        .ok_or_else(|| {
            KernelError::unsupported(
                Capability::FilletTopEdge,
                "the body has no flat bottom to read the outline from",
            )
        })?;
    if face.loops.len() != 1 {
        return Err(KernelError::unsupported(
            Capability::FilletTopEdge,
            "an outline with a hole is outside this closure: the hole's rim would meet the \
             fillet with its own vertex geometry",
        ));
    }
    let mut points = Vec::new();
    for coedge in &face.loops[0].coedges {
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        if !matches!(body.curve(edge.curve), Some(CurveDef::Line { .. })) {
            return Err(KernelError::unsupported(
                Capability::FilletTopEdge,
                "a curved edge in the outline would meet the fillet with a curved corner, \
                 which needs the vertex geometry this closure refuses",
            ));
        }
        let end = if coedge.sense == Sense::Forward { 0 } else { 1 };
        let Some(vertex) = body.vertex(edge.vertices[end]) else {
            continue;
        };
        points.push(plane.to_2d(vertex.point));
    }
    if points.len() < 3 {
        return Err(KernelError::unsupported(
            Capability::FilletTopEdge,
            "the outline has fewer than three segments",
        ));
    }
    Ok(points)
}

fn vertex(builder: &mut Builder, body: &mut Body, point: Point3) -> EntityId {
    if let Some(existing) = body.vertices.iter().find(|v| v.point == point) {
        return existing.id;
    }
    let id = builder.id();
    body.vertices.push(Vertex {
        id,
        point,
        tolerance: body.tolerance,
    });
    id
}

fn strut(builder: &mut Builder, body: &mut Body, curve: CurveDef, ends: [EntityId; 2]) -> EntityId {
    body.curves.push(curve);
    let id = builder.id();
    body.edges.push(Edge {
        id,
        curve: CurveRef(body.curves.len() - 1),
        vertices: ends,
        tolerance: body.tolerance,
    });
    id
}

fn loop_face(
    builder: &mut Builder,
    body: &mut Body,
    surface: SurfaceDef,
    coedges: Vec<(EntityId, Sense)>,
) -> Face {
    body.surfaces.push(surface);
    let id = builder.id();
    Face {
        domain: None,
        id,
        surface: SurfaceRef(body.surfaces.len() - 1),
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: coedges
                .into_iter()
                .map(|(edge, sense)| Coedge {
                    pcurve: None,
                    edge,
                    sense,
                })
                .collect(),
        }],
        tolerance: body.tolerance,
    }
}
