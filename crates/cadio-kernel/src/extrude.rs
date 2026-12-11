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
    if !(tolerance.linear.is_finite()
        && tolerance.linear > 0.0
        && tolerance.angular.is_finite()
        && tolerance.angular > 0.0)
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
        if limit_a.offset + limit_b.offset <= tolerance.linear {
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
    if below + above <= tolerance.linear {
        return Err(KernelError::Degenerate {
            what: "the extrusion span must be positive",
        });
    }

    let mut body = build_profile(&effective_profile, plane, below, above);
    crate::pcurve::fill_pcurves(&mut body);

    let needs_trim = side_a.needs_trim || side_b.needs_trim;
    if needs_trim {
        let probe_z = if above > tolerance.linear * 4.0 {
            (0.25 * side_b.min_hit.unwrap_or(above)).max(tolerance.linear * 4.0)
        } else {
            -((0.25 * side_a.min_hit.unwrap_or(below)).max(tolerance.linear * 4.0))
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
            bottom_vertices.push(vertex(&mut builder, &mut body, at(point, z0)));
            top_vertices.push(vertex(&mut builder, &mut body, at(point, z1)));
        }

        let mut bottom_edges = Vec::with_capacity(n);
        let mut top_edges = Vec::with_capacity(n);
        for (i, segment) in segments.iter().enumerate() {
            let next = (i + 1) % n;
            match *segment {
                Segment::Line { from, to } => {
                    bottom_edges.push(strut(
                        &mut builder,
                        &mut body,
                        CurveDef::line(at(from, z0), at(to, z0)),
                        [bottom_vertices[i], bottom_vertices[next]],
                    ));
                    top_edges.push(strut(
                        &mut builder,
                        &mut body,
                        CurveDef::line(at(from, z1), at(to, z1)),
                        [top_vertices[i], top_vertices[next]],
                    ));
                }
                Segment::Arc {
                    centre,
                    radius,
                    from,
                    to,
                    turn,
                } => {
                    let up = plane.normal;
                    let ccw = matches!(turn, Turn::Ccw);
                    bottom_edges.push(strut(
                        &mut builder,
                        &mut body,
                        CurveDef::arc_between(
                            at(centre, z0),
                            up,
                            radius,
                            at(from, z0),
                            at(to, z0),
                            ccw,
                        ),
                        [bottom_vertices[i], bottom_vertices[next]],
                    ));
                    top_edges.push(strut(
                        &mut builder,
                        &mut body,
                        CurveDef::arc_between(
                            at(centre, z1),
                            up,
                            radius,
                            at(from, z1),
                            at(to, z1),
                            ccw,
                        ),
                        [top_vertices[i], top_vertices[next]],
                    ));
                }
            }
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

    let outline: Vec<cadio_model::Point2> = loops
        .iter()
        .flatten()
        .map(|segment| segment.start())
        .collect();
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

    body.shells.push(Shell { faces: laterals });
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

// ---------------------------------------------------------------------------
// Thin-wall 2D offset
// ---------------------------------------------------------------------------

fn resolve_thin_wall_profile(
    profile: &Profile,
    limit_a: Limit,
    limit_b: Limit,
    tolerance: Tolerance,
) -> Result<Profile, KernelError> {
    for limit in [limit_a, limit_b] {
        if !(limit.thickness.is_finite() && limit.thickness >= 0.0) {
            return Err(KernelError::Degenerate {
                what: "a limit wall thickness must be finite and non-negative",
            });
        }
    }
    if limit_a.thickness > 0.0
        && limit_b.thickness > 0.0
        && (limit_a.thickness - limit_b.thickness).abs() > tolerance.linear
    {
        return Err(KernelError::Degenerate {
            what: "wall thickness on both limits must match within tolerance",
        });
    }
    let thickness = limit_a.thickness.max(limit_b.thickness);
    if thickness == 0.0 {
        return Ok(profile.clone());
    }

    let outer = &profile.loops()[0];
    let inner_ccw = offset_loop_2d(outer, thickness, JoinMode::Arc)?;
    let thin = if profile.loops().len() == 1 {
        let inner_cw = reverse_loop_2d(&inner_ccw);
        Profile::from_loops(vec![outer.clone(), inner_cw])
    } else {
        let inner_profile = Profile::from_segments(inner_ccw);
        if let Err(problem) = inner_profile.check() {
            return Err(KernelError::Degenerate {
                what: problem.words(),
            });
        }
        crate::profiles::subtract_profiles(profile, &inner_profile, tolerance)?
    };
    if let Err(problem) = thin.check() {
        return Err(KernelError::Degenerate {
            what: problem.words(),
        });
    }
    Ok(thin)
}

/// Reverse the traversal direction of a closed 2D loop (CCW <-> CW).
fn reverse_loop_2d(segments: &[Segment]) -> Vec<Segment> {
    segments
        .iter()
        .rev()
        .map(|seg| match *seg {
            Segment::Line { from, to } => Segment::Line { from: to, to: from },
            Segment::Arc {
                centre,
                radius,
                from,
                to,
                turn,
            } => Segment::Arc {
                centre,
                radius,
                from: to,
                to: from,
                turn: match turn {
                    Turn::Ccw => Turn::Cw,
                    Turn::Cw => Turn::Ccw,
                },
            },
        })
        .collect()
}

/// Offset a closed 2D loop of lines and arcs to its left by `delta` (`delta > 0` offsets a CCW
/// loop inward).
pub fn offset_loop_2d(
    segments: &[Segment],
    delta: f64,
    join: JoinMode,
) -> Result<Vec<Segment>, KernelError> {
    const EPS: f64 = 1e-9;
    if segments.is_empty() || !delta.is_finite() {
        return Err(KernelError::Degenerate {
            what: "cannot offset an empty or non-finite loop",
        });
    }
    if delta.abs() <= 1e-12 {
        return Ok(segments.to_vec());
    }

    if segments.len() == 1 {
        let Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } = segments[0]
        else {
            return Err(KernelError::Degenerate {
                what: "a single-segment loop must be a full circle arc",
            });
        };
        let r_prime = if matches!(turn, Turn::Ccw) {
            radius - delta
        } else {
            radius + delta
        };
        if !r_prime.is_finite() || r_prime <= EPS {
            return Err(KernelError::Degenerate {
                what: "thin-wall thickness collapses an arc in the profile",
            });
        }
        let scale = r_prime / radius;
        let from_prime = Point2::new(
            centre.x + (from.x - centre.x) * scale,
            centre.y + (from.y - centre.y) * scale,
        );
        let to_prime = if from.distance(to) <= EPS {
            from_prime
        } else {
            Point2::new(
                centre.x + (to.x - centre.x) * scale,
                centre.y + (to.y - centre.y) * scale,
            )
        };
        return Ok(vec![Segment::Arc {
            centre,
            radius: r_prime,
            from: from_prime,
            to: to_prime,
            turn,
        }]);
    }

    let n = segments.len();
    let mut raw: Vec<Segment> = Vec::with_capacity(n);
    for seg in segments {
        raw.push(offset_single_segment_2d(*seg, delta, EPS)?);
    }

    // Track whether each segment in `raw` was trimmed at start/end; we build `joined` in order.
    let mut trimmed = raw.clone();
    // First pass: resolve corners between `trimmed[prev]` and `trimmed[i]`, inserting join arcs
    // where segments diverge.
    let mut join_arcs: Vec<Option<Vec<Segment>>> = vec![None; n];
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let t0 = seg_end_tangent(&segments[prev]);
        let t1 = seg_start_tangent(&segments[i]);
        let cross = t0.0 * t1.1 - t0.1 * t1.0;
        let dot = t0.0 * t1.0 + t0.1 * t1.1;
        let p0 = trimmed[prev].end();
        let p1 = trimmed[i].start();

        if (cross.abs() <= 1e-10 && dot > 0.0) || p0.distance(p1) <= EPS {
            // Tangential or coincident: snap endpoints cleanly.
            let snap = match (trimmed[prev], trimmed[i]) {
                (Segment::Line { .. }, Segment::Arc { .. }) => p1,
                (Segment::Arc { .. }, Segment::Line { .. }) => p0,
                _ => Point2::new(0.5 * (p0.x + p1.x), 0.5 * (p0.y + p1.y)),
            };
            set_seg_end(&mut trimmed[prev], snap);
            set_seg_start(&mut trimmed[i], snap);
        } else if delta * cross > 0.0 {
            // Converging corner: trim at exact 2D intersection.
            if let Some(hit) = intersect_corner_2d(trimmed[prev], trimmed[i], p0, p1) {
                set_seg_end(&mut trimmed[prev], hit);
                set_seg_start(&mut trimmed[i], hit);
            }
        } else {
            // Diverging corner: miter if requested and within limit, else circular arc(s).
            let v = segments[i].start();
            let miter_ok = match join {
                JoinMode::Arc => false,
                JoinMode::Miter { limit } => {
                    let cos_half = ((1.0 + dot) * 0.5).clamp(0.0, 1.0).sqrt();
                    cos_half > 1e-6 && (1.0 / cos_half) <= limit
                }
            };
            if miter_ok && let Some(hit) = intersect_corner_2d(trimmed[prev], trimmed[i], p0, p1) {
                set_seg_end(&mut trimmed[prev], hit);
                set_seg_start(&mut trimmed[i], hit);
                continue;
            }
            let turn = if delta > 0.0 { Turn::Cw } else { Turn::Ccw };
            join_arcs[i] = Some(split_arc_if_needed(v, delta.abs(), p0, p1, turn));
        }
    }

    // Collect trimmed segments + inserted join arcs, tracking each segment's original raw segment.
    let mut pairs: Vec<(Segment, Segment)> = Vec::with_capacity(n * 2);
    for i in 0..n {
        if let Some(arcs) = join_arcs[i].take() {
            for arc in arcs {
                pairs.push((arc, arc));
            }
        }
        if !is_collapsed_segment(&trimmed[i], &raw[i], EPS) {
            pairs.push((trimmed[i], raw[i]));
        }
    }

    // Iteratively repair any gaps left by dropped collapsed segments.
    repair_loop_gaps(&mut pairs, EPS)?;
    let mut out: Vec<Segment> = pairs.into_iter().map(|(seg, _)| seg).collect();

    // Self-intersection cleanup for non-adjacent segments.
    cleanup_self_intersections(&mut out, delta, EPS)?;

    if out.len() < 2 {
        return Err(KernelError::Degenerate {
            what: "thin-wall thickness collapses the profile",
        });
    }

    // Enforce exact endpoint continuity.
    let m = out.len();
    for i in 0..m {
        let next = (i + 1) % m;
        let end = out[i].end();
        let start = out[next].start();
        if end.distance(start) > EPS {
            let mid = Point2::new(0.5 * (end.x + start.x), 0.5 * (end.y + start.y));
            set_seg_end(&mut out[i], mid);
            set_seg_start(&mut out[next], mid);
        } else if end != start {
            set_seg_start(&mut out[next], end);
        }
    }

    if delta > 0.0 && signed_area_2d(&out) <= EPS {
        return Err(KernelError::Degenerate {
            what: "thin-wall thickness collapses the profile area",
        });
    }
    Ok(out)
}

fn offset_single_segment_2d(seg: Segment, delta: f64, eps: f64) -> Result<Segment, KernelError> {
    match seg {
        Segment::Line { from, to } => {
            let dx = to.x - from.x;
            let dy = to.y - from.y;
            let len = (dx * dx + dy * dy).sqrt();
            if len <= eps {
                return Err(KernelError::Degenerate {
                    what: "the profile has a segment of zero length",
                });
            }
            let nx = -dy / len;
            let ny = dx / len;
            Ok(Segment::Line {
                from: Point2::new(from.x + delta * nx, from.y + delta * ny),
                to: Point2::new(to.x + delta * nx, to.y + delta * ny),
            })
        }
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            let r_prime = if matches!(turn, Turn::Ccw) {
                radius - delta
            } else {
                radius + delta
            };
            if !r_prime.is_finite() || r_prime <= eps {
                return Err(KernelError::Degenerate {
                    what: "thin-wall thickness collapses an arc in the profile",
                });
            }
            let scale = r_prime / radius;
            Ok(Segment::Arc {
                centre,
                radius: r_prime,
                from: Point2::new(
                    centre.x + (from.x - centre.x) * scale,
                    centre.y + (from.y - centre.y) * scale,
                ),
                to: Point2::new(
                    centre.x + (to.x - centre.x) * scale,
                    centre.y + (to.y - centre.y) * scale,
                ),
                turn,
            })
        }
    }
}

