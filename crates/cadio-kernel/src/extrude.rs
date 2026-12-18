//! Extrusion: a profile swept between two limits.
//!
//! Supports solid and thin-wall extrusions (`extrude`, `extrude_on`) as well as
//! geometry-limited extrusions (`extrude_to_limit`) for all five `LimitKind` variants.

use std::collections::BTreeSet;

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    Point2, Point3, Profile, Segment, Sense, Shell, SurfaceDef, SurfaceRef, Sweep, Tolerance, Turn,
    Vertex,
};

use crate::capability::{BooleanOperation, Capability, Limit, LimitKind};
use crate::classify::{PointLocation, classify_point, ray_face_hits};
use crate::error::KernelError;
use crate::fuse::{general_fuse, split_solid_by_sheet};
use crate::nurbs_intersect::Bounded;

mod limits;
mod offset;

use limits::{resolve_side_limit, sample_points_in_profile, trim_prism_against_target};
pub use offset::offset_loop_2d;
use offset::resolve_thin_wall_profile;

/// Extrude a profile between two limits.
///
/// The profile is drawn on the xy plane: `limit_a` runs against its normal and
/// `limit_b` along it, which for this plane is -z and +z.
pub fn extrude(
    profile: &Profile,
    limit_a: Limit,
    limit_b: Limit,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    extrude_on(
        profile,
        cadio_model::Plane::xy(),
        limit_a,
        limit_b,
        tolerance,
    )
}

/// Corner join strategy for 2D loop offsetting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JoinMode {
    /// Insert a circular arc at diverging corners.
    Arc,
    /// Extend and intersect diverging segments up to `limit * |delta|` from the vertex;
    /// falls back to a circular arc when the miter ratio exceeds `limit`.
    Miter { limit: f64 },
}

/// Extrude a profile drawn on `plane`, between two offsets along its normal.
///
/// The sweep is the same computation whatever the plane is: the plane only says how a
/// point of the profile becomes a point in space, and which direction is "up".
pub fn extrude_on(
    profile: &Profile,
    plane: cadio_model::Plane,
    limit_a: Limit,
    limit_b: Limit,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if let Err(problem) = profile.check() {
        return Err(KernelError::Degenerate {
            what: problem.words(),
        });
    }
    for limit in [limit_a, limit_b] {
        if limit.kind != LimitKind::OffsetFromProfile {
            return Err(KernelError::unsupported(
                Capability::ExtrudeUntilGeometry,
                "use extrude_to_limit for non-offset limits",
            ));
        }
        if !(limit.offset.is_finite() && limit.offset > 0.0) {
            return Err(KernelError::Degenerate {
                what: "a limit offset must be a positive distance",
            });
        }
    }
    let effective_profile = resolve_thin_wall_profile(profile, limit_a, limit_b, tolerance)?;
    let mut body = build_profile(&effective_profile, plane, limit_a.offset, limit_b.offset);
    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

/// Extrude a profile drawn on `plane` between two arbitrary limits (`OffsetFromProfile`,
/// `UntilGeometry`, `NextAlongAxis`, `LastAlongAxis`, `ThroughNextAlongAxis`), optionally
/// trimmed against `target`.
pub fn extrude_to_limit(
    profile: &Profile,
    plane: cadio_model::Plane,
    limit_a: Limit,
    limit_b: Limit,
    target: Option<&Body>,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if let Err(problem) = profile.check() {
        return Err(KernelError::Degenerate {
            what: problem.words(),
        });
    }
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "tolerance must be finite and positive",
        });
    }
    let effective_profile = resolve_thin_wall_profile(profile, limit_a, limit_b, tolerance)?;

    if limit_a.kind == LimitKind::OffsetFromProfile && limit_b.kind == LimitKind::OffsetFromProfile
    {
        if !(limit_a.offset.is_finite()
            && limit_a.offset >= 0.0
            && limit_b.offset.is_finite()
            && limit_b.offset >= 0.0)
        {
            return Err(KernelError::Degenerate {
                what: "a limit offset must be finite and non-negative",
            });
        }
        if limit_a.offset + limit_b.offset <= tolerance.linear() {
            return Err(KernelError::Degenerate {
                what: "the extrusion span must be positive",
            });
        }
        let mut body = build_profile(&effective_profile, plane, limit_a.offset, limit_b.offset);
        crate::pcurve::fill_pcurves(&mut body);
        crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
            check: error.check(),
        })?;
        return Ok(body);
    }

    let target_body = target.ok_or(KernelError::Degenerate {
        what: "extrude_to_limit requires a target body for non-offset limits",
    })?;
    if !matches!(target_body.kind, BodyKind::Solid | BodyKind::Sheet)
        || target_body
            .shells
            .iter()
            .all(|shell| shell.faces.is_empty())
    {
        return Err(KernelError::Degenerate {
            what: "target body must be a non-empty Solid or Sheet",
        });
    }

    let samples = sample_points_in_profile(&effective_profile);
    if samples.is_empty() {
        return Err(KernelError::Degenerate {
            what: "could not sample an interior point of the profile",
        });
    }
    let probe_2d = samples[0];

    let side_a = resolve_side_limit(
        limit_a,
        plane,
        plane.normal * -1.0,
        &samples,
        target_body,
        tolerance,
    )?;
    let side_b = resolve_side_limit(
        limit_b,
        plane,
        plane.normal,
        &samples,
        target_body,
        tolerance,
    )?;

    let below = side_a.reach;
    let above = side_b.reach;
    if below + above <= tolerance.linear() {
        return Err(KernelError::Degenerate {
            what: "the extrusion span must be positive",
        });
    }

    let mut body = build_profile(&effective_profile, plane, below, above);
    crate::pcurve::fill_pcurves(&mut body);

    let needs_trim = side_a.needs_trim || side_b.needs_trim;
    if needs_trim {
        let probe_z = if above > tolerance.linear() * 4.0 {
            (0.25 * side_b.min_hit.unwrap_or(above)).max(tolerance.linear() * 4.0)
        } else {
            -((0.25 * side_a.min_hit.unwrap_or(below)).max(tolerance.linear() * 4.0))
        };
        let probe_3d = plane.point_at(probe_2d.x, probe_2d.y, probe_z);
        body = trim_prism_against_target(&body, target_body, probe_3d, tolerance)?;
    }

    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

