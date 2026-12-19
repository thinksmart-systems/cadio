//! Revolve: a profile turned a full or partial turn about a world axis.
//!
//! A profile of straight segments drawn on a plane that contains the axis sweeps, one
//! face per segment: a plane annulus (or annular sector) when the segment runs across the
//! axis, a cylinder when it runs along it, and a cone when it runs between the two. Full
//! turns close each vertex's orbit into a circle; partial turns (`0 < |angle| < 2π`) close
//! the solid with exact planar start and end cap faces carrying the profile's straight
//! edges at `0` and `angle_radians`.
//!
//! Exactness is the point again: volume is Pappus's theorem and area is the sum of the
//! frustum terms (plus the two profile caps for a partial turn), so nothing here is
//! tessellated. A full turn may touch the axis at a profile corner, sweeping a solid cone
//! apex or disc cap without a hole; a partial turn still refuses that contact, and a profile
//! that crosses into negative radius is refused. What is *not* in this closure is refused by
//! name rather than approximated: an arc (which would sweep a torus), a profile with holes,
//! a profile that crosses the axis, a plane that does not contain the axis, and zero,
//! over-turn, or self-intersecting angles.

use cadio_model::{
    Axis, Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    Plane, Point2, Point3, Profile, Segment, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance,
    Vector3, Vertex,
};

use crate::capability::Capability;
use crate::error::KernelError;

/// One profile vertex's orbit: the circle it sweeps, and the edge and seam vertex that
/// stand for it.
#[derive(Clone, Copy)]
struct Orbit {
    edge: EntityId,
}

/// How close a profile vertex must be to the axis to count as lying on it.
const AXIS_EPS: f64 = 1e-9;

/// Validate profile, plane, and axis containment invariants shared by full and partial revolves.
fn validate_revolve_inputs(
    profile: &Profile,
    plane: Plane,
    axis: Axis,
    tolerance: Tolerance,
    allow_axis_contact: bool,
) -> Result<(Vec<Segment>, Vector3, Vec<Point3>), KernelError> {
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "tolerance must be positive and finite",
        });
    }
    if let Err(problem) = profile.check() {
        return Err(KernelError::Degenerate {
            what: problem.words(),
        });
    }
    if profile.loops().len() != 1 || !profile.holes().is_empty() {
        return Err(KernelError::unsupported(
            Capability::Revolve,
            "a profile with holes would turn into a cavity bounded by a torus; that is not \
             this closure",
        ));
    }
    let segments = profile.segments().to_vec();
    if segments.len() < 3 {
        return Err(KernelError::unsupported(
            Capability::Revolve,
            "a revolve needs a profile with a face, not a line or a point",
        ));
    }
    if segments
        .iter()
        .any(|segment| !matches!(segment, Segment::Line { .. }))
    {
        return Err(KernelError::unsupported(
            Capability::Revolve,
            "an arc would turn into a torus; that is not this closure",
        ));
    }

    let u = axis.vector();
    // The axis line has to *lie in* the profile's plane, which is two conditions: the axis
    // is parallel to the plane, and the plane passes through the axis. Testing only the
    // first lets a plane at x = 5 through, and a straight segment in it sweeps a
    // hyperboloid, not a plane, cylinder or cone.
    let parallel = u.dot(plane.normal).abs() <= 1e-9;
    let through = plane.offset_of(Point3::new(0.0, 0.0, 0.0)).abs() <= tolerance.linear().max(1e-9);
    if !parallel || !through {
        return Err(KernelError::unsupported(
            Capability::Revolve,
            "the profile's plane must contain the axis, or a straight segment would sweep a \
             hyperboloid",
        ));
    }

    // Every vertex on one side of the axis; a full turn may touch the axis at a vertex,
    // while crossing to the other side always folds the solid through itself.
    let axis_2d = Point2::new(u.dot(plane.x_axis), u.dot(plane.y_axis()));
    let mut side = 0.0f64;
    for segment in &segments {
        for point in [segment.start(), segment.end()] {
            let signed = axis_2d.x * point.y - axis_2d.y * point.x;
            if signed.abs() <= AXIS_EPS {
                if !allow_axis_contact {
                    return Err(KernelError::unsupported(
                        Capability::Revolve,
                        "a profile that touches the axis is outside this closure",
                    ));
                }
                continue;
            }
            if side == 0.0 {
                side = signed.signum();
            } else if signed.signum() != side {
                return Err(KernelError::unsupported(
                    Capability::Revolve,
                    "a profile that crosses the axis is outside this closure",
                ));
            }
        }
    }

    let points: Vec<Point3> = segments
        .iter()
        .map(|segment| {
            let start = segment.start();
            plane.point_at(start.x, start.y, 0.0)
        })
        .collect();

    Ok((segments, u, points))
}