fn seg_start_tangent(seg: &Segment) -> (f64, f64) {
    match *seg {
        Segment::Line { from, to } => norm2(to.x - from.x, to.y - from.y),
        Segment::Arc {
            centre, from, turn, ..
        } => {
            let (rx, ry) = norm2(from.x - centre.x, from.y - centre.y);
            match turn {
                Turn::Ccw => (-ry, rx),
                Turn::Cw => (ry, -rx),
            }
        }
    }
}

fn seg_end_tangent(seg: &Segment) -> (f64, f64) {
    match *seg {
        Segment::Line { from, to } => norm2(to.x - from.x, to.y - from.y),
        Segment::Arc {
            centre, to, turn, ..
        } => {
            let (rx, ry) = norm2(to.x - centre.x, to.y - centre.y);
            match turn {
                Turn::Ccw => (-ry, rx),
                Turn::Cw => (ry, -rx),
            }
        }
    }
}

fn norm2(x: f64, y: f64) -> (f64, f64) {
    let len = (x * x + y * y).sqrt();
    if len <= 1e-15 {
        (1.0, 0.0)
    } else {
        (x / len, y / len)
    }
}

fn set_seg_start(seg: &mut Segment, p: Point2) {
    match seg {
        Segment::Line { from, .. } | Segment::Arc { from, .. } => *from = p,
    }
}