/// Sweep a closed loop of lines and arcs between two offsets.
///
/// One path for every profile, so a rectangle is the four-line case of it rather than
/// a separate builder that can drift from it. A line contributes a planar lateral
/// face; an arc a cylindrical one; consecutive lateral faces share the seam edge
/// between them, which is why a body with one arc (a cylinder) uses the same edge
/// twice and a body with four segments shares four seams.
fn build_profile(profile: &Profile, plane: cadio_model::Plane, below: f64, above: f64) -> Body {
    let (z0, z1) = (-below, above);
    let loops = profile.loops().to_vec();

    let scale = loops
        .iter()
        .flatten()
        .map(|segment| segment.start().distance(Point2::new(0.0, 0.0)))
        .fold(0.0f64, f64::max)
        .max(below.max(above))
        .max(1.0);
    let mut builder = Builder::new();
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(0),
        // The sweep is a fact about the body, so the fillet can ask instead of guessing
        // which direction is "up" for it.
        sweep: Some(Sweep {
            plane,
            below,
            above,
        }),
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance: Tolerance::for_scale(2.0 * scale),
    };
    body.id = builder.id();

    // A profile point and a distance along the normal become a point in space; every
    // direction below goes through the same frame, so nothing has to know about z.
    let at = |point: Point2, z: f64| plane.point_at(point.x, point.y, z);

    let mut outline = Vec::new();
    let mut laterals: Vec<Face> = Vec::new();
    let mut bottom_loops: Vec<Vec<(EntityId, Sense)>> = Vec::with_capacity(loops.len());
    let mut top_loops: Vec<Vec<(EntityId, Sense)>> = Vec::with_capacity(loops.len());

    // Every loop is swept the same way: `Profile::check()` guarantees outer loops run CCW and holes
    // run CW, so the solid material always lies to the left of each directed segment.
    for segments in &loops {
        let n = segments.len();
        let mut bottom_vertices = Vec::with_capacity(n);
        let mut top_vertices = Vec::with_capacity(n);
        for segment in segments {
            let point = segment.start();
            outline.push(point);
            bottom_vertices.push(vertex(&mut builder, &mut body, at(point, z0)));
            top_vertices.push(vertex(&mut builder, &mut body, at(point, z1)));
        }

        let mut bottom_edges = Vec::with_capacity(n);
        let mut top_edges = Vec::with_capacity(n);
        for (i, segment) in segments.iter().enumerate() {
            let next = (i + 1) % n;
            let rim = |z| match *segment {
                Segment::Line { from, to } => CurveDef::line(at(from, z), at(to, z)),
                Segment::Arc {
                    centre,
                    radius,
                    from,
                    to,
                    turn,
                } => CurveDef::arc_between(
                    at(centre, z),
                    plane.normal,
                    radius,
                    at(from, z),
                    at(to, z),
                    matches!(turn, Turn::Ccw),
                ),
            };
            bottom_edges.push(strut(
                &mut builder,
                &mut body,
                rim(z0),
                [bottom_vertices[i], bottom_vertices[next]],
            ));
            top_edges.push(strut(
                &mut builder,
                &mut body,
                rim(z1),
                [top_vertices[i], top_vertices[next]],
            ));
        }

        let seams: Vec<EntityId> = (0..n)
            .map(|i| {
                let from = segments[i].start();
                strut(
                    &mut builder,
                    &mut body,
                    CurveDef::line(at(from, z0), at(from, z1)),
                    [bottom_vertices[i], top_vertices[i]],
                )
            })
            .collect();

        for (i, segment) in segments.iter().enumerate() {
            let next = (i + 1) % n;
            // The box the face stands over: a straight wall's four corners, or a cylinder's own
            // angle span and the height between the two limits. The march seeds from this box, so a
            // wall that stated the whole plane or the whole cylinder would seed everywhere.
            let (surface, domain) = match *segment {
                Segment::Line { from, to } => {
                    // the outward direction is the segment's own, turned a quarter turn
                    // in the plane's frame
                    let outward = plane
                        .direction_at(to.y - from.y, -(to.x - from.x))
                        .normalized()
                        .unwrap_or(plane.x_axis);
                    let surface = SurfaceDef::plane(at(from, z0), outward);
                    let corners = [at(from, z0), at(to, z0), at(to, z1), at(from, z1)];
                    let domain = box_of(&surface, &corners);
                    (surface, domain)
                }
                Segment::Arc {
                    centre,
                    radius,
                    from,
                    ..
                } => {
                    let surface = SurfaceDef::cylinder(at(centre, z0), plane.normal, radius);
                    let (right, up) = CurveDef::basis(plane.normal);
                    let spoke = plane.direction_at(from.x - centre.x, from.y - centre.y);
                    let theta = spoke.dot(up).atan2(spoke.dot(right));
                    let span = segment.sweep();
                    let (low, high) = (theta.min(theta + span), theta.max(theta + span));
                    // Both caps use these axes up to sign. Arc endpoints alone can
                    // collapse a disk drawn with two semicircles to a line in UV.
                    for (k, axis) in [right, up, right * -1., up * -1.].into_iter().enumerate() {
                        let angle = k as f64 * std::f64::consts::FRAC_PI_2;
                        if (angle - low).rem_euclid(std::f64::consts::TAU) <= high - low {
                            outline.push(Point2::new(
                                centre.x + radius * axis.dot(plane.x_axis),
                                centre.y + radius * axis.dot(plane.y_axis()),
                            ));
                        }
                    }
                    let domain = Domain::new(low, high, 0.0, z1 - z0);
                    (surface, Some(domain))
                }
            };
            let mut lateral = face(
                &mut builder,
                &mut body,
                surface,
                domain,
                vec![
                    (seams[i], Sense::Forward),
                    (top_edges[i], Sense::Forward),
                    (seams[next], Sense::Reversed),
                    (bottom_edges[i], Sense::Reversed),
                ],
            );
            // A cylinder's surface normal points radially away from its axis, whereas material always
            // lies to the left of each directed profile segment. Therefore `Turn::Ccw` arcs bound
            // convex walls (material inside, `Sense::Forward`), and `Turn::Cw` arcs — whether in a
            // clockwise hole or a concave outer notch — bound concave walls (material outside,
            // `Sense::Reversed`).
            if matches!(segment, Segment::Arc { turn: Turn::Cw, .. }) {
                lateral.sense = Sense::Reversed;
            }
            laterals.push(lateral);
        }

        bottom_loops.push(
            bottom_edges
                .iter()
                .map(|edge| (*edge, Sense::Forward))
                .collect(),
        );
        top_loops.push(
            top_edges
                .iter()
                .rev()
                .map(|edge| (*edge, Sense::Reversed))
                .collect(),
        );
    }

    let bottom_surface = SurfaceDef::plane(at(Point2::new(0.0, 0.0), z0), plane.normal * -1.0);
    let top_surface = SurfaceDef::plane(at(Point2::new(0.0, 0.0), z1), plane.normal);
    let bottom_box = box_of(
        &bottom_surface,
        &outline.iter().map(|p| at(*p, z0)).collect::<Vec<_>>(),
    );
    let top_box = box_of(
        &top_surface,
        &outline.iter().map(|p| at(*p, z1)).collect::<Vec<_>>(),
    );
    laterals.push(multi_loop_face(
        &mut builder,
        &mut body,
        bottom_surface,
        bottom_box,
        bottom_loops,
    ));
    laterals.push(multi_loop_face(
        &mut builder,
        &mut body,
        top_surface,
        top_box,
        top_loops,
    ));

    body.shells.push(Shell::new(laterals));
    body
}