/// Rotate `point` about unit axis `u` (passing through the origin) by `angle` radians.
fn turn_point(point: Point3, u: Vector3, angle: f64) -> Point3 {
    let (sin, cos) = angle.sin_cos();
    let v = Vector3::from(point);
    let rotated = v * cos + u.cross(v) * sin + u * (u.dot(v) * (1.0 - cos));
    Point3::new(rotated.x, rotated.y, rotated.z)
}

/// Rotate direction vector `dir` about unit axis `u` by `angle` radians.
fn turn_dir(dir: Vector3, u: Vector3, angle: f64) -> Vector3 {
    let (sin, cos) = angle.sin_cos();
    dir * cos + u.cross(dir) * sin + u * (u.dot(dir) * (1.0 - cos))
}

/// Analytic surface and outward sense swept by one straight profile segment `a -> b`.
fn swept_surface_and_sense(
    plane: Plane,
    u: Vector3,
    segment: &Segment,
    a: Point3,
    b: Point3,
) -> (SurfaceDef, Sense) {
    let (ta, ra) = axial_radius(a, u);
    let (tb, rb) = axial_radius(b, u);
    let outward = outward_direction(plane, segment);
    let mid = Point3::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5, (a.z + b.z) * 0.5);

    if (ta - tb).abs() <= 1e-9 {
        let normal = if outward.dot(u) < 0.0 { u * -1.0 } else { u };
        (
            SurfaceDef::Plane {
                origin: mid,
                normal,
            },
            Sense::Forward,
        )
    } else if (ra - rb).abs() <= 1e-9 {
        let along = Vector3::from(a).dot(u);
        let origin = Point3::new(u.x * along, u.y * along, u.z * along);
        let radial = Vector3::new(a.x - origin.x, a.y - origin.y, a.z - origin.z);
        let sense = if radial.dot(outward) > 0.0 {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        (
            SurfaceDef::Cylinder {
                origin,
                axis: u,
                radius: ra,
            },
            sense,
        )
    } else {
        let slope = (rb - ra) / (tb - ta);
        let apex_along = ta - ra / slope;
        let apex = Point3::new(u.x * apex_along, u.y * apex_along, u.z * apex_along);
        let (e1, _) = CurveDef::basis(u);
        let reference = if ra > AXIS_EPS { a } else { b };
        let radial = {
            let d = Vector3::new(
                reference.x - apex.x,
                reference.y - apex.y,
                reference.z - apex.z,
            );
            let along = d.dot(u);
            let r = d - u * along;
            r.normalized().unwrap_or(e1)
        };
        let canonical = (radial - u * slope).normalized().unwrap_or(radial);
        let sense = if canonical.dot(outward) > 0.0 {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        (
            SurfaceDef::Cone {
                apex,
                axis: u,
                slope,
            },
            sense,
        )
    }
}

/// Revolve a profile a full turn about `axis`.
pub fn revolve(
    profile: &Profile,
    plane: Plane,
    axis: Axis,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let (segments, u, points) = validate_revolve_inputs(profile, plane, axis, tolerance, true)?;

    let mut builder = Builder::new();
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(0),
        // The solid is not one sweep of a profile, so it records none: a fillet would
        // have to refuse it rather than interpret it, which is what its record means.
        sweep: None,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance,
    };
    body.id = builder.id();

    let mut orbits: Vec<Option<Orbit>> = Vec::with_capacity(points.len());
    for point in &points {
        let along = Vector3::from(*point).dot(u);
        let centre = Point3::new(u.x * along, u.y * along, u.z * along);
        let radius = point.distance(centre);
        let vertex = builder.id();
        body.vertices.push(Vertex {
            id: vertex,
            point: *point,
            tolerance: body.tolerance,
        });
        if radius <= AXIS_EPS {
            // A corner on the axis is one point, not a zero-radius circle: the apex vertex
            // carries it and the cone or disc face reaches the axis without a seam or hole.
            orbits.push(None);
            continue;
        }
        let start = CurveDef::angle_of(centre, u, *point);
        let curve = body.curves.len();
        body.curves.push(CurveDef::Circle {
            centre,
            normal: u,
            radius,
            start,
            span: std::f64::consts::TAU,
        });
        // A closed circle ends where it starts, so its edge names one vertex twice.
        let edge = builder.id();
        body.edges.push(Edge {
            id: edge,
            curve: CurveRef(curve),
            vertices: [vertex, vertex],
            tolerance: body.tolerance,
        });
        orbits.push(Some(Orbit { edge }));
    }

    let mut faces: Vec<Face> = Vec::with_capacity(segments.len());
    for (index, segment) in segments.iter().enumerate() {
        let next = (index + 1) % segments.len();
        let (a, b) = (points[index], points[next]);
        let orbit_a = orbits.get(index).copied().flatten();
        let orbit_b = orbits.get(next).copied().flatten();
        // A segment along the axis sweeps no face; the two discs or cone faces around it
        // meet on their own rims and close the solid on the axis itself.
        if orbit_a.is_none() && orbit_b.is_none() {
            continue;
        }
        let (_, ra) = axial_radius(a, u);
        let (_, rb) = axial_radius(b, u);
        let (surface, sense) = swept_surface_and_sense(plane, u, segment, a, b);

        let planar = matches!(surface, SurfaceDef::Plane { .. });
        let corners: Vec<Point3> = [a, b]
            .into_iter()
            .flat_map(|point| {
                let steps = [
                    0.0,
                    std::f64::consts::FRAC_PI_2,
                    std::f64::consts::PI,
                    -std::f64::consts::FRAC_PI_2,
                ];
                steps.map(move |angle| turn_point(point, u, angle))
            })
            .collect();
        // A cone's parameter inverse has no angle at its apex, so bound the box from the
        // rim corners alone; the full turn is stated below anyway.
        let bounded: Vec<Point3> = if planar {
            corners
        } else {
            corners
                .into_iter()
                .filter(|point| axial_radius(*point, u).1 > AXIS_EPS)
                .collect()
        };
        let domain = if bounded.is_empty() {
            None
        } else {
            crate::extrude::box_of(&surface, &bounded)
        }
        .map(|box_| {
            if planar {
                box_
            } else {
                Domain::new(box_.u0, box_.u0 + std::f64::consts::TAU, box_.v0, box_.v1)
            }
        });
        let surface_ref = SurfaceRef(body.surfaces.len());
        body.surfaces.push(surface);
        // Each circle is one edge shared by exactly two faces, so it runs the same way on
        // the profile and the other way on the next one — one forward, one reversed, which
        // is what the closure check demands. An axis endpoint contributes no circle.
        let mut loops = Vec::new();
        if let Some(orbit_a) = orbit_a {
            loops.push((orbit_a.edge, Sense::Reversed));
        }
        if let Some(orbit_b) = orbit_b {
            loops.push((orbit_b.edge, Sense::Forward));
        }
        // A planar annulus has an outer loop and an inner one. The inner one **says so** (a hole in the ring), and
        // the order is kept outer-first as well, so a reader that predates the flag still reads the same areas.
        let inner_is_first = planar && loops.len() == 2 && ra < rb;
        if inner_is_first {
            loops.swap(0, 1);
        }
        let id = builder.id();
        faces.push(Face {
            domain,
            id,
            surface: surface_ref,
            sense,
            loops: loops
                .into_iter()
                .enumerate()
                .map(|(index, (edge, sense))| Loop {
                    internal: planar && index == 1,
                    split: None,
                    coedges: vec![Coedge {
                        pcurve: None,
                        edge,
                        sense,
                    }],
                })
                .collect(),
            tolerance: body.tolerance,
        });
    }

    body.shells.push(Shell::new(faces));
    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

/// Revolve a profile by `angle_radians` about `axis`.
///
/// Supports partial turns (`0 < |angle_radians| < 2π`) closed with exact planar start and end
/// cap faces, as well as full turns (`±2π`, delegating to [`revolve`]). Zero, non-finite,
/// over-turn (`|angle_radians| > 2π`), and near-full-turn self-overlapping angles are refused
/// explicitly.
pub fn revolve_angle(
    profile: &Profile,
    plane: Plane,
    axis: Axis,
    angle_radians: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if !angle_radians.is_finite() {
        return Err(KernelError::Degenerate {
            what: "revolve angle must be finite",
        });
    }
    let abs_angle = angle_radians.abs();
    let angle_tol = tolerance.angular().max(1e-9);
    if abs_angle <= angle_tol {
        return Err(KernelError::unsupported(
            Capability::Revolve,
            "a zero revolve angle sweeps no solid",
        ));
    }
    if abs_angle > std::f64::consts::TAU + 1e-9 {
        return Err(KernelError::unsupported(
            Capability::Revolve,
            "revolve angle exceeds a full turn (2*pi), which would self-intersect",
        ));
    }
    if (abs_angle - std::f64::consts::TAU).abs() <= 1e-9 {
        return revolve(profile, plane, axis, tolerance);
    }

    let (segments, u, start_points) =
        validate_revolve_inputs(profile, plane, axis, tolerance, false)?;
    let n = segments.len();

    // Refuse angles so small that an arc's chord is within linear tolerance, or so close to
    // 2*pi that start and end caps collide within linear tolerance.
    let gap_angle = std::f64::consts::TAU - abs_angle;
    for &pt in &start_points {
        let (_, r) = axial_radius(pt, u);
        let chord_start_end = 2.0 * r * (abs_angle * 0.5).sin();
        if abs_angle < std::f64::consts::PI && chord_start_end <= tolerance.linear() {
            return Err(KernelError::Degenerate {
                what: "revolve angle is too small for the profile's radius and tolerance",
            });
        }
        let chord_gap = 2.0 * r * (gap_angle * 0.5).sin();
        if abs_angle > std::f64::consts::PI && chord_gap <= tolerance.linear() {
            return Err(KernelError::unsupported(
                Capability::Revolve,
                "partial revolve angle leaves start and end caps within tolerance \
                 (near self-intersection)",
            ));
        }
    }

    let end_points: Vec<Point3> = start_points
        .iter()
        .map(|&pt| turn_point(pt, u, angle_radians))
        .collect();

    // Outward sweep direction at the start profile: `sign(angle) * (u x p)` lies perpendicular
    // to `plane` because both `u` and `p` lie in `plane` and `p` is strictly off the axis.
    let sweep_into_solid = (u.cross(Vector3::from(start_points[0])) * angle_radians.signum())
        .normalized()
        .ok_or(KernelError::Degenerate {
            what: "revolve sweep direction is zero",
        })?;
    let start_outward = sweep_into_solid * -1.0;
    let end_outward = turn_dir(sweep_into_solid, u, angle_radians);

    // Polygon right-hand normal of `start_points` in traversal order.
    let mut poly_area_vec = Vector3::ZERO;
    for i in 0..n {
        let a = Vector3::from(start_points[i]);
        let b = Vector3::from(start_points[(i + 1) % n]);
        poly_area_vec = poly_area_vec + a.cross(b);
    }
    let start_cap_forward = start_outward.dot(poly_area_vec) > 0.0;

    let mut builder = Builder::new();
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(0),
        sweep: None,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance,
    };
    body.id = builder.id();

    let mut v_start = Vec::with_capacity(n);
    let mut v_end = Vec::with_capacity(n);
    for i in 0..n {
        let vs = builder.id();
        body.vertices.push(Vertex {
            id: vs,
            point: start_points[i],
            tolerance,
        });
        v_start.push(vs);
        let ve = builder.id();
        body.vertices.push(Vertex {
            id: ve,
            point: end_points[i],
            tolerance,
        });
        v_end.push(ve);
    }

    let mut push_edge = |curve: CurveDef, v0: EntityId, v1: EntityId| -> EntityId {
        let c_ref = CurveRef(body.curves.len());
        body.curves.push(curve);
        let eid = builder.id();
        body.edges.push(Edge {
            id: eid,
            curve: c_ref,
            vertices: [v0, v1],
            tolerance,
        });
        eid
    };

    let mut e_start = Vec::with_capacity(n);
    let mut e_end = Vec::with_capacity(n);
    let mut e_arc = Vec::with_capacity(n);
    for i in 0..n {
        let next = (i + 1) % n;
        e_start.push(push_edge(
            CurveDef::line(start_points[i], start_points[next]),
            v_start[i],
            v_start[next],
        ));
        e_end.push(push_edge(
            CurveDef::line(end_points[i], end_points[next]),
            v_end[i],
            v_end[next],
        ));
        let along = Vector3::from(start_points[i]).dot(u);
        let centre = Point3::new(u.x * along, u.y * along, u.z * along);
        let radius = start_points[i].distance(centre);
        let start_angle = CurveDef::angle_of(centre, u, start_points[i]);
        e_arc.push(push_edge(
            CurveDef::Circle {
                centre,
                normal: u,
                radius,
                start: start_angle,
                span: angle_radians,
            },
            v_start[i],
            v_end[i],
        ));
    }

    let mut faces = Vec::with_capacity(n + 2);

    // Swept faces: one per profile segment.
    for (i, segment) in segments.iter().enumerate() {
        let next = (i + 1) % n;
        let (a, b) = (start_points[i], start_points[next]);
        let (surface, sense) = swept_surface_and_sense(plane, u, segment, a, b);

        let domain = match &surface {
            SurfaceDef::Plane { .. } => {
                let mut corners = Vec::with_capacity(10);
                for s in 0..=4 {
                    let th = angle_radians * (s as f64 / 4.0);
                    corners.push(turn_point(a, u, th));
                    corners.push(turn_point(b, u, th));
                }
                crate::extrude::box_of(&surface, &corners)
            }
            SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } => {
                if let (Some((ua, va)), Some((_, vb))) = (
                    crate::pcurve::parameters(&surface, a),
                    crate::pcurve::parameters(&surface, b),
                ) {
                    let (u0, u1) = if angle_radians >= 0.0 {
                        (ua, ua + angle_radians)
                    } else {
                        (ua + angle_radians, ua)
                    };
                    Some(Domain::new(u0, u1, va.min(vb), va.max(vb)))
                } else {
                    None
                }
            }
            _ => None,
        };

        let surface_ref = SurfaceRef(body.surfaces.len());
        body.surfaces.push(surface);

        let coedges = if start_cap_forward {
            vec![
                Coedge {
                    pcurve: None,
                    edge: e_start[i],
                    sense: Sense::Reversed,
                },
                Coedge {
                    pcurve: None,
                    edge: e_arc[i],
                    sense: Sense::Forward,
                },
                Coedge {
                    pcurve: None,
                    edge: e_end[i],
                    sense: Sense::Forward,
                },
                Coedge {
                    pcurve: None,
                    edge: e_arc[next],
                    sense: Sense::Reversed,
                },
            ]
        } else {
            vec![
                Coedge {
                    pcurve: None,
                    edge: e_start[i],
                    sense: Sense::Forward,
                },
                Coedge {
                    pcurve: None,
                    edge: e_arc[next],
                    sense: Sense::Forward,
                },
                Coedge {
                    pcurve: None,
                    edge: e_end[i],
                    sense: Sense::Reversed,
                },
                Coedge {
                    pcurve: None,
                    edge: e_arc[i],
                    sense: Sense::Reversed,
                },
            ]
        };

        faces.push(Face {
            domain,
            id: builder.id(),
            surface: surface_ref,
            sense,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges,
            }],
            tolerance,
        });
    }

    // Start planar cap face.
    let start_surf_ref = SurfaceRef(body.surfaces.len());
    body.surfaces
        .push(SurfaceDef::plane(start_points[0], start_outward));
    let start_coedges: Vec<Coedge> = if start_cap_forward {
        e_start
            .iter()
            .map(|&edge| Coedge {
                pcurve: None,
                edge,
                sense: Sense::Forward,
            })
            .collect()
    } else {
        e_start
            .iter()
            .rev()
            .map(|&edge| Coedge {
                pcurve: None,
                edge,
                sense: Sense::Reversed,
            })
            .collect()
    };
    faces.push(Face {
        domain: None,
        id: builder.id(),
        surface: start_surf_ref,
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: start_coedges,
        }],
        tolerance,
    });

    // End planar cap face.
    let end_surf_ref = SurfaceRef(body.surfaces.len());
    body.surfaces
        .push(SurfaceDef::plane(end_points[0], end_outward));
    let end_coedges: Vec<Coedge> = if start_cap_forward {
        e_end
            .iter()
            .rev()
            .map(|&edge| Coedge {
                pcurve: None,
                edge,
                sense: Sense::Reversed,
            })
            .collect()
    } else {
        e_end
            .iter()
            .map(|&edge| Coedge {
                pcurve: None,
                edge,
                sense: Sense::Forward,
            })
            .collect()
    };
    faces.push(Face {
        domain: None,
        id: builder.id(),
        surface: end_surf_ref,
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: end_coedges,
        }],
        tolerance,
    });

    body.shells.push(Shell::new(faces));
    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