fn set_seg_end(seg: &mut Segment, p: Point2) {
    match seg {
        Segment::Line { to, .. } | Segment::Arc { to, .. } => *to = p,
    }
}

fn split_arc_if_needed(
    centre: Point2,
    radius: f64,
    from: Point2,
    to: Point2,
    turn: Turn,
) -> Vec<Segment> {
    let seg = Segment::Arc {
        centre,
        radius,
        from,
        to,
        turn,
    };
    let sweep = seg.sweep();
    if sweep.abs() <= std::f64::consts::PI + 1e-9 {
        vec![seg]
    } else {
        let a0 = (from.y - centre.y).atan2(from.x - centre.x);
        let amid = a0 + 0.5 * sweep;
        let mid = Point2::new(
            centre.x + radius * amid.cos(),
            centre.y + radius * amid.sin(),
        );
        vec![
            Segment::Arc {
                centre,
                radius,
                from,
                to: mid,
                turn,
            },
            Segment::Arc {
                centre,
                radius,
                from: mid,
                to,
                turn,
            },
        ]
    }
}

fn is_collapsed_segment(trimmed: &Segment, raw: &Segment, eps: f64) -> bool {
    match (*trimmed, *raw) {
        (Segment::Line { from: f1, to: t1 }, Segment::Line { from: f0, to: t0 }) => {
            let dx1 = t1.x - f1.x;
            let dy1 = t1.y - f1.y;
            let dx0 = t0.x - f0.x;
            let dy0 = t0.y - f0.y;
            (dx1 * dx1 + dy1 * dy1).sqrt() <= eps || (dx1 * dx0 + dy1 * dy0) <= 0.0
        }
        (Segment::Arc { from, to, .. }, _) => from.distance(to) <= eps,
        _ => false,
    }
}