/// An edge on an explicit curve, between two vertices.
/// The vertex at a point, created once: two segments meeting at a corner share it.
fn vertex(builder: &mut Builder, body: &mut Body, point: Point3) -> EntityId {
    if let Some(existing) = body
        .vertices
        .iter()
        .find(|existing| existing.point == point)
    {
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

fn strut(
    builder: &mut Builder,
    body: &mut Body,
    curve: CurveDef,
    vertices: [EntityId; 2],
) -> EntityId {
    let id = builder.id();
    let reference = CurveRef(body.curves.len());
    body.curves.push(curve);
    body.edges.push(Edge {
        id,
        curve: reference,
        vertices,
        tolerance: body.tolerance,
    });
    id
}

/// A face on a surface, bounded by one loop of coedges.
fn multi_loop_face(
    builder: &mut Builder,
    body: &mut Body,
    surface: SurfaceDef,
    domain: Option<Domain>,
    loops: Vec<Vec<(EntityId, Sense)>>,
) -> Face {
    let id = builder.id();
    let reference = SurfaceRef(body.surfaces.len());
    body.surfaces.push(surface);
    Face {
        domain,
        id,
        surface: reference,
        sense: Sense::Forward,
        loops: loops
            .into_iter()
            .enumerate()
            .map(|(index, coedges)| Loop {
                // The profile's own convention: the outer boundary first, then its holes.
                internal: index > 0,
                split: None,
                coedges: coedges
                    .into_iter()
                    .map(|(edge, sense)| Coedge {
                        pcurve: None,
                        edge,
                        sense,
                    })
                    .collect(),
            })
            .collect(),
        tolerance: body.tolerance,
    }
}

/// The box a face is built over, read from the points that bound it.
///
/// The projection is the march's own: `Analytic` inverts a point into the surface's parameters, so the
/// box this states is the box the march will search, not a second convention that can drift from it.
pub(crate) fn box_of(surface: &SurfaceDef, points: &[Point3]) -> Option<Domain> {
    let wide = Domain::new(-1e6, 1e6, -1e6, 1e6);
    let bounded = crate::nurbs_intersect::Analytic {
        surface,
        domain: wide,
    };
    let mut low = (f64::MAX, f64::MAX);
    let mut high = (f64::MIN, f64::MIN);
    for point in points {
        let (u, v) = bounded.invert(*point, 1e-6)?;
        low = (low.0.min(u), low.1.min(v));
        high = (high.0.max(u), high.1.max(v));
    }
    Some(Domain::new(low.0, high.0, low.1, high.1))
}

fn face(
    builder: &mut Builder,
    body: &mut Body,
    surface: SurfaceDef,
    domain: Option<Domain>,
    coedges: Vec<(EntityId, Sense)>,
) -> Face {
    let id = builder.id();
    let reference = SurfaceRef(body.surfaces.len());
    body.surfaces.push(surface);
    Face {
        domain,
        id,
        surface: reference,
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