/// The distance along the axis, and the distance from it, for a point.
fn axial_radius(point: Point3, u: Vector3) -> (f64, f64) {
    let along = Vector3::from(point).dot(u);
    let radial = Vector3::new(
        point.x - u.x * along,
        point.y - u.y * along,
        point.z - u.z * along,
    );
    (along, radial.length())
}

/// The outward direction of one profile segment's revolved surface, at the segment's
/// midpoint.
///
/// The profile is counter-clockwise in its own plane, so the material lies to the left of
/// the direction of travel and the outward side to its right; the plane's frame carries
/// that into space.
fn outward_direction(plane: Plane, segment: &Segment) -> Vector3 {
    let (start, end) = (segment.start(), segment.end());
    let d = Point2::new(end.x - start.x, end.y - start.y);
    let length = d.x.hypot(d.y);
    let (right_x, right_y) = if length > 0.0 {
        (d.y / length, -d.x / length)
    } else {
        (0.0, 0.0)
    };
    let in_space = plane.direction_at(right_x, right_y);
    in_space.normalized().unwrap_or(in_space)
}

/// The plane a ring profile is drawn on for `axis`, in a basis where the profile's own
/// `x` is the distance from the axis and its `y` is the distance along it.
pub fn plane_for(axis: Axis) -> Plane {
    match axis {
        // u = +x (radial), v = +z (along the axis).
        Axis::Z => Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, -1.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        // u = +x (radial), v = +y.
        Axis::Y => Plane::xy(),
        // u = +y (radial), v = +x.
        Axis::X => Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, -1.0),
            Vector3::new(0.0, 1.0, 0.0),
        ),
    }
}

/// The profile a revolved ring is turned from: a ring between two radii that may taper
/// to `top` at the far end, written counter-clockwise on the plane `plane_for` gives.
pub fn ring_profile(inner: f64, outer: f64, top: f64, height: f64) -> Profile {
    let point = |x: f64, y: f64| Point2::new(x, y);
    let mut segments = vec![
        Segment::Line {
            from: point(inner, 0.0),
            to: point(outer, 0.0),
        },
        Segment::Line {
            from: point(outer, 0.0),
            to: point(top, height),
        },
        Segment::Line {
            from: point(top, height),
            to: point(inner, height),
        },
        Segment::Line {
            from: point(inner, height),
            to: point(inner, 0.0),
        },
    ];
    // A solid cone (`inner == top == 0`) closes with three edges: the top radial edge
    // shrinks to a point on the axis and would be a zero-length segment.
    segments.retain(|segment| {
        let (from, to) = (segment.start(), segment.end());
        (from.x - to.x).abs() > AXIS_EPS || (from.y - to.y).abs() > AXIS_EPS
    });
    Profile::from_segments(segments)
}