fn intersect_corner_2d(a: Segment, b: Segment, hint_a: Point2, hint_b: Point2) -> Option<Point2> {
    let hint = Point2::new(0.5 * (hint_a.x + hint_b.x), 0.5 * (hint_a.y + hint_b.y));
    let candidates = intersect_unbounded_2d(a, b);
    candidates
        .into_iter()
        .min_by(|p, q| p.distance(hint).total_cmp(&q.distance(hint)))
}

fn intersect_unbounded_2d(a: Segment, b: Segment) -> Vec<Point2> {
    match (a, b) {
        (Segment::Line { from: a0, to: a1 }, Segment::Line { from: b0, to: b1 }) => {
            let dax = a1.x - a0.x;
            let day = a1.y - a0.y;
            let dbx = b1.x - b0.x;
            let dby = b1.y - b0.y;
            let denom = dax * dby - day * dbx;
            if denom.abs() <= 1e-12 {
                return Vec::new();
            }
            let t = ((b0.x - a0.x) * dby - (b0.y - a0.y) * dbx) / denom;
            vec![Point2::new(a0.x + t * dax, a0.y + t * day)]
        }
        (Segment::Line { from, to }, Segment::Arc { centre, radius, .. })
        | (Segment::Arc { centre, radius, .. }, Segment::Line { from, to }) => {
            line_circle_intersect_2d(from, to, centre, radius)
        }
        (
            Segment::Arc {
                centre: c1,
                radius: r1,
                ..
            },
            Segment::Arc {
                centre: c2,
                radius: r2,
                ..
            },
        ) => circle_circle_intersect_2d(c1, r1, c2, r2),
    }
}

fn line_circle_intersect_2d(p0: Point2, p1: Point2, centre: Point2, radius: f64) -> Vec<Point2> {
    let dx = p1.x - p0.x;
    let dy = p1.y - p0.y;
    let a = dx * dx + dy * dy;
    if a <= 1e-24 {
        return Vec::new();
    }
    let fx = p0.x - centre.x;
    let fy = p0.y - centre.y;
    let b = 2.0 * (fx * dx + fy * dy);
    let c = fx * fx + fy * fy - radius * radius;
    let disc = b * b - 4.0 * a * c;
    if disc < -1e-10 * a * radius * radius {
        return Vec::new();
    }
    let disc = disc.max(0.0).sqrt();
    let t1 = (-b - disc) / (2.0 * a);
    let t2 = (-b + disc) / (2.0 * a);
    let mut res = vec![Point2::new(p0.x + t1 * dx, p0.y + t1 * dy)];
    if (t2 - t1).abs() > 1e-12 {
        res.push(Point2::new(p0.x + t2 * dx, p0.y + t2 * dy));
    }
    res
}

fn circle_circle_intersect_2d(c1: Point2, r1: f64, c2: Point2, r2: f64) -> Vec<Point2> {
    let dx = c2.x - c1.x;
    let dy = c2.y - c1.y;
    let d = (dx * dx + dy * dy).sqrt();
    if d <= 1e-12 || d > r1 + r2 + 1e-9 || d < (r1 - r2).abs() - 1e-9 {
        return Vec::new();
    }
    let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h_sq = (r1 * r1 - a * a).max(0.0);
    let h = h_sq.sqrt();
    let xm = c1.x + a * dx / d;
    let ym = c1.y + a * dy / d;
    let rx = -dy * (h / d);
    let ry = dx * (h / d);
    let p1 = Point2::new(xm + rx, ym + ry);
    let p2 = Point2::new(xm - rx, ym - ry);
    if h <= 1e-12 { vec![p1] } else { vec![p1, p2] }
}

fn repair_loop_gaps(pairs: &mut Vec<(Segment, Segment)>, eps: f64) -> Result<(), KernelError> {
    let mut changed = true;
    let mut guard = 0;
    while changed && pairs.len() >= 2 && guard < 32 {
        changed = false;
        guard += 1;
        let m = pairs.len();
        for i in 0..m {
            let prev = (i + m - 1) % m;
            let p0 = pairs[prev].0.end();
            let p1 = pairs[i].0.start();
            if p0.distance(p1) > eps * 100.0
                && let Some(hit) = intersect_corner_2d(pairs[prev].0, pairs[i].0, p0, p1)
            {
                set_seg_end(&mut pairs[prev].0, hit);
                set_seg_start(&mut pairs[i].0, hit);
                if is_collapsed_segment(&pairs[prev].0, &pairs[prev].1, eps) {
                    pairs.remove(prev);
                    changed = true;
                    break;
                }
                if is_collapsed_segment(&pairs[i].0, &pairs[i].1, eps) {
                    pairs.remove(i);
                    changed = true;
                    break;
                }
            }
        }
    }
    if pairs.len() < 2 {
        return Err(KernelError::Degenerate {
            what: "thin-wall thickness collapses the profile",
        });
    }
    Ok(())
}

fn point_on_bounded_segment_2d(seg: Segment, p: Point2, eps: f64) -> Option<f64> {
    match seg {
        Segment::Line { from, to } => {
            let dx = to.x - from.x;
            let dy = to.y - from.y;
            let len_sq = dx * dx + dy * dy;
            if len_sq <= eps * eps {
                return None;
            }
            let t = ((p.x - from.x) * dx + (p.y - from.y) * dy) / len_sq;
            if t < 1e-6 || t > 1.0 - 1e-6 {
                return None;
            }
            let proj = Point2::new(from.x + t * dx, from.y + t * dy);
            if proj.distance(p) <= eps * 10.0 {
                Some(t)
            } else {
                None
            }
        }
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            if (p.distance(centre) - radius).abs() > eps * 10.0 {
                return None;
            }
            let a0 = (from.y - centre.y).atan2(from.x - centre.x);
            let sweep = Segment::Arc {
                centre,
                radius,
                from,
                to,
                turn,
            }
            .sweep();
            let ap = (p.y - centre.y).atan2(p.x - centre.x);
            let mut rel = ap - a0;
            if matches!(turn, Turn::Ccw) {
                while rel < 0.0 {
                    rel += std::f64::consts::TAU;
                }
                while rel >= std::f64::consts::TAU {
                    rel -= std::f64::consts::TAU;
                }
                let t = rel / sweep;
                (t > 1e-6 && t < 1.0 - 1e-6).then_some(t)
            } else {
                while rel > 0.0 {
                    rel -= std::f64::consts::TAU;
                }
                while rel <= -std::f64::consts::TAU {
                    rel += std::f64::consts::TAU;
                }
                let t = rel / sweep;
                (t > 1e-6 && t < 1.0 - 1e-6).then_some(t)
            }
        }
    }
}

fn cleanup_self_intersections(
    segs: &mut Vec<Segment>,
    delta: f64,
    eps: f64,
) -> Result<(), KernelError> {
    let mut guard = 0;
    while guard < 16 {
        guard += 1;
        let m = segs.len();
        if m < 4 {
            break;
        }
        let mut found: Option<(usize, usize, Point2)> = None;
        'outer: for i in 0..m {
            for j in (i + 2)..m {
                if i == 0 && j == m - 1 {
                    continue;
                }
                for hit in intersect_unbounded_2d(segs[i], segs[j]) {
                    if point_on_bounded_segment_2d(segs[i], hit, eps).is_some()
                        && point_on_bounded_segment_2d(segs[j], hit, eps).is_some()
                    {
                        found = Some((i, j, hit));
                        break 'outer;
                    }
                }
            }
        }
        let Some((i, j, hit)) = found else {
            break;
        };
        // Two candidate sub-loops: [i..=j] vs [j..m, 0..=i]. Keep the one with positive area
        // (when delta > 0) and larger area.
        let mut loop_a = Vec::new();
        let mut seg_i_a = segs[i];
        set_seg_start(&mut seg_i_a, hit);
        loop_a.push(seg_i_a);
        loop_a.extend_from_slice(&segs[(i + 1)..j]);
        let mut seg_j_a = segs[j];
        set_seg_end(&mut seg_j_a, hit);
        loop_a.push(seg_j_a);

        let mut loop_b = Vec::new();
        let mut seg_j_b = segs[j];
        set_seg_start(&mut seg_j_b, hit);
        loop_b.push(seg_j_b);
        loop_b.extend_from_slice(&segs[(j + 1)..m]);
        loop_b.extend_from_slice(&segs[..i]);
        let mut seg_i_b = segs[i];
        set_seg_end(&mut seg_i_b, hit);
        loop_b.push(seg_i_b);

        let area_a = signed_area_2d(&loop_a);
        let area_b = signed_area_2d(&loop_b);
        let choose_a = if delta > 0.0 {
            area_a > area_b && area_a > eps
        } else {
            area_a.abs() > area_b.abs()
        };
        *segs = if choose_a { loop_a } else { loop_b };
    }
    if segs.len() < 2 {
        return Err(KernelError::Degenerate {
            what: "thin-wall thickness collapses the profile",
        });
    }
    Ok(())
}

fn signed_area_2d(segs: &[Segment]) -> f64 {
    segs.iter()
        .map(|seg| match *seg {
            Segment::Line { from, to } => 0.5 * (from.x * to.y - to.x * from.y),
            Segment::Arc {
                centre,
                radius,
                from,
                to,
                turn,
            } => {
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let a1 = a0
                    + Segment::Arc {
                        centre,
                        radius,
                        from,
                        to,
                        turn,
                    }
                    .sweep();
                0.5 * (radius * centre.x * (a1.sin() - a0.sin())
                    - radius * centre.y * (a1.cos() - a0.cos())
                    + radius * radius * (a1 - a0))
            }
        })
        .sum()
}

// ---------------------------------------------------------------------------
// Limit extrude (`extrude_to_limit`) helpers
// ---------------------------------------------------------------------------

struct SideLimitPlan {
    reach: f64,
    min_hit: Option<f64>,
    needs_trim: bool,
}

fn resolve_side_limit(
    limit: Limit,
    plane: cadio_model::Plane,
    default_dir: cadio_model::Vector3,
    samples: &[Point2],
    target: &Body,
    tolerance: Tolerance,
) -> Result<SideLimitPlan, KernelError> {
    if limit.kind == LimitKind::OffsetFromProfile {
        if !(limit.offset.is_finite() && limit.offset >= 0.0) {
            return Err(KernelError::Degenerate {
                what: "a limit offset must be finite and non-negative",
            });
        }
        return Ok(SideLimitPlan {
            reach: limit.offset,
            min_hit: None,
            needs_trim: false,
        });
    }

    let dir = if limit.reversed {
        default_dir * -1.0
    } else {
        default_dir
    };

    let mut per_ray_hits: Vec<Vec<f64>> = Vec::new();
    for p2 in samples {
        let origin = plane.point_at(p2.x, p2.y, 0.0);
        let mut ts: Vec<f64> = Vec::new();
        for shell in &target.shells {
            for face in &shell.faces {
                for hit in ray_face_hits(target, face, origin, dir, tolerance) {
                    if hit.t > tolerance.linear {
                        ts.push(hit.t);
                    }
                }
            }
        }
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() <= tolerance.linear * 4.0);
        if !ts.is_empty() {
            per_ray_hits.push(ts);
        }
    }

    if per_ray_hits.is_empty() {
        return Err(KernelError::Degenerate {
            what: "extrusion ray misses the target body completely",
        });
    }

    let target_slack = target_extent_along(target, plane.origin, dir).max(1.0);
    let min_first = per_ray_hits
        .iter()
        .map(|h| h[0])
        .fold(f64::INFINITY, f64::min);
    let max_first = per_ray_hits.iter().map(|h| h[0]).fold(0.0f64, f64::max);
    let max_all = per_ray_hits
        .iter()
        .flatten()
        .copied()
        .fold(0.0f64, f64::max);

    match limit.kind {
        LimitKind::NextAlongAxis => {
            if (max_first - min_first).abs() <= tolerance.linear * 4.0 {
                Ok(SideLimitPlan {
                    reach: max_first,
                    min_hit: Some(min_first),
                    needs_trim: false,
                })
            } else {
                Ok(SideLimitPlan {
                    reach: max_first + target_slack * 0.5,
                    min_hit: Some(min_first),
                    needs_trim: true,
                })
            }
        }
        LimitKind::ThroughNextAlongAxis => {
            let max_through = per_ray_hits
                .iter()
                .map(|h| if h.len() >= 2 { h[1] } else { h[0] })
                .fold(0.0f64, f64::max);
            Ok(SideLimitPlan {
                reach: max_through,
                min_hit: Some(min_first),
                needs_trim: false,
            })
        }
        LimitKind::LastAlongAxis => Ok(SideLimitPlan {
            reach: max_all,
            min_hit: Some(min_first),
            needs_trim: false,
        }),
        LimitKind::UntilGeometry => {
            let flat_hit = (max_first - min_first).abs() <= tolerance.linear * 4.0
                && per_ray_hits.iter().all(|h| h.len() == 1);
            if flat_hit {
                Ok(SideLimitPlan {
                    reach: max_first,
                    min_hit: Some(min_first),
                    needs_trim: false,
                })
            } else {
                let min_second = per_ray_hits
                    .iter()
                    .filter_map(|h| h.get(1).copied())
                    .fold(f64::INFINITY, f64::min);
                let reach =
                    if min_second.is_finite() && min_second > max_first + tolerance.linear * 4.0 {
                        0.5 * (max_first + min_second)
                    } else {
                        max_all + target_slack
                    };
                Ok(SideLimitPlan {
                    reach,
                    min_hit: Some(min_first),
                    needs_trim: true,
                })
            }
        }
        LimitKind::OffsetFromProfile => unreachable!(),
    }
}

fn target_extent_along(target: &Body, origin: Point3, dir: cadio_model::Vector3) -> f64 {
    let mut min_d = f64::INFINITY;
    let mut max_d = f64::NEG_INFINITY;
    for v in &target.vertices {
        let d = (v.point - origin).dot(dir);
        min_d = min_d.min(d);
        max_d = max_d.max(d);
    }
    if min_d.is_finite() && max_d.is_finite() {
        (max_d - min_d).abs().max(1.0)
    } else {
        10.0
    }
}

fn trim_prism_against_target(
    prism: &Body,
    target: &Body,
    probe: Point3,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let fused = match target.kind {
        BodyKind::Sheet => {
            if let Ok(res) = split_solid_by_sheet(prism, target, true, true, tolerance) {
                res
            } else {
                let mut picked = None;
                for (kf, kb) in [(true, false), (false, true)] {
                    if let Ok(res) = split_solid_by_sheet(prism, target, kf, kb, tolerance)
                        && matches!(
                            classify_point(&res.body, probe, tolerance),
                            Ok(PointLocation::Inside)
                        )
                    {
                        picked = Some(res);
                        break;
                    }
                }
                match picked {
                    Some(res) => res,
                    None => split_solid_by_sheet(prism, target, true, true, tolerance)?,
                }
            }
        }
        BodyKind::Solid => {
            let op = match classify_point(target, probe, tolerance)? {
                PointLocation::Inside => BooleanOperation::Intersection,
                PointLocation::Outside | PointLocation::OnBoundary { .. } => {
                    BooleanOperation::Removal
                }
            };
            general_fuse(prism, target, op, tolerance)?
        }
        BodyKind::Wire => {
            return Err(KernelError::Degenerate {
                what: "cannot trim extrusion against a wire body",
            });
        }
        BodyKind::NonManifold => {
            return Err(KernelError::Degenerate {
                what: "cannot trim extrusion against a non-manifold body",
            });
        }
    };

    if fused.body.shells.len() <= 1 {
        return Ok(fused.body);
    }

    for shell in &fused.body.shells {
        let mut candidate = fused.body.clone();
        candidate.shells = vec![shell.clone()];
        let used_edges: BTreeSet<EntityId> = shell
            .faces
            .iter()
            .flat_map(|f| &f.loops)
            .flat_map(|l| &l.coedges)
            .map(|c| c.edge)
            .collect();
        candidate.edges.retain(|e| used_edges.contains(&e.id));
        let used_vertices: BTreeSet<EntityId> = candidate
            .edges
            .iter()
            .flat_map(|e| [e.vertices[0], e.vertices[1]])
            .collect();
        candidate.vertices.retain(|v| used_vertices.contains(&v.id));
        if matches!(
            classify_point(&candidate, probe, tolerance),
            Ok(PointLocation::Inside)
        ) {
            return Ok(candidate);
        }
    }

    Ok(fused.body)
}

fn sample_points_in_profile(profile: &Profile) -> Vec<Point2> {
    let (low, high) = profile.bounds();
    let dx = high[0] - low[0];
    let dy = high[1] - low[1];
    let mut pts = Vec::new();
    for ix in 1..=5 {
        for iy in 1..=5 {
            let p = Point2::new(
                low[0] + dx * (ix as f64) / 6.0,
                low[1] + dy * (iy as f64) / 6.0,
            );
            if point_in_profile_2d(profile, p) {
                pts.push(p);
            }
        }
    }
    if pts.is_empty() {
        // Fallback for narrow/thin-wall profiles: nudge segment midpoints inward along the
        // midpoint's left normal across decreasing step fractions.
        let min_span = dx.min(dy).max(1e-6);
        for scale in [0.05, 0.01, 0.002, 0.0005] {
            let eps = (min_span * scale).max(1e-6);
            for seg in &profile.loops()[0] {
                let mid = seg_midpoint_2d(*seg);
                let t = seg_midpoint_tangent(*seg);
                let inward = Point2::new(mid.x - t.1 * eps, mid.y + t.0 * eps);
                if point_in_profile_2d(profile, inward) {
                    pts.push(inward);
                }
            }
            if !pts.is_empty() {
                break;
            }
        }
    }
    pts
}

fn seg_midpoint_tangent(seg: Segment) -> (f64, f64) {
    match seg {
        Segment::Line { from, to } => norm2(to.x - from.x, to.y - from.y),
        Segment::Arc {
            centre, from, turn, ..
        } => {
            let a0 = (from.y - centre.y).atan2(from.x - centre.x);
            let amid = a0 + 0.5 * seg.sweep();
            let (rx, ry) = (amid.cos(), amid.sin());
            match turn {
                Turn::Ccw => (-ry, rx),
                Turn::Cw => (ry, -rx),
            }
        }
    }
}

fn seg_midpoint_2d(seg: Segment) -> Point2 {
    match seg {
        Segment::Line { from, to } => Point2::new(0.5 * (from.x + to.x), 0.5 * (from.y + to.y)),
        Segment::Arc {
            centre,
            radius,
            from,
            ..
        } => {
            let a0 = (from.y - centre.y).atan2(from.x - centre.x);
            let amid = a0 + 0.5 * seg.sweep();
            Point2::new(
                centre.x + radius * amid.cos(),
                centre.y + radius * amid.sin(),
            )
        }
    }
}

fn point_in_profile_2d(profile: &Profile, p: Point2) -> bool {
    let loops = profile.loops();
    if loops.is_empty() || !point_in_loop_2d(&loops[0], p) {
        return false;
    }
    for hole in &loops[1..] {
        if point_in_loop_2d(hole, p) {
            return false;
        }
    }
    true
}

fn point_in_loop_2d(segs: &[Segment], p: Point2) -> bool {
    // Sample each arc into 16 chords for fast, robust 2D ray-casting parity.
    let mut inside = false;
    let mut ray_cross = |a: Point2, b: Point2| {
        if (a.y > p.y) != (b.y > p.y) {
            let x_int = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x_int {
                inside = !inside;
            }
        }
    };
    for seg in segs {
        match *seg {
            Segment::Line { from, to } => ray_cross(from, to),
            Segment::Arc {
                centre,
                radius,
                from,
                ..
            } => {
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let sweep = seg.sweep();
                let steps = 16;
                let mut prev = from;
                for k in 1..=steps {
                    let ang = a0 + sweep * (k as f64) / (steps as f64);
                    let curr =
                        Point2::new(centre.x + radius * ang.cos(), centre.y + radius * ang.sin());
                    ray_cross(prev, curr);
                    prev = curr;
                }
            }
        }
    }
    inside
}
