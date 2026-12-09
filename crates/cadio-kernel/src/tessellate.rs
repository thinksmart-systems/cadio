//! Turning a body into triangles, for the formats that only speak triangles.
//!
//! An STL file is geometry, not a picture, so this lives with the geometry: a tessellator
//! that disagreed with the mass properties would write a lie to disk.
//!
//! The rule that makes the mesh watertight is the one that makes the counts agree: two
//! faces sharing an edge sample it the same way. A straight edge is its two ends; a
//! circular one is sampled on the circle's own basis from its own start angle, at a step
//! count that depends only on the radius and the tolerance — so a cap's boundary and the
//! band beside it produce the same points in the same order.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{Body, CurveDef, EntityId, Face, Point3, Sense, SurfaceDef, Tolerance, Vector3};

use crate::capability::Capability;
use crate::error::KernelError;

/// One triangle, wound so its normal points out of the material.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Triangle {
    pub a: Point3,
    pub b: Point3,
    pub c: Point3,
}

impl Triangle {
    /// Twice the area vector, which is what a mesh's volume integral needs.
    fn area_vector(self) -> Vector3 {
        let ab = Vector3::new(
            self.b.x - self.a.x,
            self.b.y - self.a.y,
            self.b.z - self.a.z,
        );
        let ac = Vector3::new(
            self.c.x - self.a.x,
            self.c.y - self.a.y,
            self.c.z - self.a.z,
        );
        ab.cross(ac)
    }
}

/// The triangle mesh of a body, at a tolerance.
///
/// Every surface the model carries is meshed: planes (with or without holes), cylinders
/// and cones. The one refusal left is a hole that cannot be bridged to its face's boundary
/// without crossing it — a hole that is not inside the face — which nothing a person can
/// draw produces.
pub fn tessellate(body: &Body, tolerance: Tolerance) -> Result<Vec<Triangle>, KernelError> {
    let mut triangles = Vec::new();
    for (_, face) in tessellate_faces(body, tolerance)? {
        triangles.extend(face);
    }
    Ok(triangles)
}

/// The mesh of every face, in the body's own order, each with the face it belongs to.
///
/// A wall is the material between two faces, so measuring it needs to know which face a
/// triangle came from: a distance between triangles of one face measures a triangulation, not
/// a wall.
pub fn tessellate_faces(
    body: &Body,
    tolerance: Tolerance,
) -> Result<Vec<(EntityId, Vec<Triangle>)>, KernelError> {
    let edge_cache = discretize_edges(body, tolerance);
    let mut meshes = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            meshes.push((face.id, face_triangles(body, face, &edge_cache, tolerance)?));
        }
    }
    Ok(meshes)
}

/// Stage 1: Discretize every `Edge` in `body.edges` once in forward `edge.vertices[0] -> edge.vertices[1]`
/// order, snapping endpoints to `Vertex.point` so adjacent faces share bit-identical boundary vertices.
fn discretize_edges(body: &Body, tolerance: Tolerance) -> BTreeMap<EntityId, Vec<Point3>> {
    let mut cache = BTreeMap::new();
    for edge in &body.edges {
        if let Some(points) = discretize_edge(body, edge, tolerance) {
            cache.insert(edge.id, points);
        }
    }
    cache
}

/// Discretize a single `Edge` in forward `edge.vertices[0] -> edge.vertices[1]` order.
fn discretize_edge(
    body: &Body,
    edge: &cadio_model::Edge,
    tolerance: Tolerance,
) -> Option<Vec<Point3>> {
    let curve = body.curve(edge.curve)?;
    let mut sampled = match curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let end = Point3::new(
                origin.x + direction.x * length,
                origin.y + direction.y * length,
                origin.z + direction.z * length,
            );
            vec![*origin, end]
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => circle_points(*centre, *normal, *radius, *start, *span, tolerance),
        CurveDef::Ellipse { .. } => {
            let mut pts = ellipse_points(curve, tolerance);
            snap_corners(edge, &mut pts, body, tolerance);
            simplify_chords(&mut pts, tolerance);
            return Some(pts);
        }
        CurveDef::Nurbs(spline) => {
            let [low, high] = spline.domain();
            let mut pts =
                adaptive_curve_points(|t| spline.point_at(t), low, high, 32, tolerance.linear, 6);
            snap_corners(edge, &mut pts, body, tolerance);
            simplify_chords(&mut pts, tolerance);
            return Some(pts);
        }
        CurveDef::CylinderSeam { .. } => {
            let mut pts =
                adaptive_curve_points(|t| curve.point_at(t), 0.0, 1.0, 32, tolerance.linear, 5);
            snap_corners(edge, &mut pts, body, tolerance);
            simplify_chords(&mut pts, tolerance);
            return Some(pts);
        }
    };
    snap_corners(edge, &mut sampled, body, tolerance);
    Some(sampled)
}

/// Sample a parametric curve with initial uniform segments plus adaptive midpoint subdivision
/// wherever chord deviation exceeds `linear_tol * 0.5`.
fn adaptive_curve_points<F>(
    eval: F,
    low: f64,
    high: f64,
    initial_steps: usize,
    linear_tol: f64,
    max_depth: usize,
) -> Vec<Point3>
where
    F: Fn(f64) -> Point3,
{
    let tol = (linear_tol * 0.5).max(1e-12);
    let steps = initial_steps.max(4);
    let mut out = Vec::with_capacity(steps + 1);
    let mut stack: Vec<(f64, Point3, f64, Point3, usize)> = Vec::new();
    let p0 = eval(low);
    out.push(p0);
    for i in (0..steps).rev() {
        let t0 = low + (high - low) * (i as f64 / steps as f64);
        let t1 = low + (high - low) * ((i + 1) as f64 / steps as f64);
        let a = if i == 0 { p0 } else { eval(t0) };
        let b = eval(t1);
        stack.push((t0, a, t1, b, 0));
    }
    while let Some((t0, p_a, t1, p_b, depth)) = stack.pop() {
        if depth < max_depth {
            let tm = 0.5 * (t0 + t1);
            let pm = eval(tm);
            let span = Vector3::from(p_b) - Vector3::from(p_a);
            let offset = Vector3::from(pm) - Vector3::from(p_a);
            let len = span.length();
            let dev = if len <= f64::MIN_POSITIVE {
                offset.length()
            } else {
                (offset - span * (offset.dot(span) / (len * len))).length()
            };
            if dev > tol {
                stack.push((tm, pm, t1, p_b, depth + 1));
                stack.push((t0, p_a, tm, pm, depth + 1));
                continue;
            }
        }
        out.push(p_b);
    }
    out
}

/// One face's triangles.
fn face_triangles(
    body: &Body,
    face: &Face,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let mut triangles = Vec::new();
    let Some(surface) = body.surface(face.surface) else {
        return Ok(triangles);
    };
    match surface {
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            // The surface is unbounded; the face's own vertices say which piece of it this face is, so the
            // sweep's extent is read from them rather than stored on the surface (ADR 0036).
            let Some(unit) = direction.normalized() else {
                return Err(KernelError::unsupported(
                    crate::capability::Capability::Sweep,
                    "a swept face states no direction, so there is nothing to carry the generator along",
                ));
            };
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if let Some(edge) = body.edge(coedge.edge) {
                        for vertex in edge.vertices {
                            if let Some(point) = body.vertex(vertex).map(|vertex| vertex.point) {
                                let along = unit.dot(cadio_model::Vector3::from(point));
                                low = low.min(along);
                                high = high.max(along);
                            }
                        }
                    }
                }
            }
            if !low.is_finite() || !high.is_finite() || (high - low).abs() <= tolerance.linear {
                return Err(KernelError::unsupported(
                    crate::capability::Capability::Sweep,
                    "a swept face's vertices do not span the sweep, so the face is not a wall",
                ));
            }
            // The cap's own sampler, so both sides of the shared edge carry the same points.
            let ring = match **generator {
                cadio_model::CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    start,
                    span,
                } => circle_points(centre, normal, radius, start, span, tolerance),
                cadio_model::CurveDef::Ellipse { .. } => ellipse_points(generator, tolerance),
                cadio_model::CurveDef::Nurbs(_) => {
                    let mut pts = adaptive_curve_points(
                        |t| generator.point_at(t),
                        0.0,
                        1.0,
                        32,
                        tolerance.linear,
                        6,
                    );
                    if generator.is_closed()
                        && pts.len() > 2
                        && pts
                            .first()
                            .zip(pts.last())
                            .is_some_and(|(a, b)| a.distance(*b) <= tolerance.linear)
                    {
                        pts.pop();
                    }
                    pts
                }
                cadio_model::CurveDef::Line { .. } => {
                    vec![generator.point_at(0.0), generator.point_at(1.0)]
                }
                cadio_model::CurveDef::CylinderSeam { .. } => adaptive_curve_points(
                    |t| generator.point_at(t),
                    0.0,
                    1.0,
                    32,
                    tolerance.linear,
                    5,
                ),
            };
            let mut wall = if generator.is_closed() {
                crate::swept::wall_around(&ring, unit, high - low)
            } else {
                let carried = unit * (high - low);
                let mut open_wall = Vec::with_capacity(ring.len().saturating_sub(1) * 2);
                for pair in ring.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    if a.distance(b) <= 0.0 {
                        continue;
                    }
                    let (a_far, b_far) = (a + carried, b + carried);
                    open_wall.push(Triangle { a, b, c: b_far });
                    open_wall.push(Triangle {
                        a,
                        b: b_far,
                        c: a_far,
                    });
                }
                open_wall
            };
            if face.sense == Sense::Reversed {
                for triangle in &mut wall {
                    std::mem::swap(&mut triangle.b, &mut triangle.c);
                }
            }
            // The generator sits where the file put it, which may already be the low plane: the shift is the
            // distance from *its own* plane to the low one, not the low one again — otherwise a prism whose
            // generator is its bottom rim floats off its caps by that rim's own height.
            let base = ring
                .first()
                .map(|point| unit.dot(cadio_model::Vector3::from(*point)))
                .unwrap_or(low);
            let shift = unit * (low - base);
            for triangle in &mut wall {
                triangle.a = triangle.a + shift;
                triangle.b = triangle.b + shift;
                triangle.c = triangle.c + shift;
            }
            triangles.extend(wall);
            return Ok(triangles);
        }
        SurfaceDef::Plane { normal, .. } => {
            let rings = rings_of_cached(body, face, edge_cache, tolerance);
            let outward = if face.sense == Sense::Forward {
                *normal
            } else {
                *normal * -1.0
            };
            triangles.extend(triangulate_rings(&rings, outward)?);
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let has_nurbs_hole = has_cylinder_nurbs_hole(body, face);
            if !has_nurbs_hole
                && let Some((low, high, closed)) =
                    band_rings(body, face, *axis, edge_cache, tolerance)
            {
                let tris = band(&low, &high, *origin, *axis, face.sense, closed);
                if !tris.is_empty() {
                    triangles.extend(tris);
                    return Ok(triangles);
                }
            }
            if !has_nurbs_hole
                && let Some(strip) =
                    cylinder_domain_strip(body, face, *origin, *axis, *radius, face.sense)
                && !strip.is_empty()
            {
                triangles.extend(strip);
            } else if !has_nurbs_hole
                && let Some(strip) = cylinder_strip(
                    body, face, *origin, *axis, *radius, face.sense, edge_cache, tolerance,
                )
                && !strip.is_empty()
            {
                triangles.extend(strip);
            } else if !face.loops.is_empty() {
                let domain = axial_domain(body, face, *origin, *axis, edge_cache);
                if let Some(trimmed) = trimmed_parameter_surface(
                    body, face, surface, domain, face.sense, edge_cache, tolerance, false,
                )? {
                    triangles.extend(trimmed);
                }
            }
        }
        SurfaceDef::Cone { apex, axis, .. } => {
            if let Some((low, high, closed)) = band_rings(body, face, *axis, edge_cache, tolerance)
            {
                let tris = band(&low, &high, *apex, *axis, face.sense, closed);
                if !tris.is_empty() {
                    triangles.extend(tris);
                    return Ok(triangles);
                }
            }
            if let Some(fan) = cone_apex_fan(body, face, *apex, *axis, edge_cache, tolerance) {
                triangles.extend(fan);
            } else if !face.loops.is_empty() {
                let domain = axial_domain(body, face, *apex, *axis, edge_cache);
                if let Some(trimmed) = trimmed_parameter_surface(
                    body, face, surface, domain, face.sense, edge_cache, tolerance, false,
                )? {
                    triangles.extend(trimmed);
                }
            }
        }
        // A spherical cap: rays from the sphere's centre out to the trim's own samples, so the ring
        // a neighbour draws is the ring the cap ends on.
        SurfaceDef::Sphere { centre, radius } => {
            // A spherical face bounded by **two** rings is the belt between them — the collar a bore
            // leaves — and a cap is bounded by one. Multi-loop or non-belt faces route through
            // `sphere_multi_loop`.
            if face.loops.len() == 2 {
                if let Ok(zone) = sphere_zone(body, face, *centre, *radius, edge_cache, tolerance) {
                    triangles.extend(zone);
                } else {
                    triangles.extend(sphere_multi_loop(
                        body, face, *centre, *radius, edge_cache, tolerance,
                    )?);
                }
            } else if face.loops.len() > 2 {
                triangles.extend(sphere_multi_loop(
                    body, face, *centre, *radius, edge_cache, tolerance,
                )?);
            } else if let Some((low, high)) =
                seam_split_belt_rings(body, face, edge_cache, tolerance)
            {
                triangles.extend(sphere_zone_rings(face, *centre, *radius, low, high)?);
            } else {
                triangles.extend(sphere_cap(
                    body, face, *centre, *radius, edge_cache, tolerance,
                )?);
            }
        }
        // A torus and a surface of revolution state a parameter **domain** rather than a pair of
        // rims, so their mesh is the grid over that domain: a direction that closes on itself
        // wraps instead of meeting a boundary, which is what makes a whole torus one watertight
        // ring of triangles (ADR 0039).
        SurfaceDef::Torus { .. } => {
            let domain = stated_domain(surface, face);
            let seam_only = is_pure_seam_loop(face);
            let partial = (domain.u1 - domain.u0) < std::f64::consts::TAU - 1e-6
                || (domain.v1 - domain.v0) < std::f64::consts::TAU - 1e-6
                || (!face.loops.is_empty() && !seam_only);
            if !face.loops.is_empty()
                && partial
                && let Some(trimmed) = trimmed_torus(
                    body, face, surface, domain, face.sense, edge_cache, tolerance,
                )?
            {
                triangles.extend(trimmed);
            } else {
                triangles.extend(parameter_grid(surface, domain, face.sense, tolerance));
            }
        }
        SurfaceDef::Revolution { .. } => {
            let domain = stated_domain(surface, face);
            let partial = (domain.u1 - domain.u0) < std::f64::consts::TAU - 1e-6
                || (domain.v1 - domain.v0) < std::f64::consts::TAU - 1e-6
                || !face.loops.is_empty();
            if !face.loops.is_empty()
                && partial
                && let Some(trimmed) = trimmed_revolution(
                    body, face, surface, domain, face.sense, edge_cache, tolerance,
                )?
            {
                triangles.extend(trimmed);
            } else {
                triangles.extend(parameter_grid(surface, domain, face.sense, tolerance));
            }
        }
        SurfaceDef::Nurbs(surface) => {
            // A trimmed face is meshed in its parameter domain: the trim's own samples are inverted
            // into the surface's parameters and the region they bound is triangulated there, so the
            // boundary chords are the ones the neighbour draws. **One** loop trims too — a face can be
            // part of its patch — so the rule is how much of the patch the loop covers, not how many
            // loops there are.
            let rings = rings_of_cached(body, face, edge_cache, tolerance);
            // The share a loop states in parameters decides first, and the 3D samples decide only when
            // it states none: the mass term asks exactly this, and two readers of one face that disagree
            // mesh it one way and weigh it the other.
            let trimmed = is_nurbs_face_trimmed(body, face, surface, &rings, tolerance);
            if !rings.is_empty()
                && (trimmed || face.loops.len() > 1 || crate::nurbs::folds(surface))
            {
                triangles.extend(trimmed_patch_cached(
                    body, face, surface, face.sense, edge_cache, tolerance,
                )?);
                return Ok(triangles);
            }
            if rings.is_empty() && crate::nurbs::folds(surface) {
                return Err(KernelError::unsupported(
                    Capability::MassProperties,
                    "the free-form face folds through itself: its control net turns the \
                     surface back on itself, which needs a mesh this closure does not \
                     build",
                ));
            }
            let outer_ring = (rings.len() == 1
                && face_shares_cached_boundary(body, face, edge_cache, tolerance))
            .then(|| rings[0].as_slice());
            triangles.extend(patch_grid_with_ring(
                surface, face.sense, tolerance, outer_ring,
            ));
        }
        SurfaceDef::Offset { .. } => {
            let domain = stated_domain(surface, face);
            if !face.loops.is_empty()
                && let Some(trimmed) = trimmed_parameter_surface(
                    body, face, surface, domain, face.sense, edge_cache, tolerance, false,
                )?
            {
                triangles.extend(trimmed);
            } else {
                triangles.extend(parameter_grid(surface, domain, face.sense, tolerance));
            }
        }
    }
    Ok(triangles)
}

/// Triangulate a trimmed `SurfaceDef::Torus` face from its boundary rings so shared edges keep
/// the exact vertices drawn by adjacent planar or analytic faces.
fn trimmed_torus(
    body: &Body,
    face: &cadio_model::Face,
    surface: &SurfaceDef,
    domain: cadio_model::Domain,
    sense: Sense,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Option<Vec<Triangle>>, KernelError> {
    trimmed_parameter_surface(
        body, face, surface, domain, sense, edge_cache, tolerance, true,
    )
}

/// Triangulate a trimmed `SurfaceDef::Revolution` face from its boundary rings so shared edges
/// keep the exact vertices drawn by adjacent planar or analytic faces.
fn trimmed_revolution(
    body: &Body,
    face: &cadio_model::Face,
    surface: &SurfaceDef,
    domain: cadio_model::Domain,
    sense: Sense,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Option<Vec<Triangle>>, KernelError> {
    trimmed_parameter_surface(
        body, face, surface, domain, sense, edge_cache, tolerance, false,
    )
}

/// Triangulate a loop-trimmed periodic parameter surface (`Torus` or `Revolution`) from its
/// boundary rings so shared edges keep exact vertices.
#[allow(clippy::too_many_arguments)]
fn trimmed_parameter_surface(
    body: &Body,
    face: &cadio_model::Face,
    surface: &SurfaceDef,
    domain: cadio_model::Domain,
    sense: Sense,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
    unwrap_v: bool,
) -> Result<Option<Vec<Triangle>>, KernelError> {
    let rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.is_empty() {
        return Ok(None);
    }
    let tau = std::f64::consts::TAU;
    let unwrap_into = |value: f64, previous: Option<f64>, low: f64, high: f64| -> f64 {
        let mut angle = value;
        match previous {
            Some(prev) => {
                while angle - prev > std::f64::consts::PI {
                    angle -= tau;
                }
                while prev - angle > std::f64::consts::PI {
                    angle += tau;
                }
            }
            None => {
                let mid = 0.5 * (low + high);
                while angle - mid > std::f64::consts::PI {
                    angle -= tau;
                }
                while mid - angle > std::f64::consts::PI {
                    angle += tau;
                }
            }
        }
        angle
    };
    let (period_u, _period_v) = crate::surface_eval::SurfaceEval::period(surface);
    let mut parameter: Vec<Vec<Point3>> = Vec::with_capacity(rings.len());
    for ring in &rings {
        let mut loop_ = Vec::with_capacity(ring.len());
        let mut prev_u: Option<f64> = None;
        let mut prev_v: Option<f64> = None;
        for point in ring {
            let mut admitted = tolerance.linear.max(1e-12);
            let inverted = loop {
                match crate::surface_eval::SurfaceEval::invert(
                    surface,
                    *point,
                    Some(domain),
                    admitted,
                ) {
                    Some(found) => break Some(found),
                    None if admitted < 1e-2 => admitted *= 10.0,
                    None => break None,
                }
            };
            let Some((raw_u, raw_v)) = inverted else {
                return Ok(None);
            };
            let u = if period_u.is_some() {
                unwrap_into(raw_u, prev_u, domain.u0, domain.u1)
            } else {
                raw_u
            };
            let v = if unwrap_v {
                unwrap_into(raw_v, prev_v, domain.v0, domain.v1)
            } else {
                raw_v
            };
            prev_u = Some(u);
            prev_v = Some(v);
            loop_.push(Point3::new(u, v, 0.0));
        }
        if loop_.len() < 3 {
            return Ok(None);
        }
        parameter.push(loop_);
    }
    if period_u.is_some()
        && let Some(band_tris) =
            trimmed_periodic_band(surface, domain, sense, &rings, &parameter, tolerance)
    {
        return Ok(Some(band_tris));
    }
    if period_u.is_some()
        && face.loops.len() == 1
        && let Some((seam_rings, seam_params)) =
            split_seam_periodic_rings(body, face, surface, domain, edge_cache, tolerance, unwrap_v)
        && let Some(band_tris) =
            trimmed_periodic_band(surface, domain, sense, &seam_rings, &seam_params, tolerance)
    {
        return Ok(Some(band_tris));
    }
    if parameter.len() == 1 && signed_parameter_area(&parameter[0]).abs() <= 1e-12 {
        return Ok(None);
    }
    let (span_u, span_v) = (
        parameter_span(&parameter, true),
        parameter_span(&parameter, false),
    );
    if span_u <= 1e-12 || span_v <= 1e-12 {
        return Ok(None);
    }
    let mut originals: std::collections::BTreeMap<(i64, i64), Point3> =
        std::collections::BTreeMap::new();
    for (ring, points) in parameter.iter().zip(&rings) {
        for (point, stated) in ring.iter().zip(points) {
            originals.insert(parameter_key(point.x, point.y), *stated);
        }
    }
    let extent = domain_extent(surface, domain);
    let (u_steps, v_steps) = match surface {
        SurfaceDef::Torus {
            major_radius,
            minor_radius,
            ..
        } => {
            let su = ((steps_for(major_radius.abs() + minor_radius.abs(), tolerance) as f64)
                * span_u
                / tau)
                .ceil() as usize;
            let sv = ((steps_for(*minor_radius, tolerance) as f64) * span_v / tau).ceil() as usize;
            (su.clamp(4, 64), sv.clamp(4, 32))
        }
        SurfaceDef::Cylinder { radius, .. } => {
            let su = ((steps_for(*radius, tolerance) as f64) * span_u / tau).ceil() as usize;
            (su.clamp(4, 32), 2)
        }
        SurfaceDef::Cone { .. } => {
            let su = (patch_steps_of(extent, tolerance) as f64 * span_u / tau).ceil() as usize;
            (su.clamp(4, 32), 2)
        }
        _ => {
            let s = patch_steps_of(extent, tolerance).clamp(2, 48);
            (s, s)
        }
    };
    let target = (span_u * span_v / (2 * u_steps * v_steps) as f64).max(1e-300);
    let area_floor = 1e-18 * extent * extent;
    let max_ring_rows = (matches!(surface, SurfaceDef::Torus { .. })
        && span_u <= std::f64::consts::PI + 1e-6
        && span_v <= std::f64::consts::PI + 1e-6)
        .then_some(2);
    let filled = (parameter.len() == 1)
        .then(|| {
            ring_fill(
                &parameter[0],
                RingRows::AreaTarget {
                    target,
                    small_dense_cap: max_ring_rows,
                },
            )
        })
        .flatten();
    let corners = match filled {
        Some(corners) => corners,
        None => {
            let clipped = triangulate_rings(&parameter, Vector3::new(0.0, 0.0, 1.0))?;
            let mut rim: BTreeSet<RimEdge> = BTreeSet::new();
            for ring in &parameter {
                for index in 0..ring.len() {
                    let one = parameter_key(ring[index].x, ring[index].y);
                    let next = ring[(index + 1) % ring.len()];
                    let two = parameter_key(next.x, next.y);
                    rim.insert(if one < two { (one, two) } else { (two, one) });
                }
            }
            refine_parameter_mesh(
                clipped
                    .into_iter()
                    .map(|triangle| [triangle.a, triangle.b, triangle.c])
                    .collect(),
                &rim,
                target,
            )
        }
    };
    let mut triangles = Vec::with_capacity(corners.len());
    for corners in corners {
        let mut placed = [Point3::new(0.0, 0.0, 0.0); 3];
        for (slot, corner) in corners.iter().enumerate() {
            let key = parameter_key(corner.x, corner.y);
            placed[slot] = match originals.get(&key) {
                Some(point) => *point,
                None => crate::surface_eval::SurfaceEval::eval(surface, corner.x, corner.y).point,
            };
        }
        let mut triangle = Triangle {
            a: placed[0],
            b: placed[1],
            c: placed[2],
        };
        if sense == Sense::Reversed {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
        if triangle.area_vector().length() > area_floor {
            triangles.push(triangle);
        }
    }
    Ok(Some(triangles))
}

type SeamRingPair = (Vec<Vec<Point3>>, Vec<Vec<Point3>>);

/// Split a single loop containing repeated seam edges (traversed both forward and reversed)
/// into two periodic rings and their unwrapped `(u, v)` parameter coordinates.
fn split_seam_periodic_rings(
    body: &Body,
    face: &cadio_model::Face,
    surface: &SurfaceDef,
    domain: cadio_model::Domain,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
    unwrap_v: bool,
) -> Option<SeamRingPair> {
    let loop_ = face.loops.first()?;
    let mut dir_seen: BTreeMap<EntityId, (bool, bool)> = BTreeMap::new();
    for c in &loop_.coedges {
        let entry = dir_seen.entry(c.edge).or_insert((false, false));
        match c.sense {
            Sense::Forward => entry.0 = true,
            Sense::Reversed => entry.1 = true,
        }
    }
    let seam_edges: BTreeSet<EntityId> = dir_seen
        .into_iter()
        .filter_map(|(id, (f, r))| (f && r).then_some(id))
        .collect();
    if seam_edges.is_empty() {
        return None;
    }

    // Group contiguous non-seam coedges (wrapping around the loop if needed).
    let n = loop_.coedges.len();
    let first_seam = loop_
        .coedges
        .iter()
        .position(|c| seam_edges.contains(&c.edge))?;
    let mut chains: Vec<Vec<&cadio_model::Coedge>> = Vec::new();
    let mut current: Vec<&cadio_model::Coedge> = Vec::new();
    for offset in 0..n {
        let c = &loop_.coedges[(first_seam + 1 + offset) % n];
        if seam_edges.contains(&c.edge) {
            if !current.is_empty() {
                chains.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        chains.push(current);
    }
    if chains.len() != 2 {
        return None;
    }

    let tau = std::f64::consts::TAU;
    let unwrap_into = |value: f64, previous: Option<f64>, low: f64, high: f64| -> f64 {
        let mut angle = value;
        match previous {
            Some(prev) => {
                while angle - prev > std::f64::consts::PI {
                    angle -= tau;
                }
                while prev - angle > std::f64::consts::PI {
                    angle += tau;
                }
            }
            None => {
                let mid = 0.5 * (low + high);
                while angle - mid > std::f64::consts::PI {
                    angle -= tau;
                }
                while mid - angle > std::f64::consts::PI {
                    angle += tau;
                }
            }
        }
        angle
    };

    let mut rings = Vec::with_capacity(2);
    let mut params = Vec::with_capacity(2);
    for chain in chains {
        let mut pts = Vec::new();
        for coedge in chain {
            if let Some(sampled) = edge_cache.get(&coedge.edge) {
                match coedge.sense {
                    Sense::Forward => {
                        for p in sampled {
                            push_new(&mut pts, *p, tolerance);
                        }
                    }
                    Sense::Reversed => {
                        for p in sampled.iter().rev() {
                            push_new(&mut pts, *p, tolerance);
                        }
                    }
                }
            } else if let Some(edge) = body.edge(coedge.edge)
                && let Some(mut sampled) = discretize_edge(body, edge, tolerance)
            {
                if coedge.sense == Sense::Reversed {
                    sampled.reverse();
                }
                for p in sampled {
                    push_new(&mut pts, p, tolerance);
                }
            }
        }
        if let (Some(first), Some(last)) = (pts.first(), pts.last())
            && pts.len() > 2
            && (Vector3::from(*first) - Vector3::from(*last)).length() <= tolerance.linear
        {
            pts.pop();
        }
        if pts.len() < 3 {
            return None;
        }
        let mut uv_loop = Vec::with_capacity(pts.len());
        let mut prev_u: Option<f64> = None;
        let mut prev_v: Option<f64> = None;
        for pt in &pts {
            let mut admitted = tolerance.linear.max(1e-12);
            let inverted = loop {
                match crate::surface_eval::SurfaceEval::invert(surface, *pt, Some(domain), admitted)
                {
                    Some(found) => break Some(found),
                    None if admitted < 1e-2 => admitted *= 10.0,
                    None => break None,
                }
            }?;
            let u = unwrap_into(inverted.0, prev_u, domain.u0, domain.u1);
            let v = if unwrap_v {
                unwrap_into(inverted.1, prev_v, domain.v0, domain.v1)
            } else {
                inverted.1
            };
            prev_u = Some(u);
            prev_v = Some(v);
            uv_loop.push(Point3::new(u, v, 0.0));
        }
        rings.push(pts);
        params.push(uv_loop);
    }
    Some((rings, params))
}

/// Mesh a 2-loop periodic `u`-band on a `Torus` or `Revolution` surface (such as a circular
/// fillet torus), preserving exact cached boundary vertices and using adaptive interior resolution.
fn trimmed_periodic_band(
    surface: &SurfaceDef,
    domain: cadio_model::Domain,
    sense: Sense,
    rings: &[Vec<Point3>],
    parameter: &[Vec<Point3>],
    tolerance: Tolerance,
) -> Option<Vec<Triangle>> {
    if rings.len() != 2 || parameter.len() != 2 {
        return None;
    }
    let tau = std::f64::consts::TAU;
    let ring_turn = |ring: &[Point3]| -> f64 {
        let mut turn = 0.0;
        for i in 0..ring.len() {
            let mut step = ring[(i + 1) % ring.len()].x - ring[i].x;
            while step > std::f64::consts::PI {
                step -= tau;
            }
            while step < -std::f64::consts::PI {
                step += tau;
            }
            turn += step;
        }
        turn
    };
    let turn0 = ring_turn(&parameter[0]);
    let turn1 = ring_turn(&parameter[1]);
    if (turn0.abs() - tau).abs() > tau * 0.25 || (turn1.abs() - tau).abs() > tau * 0.25 {
        return None;
    }

    let normalize_ring = |pts3d: &[Point3], uv: &[Point3], turn: f64| -> Vec<(f64, f64, Point3)> {
        let mut out: Vec<(f64, f64, Point3)> = uv
            .iter()
            .zip(pts3d.iter())
            .map(|(p, p3)| ((p.x - domain.u0).rem_euclid(tau), p.y, *p3))
            .collect();
        if turn < 0.0 {
            out.reverse();
        }
        if let Some((min_idx, _)) = out
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0))
        {
            out.rotate_left(min_idx);
        }
        out
    };
    let ring0 = normalize_ring(&rings[0], &parameter[0], turn0);
    let ring1 = normalize_ring(&rings[1], &parameter[1], turn1);
    if ring0.len() < 3 || ring1.len() < 3 {
        return None;
    }

    let v0_avg = ring0.iter().map(|x| x.1).sum::<f64>() / ring0.len() as f64;
    let v1_avg = ring1.iter().map(|x| x.1).sum::<f64>() / ring1.len() as f64;
    let v_span = (v1_avg - v0_avg).abs();
    if v_span <= 1e-12 {
        return None;
    }

    let v_steps = match surface {
        SurfaceDef::Torus { minor_radius, .. } => {
            let m = ((steps_for(*minor_radius, tolerance) as f64) * v_span / tau).ceil() as usize;
            m.clamp(4, 19)
        }
        _ => {
            let p_a = crate::surface_eval::SurfaceEval::eval(surface, domain.u0, v0_avg).point;
            let p_b =
                crate::surface_eval::SurfaceEval::eval(surface, domain.u0, 0.5 * (v0_avg + v1_avg))
                    .point;
            let p_c = crate::surface_eval::SurfaceEval::eval(surface, domain.u0, v1_avg).point;
            let chord = p_a.distance(p_c);
            let arc_est = p_a.distance(p_b) + p_b.distance(p_c);
            let bow = (arc_est - chord).max(0.0);
            if bow <= tolerance.linear * 0.5 {
                4
            } else {
                let m = (arc_est / tolerance.linear.max(1e-9)).sqrt().ceil() as usize;
                m.clamp(4, 19)
            }
        }
    };
    let u_int = ring0.len().max(ring1.len()).clamp(16, 132);

    let sample_v = |ring: &[(f64, f64, Point3)], u: f64| -> f64 {
        let n = ring.len();
        let pos = ring.partition_point(|x| x.0 <= u);
        let (prev_idx, next_idx) = if pos == 0 || pos >= n {
            (n - 1, 0)
        } else {
            (pos - 1, pos)
        };
        let u0 = ring[prev_idx].0;
        let mut u1 = ring[next_idx].0;
        if u1 <= u0 {
            u1 += tau;
        }
        let mut u_q = u;
        if u_q < u0 {
            u_q += tau;
        }
        let span = u1 - u0;
        let t = if span > 1e-12 {
            ((u_q - u0) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        ring[prev_idx].1 * (1.0 - t) + ring[next_idx].1 * t
    };

    let mut rows: Vec<Vec<(f64, f64, Point3)>> = Vec::with_capacity(v_steps + 1);
    rows.push(ring0);
    for step in 1..v_steps {
        let t = step as f64 / v_steps as f64;
        let mut row = Vec::with_capacity(u_int);
        for k in 0..u_int {
            let u_local = tau * (k as f64 / u_int as f64);
            let v = sample_v(&rows[0], u_local) * (1.0 - t) + sample_v(&ring1, u_local) * t;
            let p = crate::surface_eval::SurfaceEval::eval(surface, domain.u0 + u_local, v).point;
            row.push((u_local, v, p));
        }
        rows.push(row);
    }
    rows.push(ring1);

    let mut triangles =
        Vec::with_capacity(v_steps * u_int * 2 + rows[0].len() + rows[v_steps].len());
    for r in 0..v_steps {
        stitch_periodic_rings(
            surface,
            domain.u0,
            sense,
            &rows[r],
            &rows[r + 1],
            tau,
            &mut triangles,
        );
    }
    Some(triangles)
}

/// Stitch two `u`-periodic rings into a conformal triangle strip oriented by `surface` normal.
fn stitch_periodic_rings(
    surface: &SurfaceDef,
    u_origin: f64,
    sense: Sense,
    a: &[(f64, f64, Point3)],
    b_in: &[(f64, f64, Point3)],
    tau: f64,
    out: &mut Vec<Triangle>,
) {
    let n_a = a.len();
    let n_b = b_in.len();
    let mut b = b_in.to_vec();
    let ang_dist = |x: f64, y: f64| -> f64 {
        let mut d = (x - y).abs();
        if d > std::f64::consts::PI {
            d = tau - d;
        }
        d
    };
    if let Some((best_j, _)) = b
        .iter()
        .enumerate()
        .min_by(|(_, p), (_, q)| ang_dist(p.0, a[0].0).total_cmp(&ang_dist(q.0, a[0].0)))
    {
        b.rotate_left(best_j);
    }
    while b[0].0 - a[0].0 > std::f64::consts::PI {
        for item in &mut b {
            item.0 -= tau;
        }
    }
    while a[0].0 - b[0].0 > std::f64::consts::PI {
        for item in &mut b {
            item.0 += tau;
        }
    }
    for j in 1..n_b {
        while b[j].0 < b[j - 1].0 - 1e-12 {
            b[j].0 += tau;
        }
    }

    let u_a = |i: usize| if i < n_a { a[i].0 } else { a[0].0 + tau };
    let u_b = |j: usize| if j < n_b { b[j].0 } else { b[0].0 + tau };

    let mut push_tri = |p0: (f64, f64, Point3), p1: (f64, f64, Point3), p2: (f64, f64, Point3)| {
        if (p1.2 - p0.2).cross(p2.2 - p0.2).length() <= 1e-18 {
            return;
        }
        let u_mid = u_origin + (p0.0 + p1.0 + p2.0) / 3.0;
        let v_mid = (p0.1 + p1.1 + p2.1) / 3.0;
        let mut facing = crate::surface_eval::SurfaceEval::eval(surface, u_mid, v_mid).normal;
        if facing == Vector3::ZERO {
            facing = (p1.2 - p0.2).cross(p2.2 - p0.2);
        }
        if sense == Sense::Reversed {
            facing = facing * -1.0;
        }
        out.push(oriented(p0.2, p1.2, p2.2, facing));
    };

    let (mut i, mut j) = (0usize, 0usize);
    let pt_a = |idx: usize| (u_a(idx), a[idx % n_a].1, a[idx % n_a].2);
    let pt_b = |idx: usize| (u_b(idx), b[idx % n_b].1, b[idx % n_b].2);
    while i < n_a || j < n_b {
        if i == n_a {
            push_tri(pt_a(n_a), pt_b(j), pt_b(j + 1));
            j += 1;
        } else if j == n_b {
            push_tri(pt_a(i), pt_a(i + 1), pt_b(n_b));
            i += 1;
        } else if u_a(i + 1) <= u_b(j + 1) {
            push_tri(pt_a(i), pt_a(i + 1), pt_b(j));
            i += 1;
        } else {
            push_tri(pt_a(i), pt_b(j + 1), pt_b(j));
            j += 1;
        }
    }
}

/// The parameter box a face of a closed-parameter surface covers: the face's own when it states
/// one, and the whole period of the surface when it does not.
///
/// A torus is bounded geometry — the whole ring is the piece a face can carry without being told
/// which piece — so an unstated domain is read as the whole surface rather than refused. A
/// revolution's `v` is its generator's own parameter, whose only stated range is `[0, 1]`.
pub(crate) fn offset_mesh(
    body: &Body,
    face: &cadio_model::Face,
    surface: &SurfaceDef,
    sense: Sense,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let domain = stated_domain(surface, face);
    if !face.loops.is_empty() {
        let edge_cache = discretize_edges(body, tolerance);
        if let Some(trimmed) = trimmed_parameter_surface(
            body,
            face,
            surface,
            domain,
            sense,
            &edge_cache,
            tolerance,
            false,
        )? {
            return Ok(trimmed);
        }
    }
    Ok(parameter_grid(surface, domain, sense, tolerance))
}

pub(crate) fn stated_domain(surface: &SurfaceDef, face: &Face) -> cadio_model::Domain {
    if let Some(domain) = face.domain {
        return domain;
    }
    match surface {
        SurfaceDef::Offset { base, .. } => stated_domain(base, face),
        SurfaceDef::Nurbs(patch) => {
            let ([u0, u1], [v0, v1]) = patch.domain();
            cadio_model::Domain::new(u0, u1, v0, v1)
        }
        _ => {
            let (period_u, period_v) = crate::surface_eval::SurfaceEval::period(surface);
            cadio_model::Domain::new(
                0.0,
                period_u.unwrap_or(std::f64::consts::TAU),
                0.0,
                period_v.unwrap_or(1.0),
            )
        }
    }
}

/// A surface meshed on its own `(u, v)` grid.
///
/// A direction whose domain is exactly one period has no boundary there: its samples wrap, so the
/// seam is not a rim and the mesh closes across it. The step count follows the domain's own extent,
/// so the same surface meshes the same way whichever face of it is asked for.
fn parameter_grid(
    surface: &SurfaceDef,
    domain: cadio_model::Domain,
    sense: Sense,
    tolerance: Tolerance,
) -> Vec<Triangle> {
    let extent = domain_extent(surface, domain);
    let (steps_u, steps_v) = match surface {
        SurfaceDef::Torus {
            major_radius,
            minor_radius,
            ..
        } => {
            let tau = std::f64::consts::TAU;
            let patch_s = patch_steps_of(extent, tolerance);
            let su = (((steps_for(major_radius.abs() + minor_radius.abs(), tolerance) as f64)
                * (domain.u1 - domain.u0).abs()
                / tau)
                .ceil() as usize)
                .max(patch_s);
            let sv = (((steps_for(*minor_radius, tolerance) as f64) * (domain.v1 - domain.v0).abs()
                / tau)
                .ceil() as usize)
                .max(patch_s);
            (su.clamp(8, 96), sv.clamp(8, 48))
        }
        _ => {
            let s = patch_steps_of(extent, tolerance).clamp(4, 64);
            (s, s)
        }
    };
    // A cell with no area is nothing at all; the floor is a length to the fourth so that a
    // millimetre-scale ring and a metre-scale one lose exactly the cells they should.
    let floor = 1e-18 * extent * extent;
    let (period_u, period_v) = crate::surface_eval::SurfaceEval::period(surface);
    let closes = |period: Option<f64>, low: f64, high: f64| {
        period.is_some_and(|period| {
            period > 0.0 && (high - low - period).abs() <= 1e-9 * period.abs().max(1.0)
        })
    };
    let closed_u = closes(period_u, domain.u0, domain.u1);
    let closed_v = closes(period_v, domain.v0, domain.v1);
    let positions = |closed: bool, low: f64, high: f64, steps: usize| -> Vec<f64> {
        if closed {
            uniform_positions([low, high], steps)
        } else {
            (0..=steps)
                .map(|step| low + (high - low) * step as f64 / steps as f64)
                .collect()
        }
    };
    let us = positions(closed_u, domain.u0, domain.u1, steps_u);
    let vs = positions(closed_v, domain.v0, domain.v1, steps_v);
    let (columns, rows) = (us.len(), vs.len());
    if columns < 2 || rows < 2 {
        return Vec::new();
    }
    let mut grid = Vec::with_capacity(columns * rows);
    for u in &us {
        for v in &vs {
            grid.push(crate::surface_eval::SurfaceEval::eval(surface, *u, *v).point);
        }
    }
    let at = |i: usize, j: usize| grid[(i % columns) * rows + (j % rows)];
    let step_u = (domain.u1 - domain.u0) / if closed_u { columns } else { columns - 1 } as f64;
    let step_v = (domain.v1 - domain.v0) / if closed_v { rows } else { rows - 1 } as f64;

    let last_i = if closed_u { columns } else { columns - 1 };
    let last_j = if closed_v { rows } else { rows - 1 };
    let mut triangles = Vec::with_capacity(last_i * last_j * 2);
    for i in 0..last_i {
        for j in 0..last_j {
            let corners = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            // The reference is the **cell's** own normal, not one normal for the whole face: a
            // torus's normal turns a whole turn as its tube is walked, so a single one would flip
            // half the ring inside out and its mesh would weigh nothing.
            let mut facing = crate::surface_eval::SurfaceEval::eval(
                surface,
                domain.u0 + (i as f64 + 0.5) * step_u,
                domain.v0 + (j as f64 + 0.5) * step_v,
            )
            .normal;
            if facing == Vector3::ZERO {
                facing = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
            }
            if sense == Sense::Reversed {
                facing = facing * -1.0;
            }
            for (a, b, c) in [
                (corners[0], corners[1], corners[2]),
                (corners[0], corners[2], corners[3]),
            ] {
                // A cell with no area is nothing at all, which is what a pole's own ring states.
                if (b - a).cross(c - a).length() > floor {
                    triangles.push(oriented(a, b, c, facing));
                }
            }
        }
    }
    triangles
}

/// The diagonal of the box the surface's own samples over `domain` span.
fn domain_extent(surface: &SurfaceDef, domain: cadio_model::Domain) -> f64 {
    let mut low = Point3::new(f64::MAX, f64::MAX, f64::MAX);
    let mut high = Point3::new(f64::MIN, f64::MIN, f64::MIN);
    for i in 0..=4 {
        let u = domain.u0 + (domain.u1 - domain.u0) * i as f64 / 4.0;
        for j in 0..=4 {
            let v = domain.v0 + (domain.v1 - domain.v0) * j as f64 / 4.0;
            let point = crate::surface_eval::SurfaceEval::eval(surface, u, v).point;
            low = Point3::new(low.x.min(point.x), low.y.min(point.y), low.z.min(point.z));
            high = Point3::new(
                high.x.max(point.x),
                high.y.max(point.y),
                high.z.max(point.z),
            );
        }
    }
    if low.x > high.x {
        return 1.0;
    }
    low.distance(high)
}

/// The points an elliptical arc is sampled at, on the ellipse's own axes.
///
/// The count comes from the larger semi-axis, so a long thin ellipse is sampled finely enough
/// along its flat ends, and every face that uses the same curve produces the same points.
fn ellipse_points(curve: &CurveDef, tolerance: Tolerance) -> Vec<Point3> {
    let CurveDef::Ellipse {
        major, minor, span, ..
    } = *curve
    else {
        return Vec::new();
    };
    let sweep = span.abs();
    let steps = steps_for(major.abs().max(minor.abs()), tolerance);
    let count = (((steps as f64) * sweep / std::f64::consts::TAU).ceil() as usize).max(1);
    let whole = (sweep - std::f64::consts::TAU).abs() <= 1e-9;
    let samples = if whole { count } else { count + 1 };
    (0..samples)
        .map(|step| curve.point_at(step as f64 / count as f64))
        .collect()
}

/// How many steps a circle of this radius is sampled in, so a chord's sag stays inside the
/// tolerance.
fn steps_for(radius: f64, tolerance: Tolerance) -> usize {
    let sag = tolerance.linear.max(1e-9);
    let radius = radius.abs().max(1e-9);
    let ratio = (1.0 - sag / radius).clamp(-1.0, 1.0);
    let angle = 2.0 * ratio.acos();
    if angle <= 1e-6 {
        return 512;
    }
    ((std::f64::consts::TAU / angle).ceil() as usize).clamp(8, 512)
}

/// One point of a circle, in the circle's own basis.
fn on_circle(centre: Point3, normal: Vector3, radius: f64, angle: f64) -> Point3 {
    let (u, v) = CurveDef::basis(normal);
    let (sin, cos) = angle.sin_cos();
    Point3::new(
        centre.x + radius * (cos * u.x + sin * v.x),
        centre.y + radius * (cos * u.y + sin * v.y),
        centre.z + radius * (cos * u.z + sin * v.z),
    )
}

/// The points of a circle curve, sampled the one way both a cap and a band use.
fn circle_points(
    centre: Point3,
    normal: Vector3,
    radius: f64,
    start: f64,
    span: f64,
    tolerance: Tolerance,
) -> Vec<Point3> {
    let sweep = span.abs();
    let steps = steps_for(radius, tolerance);
    let count = (((steps as f64) * sweep / std::f64::consts::TAU).ceil() as usize).max(1);
    let direction = if span >= 0.0 { 1.0 } else { -1.0 };
    // A whole turn ends where it began, so the last sample is the first. A partial arc ends
    // somewhere else, and the faces on either side of it close against that end: the end is a
    // sample like the start, or the wall stops one step short of its own seam.
    let whole = (sweep - std::f64::consts::TAU).abs() <= 1e-9;
    let samples = if whole { count } else { count + 1 };
    (0..samples)
        .map(|step| {
            let angle = start + direction * sweep * (step as f64) / (count as f64);
            on_circle(centre, normal, radius, angle)
        })
        .collect()
}

/// Every loop of a face as a ring of points, outer first.
pub(crate) fn rings_of(
    body: &Body,
    face: &cadio_model::Face,
    tolerance: Tolerance,
) -> Vec<Vec<Point3>> {
    let edge_cache = discretize_edges(body, tolerance);
    rings_of_cached(body, face, &edge_cache, tolerance)
}

/// Every loop of a face as a ring of points, outer first, consuming Stage 1 cached edge polylines.
fn rings_of_cached(
    body: &Body,
    face: &cadio_model::Face,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Vec<Vec<Point3>> {
    // The outer boundary first, then the holes: the triangulator treats the first ring as the region. The
    // ordering is stable, so a face that states no holes reads exactly as it did.
    let mut loops: Vec<&cadio_model::Loop> = face.loops.iter().collect();
    loops.sort_by_key(|loop_| loop_.internal);
    loops
        .into_iter()
        .map(|loop_| ring_of_loop_cached(body, loop_, edge_cache, tolerance))
        .filter(|ring| ring.len() >= 3)
        .collect()
}

/// One loop as a ring of points.
pub(crate) fn ring_of_loop(
    body: &Body,
    loop_: &cadio_model::Loop,
    tolerance: Tolerance,
) -> Vec<Point3> {
    let edge_cache = discretize_edges(body, tolerance);
    ring_of_loop_cached(body, loop_, &edge_cache, tolerance)
}

/// One loop as a ring of points, consuming Stage 1 cached edge polylines forward or reversed.
fn ring_of_loop_cached(
    body: &Body,
    loop_: &cadio_model::Loop,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Vec<Point3> {
    let mut points: Vec<Point3> = Vec::new();
    for coedge in &loop_.coedges {
        if let Some(sampled) = edge_cache.get(&coedge.edge) {
            match coedge.sense {
                Sense::Forward => {
                    for point in sampled {
                        push_new(&mut points, *point, tolerance);
                    }
                }
                Sense::Reversed => {
                    for point in sampled.iter().rev() {
                        push_new(&mut points, *point, tolerance);
                    }
                }
            }
            continue;
        }
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        if let Some(mut sampled) = discretize_edge(body, edge, tolerance) {
            if coedge.sense == Sense::Reversed {
                sampled.reverse();
            }
            for point in sampled {
                push_new(&mut points, point, tolerance);
            }
        }
    }
    // A closed ring does not repeat where it started. The last edge ends at a corner computed
    // from a different angle than the first one started from, so they meet to the tolerance and
    // not to the last bit.
    let closes = match (points.first(), points.last()) {
        (Some(first), Some(last)) => {
            (Vector3::from(*first) - Vector3::from(*last)).length() <= tolerance.linear
        }
        _ => false,
    };
    if points.len() > 2 && closes {
        points.pop();
    }
    points
}

/// Drop the samples that stand on the chord between their neighbours.
///
/// A curve this build fits — the crossing of two surfaces, a straight run stated as a spline —
/// carries points that the chord already states, and a ring made of them is a polygon with a
/// thousand nearly-collinear corners: ear clipping then clips across them, and the chord it draws
/// on the rim is not the chord the face across the rim draws. The simplification is a property of
/// the curve's own samples, so both faces of one rim apply exactly the same one.
fn simplify_chords(sampled: &mut Vec<Point3>, tolerance: Tolerance) {
    if sampled.len() < 3 {
        return;
    }
    let admitted = tolerance.linear * 0.1;
    let mut kept: Vec<Point3> = Vec::with_capacity(sampled.len());
    kept.push(sampled[0]);
    for index in 1..sampled.len() - 1 {
        let (previous, point, next) = (kept[kept.len() - 1], sampled[index], sampled[index + 1]);
        let span = Vector3::from(next) - Vector3::from(previous);
        let offset = Vector3::from(point) - Vector3::from(previous);
        let length = span.length();
        let distance = if length <= f64::MIN_POSITIVE {
            offset.length()
        } else {
            (offset - span * (offset.dot(span) / (length * length))).length()
        };
        if distance > admitted {
            kept.push(point);
        }
    }
    kept.push(sampled[sampled.len() - 1]);
    *sampled = kept;
}

/// Put an arc's own corners on the vertices its edge states.
///
/// A curve sampled from its own parameters ends within a rounding of its corner, and the face across
/// the rim draws the same arc from the same edge — but the two faces' rings may keep different ends of
/// the two arcs meeting there, and a corner one part in `1e9` apart is an open edge in the mesh. The
/// vertex is the corner both faces share, so both rings end exactly there.
fn snap_corners(
    edge: &cadio_model::Edge,
    sampled: &mut [Point3],
    body: &Body,
    tolerance: Tolerance,
) {
    let ends = edge.vertices.map(|id| {
        body.vertices
            .iter()
            .find(|vertex| vertex.id == id)
            .map(|vertex| vertex.point)
    });
    // A closed rim has no corner to snap: both of its ends are the same point, and moving them
    // along the circle would open the ring.
    if edge.vertices[0] == edge.vertices[1] {
        return;
    }
    // Only a rounding is snapped: an arc whose end stands away from its own vertex is a different
    // statement, not the same one written twice.
    let admitted = tolerance.linear;
    if let (Some(first), Some(last)) = (ends[0], ends[1]) {
        if let Some(start) = sampled.first_mut()
            && start.distance(first) <= admitted
        {
            *start = first;
        }
        if let Some(end) = sampled.last_mut()
            && end.distance(last) <= admitted
        {
            *end = last;
        }
    }
}

/// Append a point unless it is already the last one.
fn push_new(points: &mut Vec<Point3>, point: Point3, tolerance: Tolerance) {
    // Two arc ends that meet at a corner are computed from different arguments and differ in the
    // last bits; a ring that keeps both draws a sliver whose corners are one point to the mesh.
    let close = points
        .last()
        .map(|last| (Vector3::from(*last) - Vector3::from(point)).length() <= tolerance.linear)
        .unwrap_or(false);
    if !close {
        points.push(point);
    }
}

/// Whether a multi-loop cylinder face has a circle/ellipse outer rim loop plus a pure-NURBS
/// side-bore hole loop (which STEP may emit with `internal == false`).
fn has_cylinder_nurbs_hole(body: &Body, face: &cadio_model::Face) -> bool {
    if face.loops.len() <= 1 {
        return false;
    }
    let has_circle_loop = face.loops.iter().any(|l| {
        l.coedges.iter().any(|c| {
            body.edge(c.edge)
                .and_then(|e| body.curve(e.curve))
                .is_some_and(|cv| matches!(cv, CurveDef::Circle { .. } | CurveDef::Ellipse { .. }))
        })
    });
    let has_pure_nurbs_loop = face.loops.iter().any(|l| {
        !l.coedges.is_empty()
            && l.coedges.iter().all(|c| {
                body.edge(c.edge)
                    .and_then(|e| body.curve(e.curve))
                    .is_some_and(|cv| matches!(cv, CurveDef::Nurbs(_)))
            })
    });
    has_circle_loop && has_pure_nurbs_loop
}

/// The two rings a cylinder or cone face runs between.
fn band_rings(
    body: &Body,
    face: &cadio_model::Face,
    axis: Vector3,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Option<(Vec<Point3>, Vec<Point3>, bool)> {
    if has_cylinder_nurbs_hole(body, face) {
        return None;
    }
    // Each entry carries the rim, and how much of a full turn its arcs have added up to.
    let mut rings: Vec<(f64, Vec<Point3>, f64)> = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            // The rim's own centre, and its own sampling: a slanted cut leaves an ellipse, and
            // the ring still has one point per parameter, so the band stays untwisted.
            let (centre, sweep_arc) = match curve {
                CurveDef::Circle { centre, span, .. } => (*centre, span.abs()),
                CurveDef::Ellipse { centre, span, .. } => (*centre, span.abs()),
                // A seam and a spline are never a band's rim: a band is bounded by circles, and a corner is
                // not one.
                CurveDef::CylinderSeam { .. } | CurveDef::Line { .. } | CurveDef::Nurbs(_) => {
                    continue;
                }
            };
            let points = edge_cache
                .get(&edge.id)
                .cloned()
                .or_else(|| discretize_edge(body, edge, tolerance))
                .unwrap_or_default();
            // Measured along the face's own axis, not along each rim circle's normal: a
            // cylinder face's two rims carry opposite circle normals, and projecting on
            // those would put both rims at the same end of the axis.
            let along =
                Vector3::from(centre).dot(axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0)));
            // A rim drawn as several arcs is **one** rim: the arcs at one height are appended to each
            // other, so a wall whose rims are quarter circles is a wall and not a quarter of one.
            if let Some((_, existing, sweep_total)) = rings
                .iter_mut()
                .find(|(height, _, _)| (*height - along).abs() < 1e-9)
            {
                for point in points {
                    if existing
                        .last()
                        .is_none_or(|last: &Point3| last.distance(point) > tolerance.linear)
                        && existing
                            .first()
                            .is_none_or(|first| first.distance(point) > tolerance.linear)
                    {
                        existing.push(point);
                    }
                }
                *sweep_total += sweep_arc;
                continue;
            }
            rings.push((along, points, sweep_arc));
        }
    }
    rings.sort_by(|left, right| left.0.total_cmp(&right.0));
    if rings.len() != 2 {
        return None;
    }
    let (_, mut high, high_sweep) = rings.pop()?;
    let (_, mut low, low_sweep) = rings.pop()?;
    let whole_turn = |sweep: f64| (sweep - std::f64::consts::TAU).abs() <= 1e-6;
    let closed = whole_turn(high_sweep) && whole_turn(low_sweep);
    if closed {
        // Both rims must run the same way round the axis, or the band they make is a twist that
        // still closes and still has the right counts, and encloses the wrong volume. An open
        // arc has no way round: its two rims are paired point for point by their own sampling.
        orient_ring(&mut low, axis);
        orient_ring(&mut high, axis);
        // Two rims of one wall are the same circle at two heights, but each is read from its own
        // curve, and two curves of one circle may start at different angles. Pairing them by
        // index without lining the starts up twists the band: it closes, and it encloses the
        // wrong volume.
        if let Some(start) = low.first().copied()
            && high.len() == low.len()
            && let Some((offset, _)) = high.iter().enumerate().min_by(|(_, one), (_, other)| {
                one.distance(start).total_cmp(&other.distance(start))
            })
        {
            high.rotate_left(offset);
        }
    } else if let (Some(&l0), Some(&l1), Some(&h0), Some(&h1)) =
        (low.first(), low.last(), high.first(), high.last())
        && l0.distance(h0) + l1.distance(h1) > l0.distance(h1) + l1.distance(h0)
    {
        high.reverse();
    }
    Some((low, high, closed))
}

/// Whether a ring runs counter-clockwise about an axis, and reversing it when it does not.
fn orient_ring(ring: &mut [Point3], axis: Vector3) {
    let centre = ring.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
        sum + Vector3::from(*point)
    }) * (1.0 / ring.len() as f64);
    let mut total = 0.0;
    for index in 0..ring.len() {
        let a = Vector3::from(ring[index]) - centre;
        let b = Vector3::from(ring[(index + 1) % ring.len()]) - centre;
        total += a.cross(b).dot(axis);
    }
    if total < 0.0 {
        ring.reverse();
    }
}

/// A band between two rings of the same length, cut into quads and then into triangles.
fn band(
    low: &[Point3],
    high: &[Point3],
    origin: Point3,
    axis: Vector3,
    sense: Sense,
    closed: bool,
) -> Vec<Triangle> {
    let mut triangles = Vec::new();
    if low.len() != high.len() || low.len() < 3 {
        return triangles;
    }
    let axis = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let origin_vec = Vector3::from(origin);
    let count = low.len();
    // A whole rim closes on itself; a partial one ends at its two seams, and the strip between
    // them does not wrap: the last pair and the first are two different seams, not one edge.
    let pairs = if closed { count } else { count - 1 };
    let mut agreement = 0.0;
    for index in 0..pairs {
        let next = (index + 1) % count;
        let (a, b, c, d) = (low[index], low[next], high[next], high[index]);
        let va = Vector3::from(a);
        let vb = Vector3::from(b);
        let vc = Vector3::from(c);
        let vd = Vector3::from(d);
        let mid = (va + vb + vc + vd) * 0.25;
        let offset = mid - origin_vec;
        let radial = offset - axis * offset.dot(axis);
        let geom = (vb - va).cross(vc - va) + (vc - va).cross(vd - va);
        agreement += geom.dot(radial);
        triangles.push(Triangle { a, b, c });
        triangles.push(Triangle { a, b: c, c: d });
    }
    // Every triangle in the band carries the same outward vs inward sense measured directly
    // against `origin`/`axis`, so closed rings, split-arc bores, and mirrored bodies agree.
    if (agreement > 0.0) != (sense == Sense::Forward) {
        for triangle in &mut triangles {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
    }
    triangles
}

/// Triangulate a planar face: one ring, or an outer ring with holes, in O(N log N) time using
/// sweep-line y-monotone partitioning and linear-time monotone polygon triangulation.
///
/// Every output triangle uses the exact original 3D `Point3` vertices from `rings` so shared
/// boundary edges remain bit-identical across adjacent faces.
fn triangulate_rings(
    rings: &[Vec<Point3>],
    outward: Vector3,
) -> Result<Vec<Triangle>, KernelError> {
    let Some(outer) = rings.first() else {
        return Ok(Vec::new());
    };
    if outer.len() < 3 {
        return Ok(Vec::new());
    }
    let outward_unit = outward.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let (u_axis, mut v_axis) = cadio_model::CurveDef::basis(outward_unit);
    if u_axis.cross(v_axis).dot(outward_unit) < 0.0 {
        v_axis = v_axis * -1.0;
    }

    let mut pts3: Vec<Point3> = Vec::new();
    let mut pts2: Vec<(f64, f64)> = Vec::new();
    let mut ring_ranges: Vec<(usize, usize)> = Vec::with_capacity(rings.len());

    for (ring_idx, ring) in rings.iter().enumerate() {
        let mut clean: Vec<Point3> = Vec::with_capacity(ring.len());
        for point in ring {
            let repeated = clean.last().is_some_and(|last: &Point3| {
                (last.x - point.x).abs() < 1e-12
                    && (last.y - point.y).abs() < 1e-12
                    && (last.z - point.z).abs() < 1e-12
            });
            if !repeated {
                clean.push(*point);
            }
        }
        if clean.len() > 3 {
            let first = clean[0];
            let last = *clean.last().expect("three points");
            if (last.x - first.x).abs() < 1e-12
                && (last.y - first.y).abs() < 1e-12
                && (last.z - first.z).abs() < 1e-12
            {
                clean.pop();
            }
        }
        if clean.len() < 3 {
            if ring_idx == 0 {
                return Ok(Vec::new());
            }
            continue;
        }
        let mut proj: Vec<(f64, f64)> = clean
            .iter()
            .map(|p| {
                let v = Vector3::from(*p);
                (v.dot(u_axis), v.dot(v_axis))
            })
            .collect();
        let mut area2 = 0.0;
        for i in 0..proj.len() {
            let j = (i + 1) % proj.len();
            area2 += proj[i].0 * proj[j].1 - proj[j].0 * proj[i].1;
        }
        let want_ccw = ring_idx == 0;
        if (area2 > 0.0) != want_ccw {
            clean.reverse();
            proj.reverse();
        }
        let start = pts3.len();
        pts3.extend(clean);
        pts2.extend(proj);
        ring_ranges.push((start, pts3.len()));
    }

    if ring_ranges.is_empty() {
        return Ok(Vec::new());
    }

    let tris_opt = monotone_triangulate_pslg(&pts2, &ring_ranges).or_else(|| {
        // Axis-aligned horizontal edges can create sweep tie-breaks where monotone partitioning
        // returns None; retry once with an irrational-angle rotation of the 2D projection.
        const THETA: f64 = 0.371_234_5;
        let (sin_t, cos_t) = THETA.sin_cos();
        let pts2_rot: Vec<(f64, f64)> = pts2
            .iter()
            .map(|&(u, v)| (u * cos_t - v * sin_t, u * sin_t + v * cos_t))
            .collect();
        monotone_triangulate_pslg(&pts2_rot, &ring_ranges)
    });
    if let Some(tris) = tris_opt {
        let mut out = Vec::with_capacity(tris.len());
        for (i, j, k) in tris {
            let (a, b, c) = (pts3[i], pts3[j], pts3[k]);
            let geom = (b - a).cross(c - a);
            if geom.dot(outward_unit) < 0.0 {
                out.push(Triangle { a, b: c, c: b });
            } else {
                out.push(Triangle { a, b, c });
            }
        }
        return Ok(out);
    }

    bridge_and_ear_clip(rings, outward)
}

/// Fallback bridging + ear-clipping for degenerate parameter-space loops (e.g. 0-area periodic
/// UV ribbons where sweep-line y-monotone partitioning cannot find a strictly interior left edge).
fn bridge_and_ear_clip(
    rings: &[Vec<Point3>],
    outward: Vector3,
) -> Result<Vec<Triangle>, KernelError> {
    let Some(outer) = rings.first() else {
        return Ok(Vec::new());
    };
    let outward_unit = outward.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let (u_axis, mut v_axis) = cadio_model::CurveDef::basis(outward_unit);
    if u_axis.cross(v_axis).dot(outward_unit) < 0.0 {
        v_axis = v_axis * -1.0;
    }
    let project2 = |p: Point3| -> (f64, f64) {
        let v = Vector3::from(p);
        (v.dot(u_axis), v.dot(v_axis))
    };
    let dedup_clean = |ring: &[Point3]| -> Vec<(Point3, (f64, f64))> {
        let mut clean: Vec<Point3> = Vec::with_capacity(ring.len());
        for point in ring {
            let repeated = clean.last().is_some_and(|last: &Point3| {
                (last.x - point.x).abs() < 1e-12
                    && (last.y - point.y).abs() < 1e-12
                    && (last.z - point.z).abs() < 1e-12
            });
            if !repeated {
                clean.push(*point);
            }
        }
        if clean.len() > 3 {
            let first = clean[0];
            let last = *clean.last().expect("three points");
            if (last.x - first.x).abs() < 1e-12
                && (last.y - first.y).abs() < 1e-12
                && (last.z - first.z).abs() < 1e-12
            {
                clean.pop();
            }
        }
        clean.into_iter().map(|p| (p, project2(p))).collect()
    };
    let signed_area2 = |verts: &[(Point3, (f64, f64))]| -> f64 {
        let mut area = 0.0;
        for i in 0..verts.len() {
            let j = (i + 1) % verts.len();
            area += verts[i].1.0 * verts[j].1.1 - verts[j].1.0 * verts[i].1.1;
        }
        area
    };
    let orient = |verts: &mut [(Point3, (f64, f64))], positive: bool| {
        if (signed_area2(verts) > 0.0) != positive {
            verts.reverse();
        }
    };
    let cross2 = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| -> f64 {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    let segments_cross2 = |a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)| -> bool {
        if a.0.max(b.0) < c.0.min(d.0)
            || c.0.max(d.0) < a.0.min(b.0)
            || a.1.max(b.1) < c.1.min(d.1)
            || c.1.max(d.1) < a.1.min(b.1)
        {
            return false;
        }
        let (d1, d2) = (cross2(c, d, a), cross2(c, d, b));
        let (d3, d4) = (cross2(a, b, c), cross2(a, b, d));
        (d1 * d2 < 0.0) && (d3 * d4 < 0.0)
    };
    let point_on_open_seg2 = |pt: (f64, f64), a: (f64, f64), b: (f64, f64)| -> bool {
        let ab_u = b.0 - a.0;
        let ab_v = b.1 - a.1;
        let len2 = ab_u * ab_u + ab_v * ab_v;
        if len2 <= 1e-24 {
            return false;
        }
        let cross = cross2(a, b, pt);
        if cross * cross > 1e-20 * len2 {
            return false;
        }
        let t = ((pt.0 - a.0) * ab_u + (pt.1 - a.1) * ab_v) / len2;
        t > 1e-9 && t < 1.0 - 1e-9
    };
    let in_cone2 = |a: (f64, f64), b: (f64, f64), c: (f64, f64), q: (f64, f64)| -> bool {
        let turn = cross2(a, b, c);
        if turn > 1e-12 {
            cross2(a, b, q) > 1e-12 && cross2(b, c, q) > 1e-12
        } else if turn < -1e-12 {
            cross2(a, b, q) > 1e-12 || cross2(b, c, q) > 1e-12
        } else {
            let dot = (b.0 - a.0) * (c.0 - b.0) + (b.1 - a.1) * (c.1 - b.1);
            if dot >= 0.0 {
                cross2(a, b, q) > 1e-12
            } else {
                let ab_u = b.0 - a.0;
                let ab_v = b.1 - a.1;
                let bq_u = q.0 - b.0;
                let bq_v = q.1 - b.1;
                cross2(a, b, q).abs() > 1e-12 || (ab_u * bq_u + ab_v * bq_v) > 0.0
            }
        }
    };
    let crosses_ring2 = |a: (f64, f64),
                         b: (f64, f64),
                         ring: &[(Point3, (f64, f64))],
                         skip: usize,
                         check_open_seg: bool|
     -> bool {
        let (min_u, max_u) = (a.0.min(b.0), a.0.max(b.0));
        let (min_v, max_v) = (a.1.min(b.1), a.1.max(b.1));
        for index in 0..ring.len() {
            if index == skip || (index + 1) % ring.len() == skip {
                continue;
            }
            let (c, d) = (ring[index].1, ring[(index + 1) % ring.len()].1);
            if c.0.max(d.0) < min_u
                || c.0.min(d.0) > max_u
                || c.1.max(d.1) < min_v
                || c.1.min(d.1) > max_v
            {
                continue;
            }
            if segments_cross2(a, b, c, d) || (check_open_seg && point_on_open_seg2(c, a, b)) {
                return true;
            }
        }
        false
    };
    let crosses_any2 =
        |a: (f64, f64), b: (f64, f64), ring: &[(Point3, (f64, f64))], skip: usize| {
            crosses_ring2(a, b, ring, skip, true)
        };
    let crosses_strict2 =
        |a: (f64, f64), b: (f64, f64), ring: &[(Point3, (f64, f64))], skip: usize| {
            crosses_ring2(a, b, ring, skip, false)
        };

    let mut polygon = dedup_clean(outer);
    if polygon.len() < 3 {
        return Ok(Vec::new());
    }
    orient(&mut polygon, true);

    // Order holes from rightmost max-u to leftmost (Eberly's rightmost-vertex bridge method).
    type ProjectedRing = Vec<(Point3, (f64, f64))>;
    let mut holes: Vec<(f64, usize, ProjectedRing)> = Vec::new();
    for hole in &rings[1..] {
        let mut ring = dedup_clean(hole);
        if ring.len() < 3 {
            continue;
        }
        orient(&mut ring, false);
        let (right_idx, right_pt) = ring
            .iter()
            .enumerate()
            .max_by(|(_, (_, a)), (_, (_, b))| {
                a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1))
            })
            .expect("ring has >= 3 verts");
        holes.push((right_pt.1.0, right_idx, ring));
    }
    holes.sort_by(|a, b| b.0.total_cmp(&a.0));

    for (_, right_j, ring) in holes {
        let n = polygon.len();
        let can_bridge = |i: usize, k: usize| -> bool {
            let p = polygon[i].1;
            let q = ring[k].1;
            let prev_i = (i + n - 1) % n;
            let next_i = (i + 1) % n;
            let prev_k = (k + ring.len() - 1) % ring.len();
            let next_k = (k + 1) % ring.len();
            in_cone2(polygon[prev_i].1, p, polygon[next_i].1, q)
                && in_cone2(ring[prev_k].1, q, ring[next_k].1, p)
                && !crosses_any2(q, p, &polygon, i)
                && !crosses_any2(q, p, &ring, k)
        };

        // Tier 0: Coincident / touching vertex between hole and polygon (filter by bbox first).
        let mut chosen: Option<(usize, usize)> = None;
        let (mut rmin_u, mut rmax_u) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut rmin_v, mut rmax_v) = (f64::INFINITY, f64::NEG_INFINITY);
        for &(_, pt) in &ring {
            rmin_u = rmin_u.min(pt.0);
            rmax_u = rmax_u.max(pt.0);
            rmin_v = rmin_v.min(pt.1);
            rmax_v = rmax_v.max(pt.1);
        }
        'tier0: for (i, &(_, p)) in polygon.iter().enumerate() {
            if p.0 < rmin_u - 1e-9
                || p.0 > rmax_u + 1e-9
                || p.1 < rmin_v - 1e-9
                || p.1 > rmax_v + 1e-9
            {
                continue;
            }
            for (k, &(_, r)) in ring.iter().enumerate() {
                if (p.0 - r.0).abs() < 1e-9 && (p.1 - r.1).abs() < 1e-9 {
                    chosen = Some((i, k));
                    break 'tier0;
                }
            }
        }

        // Tier 1: Eberly +u ray from rightmost hole vertex `right_j`.
        let m = ring[right_j].1;
        if chosen.is_none() {
            let mut hit: Option<(f64, usize, (f64, f64))> = None;
            for e in 0..n {
                let a = polygon[e].1;
                let b = polygon[(e + 1) % n].1;
                if !(a.1 <= m.1 && b.1 > m.1) {
                    continue;
                }
                let denom = b.1 - a.1;
                if denom.abs() <= 1e-18 {
                    continue;
                }
                let t = (m.1 - a.1) / denom;
                let u_hit = a.0 + t * (b.0 - a.0);
                if u_hit >= m.0 - 1e-12 && hit.is_none_or(|(best_u, _, _)| u_hit < best_u) {
                    hit = Some((u_hit, e, (u_hit, m.1)));
                }
            }
            if let Some((_, e_hit, inter)) = hit {
                let a_idx = e_hit;
                let b_idx = (e_hit + 1) % n;
                let p_idx = if polygon[a_idx].1.0 >= polygon[b_idx].1.0 {
                    a_idx
                } else {
                    b_idx
                };
                let p = polygon[p_idx].1;
                let cand_i = if (inter.0 - p.0).abs() <= 1e-12 && (inter.1 - p.1).abs() <= 1e-12 {
                    p_idx
                } else {
                    let mut best_cand: Option<(f64, f64, usize)> = None;
                    let tri_sign = cross2(m, inter, p);
                    for (r_idx, &(_, r)) in polygon.iter().enumerate() {
                        if r_idx == p_idx || r.0 < m.0 - 1e-12 {
                            continue;
                        }
                        let c1 = cross2(m, inter, r);
                        let c2 = cross2(inter, p, r);
                        let c3 = cross2(p, m, r);
                        let inside = if tri_sign >= 0.0 {
                            c1 >= -1e-12 && c2 >= -1e-12 && c3 >= -1e-12
                        } else {
                            c1 <= 1e-12 && c2 <= 1e-12 && c3 <= 1e-12
                        };
                        if !inside {
                            continue;
                        }
                        let du = r.0 - m.0;
                        let dv = r.1 - m.1;
                        let dist2 = du * du + dv * dv;
                        if dist2 <= 1e-24 {
                            continue;
                        }
                        let cos_theta = (du / dist2.sqrt()).clamp(-1.0, 1.0);
                        if best_cand.is_none_or(|(best_cos, best_d2, _)| {
                            cos_theta > best_cos + 1e-12
                                || ((cos_theta - best_cos).abs() <= 1e-12 && dist2 < best_d2)
                        }) {
                            best_cand = Some((cos_theta, dist2, r_idx));
                        }
                    }
                    best_cand.map_or(p_idx, |(_, _, idx)| idx)
                };
                if can_bridge(cand_i, right_j) {
                    chosen = Some((cand_i, right_j));
                }
            }
        }

        let nearest_poly_for = |q: (f64, f64), cap: usize| -> Vec<(f64, usize)> {
            let mut order: Vec<(f64, usize)> = polygon
                .iter()
                .enumerate()
                .map(|(i, (_, p))| ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2), i))
                .collect();
            if cap < order.len() {
                order.select_nth_unstable_by(cap, |a, b| a.0.total_cmp(&b.0));
                order.truncate(cap);
            }
            order.sort_by(|a, b| a.0.total_cmp(&b.0));
            order
        };

        // Tier 2: Rightmost hole vertex `right_j` strict visibility over all polygon vertices.
        if chosen.is_none() {
            for (_, i) in nearest_poly_for(m, n) {
                if can_bridge(i, right_j) {
                    chosen = Some((i, right_j));
                    break;
                }
            }
        }

        let sample_count = ring.len().min(16);
        let sampled_hole_indices: Vec<usize> = (0..sample_count)
            .map(|s| (s * ring.len()) / sample_count)
            .collect();

        // Tier 3: Bounded multi-vertex strict visibility around hole vertices (`k != right_j`).
        if chosen.is_none() {
            let mut best: Option<(f64, usize, usize)> = None;
            for &k in &sampled_hole_indices {
                if k == right_j {
                    continue;
                }
                let q = ring[k].1;
                for (d2, i) in nearest_poly_for(q, 32) {
                    if best.is_some_and(|(cur_d2, _, _)| d2 >= cur_d2) {
                        break;
                    }
                    if can_bridge(i, k) {
                        best = Some((d2, i, k));
                        break;
                    }
                }
            }
            if let Some((_, i, k)) = best {
                chosen = Some((i, k));
            }
        }

        // Tier 4: Permissive non-crossing fallback (2D segment crossing only, bounded).
        if chosen.is_none() {
            let mut best: Option<(f64, usize, usize)> = None;
            let poly_cap = n.min(64);
            for &k in &sampled_hole_indices {
                let q = ring[k].1;
                for (d2, i) in nearest_poly_for(q, poly_cap) {
                    if best.is_some_and(|(cur_d2, _, _)| d2 >= cur_d2) {
                        break;
                    }
                    let p = polygon[i].1;
                    if !crosses_strict2(q, p, &polygon, i) && !crosses_strict2(q, p, &ring, k) {
                        best = Some((d2, i, k));
                        break;
                    }
                }
            }
            if let Some((_, i, k)) = best {
                chosen = Some((i, k));
            }
        }

        let Some((i, j)) = chosen else {
            return Err(KernelError::unsupported(
                Capability::MassProperties,
                "a hole in this face cannot be bridged to its boundary without crossing it, so \
                 the face is not tessellated",
            ));
        };
        let mut merged = Vec::with_capacity(polygon.len() + ring.len() + 2);
        merged.extend_from_slice(&polygon[..=i]);
        for step in 0..ring.len() {
            merged.push(ring[(j + step) % ring.len()]);
        }
        merged.push(ring[j]);
        merged.extend_from_slice(&polygon[i..]);
        polygon = merged;
    }

    let mut points: Vec<(Point3, (f64, f64))> = Vec::with_capacity(polygon.len());
    for &(pt3, pt2) in &polygon {
        let repeated = points.last().is_some_and(|(last, _)| {
            (last.x - pt3.x).abs() < 1e-12
                && (last.y - pt3.y).abs() < 1e-12
                && (last.z - pt3.z).abs() < 1e-12
        });
        if !repeated {
            points.push((pt3, pt2));
        }
    }
    if points.len() > 3 {
        let (first, _) = points[0];
        let (last, _) = *points.last().expect("three points");
        if (last.x - first.x).abs() < 1e-12
            && (last.y - first.y).abs() < 1e-12
            && (last.z - first.z).abs() < 1e-12
        {
            points.pop();
        }
    }
    if points.len() < 3 {
        return Ok(Vec::new());
    }
    orient(&mut points, true);

    let coincident2 = |one: (f64, f64), other: (f64, f64)| {
        (one.0 - other.0).abs() < 1e-9 && (one.1 - other.1).abs() < 1e-9
    };
    let point_in_tri2 = |pt: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)| -> bool {
        let min_u = a.0.min(b.0).min(c.0);
        let max_u = a.0.max(b.0).max(c.0);
        let min_v = a.1.min(b.1).min(c.1);
        let max_v = a.1.max(b.1).max(c.1);
        if pt.0 < min_u || pt.0 > max_u || pt.1 < min_v || pt.1 > max_v {
            return false;
        }
        let s1 = cross2(a, b, pt);
        let s2 = cross2(b, c, pt);
        let s3 = cross2(c, a, pt);
        (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0)
    };
    const GRID: usize = 32;
    let m = points.len();
    let (mut min_u, mut max_u) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_v, mut max_v) = (f64::INFINITY, f64::NEG_INFINITY);
    for &(_, pt) in &points {
        min_u = min_u.min(pt.0);
        max_u = max_u.max(pt.0);
        min_v = min_v.min(pt.1);
        max_v = max_v.max(pt.1);
    }
    let span_u = (max_u - min_u).max(1e-12);
    let span_v = (max_v - min_v).max(1e-12);
    let cell_of = |pt: (f64, f64)| -> (usize, usize) {
        let gx = (((pt.0 - min_u) / span_u) * (GRID as f64 - 1e-9)).floor() as isize;
        let gy = (((pt.1 - min_v) / span_v) * (GRID as f64 - 1e-9)).floor() as isize;
        (
            gx.clamp(0, GRID as isize - 1) as usize,
            gy.clamp(0, GRID as isize - 1) as usize,
        )
    };
    let mut grid: Vec<Vec<usize>> = vec![Vec::new(); GRID * GRID];
    let mut prev = vec![0usize; m];
    let mut next = vec![0usize; m];
    let mut alive = vec![true; m];
    for (idx, &(_, pt)) in points.iter().enumerate() {
        prev[idx] = (idx + m - 1) % m;
        next[idx] = (idx + 1) % m;
        let (gx, gy) = cell_of(pt);
        grid[gy * GRID + gx].push(idx);
    }

    let mut triangles = Vec::with_capacity(m.saturating_sub(2));
    let mut remaining = m;
    let mut curr = 0usize;
    let mut no_clip_streak = 0usize;
    while remaining > 3 && no_clip_streak < remaining {
        let p = prev[curr];
        let nx = next[curr];
        let (a3, a2) = points[p];
        let (b3, b2) = points[curr];
        let (c3, c2) = points[nx];
        if cross2(a2, b2, c2) <= 0.0 {
            curr = nx;
            no_clip_streak += 1;
            continue;
        }
        let tri_min_u = a2.0.min(b2.0).min(c2.0) - 1e-12;
        let tri_max_u = a2.0.max(b2.0).max(c2.0) + 1e-12;
        let tri_min_v = a2.1.min(b2.1).min(c2.1) - 1e-12;
        let tri_max_v = a2.1.max(b2.1).max(c2.1) + 1e-12;
        let (gx0, gy0) = cell_of((tri_min_u, tri_min_v));
        let (gx1, gy1) = cell_of((tri_max_u, tri_max_v));
        let mut inside = false;
        'cell_scan: for gy in gy0..=gy1 {
            for gx in gx0..=gx1 {
                for &other in &grid[gy * GRID + gx] {
                    if !alive[other] || other == p || other == curr || other == nx {
                        continue;
                    }
                    let p2 = points[other].1;
                    if !coincident2(p2, a2)
                        && !coincident2(p2, b2)
                        && !coincident2(p2, c2)
                        && point_in_tri2(p2, a2, b2, c2)
                    {
                        inside = true;
                        break 'cell_scan;
                    }
                }
            }
        }
        if inside {
            curr = nx;
            no_clip_streak += 1;
            continue;
        }
        triangles.push(Triangle {
            a: a3,
            b: b3,
            c: c3,
        });
        alive[curr] = false;
        next[p] = nx;
        prev[nx] = p;
        remaining -= 1;
        no_clip_streak = 0;
        curr = nx;
    }
    if remaining == 3 {
        triangles.push(Triangle {
            a: points[prev[curr]].0,
            b: points[curr].0,
            c: points[next[curr]].0,
        });
    }
    Ok(triangles)
}

/// Partition a 2D PSLG (outer CCW ring + CW hole rings) into y-monotone faces via sweep-line
/// and triangulate each monotone face in linear time.
fn monotone_triangulate_pslg(
    pts2: &[(f64, f64)],
    ring_ranges: &[(usize, usize)],
) -> Option<Vec<(usize, usize, usize)>> {
    let n = pts2.len();
    if n < 3 {
        return Some(Vec::new());
    }

    let above = |a: usize, b: usize| -> bool {
        let (ax, ay) = pts2[a];
        let (bx, by) = pts2[b];
        ay > by || (ay == by && ax < bx)
    };
    let orient2d = |a: usize, b: usize, c: usize| -> f64 {
        let (ax, ay) = pts2[a];
        let (bx, by) = pts2[b];
        let (cx, cy) = pts2[c];
        (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
    };

    let mut prev = vec![0usize; n];
    let mut next = vec![0usize; n];
    for &(start, end) in ring_ranges {
        let len = end - start;
        for offset in 0..len {
            let v = start + offset;
            prev[v] = start + (offset + len - 1) % len;
            next[v] = start + (offset + 1) % len;
        }
    }

    // Edge `e` is directed `e -> next[e]`.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        if a == b {
            std::cmp::Ordering::Equal
        } else if above(a, b) {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        }
    });

    let edge_x_at = |e: usize, y: f64| -> f64 {
        let u = e;
        let v = next[e];
        let (x0, y0) = pts2[u];
        let (x1, y1) = pts2[v];
        let dy = y1 - y0;
        if dy.abs() <= 1e-15 {
            x0.min(x1)
        } else {
            x0 + (x1 - x0) * ((y - y0) / dy)
        }
    };

    let mut active: Vec<usize> = Vec::new();
    let mut helper: Vec<(usize, bool)> = vec![(0, false); n];
    let mut diagonals: Vec<(usize, usize)> = Vec::new();

    let find_left_edge = |active: &[usize], v: usize| -> Option<usize> {
        let (vx, vy) = pts2[v];
        let mut best: Option<(f64, usize)> = None;
        for &e in active {
            if e == v || next[e] == v {
                continue;
            }
            let x = edge_x_at(e, vy);
            if x <= vx + 1e-11 && best.is_none_or(|(bx, _)| x > bx) {
                best = Some((x, e));
            }
        }
        best.map(|(_, e)| e)
    };

    let remove_edge = |active: &mut Vec<usize>, e: usize| {
        if let Some(pos) = active.iter().position(|&x| x == e) {
            active.swap_remove(pos);
        }
    };

    for &v in &order {
        let p = prev[v];
        let nx = next[v];
        let p_below = above(v, p);
        let n_below = above(v, nx);
        let convex = orient2d(p, v, nx) >= 0.0;

        if p_below && n_below {
            if convex {
                // Start vertex
                helper[v] = (v, false);
                active.push(v);
            } else {
                // Split vertex
                let left = find_left_edge(&active, v)?;
                diagonals.push((v, helper[left].0));
                helper[left] = (v, false);
                helper[v] = (v, false);
                active.push(v);
            }
        } else if !p_below && !n_below {
            if convex {
                // End vertex
                if helper[p].1 {
                    diagonals.push((v, helper[p].0));
                }
                remove_edge(&mut active, p);
            } else {
                // Merge vertex
                if helper[p].1 {
                    diagonals.push((v, helper[p].0));
                }
                remove_edge(&mut active, p);
                let left = find_left_edge(&active, v)?;
                if helper[left].1 {
                    diagonals.push((v, helper[left].0));
                }
                helper[left] = (v, true);
            }
        } else if !p_below && n_below {
            // RegularLeft: interior is to the right of `p -> v -> nx`.
            if helper[p].1 {
                diagonals.push((v, helper[p].0));
            }
            remove_edge(&mut active, p);
            helper[v] = (v, false);
            active.push(v);
        } else {
            // RegularRight: interior is to the left of `p -> v -> nx`.
            let left = find_left_edge(&active, v)?;
            if helper[left].1 {
                diagonals.push((v, helper[left].0));
            }
            helper[left] = (v, false);
        }
    }

    // Build half-edge adjacency list: each original edge `v -> next[v]` has 1 half-edge,
    // each deduplicated non-boundary diagonal `(a, b)` has 2 half-edges `a -> b` and `b -> a`.
    let mut boundary_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (v, &nx) in next.iter().enumerate() {
        boundary_edges.insert(if v < nx { (v, nx) } else { (nx, v) });
    }
    let mut unique_diagonals: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (a, b) in diagonals {
        if a != b {
            let key = if a < b { (a, b) } else { (b, a) };
            if !boundary_edges.contains(&key) {
                unique_diagonals.insert(key);
            }
        }
    }

    #[derive(Clone, Copy)]
    struct HalfEdge {
        from: usize,
        to: usize,
        angle: f64,
        used: bool,
    }
    let mut half_edges: Vec<HalfEdge> = Vec::with_capacity(n + unique_diagonals.len() * 2);
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut add_he = |from: usize, to: usize| {
        let id = half_edges.len();
        let angle = (pts2[to].1 - pts2[from].1).atan2(pts2[to].0 - pts2[from].0);
        half_edges.push(HalfEdge {
            from,
            to,
            angle,
            used: false,
        });
        adj[from].push(id);
    };
    for (v, &nx) in next.iter().enumerate() {
        add_he(v, nx);
    }
    for (a, b) in unique_diagonals {
        add_he(a, b);
        add_he(b, a);
    }
    for list in &mut adj {
        list.sort_by(|&a, &b| half_edges[a].angle.total_cmp(&half_edges[b].angle));
    }

    let mut triangles: Vec<(usize, usize, usize)> = Vec::with_capacity(n);
    for start_he in 0..half_edges.len() {
        if half_edges[start_he].used {
            continue;
        }
        let mut face: Vec<usize> = Vec::new();
        let mut cur = start_he;
        let mut guard = 0usize;
        while !half_edges[cur].used && guard <= half_edges.len() {
            guard += 1;
            half_edges[cur].used = true;
            let u = half_edges[cur].from;
            let v = half_edges[cur].to;
            face.push(u);
            let list = &adj[v];
            if list.is_empty() {
                break;
            }
            // Find the reverse half-edge `(v -> u)` in `adj[v]` (or match opposite angle).
            let rev_pos = list.iter().position(|&id| half_edges[id].to == u);
            let next_he = match rev_pos {
                Some(pos) => list[(pos + list.len() - 1) % list.len()],
                None => {
                    // For boundary half-edges without a twin (outer/hole boundary), find the
                    // outgoing edge closest clockwise from the incoming reverse direction.
                    let back_angle = (pts2[u].1 - pts2[v].1).atan2(pts2[u].0 - pts2[v].0);
                    let pos = list.partition_point(|&id| half_edges[id].angle < back_angle);
                    list[(pos + list.len() - 1) % list.len()]
                }
            };
            cur = next_he;
            if cur == start_he {
                break;
            }
        }
        if face.len() >= 3 {
            triangulate_monotone_face(pts2, &face, &above, &orient2d, &mut triangles);
        }
    }

    let holes = ring_ranges.len().saturating_sub(1);
    let expected_tris = n + 2 * holes - 2;
    if triangles.len() != expected_tris {
        return None;
    }
    let pslg_area: f64 = 0.5
        * (0..n)
            .map(|i| {
                let j = next[i];
                pts2[i].0 * pts2[j].1 - pts2[j].0 * pts2[i].1
            })
            .sum::<f64>();
    let tri_area: f64 = 0.5
        * triangles
            .iter()
            .map(|&(i, j, k)| orient2d(i, j, k).abs())
            .sum::<f64>();
    if (tri_area - pslg_area.abs()).abs() > 1e-5 * pslg_area.abs() + 1e-9 {
        return None;
    }

    Some(triangles)
}

/// Triangulate a single y-monotone CCW polygon in O(M) time using a reflex chain stack.
fn triangulate_monotone_face<F, G>(
    pts2: &[(f64, f64)],
    face: &[usize],
    above: &F,
    orient2d: &G,
    out: &mut Vec<(usize, usize, usize)>,
) where
    F: Fn(usize, usize) -> bool,
    G: Fn(usize, usize, usize) -> f64,
{
    let m = face.len();
    if m < 3 {
        return;
    }
    if m == 3 {
        out.push((face[0], face[1], face[2]));
        return;
    }
    // Find top-most and bottom-most vertices in `face`.
    let mut top_idx = 0usize;
    let mut bot_idx = 0usize;
    for i in 1..m {
        if above(face[i], face[top_idx]) {
            top_idx = i;
        }
        if above(face[bot_idx], face[i]) {
            bot_idx = i;
        }
    }
    // In a CCW face, walking forward from `top_idx` to `bot_idx` is the LEFT chain,
    // and walking backward from `top_idx` to `bot_idx` is the RIGHT chain.
    let mut left_chain: Vec<usize> = Vec::new();
    let mut idx = (top_idx + 1) % m;
    while idx != bot_idx {
        left_chain.push(face[idx]);
        idx = (idx + 1) % m;
    }
    let mut right_chain: Vec<usize> = Vec::new();
    let mut idx = (top_idx + m - 1) % m;
    while idx != bot_idx {
        right_chain.push(face[idx]);
        idx = (idx + m - 1) % m;
    }

    // Merge top, left_chain, right_chain, bottom into top-to-bottom order with chain flag (true = left).
    let mut sorted: Vec<(usize, bool)> = Vec::with_capacity(m);
    sorted.push((face[top_idx], true));
    let (mut li, mut ri) = (0usize, 0usize);
    while li < left_chain.len() || ri < right_chain.len() {
        if ri >= right_chain.len()
            || (li < left_chain.len() && above(left_chain[li], right_chain[ri]))
        {
            sorted.push((left_chain[li], true));
            li += 1;
        } else {
            sorted.push((right_chain[ri], false));
            ri += 1;
        }
    }
    sorted.push((face[bot_idx], true));

    let _ = pts2;
    let mut stack: Vec<(usize, bool)> = Vec::with_capacity(m);
    stack.push(sorted[0]);
    stack.push(sorted[1]);

    for idx in 2..m - 1 {
        let (u, u_left) = sorted[idx];
        let (_, top_left) = *stack.last().expect("non-empty stack");
        if u_left != top_left {
            while stack.len() > 1 {
                let (v1, _) = stack.pop().expect("v1");
                let (v2, _) = *stack.last().expect("v2");
                out.push((u, v1, v2));
            }
            stack.pop();
            let prev_v = sorted[idx - 1];
            stack.push(prev_v);
            stack.push((u, u_left));
        } else {
            let mut last = stack.pop().expect("last");
            while let Some(&prev) = stack.last() {
                // Diagonal (u, prev.0) is inside iff:
                // - on left chain (`u_left == true`): `orient2d(prev.0, last.0, u) > 0`
                // - on right chain (`u_left == false`): `orient2d(prev.0, last.0, u) < 0`
                let cross = orient2d(prev.0, last.0, u);
                let inside = if u_left { cross > 0.0 } else { cross < 0.0 };
                if !inside {
                    break;
                }
                out.push((u, last.0, prev.0));
                last = stack.pop().expect("popped");
            }
            stack.push(last);
            stack.push((u, u_left));
        }
    }

    let (bot, _) = sorted[m - 1];
    while stack.len() > 1 {
        let (v1, _) = stack.pop().expect("v1");
        let (v2, _) = *stack.last().expect("v2");
        out.push((bot, v1, v2));
    }
}

/// The vector area of a polygon: ½ Σ a × b over its edges.
fn polygon_area_vector(points: &[Point3]) -> Vector3 {
    let mut total = Vector3::new(0.0, 0.0, 0.0);
    for index in 0..points.len() {
        let a = Vector3::from(points[index]);
        let b = Vector3::from(points[(index + 1) % points.len()]);
        total = total + a.cross(b) * 0.5;
    }
    total
}

/// The volume a closed triangle mesh encloses, by the divergence theorem.
pub fn mesh_volume(triangles: &[Triangle]) -> f64 {
    let mut total = 0.0;
    for triangle in triangles {
        total += Vector3::from(triangle.a).dot(triangle.area_vector()) / 6.0;
    }
    total
}

/// A mesh edge, as two quantised endpoints in a fixed order.
type EdgeKey = ((i64, i64, i64), (i64, i64, i64));

/// Whether every edge in the mesh is shared by exactly two triangles.
pub fn is_closed(triangles: &[Triangle]) -> bool {
    let key = |p: Point3| {
        (
            (p.x * 1e9).round() as i64,
            (p.y * 1e9).round() as i64,
            (p.z * 1e9).round() as i64,
        )
    };
    let mut edges: BTreeMap<EdgeKey, i32> = BTreeMap::new();
    for triangle in triangles {
        let corners = [triangle.a, triangle.b, triangle.c];
        for index in 0..3 {
            let (one, two) = (key(corners[index]), key(corners[(index + 1) % 3]));
            let edge = if one < two { (one, two) } else { (two, one) };
            *edges.entry(edge).or_default() += 1;
        }
    }
    edges.values().all(|count| *count == 2)
}

/// Adaptive chordal and angular isoparametric discretizer for NURBS surfaces.
///
/// Samples representative u/v iso-curves and recursively subdivides intervals whose 3D midpoint
/// chordal sag exceeds `tolerance.linear` or whose surface normal turns by more than the angular
/// bound, so flat or gently curved patches use minimal steps instead of a fixed bounding-box cap.
struct ChordalPatchSampler {
    linear_tol: f64,
    angular_tol: f64,
    max_depth: usize,
}

impl ChordalPatchSampler {
    fn new(tolerance: Tolerance) -> Self {
        Self {
            linear_tol: tolerance.linear.max(1e-12),
            // `Tolerance::default().angular` is 1e-9 (geometric coincidence); floor tessellation
            // normal-turn tolerance at ~2.86 deg while relaxing proportionally for coarse linear tolerances.
            angular_tol: tolerance
                .angular
                .max(0.05)
                .max((tolerance.linear * 0.8).min(0.8)),
            max_depth: 5,
        }
    }

    fn iso_steps(&self, surface: &cadio_model::NurbsSurface) -> (usize, usize) {
        let ([u0, u1], [v0, v1]) = surface.domain();
        let u_mid = 0.5 * (u0 + u1);
        let v_mid = 0.5 * (v0 + v1);

        let mut steps_u = 2usize;
        for &v in &[v0, v_mid, v1] {
            steps_u = steps_u.max(self.curve_steps(surface, true, u0, u1, v));
        }

        let mut steps_v = 2usize;
        for &u in &[u0, u_mid, u1] {
            steps_v = steps_v.max(self.curve_steps(surface, false, v0, v1, u));
        }

        (steps_u, steps_v)
    }

    fn curve_steps(
        &self,
        surface: &cadio_model::NurbsSurface,
        along_u: bool,
        t0: f64,
        t1: f64,
        fixed: f64,
    ) -> usize {
        if (t1 - t0).abs() <= 1e-12 {
            return 2;
        }
        let (knots, degree) = if along_u {
            (&surface.knots_u, surface.degree_u)
        } else {
            (&surface.knots_v, surface.degree_v)
        };
        let mut breaks = vec![t0];
        breaks.extend(c0_interior_knots(knots, degree, [t0, t1]));
        breaks.push(t1);
        breaks.sort_by(f64::total_cmp);
        breaks.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);

        let mut total = 0usize;
        if breaks.len() == 2 {
            let t_mid = 0.5 * (t0 + t1);
            total += self.interval_steps(surface, along_u, t0, t_mid, fixed, 0);
            total += self.interval_steps(surface, along_u, t_mid, t1, fixed, 0);
        } else {
            for span in breaks.windows(2) {
                total += self.interval_steps(surface, along_u, span[0], span[1], fixed, 0);
            }
        }
        total.clamp(2, 64)
    }

    fn interval_steps(
        &self,
        surface: &cadio_model::NurbsSurface,
        along_u: bool,
        ta: f64,
        tb: f64,
        fixed: f64,
        depth: usize,
    ) -> usize {
        if depth >= self.max_depth {
            return 1;
        }
        let tm = 0.5 * (ta + tb);
        let eps = (tb - ta) * 1e-6;
        let eval = |t: f64| {
            if along_u {
                crate::nurbs::evaluate(surface, t, fixed)
            } else {
                crate::nurbs::evaluate(surface, fixed, t)
            }
        };
        let (pa, _, _) = eval(ta);
        let (pm, dum, dvm) = eval(tm);
        let (pb, _, _) = eval(tb);
        // Sample endpoint normals slightly inside `(ta, tb)` so C0 corner knots do not
        // pull an adjacent span's normal into a flat span.
        let (_, dua, dva) = eval(ta + eps);
        let (_, dub, dvb) = eval(tb - eps);

        let sag = point_to_segment_distance(pm, pa, pb);
        let angle = max_normal_turn((dua, dva), (dum, dvm), (dub, dvb));
        if sag <= self.linear_tol && angle <= self.angular_tol {
            return 1;
        }
        self.interval_steps(surface, along_u, ta, tm, fixed, depth + 1)
            + self.interval_steps(surface, along_u, tm, tb, fixed, depth + 1)
    }
}

fn point_to_segment_distance(p: Point3, a: Point3, b: Point3) -> f64 {
    let ab = Vector3::from(b) - Vector3::from(a);
    let len_sq = ab.dot(ab);
    if len_sq <= 1e-24 {
        return p.distance(a);
    }
    let t = ((Vector3::from(p) - Vector3::from(a)).dot(ab) / len_sq).clamp(0.0, 1.0);
    let proj = Vector3::from(a) + ab * t;
    (Vector3::from(p) - proj).length()
}

fn unit_normal(du: Vector3, dv: Vector3) -> Option<Vector3> {
    let n = du.cross(dv);
    let len = n.length();
    (len > 1e-18).then(|| n * (1.0 / len))
}

fn normal_angle(n1: Option<Vector3>, n2: Option<Vector3>) -> f64 {
    match (n1, n2) {
        (Some(a), Some(b)) => a.dot(b).clamp(-1.0, 1.0).acos(),
        _ => 0.0,
    }
}

fn max_normal_turn(a: (Vector3, Vector3), m: (Vector3, Vector3), b: (Vector3, Vector3)) -> f64 {
    let na = unit_normal(a.0, a.1);
    let nm = unit_normal(m.0, m.1);
    let nb = unit_normal(b.0, b.1);
    normal_angle(na, nb)
        .max(normal_angle(na, nm))
        .max(normal_angle(nm, nb))
}

/// The step count a NURBS patch gets from adaptive chordal and angular isoparametric sampling.
pub(crate) fn patch_steps(surface: &cadio_model::NurbsSurface, tolerance: Tolerance) -> usize {
    let (steps_u, steps_v) = ChordalPatchSampler::new(tolerance).iso_steps(surface);
    steps_u.max(steps_v)
}

fn patch_steps_of(extent: f64, tolerance: Tolerance) -> usize {
    let target = tolerance.linear.max(1e-12);
    ((extent.max(1e-6) / target).sqrt().ceil() as usize).clamp(2, 200)
}

/// The `n` positions a closed direction is sampled at, without layers: a closed direction has no boundary
/// to grade near (see `patch_grid`).
pub(crate) fn uniform_positions(domain: [f64; 2], steps: usize) -> Vec<f64> {
    let spacing = (domain[1] - domain[0]) / steps as f64;
    (0..steps)
        .map(|step| domain[0] + spacing * step as f64)
        .collect()
}

/// True when a NURBS face's loop covers strictly less than its full parameter domain.
fn is_nurbs_face_trimmed(
    body: &Body,
    face: &cadio_model::Face,
    surface: &cadio_model::NurbsSurface,
    rings: &[Vec<Point3>],
    tolerance: Tolerance,
) -> bool {
    match crate::nurbs::stated_coverage(face, surface) {
        Some(share) => share < 1.0 - 1e-6,
        None => rings.first().is_some_and(|outer| {
            crate::nurbs::loop_coverage(
                surface,
                outer,
                tolerance
                    .linear
                    .max(face.tolerance.linear)
                    .max(body.tolerance.linear),
            )
            .is_some_and(|share| share < 1.0 - 1e-6)
        }),
    }
}

/// True when `face` shares at least one boundary edge with an adjacent face whose mesh uses
/// `edge_cache` vertices (i.e. anything other than an untrimmed `patch_grid` NURBS face).
fn face_shares_cached_boundary(
    body: &Body,
    face: &cadio_model::Face,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> bool {
    let face_edges: BTreeSet<EntityId> = face
        .loops
        .iter()
        .flat_map(|loop_| loop_.coedges.iter().map(|coedge| coedge.edge))
        .collect();
    if face_edges.is_empty() {
        return false;
    }
    body.shells.iter().any(|shell| {
        shell.faces.iter().any(|other| {
            if other.id == face.id {
                return false;
            }
            let shares = other.loops.iter().any(|loop_| {
                loop_
                    .coedges
                    .iter()
                    .any(|coedge| face_edges.contains(&coedge.edge))
            });
            if !shares {
                return false;
            }
            match body.surface(other.surface) {
                Some(SurfaceDef::Nurbs(other_surf)) => {
                    if other.loops.len() > 1 || crate::nurbs::folds(other_surf) {
                        return true;
                    }
                    let other_rings = rings_of_cached(body, other, edge_cache, tolerance);
                    !other_rings.is_empty()
                        && is_nurbs_face_trimmed(body, other, other_surf, &other_rings, tolerance)
                }
                _ => true,
            }
        })
    })
}

/// A grid over a whole free-form patch, at a step count that depends only on the patch's own
/// size and the tolerance — so two faces sharing a boundary sample it the same way, which is
/// what keeps the mesh watertight — plus a few layers near each edge where the boundary
/// curve's own bow asks for them.
#[allow(dead_code)]
fn patch_grid(
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    tolerance: Tolerance,
) -> Vec<Triangle> {
    patch_grid_with_ring(surface, sense, tolerance, None)
}

/// Triangulate an untrimmed NURBS patch using `ChordalPatchSampler` for the interior grid,
/// optionally conforming the outer boundary strip to `outer_ring` so shared `edge_cache` vertices
/// stay bit-identical with adjacent faces.
fn patch_grid_with_ring(
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    tolerance: Tolerance,
    outer_ring: Option<&[Point3]>,
) -> Vec<Triangle> {
    let (domain_u, domain_v) = surface.domain();
    let (steps_u, steps_v) = ChordalPatchSampler::new(tolerance).iso_steps(surface);

    // A `u` sample lies on the patch's two `v` edges — its first and last columns — and a `v`
    // sample on its two `u` edges, so those curves' own bow is what sets how close the first
    // layer must sit. A neighbour across an edge holds those same control points and derives
    // the same layers; the interior decides nothing here.
    let last_row = surface.control.len() - 1;
    let last_column = surface.control[0].len() - 1;
    let column =
        |column: usize| -> Vec<Point3> { surface.control.iter().map(|row| row[column]).collect() };
    let bow_u = bow(&column(0)).max(bow(&column(last_column)));
    let bow_v = bow(&surface.control[0]).max(bow(&surface.control[last_row]));

    // A closed direction is one ring, not two: its last sample is its first, so the seam column is
    // dropped and the quads that reach it wrap. Without this a hemisphere's mesh keeps a duplicate
    // seam ring and every edge on it is used once — a closed ball read as an open one.
    let closed_u = crate::nurbs_intersect::closes_along(surface, true);
    let closed_v = crate::nurbs_intersect::closes_along(surface, false);
    // A closed direction has no boundary to grade near: its layers would sit on the seam, and beside a
    // pole they collapse onto the seam's own points (the u = 2.5e-7 column and u = 0 are 2e-13 apart on a
    // ring of radius 8e-7), which gives one key two edges and the closure check four uses where two are
    // right. So a closed direction is sampled uniformly.
    let mut us = if closed_u {
        uniform_positions(domain_u, steps_u.max(4))
    } else {
        sample_positions(domain_u, steps_u, bow_u, tolerance)
    };
    let mut vs = if closed_v {
        uniform_positions(domain_v, steps_v.max(4))
    } else {
        sample_positions(domain_v, steps_v, bow_v, tolerance)
    };
    // Merge C0 interior knots (multiplicity >= degree) so sharp polygonal loft/sweep corners land
    // on exact mesh vertices rather than straddling a cell. `uniform_positions` already omits the
    // closing endpoint `domain[1]` once when closed, and interior knots lie strictly inside `(low, high)`.
    us.extend(c0_interior_knots(
        &surface.knots_u,
        surface.degree_u,
        domain_u,
    ));
    us.sort_by(f64::total_cmp);
    us.dedup_by(|one, two| (*one - *two).abs() <= 1e-12);
    if closed_u {
        us.retain(|u| (domain_u[1] - *u).abs() > 1e-12);
    }

    vs.extend(c0_interior_knots(
        &surface.knots_v,
        surface.degree_v,
        domain_v,
    ));
    vs.sort_by(f64::total_cmp);
    vs.dedup_by(|one, two| (*one - *two).abs() <= 1e-12);
    if closed_v {
        vs.retain(|v| (domain_v[1] - *v).abs() > 1e-12);
    }

    // When conforming the boundary strip to an outer ring, ensure any non-3x3 patch has a
    // non-degenerate interior rectangle `[1..columns-2] x [1..rows-2]` (at least 4x4).
    if outer_ring.is_some() && !closed_u && !closed_v {
        if us.len() == 3 && vs.len() > 3 {
            us.push(0.5 * (us[0] + us[1]));
            us.push(0.5 * (us[1] + us[2]));
            us.sort_by(f64::total_cmp);
            us.dedup_by(|one, two| (*one - *two).abs() <= 1e-12);
        } else if vs.len() == 3 && us.len() > 3 {
            vs.push(0.5 * (vs[0] + vs[1]));
            vs.push(0.5 * (vs[1] + vs[2]));
            vs.sort_by(f64::total_cmp);
            vs.dedup_by(|one, two| (*one - *two).abs() <= 1e-12);
        }
    }

    let (columns, rows) = (us.len(), vs.len());
    if columns < 2 || rows < 2 {
        return Vec::new();
    }
    let mut grid = Vec::with_capacity(columns * rows);
    for u in &us {
        for v in &vs {
            grid.push(crate::nurbs::evaluate(surface, *u, *v).0);
        }
    }
    let at = |i: usize, j: usize| grid[(i % columns) * rows + (j % rows)];

    let (last_i, last_j) = if closed_u {
        (columns, rows.saturating_sub(1))
    } else {
        (columns - 1, rows - 1)
    };
    let mut last_j = if closed_v { rows } else { last_j };
    // A pole is one point: the last row of the grid collapses onto it. Meshing that degenerate ring
    // as cells gives the fan's own edges to two cells at once — 18 edges the closure check counted
    // four and eight times — so the band next to a pole is a fan from the row before it.
    let pole = (!closed_v && rows > 2)
        .then(|| at(0, rows - 1))
        .filter(|pole| (1..columns).all(|i| at(i, rows - 1).distance(*pole) <= 1e-9));
    if pole.is_some() {
        last_j = rows - 2;
    }

    if let Some(outer) = outer_ring
        && !closed_u
        && !closed_v
        && pole.is_none()
        && columns >= 3
        && rows >= 3
        && let Some(conformed) =
            conformed_patch_grid(surface, sense, tolerance, &us, &vs, &grid, outer)
    {
        return conformed;
    }

    let mut triangles = Vec::with_capacity(last_i * last_j * 2);
    for i in 0..last_i {
        let u0 = us[i];
        let u1 = if i + 1 < columns {
            us[i + 1]
        } else {
            domain_u[1]
        };
        for j in 0..last_j {
            let v0 = vs[j];
            let v1 = if j + 1 < rows { vs[j + 1] } else { domain_v[1] };
            let low_u = !closed_u && i == 0;
            let high_u = !closed_u && i + 1 == last_i;
            let low_v = !closed_v && j == 0;
            let high_v = !closed_v && j + 1 == last_j;
            let shared = if (low_u && low_v) || (high_u && high_v) {
                0
            } else if (high_u && low_v) || (low_u && high_v) {
                1
            } else {
                0
            };
            emit_patch_quad(
                surface,
                sense,
                u0,
                u1,
                v0,
                v1,
                [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)],
                shared,
                &mut triangles,
            );
        }
    }
    if let Some(pole) = pole {
        let v0 = vs[rows - 2];
        let v1 = domain_v[1];
        for i in 0..last_i {
            let u0 = us[i];
            let u1 = if i + 1 < columns {
                us[i + 1]
            } else {
                domain_u[1]
            };
            let (one, two) = (at(i, rows - 2), at(i + 1, rows - 2));
            if (two - one).cross(pole - one).length() > 1e-18 {
                let facing = cell_facing(surface, u0, u1, v0, v1, sense).unwrap_or_else(|| {
                    let fallback = (two - one).cross(pole - one);
                    if sense == Sense::Reversed {
                        fallback * -1.0
                    } else {
                        fallback
                    }
                });
                triangles.push(oriented(pole, two, one, facing));
            }
        }
    }
    triangles
}

/// Emit the two oriented triangles of one parameter cell `[u0, u1] x [v0, v1]`.
#[allow(clippy::too_many_arguments)]
fn emit_patch_quad(
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    u0: f64,
    u1: f64,
    v0: f64,
    v1: f64,
    corners: [Point3; 4],
    diagonal_corner: usize,
    triangles: &mut Vec<Triangle>,
) {
    let facing = cell_facing(surface, u0, u1, v0, v1, sense).unwrap_or_else(|| {
        let fallback = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        if sense == Sense::Reversed {
            fallback * -1.0
        } else {
            fallback
        }
    });
    let (one, two) = if diagonal_corner == 0 {
        (
            (corners[0], corners[1], corners[2]),
            (corners[0], corners[2], corners[3]),
        )
    } else {
        (
            (corners[0], corners[1], corners[3]),
            (corners[1], corners[2], corners[3]),
        )
    };
    for (a, b, c) in [one, two] {
        if (b - a).cross(c - a).length() > 1e-18 {
            triangles.push(oriented(a, b, c, facing));
        }
    }
}

/// Mesh an untrimmed non-periodic NURBS patch with its interior grid `(1..columns-1) x (1..rows-1)`
/// and an outer boundary strip conformed to `outer` (`edge_cache` vertices).
fn conformed_patch_grid(
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    tolerance: Tolerance,
    us: &[f64],
    vs: &[f64],
    grid: &[Point3],
    outer: &[Point3],
) -> Option<Vec<Triangle>> {
    let (columns, rows) = (us.len(), vs.len());
    let at = |i: usize, j: usize| grid[i * rows + j];
    let max_gap = tolerance.linear.max(0.05 * patch_extent(surface)).max(1e-2);
    let outer_uv = project_ring_to_patch_boundary(surface, us, vs, grid, outer, max_gap)?;

    let mut originals: BTreeMap<(i64, i64), Point3> = BTreeMap::new();
    for (uv, &pt) in outer_uv.iter().zip(outer.iter()) {
        originals.insert(parameter_key(uv.x, uv.y), pt);
    }

    let mut triangles = Vec::with_capacity(columns * rows * 2 + outer.len() * 2);

    if columns == 3 && rows == 3 {
        let center_uv = Point3::new(us[1], vs[1], 0.0);
        let center_pt = at(1, 1);
        for k in 0..outer_uv.len() {
            let next = (k + 1) % outer_uv.len();
            let (a, b, c) = (center_pt, outer[k], outer[next]);
            if (b - a).cross(c - a).length() <= 1e-18 {
                continue;
            }
            let (ua, va) = (center_uv.x, center_uv.y);
            let (ub, vb) = (outer_uv[k].x, outer_uv[k].y);
            let (uc, vc) = (outer_uv[next].x, outer_uv[next].y);
            let u_min = ua.min(ub).min(uc);
            let u_max = ua.max(ub).max(uc);
            let v_min = va.min(vb).min(vc);
            let v_max = va.max(vb).max(vc);
            let facing =
                cell_facing(surface, u_min, u_max, v_min, v_max, sense).unwrap_or_else(|| {
                    let fallback = (b - a).cross(c - a);
                    if sense == Sense::Reversed {
                        fallback * -1.0
                    } else {
                        fallback
                    }
                });
            triangles.push(oriented(a, b, c, facing));
        }
        return Some(triangles);
    }

    // Interior quads `[1..columns-2] x [1..rows-2]`.
    for i in 1..columns - 2 {
        for j in 1..rows - 2 {
            emit_patch_quad(
                surface,
                sense,
                us[i],
                us[i + 1],
                vs[j],
                vs[j + 1],
                [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)],
                0,
                &mut triangles,
            );
        }
    }

    // Inner boundary polygon (strictly inside `[u0, u1] x [v0, v1]`) + point lookup.
    let mut inner_uv = Vec::new();
    let mut inner_points: BTreeMap<(i64, i64), Point3> = BTreeMap::new();
    let mut push_inner = |i: usize, j: usize| {
        let uv = Point3::new(us[i], vs[j], 0.0);
        inner_points.insert(parameter_key(uv.x, uv.y), at(i, j));
        inner_uv.push(uv);
    };
    for i in 1..columns - 1 {
        push_inner(i, 1);
    }
    for j in 2..rows - 1 {
        push_inner(columns - 2, j);
    }
    for i in (1..columns - 2).rev() {
        push_inner(i, rows - 2);
    }
    for j in (2..rows - 2).rev() {
        push_inner(1, j);
    }

    let strip = triangulate_rings(&[outer_uv, inner_uv], Vector3::new(0.0, 0.0, 1.0)).ok()?;
    if strip.is_empty() {
        return None;
    }

    for tri in strip {
        let mut pts = [Point3::new(0.0, 0.0, 0.0); 3];
        let uvs = [tri.a, tri.b, tri.c];
        for (slot, uv) in uvs.iter().enumerate() {
            let key = parameter_key(uv.x, uv.y);
            pts[slot] = originals
                .get(&key)
                .copied()
                .or_else(|| inner_points.get(&key).copied())
                .unwrap_or_else(|| crate::nurbs::evaluate(surface, uv.x, uv.y).0);
        }
        let (a, b, c) = (pts[0], pts[1], pts[2]);
        if (b - a).cross(c - a).length() <= 1e-18 {
            continue;
        }
        let u_min = tri.a.x.min(tri.b.x).min(tri.c.x);
        let u_max = tri.a.x.max(tri.b.x).max(tri.c.x);
        let v_min = tri.a.y.min(tri.b.y).min(tri.c.y);
        let v_max = tri.a.y.max(tri.b.y).max(tri.c.y);
        let facing = cell_facing(surface, u_min, u_max, v_min, v_max, sense).unwrap_or_else(|| {
            let fallback = (b - a).cross(c - a);
            if sense == Sense::Reversed {
                fallback * -1.0
            } else {
                fallback
            }
        });
        triangles.push(oriented(a, b, c, facing));
    }

    Some(triangles)
}

/// Project a 3D boundary ring onto the 4 boundary curves of `surface` using 1D Newton-Raphson
/// seeded from the already-evaluated `grid` boundary polylines.
fn project_ring_to_patch_boundary(
    surface: &cadio_model::NurbsSurface,
    us: &[f64],
    vs: &[f64],
    grid: &[Point3],
    outer: &[Point3],
    max_gap: f64,
) -> Option<Vec<Point3>> {
    let (columns, rows) = (us.len(), vs.len());
    let ([u0, u1], [v0, v1]) = surface.domain();
    let at = |i: usize, j: usize| grid[i * rows + j];

    #[derive(Clone, Copy)]
    enum Side {
        Bottom,
        Right,
        Top,
        Left,
    }

    let project_seg = |p: Point3, pa: Point3, pb: Point3, ta: f64, tb: f64| -> (f64, f64) {
        let ab = pb - pa;
        let len_sq = ab.dot(ab);
        let f = if len_sq <= 1e-24 {
            0.0
        } else {
            ((p - pa).dot(ab) / len_sq).clamp(0.0, 1.0)
        };
        let proj = pa + ab * f;
        let diff = p - proj;
        (ta + f * (tb - ta), diff.dot(diff))
    };

    let mut result = Vec::with_capacity(outer.len());
    for &p in outer {
        let mut best = (Side::Bottom, u0, f64::INFINITY);
        for i in 0..columns - 1 {
            let (t, d2) = project_seg(p, at(i, 0), at(i + 1, 0), us[i], us[i + 1]);
            if d2 < best.2 {
                best = (Side::Bottom, t, d2);
            }
            let (t, d2) = project_seg(p, at(i, rows - 1), at(i + 1, rows - 1), us[i], us[i + 1]);
            if d2 < best.2 {
                best = (Side::Top, t, d2);
            }
        }
        for j in 0..rows - 1 {
            let (t, d2) = project_seg(
                p,
                at(columns - 1, j),
                at(columns - 1, j + 1),
                vs[j],
                vs[j + 1],
            );
            if d2 < best.2 {
                best = (Side::Right, t, d2);
            }
            let (t, d2) = project_seg(p, at(0, j), at(0, j + 1), vs[j], vs[j + 1]);
            if d2 < best.2 {
                best = (Side::Left, t, d2);
            }
        }

        let (side, mut t, _) = best;
        let (low, high) = match side {
            Side::Bottom | Side::Top => (u0, u1),
            Side::Right | Side::Left => (v0, v1),
        };
        let span = (high - low).abs().max(1.0);
        for _ in 0..6 {
            let (q, deriv) = match side {
                Side::Bottom => {
                    let (q, du, _) = crate::nurbs::evaluate(surface, t, v0);
                    (q, du)
                }
                Side::Top => {
                    let (q, du, _) = crate::nurbs::evaluate(surface, t, v1);
                    (q, du)
                }
                Side::Right => {
                    let (q, _, dv) = crate::nurbs::evaluate(surface, u1, t);
                    (q, dv)
                }
                Side::Left => {
                    let (q, _, dv) = crate::nurbs::evaluate(surface, u0, t);
                    (q, dv)
                }
            };
            let denom = deriv.dot(deriv);
            if denom <= 1e-24 {
                break;
            }
            let step = (p - q).dot(deriv) / denom;
            t = (t + step).clamp(low, high);
            if step.abs() <= 1e-12 * span {
                break;
            }
        }

        let (u, v) = match side {
            Side::Bottom => (t, v0),
            Side::Top => (t, v1),
            Side::Right => (u1, t),
            Side::Left => (u0, t),
        };
        let q = crate::nurbs::evaluate(surface, u, v).0;
        if p.distance(q) > max_gap {
            return None;
        }
        result.push(Point3::new(u, v, 0.0));
    }
    Some(result)
}

/// Interior knots where continuity drops to C0 (`multiplicity >= degree`).
fn c0_interior_knots(knots: &[f64], degree: usize, domain: [f64; 2]) -> Vec<f64> {
    let mut interior = Vec::new();
    let mut index = 0;
    while index < knots.len() {
        let value = knots[index];
        let mut end = index + 1;
        while end < knots.len() && (knots[end] - value).abs() <= 1e-12 {
            end += 1;
        }
        let multiplicity = end - index;
        if multiplicity >= degree && value > domain[0] + 1e-12 && value < domain[1] - 1e-12 {
            interior.push(value);
        }
        index = end;
    }
    interior
}

/// Local outward normal for a parameter cell `[u0, u1] x [v0, v1]`, probing nearby interior
/// points if the midpoint Jacobian is degenerate.
fn cell_facing(
    surface: &cadio_model::NurbsSurface,
    u0: f64,
    u1: f64,
    v0: f64,
    v1: f64,
    sense: Sense,
) -> Option<Vector3> {
    const PROBES: [(f64, f64); 5] = [
        (0.5, 0.5),
        (0.25, 0.25),
        (0.75, 0.25),
        (0.25, 0.75),
        (0.75, 0.75),
    ];
    for (fu, fv) in PROBES {
        let u = u0 + (u1 - u0) * fu;
        let v = v0 + (v1 - v0) * fv;
        if let Some(normal) = crate::nurbs::normal(surface, u, v) {
            return Some(if sense == Sense::Reversed {
                normal * -1.0
            } else {
                normal
            });
        }
    }
    None
}

/// How far a boundary curve bows away from its own chord, read from its control points: one of
/// the patch's own iso-rows or iso-columns, never its interior.
fn bow(points: &[Point3]) -> f64 {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return 0.0;
    };
    // A boundary whose ends meet has no chord to bow away from, and no layer to derive from it.
    let Some(direction) = (*last - *first).normalized() else {
        return 0.0;
    };
    let start = Vector3::from(*first);
    points.iter().fold(0.0, |bow, point| {
        let offset = Vector3::from(*point) - start;
        bow.max((offset - direction * offset.dot(direction)).length())
    })
}

/// The parameter positions a patch is sampled at in one direction: the uniform grid, plus a few
/// layers doubling outwards from each end where the boundary curve's bow asks for them.
///
/// The boundary's departure from its chord is twice its bow times the parameter fraction, which is
/// what a quadratic's is exactly, so a fraction `tolerance / 2·bow` of the way in from a corner it
/// is already the tolerance clear of that chord: a straight chord from the corner to a layer placed
/// there replaces the arc within the tolerance. Doubling out from that layer reaches the uniform
/// spacing in a few steps, and four layers a side is the cap, so a tiny tolerance cannot run away.
fn sample_positions(domain: [f64; 2], steps: usize, bow: f64, tolerance: Tolerance) -> Vec<f64> {
    let span = domain[1] - domain[0];
    let spacing = span / steps as f64;
    let fraction = (tolerance.linear.max(1e-12) / (2.0 * bow.max(1e-12))).min(1.0);
    let mut layers: Vec<f64> = Vec::new();
    let mut thickness = span * fraction;
    while thickness < spacing && layers.len() < 4 {
        layers.push(thickness);
        thickness *= 2.0;
    }
    // The domain's own two ends are the outer rows, and the graded layers sit **inside** them. Emitting
    // a layer before the end put the layer outside its own domain: the outermost ring of the mesh was
    // then a layer row rather than the boundary, so it was used by one cell and not two, and a ball of
    // two hemisphere patches came out with 816 edges used once — all of them on those layer rows.
    let mut positions = Vec::with_capacity(2 + steps + 1 + 2 * layers.len());
    positions.push(domain[0]);
    positions.extend(layers.iter().map(|thickness| domain[0] + thickness));
    positions.extend((1..steps).map(|step| domain[0] + spacing * step as f64));
    positions.extend(layers.iter().rev().map(|thickness| domain[1] - thickness));
    positions.push(domain[1]);
    // Two rows closer than the key the closure check rounds at are one row: leaving them in gives the
    // cells on either side of the pair the same edges, and an edge used four times instead of two.
    positions.dedup_by(|one, two| (*one - *two).abs() <= 1e-9 * span.abs().max(1.0));
    positions
}

/// A triangle wound so its normal agrees with `facing`.
fn oriented(a: Point3, b: Point3, c: Point3, facing: Vector3) -> Triangle {
    let ab = b - a;
    let ac = c - a;
    let normal = ab.cross(ac);
    if normal.dot(facing) < 0.0 {
        Triangle { a, b: c, c: b }
    } else {
        Triangle { a, b, c }
    }
}

/// A free-form face with holes, meshed in the surface's own parameter domain.
///
/// Every loop's 3D samples are inverted into `(u, v)` via parameter-domain projection, and the region between the loops is
/// triangulated there by the bridging ear-clipper a planar face already uses. Each parameter is then
/// mapped back to the surface, **except** where it came from a loop: there the loop's own 3D sample
/// is kept, so the chord this face draws on the boundary is the chord its neighbour draws, and the
/// mesh stays watertight.
pub(crate) fn trimmed_patch(
    body: &Body,
    face: &cadio_model::Face,
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let edge_cache = discretize_edges(body, tolerance);
    trimmed_patch_cached(body, face, surface, sense, &edge_cache, tolerance)
}

fn trimmed_patch_cached(
    body: &Body,
    face: &cadio_model::Face,
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.is_empty() {
        return Ok(Vec::new());
    }
    // `rings_of` drops a loop with fewer than three samples before this point: such a loop bounds no
    // region, so there is nothing to mesh and nothing to refuse. **One** ring is a face trimmed to
    // part of its patch, and its interior in the parameter domain is that part.
    // The loops, in the surface's parameter domain.
    let mut seed_grid: Option<Vec<(f64, f64, Point3)>> = None;
    let mut parameter: Vec<Vec<Point3>> = Vec::with_capacity(rings.len());
    for ring in rings.iter() {
        // The loop is inverted, not taken from the face's own statement of it: the ring is what the
        // neighbour across the rim draws, and a boundary the two faces drew from different sources met a
        // few parts in ten thousand apart — 512 open edges round one cap, one per rim point.
        let mut loop_ = Vec::with_capacity(ring.len());
        let mut prev_uv: Option<(f64, f64)> = None;
        for point in ring {
            // A rim's samples are the vertices of a polygon on the surface, so they miss it by the polygon's
            // own chord error and not by the body's tolerance: the admission is raised until that error is
            // covered, and the samples themselves stay the ones the neighbour draws.
            let base_tol = tolerance.linear.max(1e-12);
            let warm = prev_uv.and_then(|seed| {
                let mut admitted = base_tol;
                loop {
                    if let Some(found) = warm_start_nurbs_uv(surface, *point, seed, admitted) {
                        return Some(found);
                    }
                    if admitted >= 1e-3 {
                        return None;
                    }
                    admitted *= 10.0;
                }
            });
            let (u, v) = match warm {
                Some(uv) => uv,
                None => {
                    let mut admitted = base_tol;
                    let inverted = loop {
                        match crate::nurbs::invert(surface, *point, admitted) {
                            Some(found) => break Some(found),
                            None if admitted < 1e-2 => admitted *= 10.0,
                            None => break None,
                        }
                    };
                    match inverted {
                        Some(uv) => uv,
                        None => {
                            let patch_ext = patch_extent(surface);
                            let max_gap = face
                                .tolerance
                                .linear
                                .max(tolerance.linear)
                                .max(0.05 * patch_ext)
                                .max(0.1);
                            nurbs_closest_uv(surface, *point, max_gap, &mut seed_grid)
                                .ok_or_else(|| {
                                    KernelError::unsupported(
                                        Capability::MassProperties,
                                        "a trim sample is not on its own surface within the body's tolerance, so it cannot be \
                     inverted into the parameter domain",
                                    )
                                })?
                        }
                    }
                }
            };
            prev_uv = Some((u, v));
            loop_.push(Point3::new(u, v, 0.0));
        }
        parameter.push(loop_);
    }
    // A rim that wraps the patch's closed direction bounds a **band**, not an interior region: the
    // material is everything between the rim and the patch's own boundary row. Ear-clipping has no
    // polygon to fill there, which is why such a face used to weigh nothing at all.
    if parameter.len() == 1
        && let Some(triangles) = patch_band(surface, &parameter[0], &rings[0], sense, tolerance)
    {
        return Ok(triangles);
    }
    let (us, _) = surface.domain();
    let period = us[1] - us[0];
    // A chart the evaluator wraps reads a run past its own end; a clamped rational patch reads the
    // end as its boundary row, so a rim that crosses the seam comes back from the inversion in two
    // pieces. The pieces are unwrapped into the one band the region actually is, and a parameter
    // that leaves the box is read back as its remainder when the mesh is placed on the patch. A
    // chart whose period is exact is left as it is: the evaluator already wraps it.
    let unwrapped = crate::nurbs_intersect::closes_along(surface, true)
        && !wraps_along_u(surface)
        && period.abs() > 1e-12;
    if unwrapped {
        for ring in &mut parameter {
            let mut previous: Option<f64> = None;
            for point in ring.iter_mut() {
                let mut u = point.x;
                match previous {
                    Some(previous) => {
                        while u - previous > period * 0.5 {
                            u -= period;
                        }
                        while previous - u > period * 0.5 {
                            u += period;
                        }
                    }
                    None => {
                        while u - us[0] > period {
                            u -= period;
                        }
                        while us[0] - u > period {
                            u += period;
                        }
                    }
                }
                point.x = u;
                previous = Some(u);
            }
        }
    }
    let mut originals: std::collections::BTreeMap<(i64, i64), Point3> =
        std::collections::BTreeMap::new();
    for (ring, points) in parameter.iter().zip(&rings) {
        for (point, stated) in ring.iter().zip(points) {
            originals.insert(parameter_key(point.x, point.y), *stated);
        }
    }
    let (span_u, span_v) = (
        parameter_span(&parameter, true),
        parameter_span(&parameter, false),
    );
    let aspect = (span_u / span_v.max(1e-12)).max(span_v / span_u.max(1e-12));
    let is_narrow = aspect > 16.0;
    let steps = patch_steps(surface, tolerance).max(2);
    // One ring is a region with no hole in it, and a region the rays from one interior point cover
    // is filled by rings: the rim's own points stay the outer ring, so the chord a neighbour draws
    // is the chord this face draws, and the rows inside are the surface's own samples. High-aspect
    // narrow trims skip radial ring-fill and use constrained ear-clipping + chordal refinement.
    let filled = (parameter.len() == 1 && !is_narrow)
        .then(|| {
            let max_rows = chordal_ring_rows(
                surface,
                &parameter[0],
                steps,
                tolerance,
                unwrapped,
                us[0],
                period,
            );
            ring_fill(&parameter[0], RingRows::Chordal(max_rows))
        })
        .flatten();
    let corners = match filled {
        Some(corners) => corners,
        None => {
            let clipped = triangulate_rings(&parameter, Vector3::new(0.0, 0.0, 1.0))?;
            let mut rim: BTreeSet<RimEdge> = BTreeSet::new();
            for ring in &parameter {
                for index in 0..ring.len() {
                    let one = parameter_key(ring[index].x, ring[index].y);
                    let next = ring[(index + 1) % ring.len()];
                    let two = parameter_key(next.x, next.y);
                    rim.insert(if one < two { (one, two) } else { (two, one) });
                }
            }
            refine_nurbs_parameter_mesh(
                surface,
                clipped
                    .into_iter()
                    .map(|triangle| [triangle.a, triangle.b, triangle.c])
                    .collect(),
                &rim,
                tolerance,
                unwrapped,
                us[0],
                period,
            )
        }
    };
    let mut triangles = Vec::with_capacity(corners.len());
    for corners in corners {
        let mut placed = [Point3::new(0.0, 0.0, 0.0); 3];
        for (slot, corner) in corners.iter().enumerate() {
            let key = parameter_key(corner.x, corner.y);
            placed[slot] = match originals.get(&key) {
                Some(point) => *point,
                None if unwrapped => {
                    let u = us[0] + (corner.x - us[0]).rem_euclid(period);
                    crate::nurbs::evaluate(surface, u, corner.y).0
                }
                None => crate::nurbs::evaluate(surface, corner.x, corner.y).0,
            };
        }
        let mut triangle = Triangle {
            a: placed[0],
            b: placed[1],
            c: placed[2],
        };
        if sense == Sense::Reversed {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
        triangles.push(triangle);
    }
    Ok(triangles)
}

/// Closest-point UV projection fallback on a `NurbsSurface` when `nurbs::invert` cannot reach
/// within `1e-2` (e.g. production STEP edge-to-surface gaps). Boundary vertices are still snapped
/// back to exact cached 3D edge samples via `originals`.
fn patch_extent(surface: &cadio_model::NurbsSurface) -> f64 {
    let mut low = Point3::new(f64::MAX, f64::MAX, f64::MAX);
    let mut high = Point3::new(f64::MIN, f64::MIN, f64::MIN);
    for row in &surface.control {
        for p in row {
            low = Point3::new(low.x.min(p.x), low.y.min(p.y), low.z.min(p.z));
            high = Point3::new(high.x.max(p.x), high.y.max(p.y), high.z.max(p.z));
        }
    }
    if low.x > high.x {
        1.0
    } else {
        low.distance(high)
    }
}

fn nurbs_closest_uv(
    surface: &cadio_model::NurbsSurface,
    point: Point3,
    max_gap: f64,
    seed_grid: &mut Option<Vec<(f64, f64, Point3)>>,
) -> Option<(f64, f64)> {
    let ([u0, u1], [v0, v1]) = surface.domain();
    let grid = seed_grid.get_or_insert_with(|| {
        let mut pts = Vec::with_capacity(17 * 17);
        for i in 0..=16 {
            let u = u0 + (u1 - u0) * (i as f64 / 16.0);
            for j in 0..=16 {
                let v = v0 + (v1 - v0) * (j as f64 / 16.0);
                pts.push((u, v, crate::nurbs::evaluate(surface, u, v).0));
            }
        }
        pts
    });
    let mut best = (u0, v0, f64::INFINITY);
    for &(u, v, p) in grid.iter() {
        let d2 = {
            let dx = p.x - point.x;
            let dy = p.y - point.y;
            let dz = p.z - point.z;
            dx * dx + dy * dy + dz * dz
        };
        if d2 < best.2 {
            best = (u, v, d2);
        }
    }
    let (mut u, mut v, mut best_d2) = best;
    for _ in 0..12 {
        let (p, du, dv) = crate::nurbs::evaluate(surface, u, v);
        let r = Vector3::from(point) - Vector3::from(p);
        let a11 = du.dot(du);
        let a12 = du.dot(dv);
        let a22 = dv.dot(dv);
        let b1 = du.dot(r);
        let b2 = dv.dot(r);
        let det = a11 * a22 - a12 * a12;
        if det.abs() <= 1e-24 {
            break;
        }
        let step_u = (b1 * a22 - b2 * a12) / det;
        let step_v = (a11 * b2 - a12 * b1) / det;
        if step_u.abs() + step_v.abs() < 1e-12 {
            break;
        }
        let mut alpha = 1.0;
        let mut improved = false;
        for _ in 0..5 {
            let nu = (u + alpha * step_u).clamp(u0, u1);
            let nv = (v + alpha * step_v).clamp(v0, v1);
            let np = crate::nurbs::evaluate(surface, nu, nv).0;
            let dx = np.x - point.x;
            let dy = np.y - point.y;
            let dz = np.z - point.z;
            let d2 = dx * dx + dy * dy + dz * dz;
            if d2 < best_d2 {
                u = nu;
                v = nv;
                best_d2 = d2;
                improved = true;
                break;
            }
            alpha *= 0.5;
        }
        if !improved {
            break;
        }
    }
    (best_d2.sqrt() <= max_gap).then_some((u, v))
}

/// Whether the evaluator reads this patch past its own `u` end.
///
/// That is exactly the period `SurfaceEval` states for a patch: its first and last control rows are
/// the same net with the same weights. A patch that closes only to the last bits is the clamped box
/// it is written as, and its parameter has to be read back as a remainder instead.
fn wraps_along_u(surface: &cadio_model::NurbsSurface) -> bool {
    let rows = surface.control.len();
    if rows < 2 {
        return false;
    }
    let columns = surface.control[0].len();
    (0..columns).all(|column| {
        surface.control[0][column] == surface.control[rows - 1][column]
            && surface.weights[0][column] == surface.weights[rows - 1][column]
    })
}

/// Maximum triangles allowed for a single trimmed NURBS face fill/refinement pass.
const MAX_FACE_TRIANGLES: usize = 65_536;

/// Outer rim sample count above which `ring_fill` bridges onto a compact interior ring.
const DENSE_RIM_THRESHOLD: usize = 600;

/// Maximum samples per interior ring when bridging a dense outer trim boundary.
const INNER_RING_CAP: usize = 192;

/// How `ring_fill` chooses its concentric radial row count.
enum RingRows {
    /// Legacy analytic surface area-target sizing with an optional dense small-domain cap.
    AreaTarget {
        target: f64,
        small_dense_cap: Option<usize>,
    },
    /// Explicit chordal/angular row count derived from NURBS curvature sampling.
    Chordal(usize),
}

/// Maximum triangles added during interior chordal refinement on a trimmed NURBS face.
const MAX_REFINE_TRIANGLES: usize = 4_096;

/// Fast local Newton projection from a previous rim point's `(u, v)` before falling back to
/// a full surface grid search.
fn warm_start_nurbs_uv(
    surface: &cadio_model::NurbsSurface,
    point: Point3,
    seed: (f64, f64),
    admitted: f64,
) -> Option<(f64, f64)> {
    let ([u_low, u_high], [v_low, v_high]) = surface.domain();
    let target = Vector3::from(point);
    let (mut u, mut v) = (seed.0.clamp(u_low, u_high), seed.1.clamp(v_low, v_high));
    for _ in 0..10 {
        let (at, along_u, along_v) = crate::nurbs::evaluate(surface, u, v);
        let residual = Vector3::from(at) - target;
        if residual.length() <= admitted {
            return Some((u, v));
        }
        let a = along_u.dot(along_u);
        let b = along_u.dot(along_v);
        let c = along_v.dot(along_v);
        let det = a * c - b * b;
        if det.abs() <= 1e-18 {
            return None;
        }
        let p = -along_u.dot(residual);
        let q = -along_v.dot(residual);
        let step_u = (p * c - q * b) / det;
        let step_v = (a * q - b * p) / det;
        if !step_u.is_finite() || !step_v.is_finite() {
            return None;
        }
        let next_u = (u + step_u).clamp(u_low, u_high);
        let next_v = (v + step_v).clamp(v_low, v_high);
        let moved = (next_u - u).abs().max((next_v - v).abs());
        u = next_u;
        v = next_v;
        if moved <= 1e-15 {
            break;
        }
    }
    let (at, _, _) = crate::nurbs::evaluate(surface, u, v);
    ((Vector3::from(at) - target).length() <= admitted).then_some((u, v))
}

/// Evaluate a parameter-space point `(u, v)` on a NURBS surface, unwrapping periodic `u` when needed.
fn eval_nurbs_param(
    surface: &cadio_model::NurbsSurface,
    u: f64,
    v: f64,
    unwrapped: bool,
    u_start: f64,
    period: f64,
) -> (Point3, Vector3, Vector3) {
    let eval_u = if unwrapped {
        u_start + (u - u_start).rem_euclid(period)
    } else {
        u
    };
    crate::nurbs::evaluate(surface, eval_u, v)
}

/// Compute a chordal-error-bounded row count for `ring_fill` on a trimmed NURBS face.
fn chordal_ring_rows(
    surface: &cadio_model::NurbsSurface,
    ring: &[Point3],
    iso_steps: usize,
    tolerance: Tolerance,
    unwrapped: bool,
    u_start: f64,
    period: f64,
) -> usize {
    let (effective_ring_len, max_rows_cap, budget) = if ring.len() > DENSE_RIM_THRESHOLD {
        (INNER_RING_CAP, 48usize, MAX_FACE_TRIANGLES / 2)
    } else {
        (ring.len().max(1), 96usize, MAX_FACE_TRIANGLES * 2)
    };
    let budget_cap = (budget / (2 * effective_ring_len)).clamp(2, max_rows_cap);
    if ring.len() < 3 {
        return 1;
    }
    let centre = ring.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
        sum + Vector3::new(point.x, point.y, 0.0)
    }) * (1.0 / ring.len() as f64);
    let (pc, duc, dvc) = eval_nurbs_param(surface, centre.x, centre.y, unwrapped, u_start, period);
    let nc = unit_normal(duc, dvc);
    let linear_tol = tolerance.linear.max(1e-12);
    let angular_tol = tolerance.angular.max(0.05);

    let sample_count = ring.len().min(32);
    let stride = (ring.len() / sample_count).max(1);
    let mut max_sag = 0.0_f64;
    let mut max_ang = 0.0_f64;
    for idx in (0..ring.len()).step_by(stride) {
        let rim = ring[idx];
        let (pr, dur, dvr) = eval_nurbs_param(surface, rim.x, rim.y, unwrapped, u_start, period);
        let (pm, dum, dvm) = eval_nurbs_param(
            surface,
            0.5 * (centre.x + rim.x),
            0.5 * (centre.y + rim.y),
            unwrapped,
            u_start,
            period,
        );
        max_sag = max_sag.max(point_to_segment_distance(pm, pc, pr));
        let nr = unit_normal(dur, dvr);
        let nm = unit_normal(dum, dvm);
        max_ang = max_ang
            .max(normal_angle(nc, nr))
            .max(normal_angle(nc, nm))
            .max(normal_angle(nm, nr));
    }

    if max_sag <= linear_tol && max_ang <= angular_tol {
        return 1;
    }
    let sag_rows = (max_sag / linear_tol).sqrt().ceil() as usize;
    let ang_rows = (max_ang / angular_tol).ceil() as usize;
    sag_rows
        .max(ang_rows)
        .max(iso_steps / 2)
        .clamp(2, budget_cap)
}

/// Fill a trim's parameter polygon with rings between one interior point and its own rim.
///
/// The rim is the outer ring, one ring per row inside it, and the innermost row is the point itself.
/// When the outer rim is dense (`> INNER_RING_CAP`), inner rings use at most `INNER_RING_CAP`
/// angular samples bridged cleanly to every outer rim vertex via a conforming monotone strip so
/// interior curvature rows remain bounded without disturbing neighboring face closure.
fn ring_fill(ring: &[Point3], mode: RingRows) -> Option<Vec<[Point3; 3]>> {
    if ring.len() < 3 {
        return None;
    }
    let mut outer = ring.to_vec();
    let signed = signed_parameter_area(&outer);
    if signed.abs() <= 1e-18 {
        return None;
    }
    // The rings are built counter-clockwise in the patch's parameters, which is the winding the
    // clipper states and the one the face's sense is read against.
    if signed < 0.0 {
        outer.reverse();
    }
    let outer_len = outer.len();
    let count = outer_len as f64;
    let (mut min_u, mut max_u) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_v, mut max_v) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut sum_uv = Vector3::new(0.0, 0.0, 0.0);
    for point in &outer {
        min_u = min_u.min(point.x);
        max_u = max_u.max(point.x);
        min_v = min_v.min(point.y);
        max_v = max_v.max(point.y);
        sum_uv = sum_uv + Vector3::new(point.x, point.y, 0.0);
    }
    let bbox_centre = Point3::new(0.5 * (min_u + max_u), 0.5 * (min_v + max_v), 0.0);
    let mean_centre = {
        let c = sum_uv * (1.0 / count);
        Point3::new(c.x, c.y, 0.0)
    };
    let centre = if inside_parameter_polygon(&outer, bbox_centre) {
        bbox_centre
    } else if inside_parameter_polygon(&outer, mean_centre) {
        mean_centre
    } else {
        return None;
    };
    let area = signed.abs();
    let (inner_len, max_rows_cap, budget) = if outer_len > DENSE_RIM_THRESHOLD {
        (INNER_RING_CAP, 48usize, MAX_FACE_TRIANGLES / 2)
    } else {
        (outer_len.max(1), 96usize, MAX_FACE_TRIANGLES * 2)
    };
    let budget_cap = (budget / (2 * inner_len)).clamp(2, max_rows_cap);
    let rows = match mode {
        RingRows::Chordal(chord_rows) => {
            chord_rows.clamp(if chord_rows <= 1 { 1 } else { 2 }, budget_cap)
        }
        RingRows::AreaTarget {
            target,
            small_dense_cap,
        } => {
            let mut r = ((area / (target * count)).ceil() as usize)
                .clamp(2, 512)
                .min(budget_cap);
            if let Some(cap) = small_dense_cap
                && outer_len > 160
                && area < 3.0
            {
                r = r.min(cap.max(1));
            }
            r
        }
    };

    if outer_len <= DENSE_RIM_THRESHOLD || rows == 1 {
        // A reflex rim can put a row outside the region; the fill is only right when every row is in it.
        for row in 1..rows {
            let share = row as f64 / rows as f64;
            for point in &outer {
                let at = centre + (Vector3::from(*point) - Vector3::from(centre)) * share;
                if !inside_parameter_polygon(&outer, at) {
                    return None;
                }
            }
        }
        let row_point = |row: usize, index: usize| -> Point3 {
            if row == 0 {
                return centre;
            }
            let point = outer[index];
            let share = row as f64 / rows as f64;
            centre + (Vector3::from(point) - Vector3::from(centre)) * share
        };
        let mut out = Vec::with_capacity(2 * rows * outer_len);
        for row in 0..rows {
            for index in 0..outer_len {
                let next = (index + 1) % outer_len;
                let inside = (row_point(row, index), row_point(row, next));
                let outside = (row_point(row + 1, index), row_point(row + 1, next));
                // The innermost row is one point, so its quads are the fan's triangles.
                out.push([inside.0, outside.0, outside.1]);
                if row > 0 {
                    out.push([inside.0, outside.1, inside.1]);
                }
            }
        }
        return Some(out);
    }

    // Dense outer rim: bridge `outer` cleanly onto `inner_len` concentric inner rings.
    let anchors: Vec<usize> = (0..=inner_len)
        .map(|j| (j * outer_len) / inner_len)
        .collect();
    let outermost_inner_share = (rows - 1) as f64 / rows as f64;
    let inner_outer_ring: Vec<Point3> = (0..inner_len)
        .map(|j| {
            let p = outer[anchors[j]];
            centre + (Vector3::from(p) - Vector3::from(centre)) * outermost_inner_share
        })
        .collect();
    for j in 0..inner_len {
        let next_j = (j + 1) % inner_len;
        let mid_inner = Point3::new(
            0.5 * (inner_outer_ring[j].x + inner_outer_ring[next_j].x),
            0.5 * (inner_outer_ring[j].y + inner_outer_ring[next_j].y),
            0.0,
        );
        let bridge_end = outer[anchors[j + 1] % outer_len];
        let mid_bridge = Point3::new(
            0.5 * (inner_outer_ring[j].x + bridge_end.x),
            0.5 * (inner_outer_ring[j].y + bridge_end.y),
            0.0,
        );
        if !inside_parameter_polygon(&outer, inner_outer_ring[j])
            || !inside_parameter_polygon(&outer, mid_inner)
            || !inside_parameter_polygon(&outer, mid_bridge)
        {
            return None;
        }
    }

    let inner_row_point = |row: usize, j: usize| -> Point3 {
        if row == 0 {
            return centre;
        }
        let p = outer[anchors[j]];
        let share = row as f64 / rows as f64;
        centre + (Vector3::from(p) - Vector3::from(centre)) * share
    };
    let inner_rows = rows - 1;
    let mut out = Vec::with_capacity(2 * inner_rows * inner_len + outer_len + inner_len);
    for row in 0..inner_rows {
        for j in 0..inner_len {
            let next = (j + 1) % inner_len;
            let inside = (inner_row_point(row, j), inner_row_point(row, next));
            let outside = (inner_row_point(row + 1, j), inner_row_point(row + 1, next));
            out.push([inside.0, outside.0, outside.1]);
            if row > 0 {
                out.push([inside.0, outside.1, inside.1]);
            }
        }
    }
    for j in 0..inner_len {
        let k0 = anchors[j];
        let k1 = anchors[j + 1];
        let inner_cur = inner_outer_ring[j];
        let inner_next = inner_outer_ring[(j + 1) % inner_len];
        for k in k0..k1 {
            out.push([inner_cur, outer[k % outer_len], outer[(k + 1) % outer_len]]);
        }
        out.push([inner_cur, outer[k1 % outer_len], inner_next]);
    }
    Some(out)
}

/// The area a parameter polygon encloses, signed by its winding.
fn signed_parameter_area(points: &[Point3]) -> f64 {
    let mut total = 0.0;
    for index in 0..points.len() {
        let one = points[index];
        let two = points[(index + 1) % points.len()];
        total += one.x * two.y - two.x * one.y;
    }
    total * 0.5
}

/// Whether a point stands inside a parameter polygon, by the crossings of the ray to `+u`.
fn inside_parameter_polygon(points: &[Point3], at: Point3) -> bool {
    let mut inside = false;
    for index in 0..points.len() {
        let one = points[index];
        let two = points[(index + 1) % points.len()];
        if (one.y > at.y) != (two.y > at.y) {
            let crossing = one.x + (at.y - one.y) * (two.x - one.x) / (two.y - one.y);
            if at.x < crossing {
                inside = !inside;
            }
        }
    }
    inside
}

/// The extent a parameter ring spans along one of its own directions.
fn parameter_span(rings: &[Vec<Point3>], along_u: bool) -> f64 {
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for ring in rings {
        for point in ring {
            let value = if along_u { point.x } else { point.y };
            low = low.min(value);
            high = high.max(value);
        }
    }
    if low.is_finite() && high.is_finite() && high > low {
        high - low
    } else {
        1.0
    }
}

/// One edge of a parameter-space mesh: two quantised corners in a fixed order.
type RimEdge = ((i64, i64), (i64, i64));

/// Chordal-error-driven conforming refinement for trimmed NURBS parameter meshes.
///
/// Only interior (non-rim) edges whose 3D chordal sag or normal turn exceeds tolerance are split,
/// with an explicit per-face triangle budget guard and short-edge isolation for narrow trims.
/// Rim edges are never split, keeping neighboring faces watertight.
fn refine_nurbs_parameter_mesh(
    surface: &cadio_model::NurbsSurface,
    triangles: Vec<[Point3; 3]>,
    rim: &BTreeSet<RimEdge>,
    tolerance: Tolerance,
    unwrapped: bool,
    u_start: f64,
    period: f64,
) -> Vec<[Point3; 3]> {
    let linear_tol = tolerance.linear.max(1e-12);
    let angular_tol = tolerance.angular.max(0.05);
    let max_total = (triangles.len() + MAX_REFINE_TRIANGLES).min(16_384);
    let mut mesh = triangles;
    for _ in 0..5 {
        if mesh.is_empty() || mesh.len() >= max_total {
            break;
        }
        let mut any_split = false;
        let next = split_interior_edges_where(&mesh, rim, |one, two| {
            let (p1, du1, dv1) =
                eval_nurbs_param(surface, one.x, one.y, unwrapped, u_start, period);
            let (p2, du2, dv2) =
                eval_nurbs_param(surface, two.x, two.y, unwrapped, u_start, period);
            // Narrow-region isolation: skip edges already shorter than the linear tolerance.
            if p1.distance(p2) <= linear_tol * 2.0 {
                return false;
            }
            let (pm, dum, dvm) = eval_nurbs_param(
                surface,
                0.5 * (one.x + two.x),
                0.5 * (one.y + two.y),
                unwrapped,
                u_start,
                period,
            );
            let sag = point_to_segment_distance(pm, p1, p2);
            let angle = max_normal_turn((du1, dv1), (dum, dvm), (du2, dv2));
            let split = sag > linear_tol || angle > angular_tol;
            if split {
                any_split = true;
            }
            split
        });
        if !any_split {
            break;
        }
        mesh = next;
    }
    mesh
}

/// Refine a parameter-space mesh until its cells are as small as the patch's own grading asks.
///
/// Ear clipping fills a parameter polygon with a fan over its own boundary, so a curved cap's
/// interior is the plane through its rim and the cap is weighed as a cone. Every **interior** edge
/// is split at its midpoint — one midpoint per edge, shared by both triangles that meet there, so
/// the mesh stays conforming — while a rim edge is never split: its chord is the one the face
/// across the rim draws, and a face cannot refine a rim its neighbour does not.
fn refine_parameter_mesh(
    triangles: Vec<[Point3; 3]>,
    rim: &BTreeSet<RimEdge>,
    target: f64,
) -> Vec<[Point3; 3]> {
    let area = |corners: &[Point3; 3]| {
        ((corners[1].x - corners[0].x) * (corners[2].y - corners[0].y)
            - (corners[2].x - corners[0].x) * (corners[1].y - corners[0].y))
            .abs()
            * 0.5
    };
    let mut mesh = triangles;
    // A fan over a rim already has one triangle per rim point, so five levels is a cell far
    // smaller than any rounding this build states; the cap keeps a degenerate patch bounded.
    for _ in 0..7 {
        // Each `split_interior_edges` pass can quadruple the triangle count, so stop before
        // exceeding the ~2,048-triangle per-face interior budget.
        if mesh.is_empty() || mesh.len() > 512 {
            break;
        }
        let mean: f64 = mesh.iter().map(area).sum::<f64>() / mesh.len() as f64;
        if mean <= target {
            break;
        }
        mesh = split_interior_edges(&mesh, rim);
    }
    mesh
}

/// One conforming refinement: every non-rim edge gets its own midpoint, used by both of its sides.
fn split_interior_edges(triangles: &[[Point3; 3]], rim: &BTreeSet<RimEdge>) -> Vec<[Point3; 3]> {
    split_interior_edges_where(triangles, rim, |_, _| true)
}

/// Conforming 1-to-2/3/4 edge refinement for interior edges satisfying `should_split`.
fn split_interior_edges_where<F>(
    triangles: &[[Point3; 3]],
    rim: &BTreeSet<RimEdge>,
    mut should_split: F,
) -> Vec<[Point3; 3]>
where
    F: FnMut(Point3, Point3) -> bool,
{
    let edge = |one: Point3, two: Point3| {
        let (a, b) = (parameter_key(one.x, one.y), parameter_key(two.x, two.y));
        if a < b { (a, b) } else { (b, a) }
    };
    let mut decisions: BTreeMap<RimEdge, bool> = BTreeMap::new();
    let mut midpoints: BTreeMap<RimEdge, Point3> = BTreeMap::new();
    let mut refined = Vec::with_capacity(triangles.len() * 2);
    for corners in triangles {
        let mut split = [false; 3];
        let mut middle = [Point3::new(0.0, 0.0, 0.0); 3];
        for index in 0..3 {
            let (one, two) = (corners[index], corners[(index + 1) % 3]);
            let key = edge(one, two);
            if rim.contains(&key) {
                continue;
            }
            let do_split = *decisions
                .entry(key)
                .or_insert_with(|| should_split(one, two));
            if !do_split {
                continue;
            }
            split[index] = true;
            middle[index] = *midpoints
                .entry(key)
                .or_insert_with(|| Point3::new((one.x + two.x) * 0.5, (one.y + two.y) * 0.5, 0.0));
        }
        // Rotate the triangle so the case reads the same whichever edges were split.
        let turned = match split {
            [true, true, true] | [false, false, false] => 0,
            [true, false, false] => 0,
            [false, true, false] => 1,
            [false, false, true] => 2,
            [true, true, false] | [false, true, true] | [true, false, true] => {
                if !split[2] {
                    0
                } else if !split[0] {
                    1
                } else {
                    2
                }
            }
        };
        let corner = |index: usize| corners[(index + turned) % 3];
        let mid = |index: usize| middle[(index + turned) % 3];
        let split_at = |index: usize| split[(index + turned) % 3];
        let (a, b, c) = (corner(0), corner(1), corner(2));
        match (split_at(0), split_at(1), split_at(2)) {
            (false, false, false) => refined.push([a, b, c]),
            (true, false, false) => {
                let (ab, bc, ca) = (mid(0), mid(1), mid(2));
                let _ = (bc, ca);
                refined.push([a, ab, c]);
                refined.push([ab, b, c]);
            }
            (true, true, false) => {
                let (ab, bc) = (mid(0), mid(1));
                refined.push([a, ab, c]);
                refined.push([ab, b, bc]);
                refined.push([ab, bc, c]);
            }
            (true, true, true) => {
                let (ab, bc, ca) = (mid(0), mid(1), mid(2));
                refined.push([a, ab, ca]);
                refined.push([ab, b, bc]);
                refined.push([ca, bc, c]);
                refined.push([ab, bc, ca]);
            }
            _ => unreachable!("the rotation states every split pattern"),
        }
    }
    refined
}

/// A patch face whose rim runs a whole turn of the patch's closed direction: a band between the rim and
/// the patch's own boundary row.
///
/// The rim's own samples are the band's near row, so the chord this face draws on the rim is the chord
/// its neighbour draws. Which boundary the band runs to is the **left of the rim's traversal**: with
/// `(u, v, n)` right-handed, material on the left of a rim that advances in `+u` lies at `v` above it.
fn patch_band(
    surface: &cadio_model::NurbsSurface,
    rim: &[Point3],
    rim3d: &[Point3],
    sense: Sense,
    tolerance: Tolerance,
) -> Option<Vec<Triangle>> {
    if rim.len() < 3 || rim3d.len() != rim.len() {
        return None;
    }
    let (us, vs) = surface.domain();
    // A patch's own `u` need not be an angle — this hemisphere's is a fraction of a turn — so the
    // question is whether the surface *closes* along it, not what its span equals.
    if !crate::nurbs_intersect::closes_along(surface, true) {
        return None;
    }
    // And the rim has to run that closed direction **once**. A rim that turns only part of the way
    // bounds an interior region of the chart, and a band drawn from it fills the rest of the patch
    // — which weighs a lune as the whole patch it was cut from.
    let period = us[1] - us[0];
    if period.abs() <= 1e-12 {
        return None;
    }
    let mut turn = 0.0;
    for index in 0..rim.len() {
        let mut step = rim[(index + 1) % rim.len()].x - rim[index].x;
        while step > period * 0.5 {
            step -= period;
        }
        while step < -period * 0.5 {
            step += period;
        }
        turn += step;
    }
    if (turn.abs() - period.abs()).abs() > period.abs() * 0.25 {
        return None;
    }
    let radiate = us[1] - us[0];
    let across = (vs[1] - vs[0]).abs();
    if radiate.abs() <= 1e-12 || across <= 0.0 {
        return None;
    }
    // Which boundary the band runs to is the **face's sense**, not the rim's direction: the march may hand
    // the same rim clockwise or anticlockwise, and a band that followed that turned a cap into the band
    // below it — the same cut meshed to `z = 0` in one assembly mode and to `z = 1` in the other. The sense
    // is the model's own statement of which side of the surface the material is on, so it decides.
    let far = if sense == Sense::Forward {
        vs[1]
    } else {
        vs[0]
    };

    // The band's chord error is what sets the rows: a step of `across / ROWS` of the parameter is what
    // the mass term reads as a few parts in a thousand.
    let rows = (((across * 1024.0).sqrt() as usize).clamp(8, 64)).max(8);
    let mut triangles = Vec::with_capacity(rim.len() * rows * 2);
    let point_at = |u: f64, v: f64| crate::nurbs::evaluate(surface, u, v).0;
    let push = |corners: [Point3; 3],
                parameters: [(f64, f64); 3],
                triangles: &mut Vec<Triangle>| {
        if (corners[1] - corners[0])
            .cross(corners[2] - corners[0])
            .length()
            <= 1e-18
        {
            return;
        }
        // Each triangle is oriented by the surface's own normal at its own parameters: one `facing` for
        // the whole band is a normal at one point, and where that point's normal is degenerate the
        // fallback leaves the band half one way and half the other, cancelling the mass term.
        let (u, v) = (
            (parameters[0].0 + parameters[1].0 + parameters[2].0) / 3.0,
            (parameters[0].1 + parameters[1].1 + parameters[2].1) / 3.0,
        );
        let mut facing = crate::nurbs::normal(surface, u, v).unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        if sense == Sense::Reversed {
            facing = facing * -1.0;
        }
        triangles.push(oriented(corners[0], corners[1], corners[2], facing));
    };
    for index in 0..rim.len() {
        let next = (index + 1) % rim.len();
        let (u0, v0) = (rim[index].x, rim[index].y);
        let (u1, v1) = (rim[next].x, rim[next].y);
        let mut one = (u0, v0);
        let mut two = (u1, v1);
        let mut one_point = rim3d[index];
        let mut two_point = rim3d[next];
        for row in 1..=rows {
            let share = row as f64 / rows as f64;
            let a = (u0, v0 + (far - v0) * share);
            let b = (u1, v1 + (far - v1) * share);
            let a_point = point_at(a.0, a.1);
            let b_point = point_at(b.0, b.1);
            push(
                [one_point, two_point, b_point],
                [one, two, b],
                &mut triangles,
            );
            push([one_point, b_point, a_point], [one, b, a], &mut triangles);
            one = a;
            two = b;
            one_point = a_point;
            two_point = b_point;
        }
    }
    let _ = tolerance;
    Some(triangles)
}

/// A parameter, quantised so a loop's sample can be recognised again after triangulation.
fn parameter_key(u: f64, v: f64) -> (i64, i64) {
    ((u * 1e9).round() as i64, (v * 1e9).round() as i64)
}

/// A spherical face's triangles: rings about the cap's own axis, ending on the trim loop's own
/// samples, because that ring is the edge the neighbouring face draws too.
pub(crate) fn sphere_cap(
    body: &Body,
    face: &cadio_model::Face,
    centre: Point3,
    radius: f64,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let refuse =
        |reason: &'static str| KernelError::unsupported(Capability::MassProperties, reason);
    let rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.is_empty() {
        let surface = SurfaceDef::Sphere { centre, radius };
        let domain = cadio_model::Domain::new(
            0.0,
            std::f64::consts::TAU,
            -std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2,
        );
        return Ok(parameter_grid(&surface, domain, face.sense, tolerance));
    }
    if rings.len() != 1 {
        return sphere_multi_loop(body, face, centre, radius, edge_cache, tolerance);
    }
    let trim = &rings[0];
    if trim.len() < 3 {
        return Err(refuse("the spherical face's trim has no measurable ring"));
    }
    // The cap turns about the line from the sphere's centre to the trim's middle. A ring that
    // passes through the centre leaves two equal halves, and the loops do not say which one the
    // face is, so that face is refused rather than guessed.
    let middle = trim.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
        sum + Vector3::from(*point)
    }) * (1.0 / trim.len() as f64);
    let from_centre = middle - Vector3::from(centre);
    let thin = from_centre.length() <= tolerance.linear;
    // A ring that passes through the centre still names which half it bounds: its own winding about
    // the sphere's outward side. The face's sense says which way that is, so a ball is two
    // hemispheres whose loops wind the same way and whose poles point opposite.
    let axis = match from_centre.normalized() {
        Some(axis) if !thin => axis,
        _ => match polygon_area_vector(trim).normalized() {
            Some(normal) if face.sense == cadio_model::Sense::Forward => normal,
            Some(normal) => normal * -1.0,
            None => {
                return Err(refuse(
                    "the spherical face's trim has no plane, so the face does not say which half \
                     of the sphere it is",
                ));
            }
        },
    };
    let phi_max = if thin {
        std::f64::consts::FRAC_PI_2
    } else {
        (from_centre.length() / radius).clamp(-1.0, 1.0).acos()
    };
    if phi_max <= 1e-9 || phi_max >= std::f64::consts::PI - 1e-9 {
        return Err(refuse(
            "the spherical face is a whole sphere, so there is no trim to end its rings on",
        ));
    }
    // Each trim point names a ray from the centre; the rings are those rays at smaller angles from
    // the axis. No chart angle is used, so no branch cut stands between two neighbouring samples.
    let rays: Vec<Vector3> = trim
        .iter()
        .map(|point| {
            let offset = Vector3::from(*point) - Vector3::from(centre);
            (offset - axis * offset.dot(axis))
                .normalized()
                .unwrap_or(axis)
        })
        .collect();
    // The rings are spaced to match the trim's own samples: a ring's turn per point is about
    // `2 pi / count` radians of the sphere, so the cap is equally fine along both.
    let count = trim.len();
    let steps = ((phi_max / (std::f64::consts::TAU / count as f64)).ceil() as usize).clamp(2, 32);
    let mut grid: Vec<Vec<Point3>> = Vec::with_capacity(steps);
    for step in 1..=steps {
        if step == steps {
            grid.push(trim.clone());
            continue;
        }
        let phi = phi_max * step as f64 / steps as f64;
        grid.push(
            rays.iter()
                .map(|ray| {
                    let direction = *ray * phi.sin() + axis * phi.cos();
                    Point3::new(
                        centre.x + radius * direction.x,
                        centre.y + radius * direction.y,
                        centre.z + radius * direction.z,
                    )
                })
                .collect(),
        );
    }
    let pole = Point3::new(
        centre.x + radius * axis.x,
        centre.y + radius * axis.y,
        centre.z + radius * axis.z,
    );
    let mut triangles = Vec::new();
    for index in 0..count {
        let next = (index + 1) % count;
        // The fan runs opposite to the strips, so the ring it shares with the first strip is
        // walked one way by each of them: same direction twice would leave the patch open.
        triangles.push(Triangle {
            a: pole,
            b: grid[0][next],
            c: grid[0][index],
        });
    }
    for step in 0..steps - 1 {
        let low = &grid[step];
        let high = &grid[step + 1];
        for index in 0..count {
            let next = (index + 1) % count;
            triangles.push(Triangle {
                a: low[index],
                b: low[next],
                c: high[next],
            });
            triangles.push(Triangle {
                a: low[index],
                b: high[next],
                c: high[index],
            });
        }
    }
    // The whole patch is flipped at most once. Flipping a triangle on its own would leave a quad
    // whose halves disagree, closing the boundary and opening the diagonal.
    // When the pole came from the ring's own winding it already points to the face's outside — the
    // sense chose it — so the winding follows it; a pole taken from the trim's middle is the
    // surface's outward direction only for a forward face.
    // The cap's own outside is the way its pole points when the face is forward, and the
    // opposite direction when the face is a true reversed sphere (cavity/shell/planar-rim).
    let outward = if face.sense == cadio_model::Sense::Forward
        || !crate::mass::is_true_reversed_sphere(body, face)
    {
        axis
    } else {
        axis * -1.0
    };
    let agreement: f64 = triangles
        .iter()
        .map(|t| {
            let ab = Vector3::from(t.b) - Vector3::from(t.a);
            let ac = Vector3::from(t.c) - Vector3::from(t.a);
            ab.cross(ac).dot(outward)
        })
        .sum();
    if agreement < 0.0 {
        for triangle in &mut triangles {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
    }
    Ok(triangles)
}

/// A planar face's own triangles, with a sampled loop cutting a hole in it.
///
/// A boolean that meets two free-form faces has a **sampled** curve where they cross, not a line or
/// a circle; this is the trim that curve implies on a planar face. The face's own loops are its outer
/// boundary and its holes, the cut is another hole, and the region between them is triangulated by
/// the same bridging ear clip a drawn hole uses. A cut that is not on the face's plane, or that leaves
/// no material, is refused by name: a trim is a hole, and a hole that is not in the face is not one.
pub fn trim_face_with_loop(
    body: &Body,
    face: &cadio_model::Face,
    cut: &[cadio_model::Point3],
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let refuse = |reason: String| {
        KernelError::unsupported(crate::capability::Capability::MassProperties, reason)
    };
    let Some(cadio_model::SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
        return Err(refuse(
            "the face a sampled loop trims must be a plane: a free-form face is trimmed by its own \
             parameter domain, not by a hole in it"
                .to_owned(),
        ));
    };
    let outward = if face.sense == cadio_model::Sense::Forward {
        *normal
    } else {
        *normal * -1.0
    };
    let plane_distance = |point: &cadio_model::Point3| {
        (cadio_model::Vector3::from(*point) - cadio_model::Vector3::from(*origin)).dot(outward)
    };
    if cut
        .iter()
        .any(|point| plane_distance(point).abs() > tolerance.linear)
    {
        return Err(refuse(
            "the sampled loop is not on the face's plane, so it cannot cut a hole in that face"
                .to_owned(),
        ));
    }
    if cut.len() < 3 {
        return Err(refuse(
            "the sampled loop has fewer than three points, so it is not a boundary".to_owned(),
        ));
    }
    let mut rings = rings_of(body, face, tolerance);
    if rings.is_empty() {
        return Err(refuse("the face has no loop to trim".to_owned()));
    }
    rings.push(cut.to_vec());
    triangulate_rings(&rings, outward)
}

/// A spherical **belt** between two rings: the collar a bore leaves.
///
/// The two rims are walked together and the surface between them is the great-circle arc from one rim
/// point to the other, so every intermediate ring is on the sphere and each rim's chords are the ones
/// the neighbouring face draws.
fn seam_split_belt_rings(
    body: &Body,
    face: &cadio_model::Face,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Option<(Vec<Point3>, Vec<Point3>)> {
    if face.loops.len() != 1 {
        return None;
    }
    let coedges = &face.loops[0].coedges;
    if coedges.len() < 4 {
        return None;
    }
    let mut seam_indices: Vec<usize> = Vec::new();
    let mut counts: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
    for (idx, coedge) in coedges.iter().enumerate() {
        counts.entry(coedge.edge).or_default().push(idx);
    }
    for indices in counts.values() {
        if indices.len() == 2 {
            if !seam_indices.is_empty() {
                return None;
            }
            seam_indices.extend_from_slice(indices);
        }
    }
    if seam_indices.len() != 2 {
        return None;
    }
    let (s0, s1) = (seam_indices[0], seam_indices[1]);
    let ring_a_coedges: Vec<_> = coedges[(s0 + 1)..s1].to_vec();
    let mut ring_b_coedges: Vec<_> = coedges[(s1 + 1)..].to_vec();
    ring_b_coedges.extend_from_slice(&coedges[..s0]);
    if ring_a_coedges.is_empty() || ring_b_coedges.is_empty() {
        return None;
    }
    let ring_a = ring_of_loop_cached(
        body,
        &cadio_model::Loop {
            coedges: ring_a_coedges,
            split: None,
            internal: false,
        },
        edge_cache,
        tolerance,
    );
    let ring_b = ring_of_loop_cached(
        body,
        &cadio_model::Loop {
            coedges: ring_b_coedges,
            split: None,
            internal: false,
        },
        edge_cache,
        tolerance,
    );
    if ring_a.len() < 3 || ring_b.len() < 3 {
        return None;
    }
    Some((ring_a, ring_b))
}

fn sphere_zone(
    body: &Body,
    face: &cadio_model::Face,
    centre: Point3,
    radius: f64,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let refuse =
        |reason: &'static str| KernelError::unsupported(Capability::MassProperties, reason);
    let rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.len() != 2 {
        return Err(refuse(
            "a spherical belt needs exactly two rings, one at each of its edges",
        ));
    }
    let (low, high) = (rings[0].clone(), rings[1].clone());
    sphere_zone_rings(face, centre, radius, low, high)
}

fn sphere_zone_rings(
    face: &cadio_model::Face,
    centre: Point3,
    radius: f64,
    low: Vec<Point3>,
    mut high: Vec<Point3>,
) -> Result<Vec<Triangle>, KernelError> {
    let refuse =
        |reason: &'static str| KernelError::unsupported(Capability::MassProperties, reason);
    if low.len() < 3 || high.len() < 3 {
        return Err(refuse(
            "a spherical belt's rings must have at least three samples each",
        ));
    }
    if low.len() != high.len() {
        return sphere_zone_unequal(face, centre, radius, &low, &high);
    }
    let centre_vector = Vector3::from(centre);
    let count = low.len();
    // The two rims have to be walked the same way round before they are striped together: the belt's
    // own two loops are walked opposite (each cap of the ball walked its rim the other way), so
    // pairing them by index would twist the belt and half its triangles would face in.
    if count > 2 {
        let along_low = Vector3::from(low[1]) - Vector3::from(low[0]);
        let along_high = Vector3::from(high[1]) - Vector3::from(high[0]);
        if along_low.dot(along_high) < 0.0 {
            high.reverse();
        }
    }
    // Pair the two rims by **angle about the belt's own axis**, choosing between the two ways a rim can
    // be read: away from the first rim's direction, or back along it. Where a rim's loop starts is
    // arbitrary, and a great circle and a small circle can be walked opposite ways; aligning the first
    // point alone then leaves every other point antipodal, and each strip sweeps the other side of the
    // sphere — which is how the band came out as the sphere *less* the band (area 286.956 where the band
    // is 31.4). The candidate with the smaller total gap is the one that pairs point to point.
    if count > 3 {
        let middle = |ring: &[Point3]| -> Vector3 {
            ring.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
                sum + Vector3::from(*point)
            }) * (1.0 / ring.len() as f64)
        };
        if let Some(axis) = (middle(&low) - middle(&high)).normalized() {
            let helper = if axis.z.abs() < 0.9 {
                Vector3::new(0.0, 0.0, 1.0)
            } else {
                Vector3::new(1.0, 0.0, 0.0)
            };
            let right = axis.cross(helper).normalized().unwrap_or(helper);
            let up = axis.cross(right);
            let angle_of = |point: &Point3| -> f64 {
                let offset = Vector3::from(*point) - centre_vector;
                offset.dot(up).atan2(offset.dot(right))
            };
            let gap = |one: f64, two: f64| -> f64 {
                let mut apart = (one - two).abs();
                if apart > std::f64::consts::PI {
                    apart = std::f64::consts::TAU - apart;
                }
                apart
            };
            let aligned = |ring: &[Point3]| -> Vec<Point3> {
                let target = angle_of(&low[0]);
                let mut best = (f64::INFINITY, 0usize);
                for (index, point) in ring.iter().enumerate() {
                    let apart = gap(angle_of(point), target);
                    if apart < best.0 {
                        best = (apart, index);
                    }
                }
                let mut rotated: Vec<Point3> = ring[best.1..].to_vec();
                rotated.extend_from_slice(&ring[..best.1]);
                rotated
            };
            let mut backwards = high.clone();
            backwards.reverse();
            let forward_ring = aligned(&high);
            let backward_ring = aligned(&backwards);
            let score = |ring: &[Point3]| -> f64 {
                ring.iter()
                    .zip(low.iter())
                    .map(|(one, two)| gap(angle_of(one), angle_of(two)))
                    .sum::<f64>()
            };
            high = if score(&forward_ring) <= score(&backward_ring) {
                forward_ring
            } else {
                backward_ring
            };
        }
    }
    let high = &high;
    if std::env::var("CADIO_ZONE_TRACE").is_ok() {
        for index in [0usize, 128, 256, 384] {
            let one = low[index % low.len()];
            let two = high[index % high.len()];
            eprintln!(
                "  pair {index}: ({:.2},{:.2},{:.2}) -> ({:.2},{:.2},{:.2})",
                one.x, one.y, one.z, two.x, two.y, two.z
            );
        }
    }
    let steps = count.div_ceil(2).clamp(2, 32);
    let mut grid: Vec<Vec<Point3>> = Vec::with_capacity(steps + 1);
    for step in 0..=steps {
        // The two boundary rows are the rims themselves, not the sphere's re-evaluation of them: the
        // face across each rim draws those same cached points, and putting them back on the sphere
        // moves them by the rounding the cut left in its circle, which is enough to open every edge
        // of the rim. Only the rows between the rims are interpolated here.
        if step == 0 {
            grid.push(low.clone());
            continue;
        }
        if step == steps {
            grid.push(high.to_vec());
            continue;
        }
        let fraction = step as f64 / steps as f64;
        let mut ring = Vec::with_capacity(count);
        for index in 0..count {
            let one = (Vector3::from(low[index]) - centre_vector).normalized();
            let two = (Vector3::from(high[index]) - centre_vector).normalized();
            let (Some(one), Some(two)) = (one, two) else {
                return Err(refuse("a rim point of the belt is the sphere's own centre"));
            };
            let angle = one.dot(two).clamp(-1.0, 1.0).acos();
            let direction = if angle < 1e-9 {
                one
            } else {
                let sine = angle.sin();
                (one * (((1.0 - fraction) * angle).sin() / sine)
                    + two * ((fraction * angle).sin() / sine))
                    .normalized()
                    .unwrap_or(one)
            };
            let point = centre_vector + direction * radius;
            ring.push(Point3::new(point.x, point.y, point.z));
        }
        grid.push(ring);
    }
    let mut triangles = Vec::with_capacity(steps * count * 2);
    for step in 0..steps {
        for index in 0..count {
            let next = (index + 1) % count;
            let (a, b, c, d) = (
                grid[step][index],
                grid[step][next],
                grid[step + 1][next],
                grid[step + 1][index],
            );
            triangles.push(Triangle { a, b, c });
            triangles.push(Triangle { a, b: c, c: d });
        }
    }
    // The whole belt is flipped at most once, so its halves cannot disagree at a diagonal.
    let outward = |point: Point3| (Vector3::from(point) - centre_vector).normalized();
    let agreement: f64 = triangles
        .iter()
        .map(|triangle| {
            let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
            let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
            let own = outward(triangle.a).unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            ab.cross(ac).dot(own)
        })
        .sum();
    if (agreement > 0.0) != (face.sense == Sense::Forward) {
        for triangle in &mut triangles {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
    }
    Ok(triangles)
}

/// Stitch a spherical belt whose two latitude rings carry different sample counts.
fn sphere_zone_unequal(
    face: &cadio_model::Face,
    centre: Point3,
    radius: f64,
    low: &[Point3],
    high: &[Point3],
) -> Result<Vec<Triangle>, KernelError> {
    let refuse =
        |reason: &'static str| KernelError::unsupported(Capability::MassProperties, reason);
    let centre_vector = Vector3::from(centre);
    let middle = |ring: &[Point3]| -> Vector3 {
        ring.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
            sum + Vector3::from(*point)
        }) * (1.0 / ring.len() as f64)
    };
    let axis = (middle(low) - middle(high))
        .normalized()
        .ok_or_else(|| refuse("spherical belt rings have coinciding centres"))?;
    let helper = if axis.z.abs() < 0.9 {
        Vector3::new(0.0, 0.0, 1.0)
    } else {
        Vector3::new(1.0, 0.0, 0.0)
    };
    let right = axis.cross(helper).normalized().unwrap_or(helper);
    let up = axis.cross(right);
    let tau = std::f64::consts::TAU;

    let normalize_ring = |ring: &[Point3]| -> Option<Vec<(f64, Vector3, Point3)>> {
        let mut pts: Vec<(f64, Vector3, Point3)> = Vec::with_capacity(ring.len());
        for p in ring {
            let dir = (Vector3::from(*p) - centre_vector).normalized()?;
            let theta = dir.dot(up).atan2(dir.dot(right)).rem_euclid(tau);
            pts.push((theta, dir, *p));
        }
        // Determine winding turn in theta.
        let mut turn = 0.0;
        for i in 0..pts.len() {
            let mut d = pts[(i + 1) % pts.len()].0 - pts[i].0;
            while d > std::f64::consts::PI {
                d -= tau;
            }
            while d < -std::f64::consts::PI {
                d += tau;
            }
            turn += d;
        }
        if (turn.abs() - tau).abs() > tau * 0.25 {
            return None;
        }
        if turn < 0.0 {
            pts.reverse();
        }
        if let Some((min_idx, _)) = pts
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0))
        {
            pts.rotate_left(min_idx);
        }
        Some(pts)
    };

    let ring_low = normalize_ring(low)
        .ok_or_else(|| refuse("spherical belt ring does not wrap a full turn"))?;
    let ring_high = normalize_ring(high)
        .ok_or_else(|| refuse("spherical belt ring does not wrap a full turn"))?;

    let sample_dir = |ring: &[(f64, Vector3, Point3)], theta: f64| -> Vector3 {
        let n = ring.len();
        let pos = ring.partition_point(|x| x.0 <= theta);
        let (i0, i1) = if pos == 0 || pos >= n {
            (n - 1, 0)
        } else {
            (pos - 1, pos)
        };
        let t0 = ring[i0].0;
        let mut t1 = ring[i1].0;
        if t1 <= t0 {
            t1 += tau;
        }
        let mut tq = theta;
        if tq < t0 {
            tq += tau;
        }
        let span = t1 - t0;
        let frac = if span > 1e-12 {
            ((tq - t0) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let d0 = ring[i0].1;
        let d1 = ring[i1].1;
        (d0 * (1.0 - frac) + d1 * frac).normalized().unwrap_or(d0)
    };

    let steps = low.len().max(high.len()).div_ceil(2).clamp(2, 16);
    let u_int = low.len().max(high.len()).clamp(16, 132);
    let mut rows: Vec<Vec<(f64, Point3)>> = Vec::with_capacity(steps + 1);
    rows.push(ring_low.iter().map(|(t, _, p)| (*t, *p)).collect());
    for step in 1..steps {
        let frac = step as f64 / steps as f64;
        let mut row = Vec::with_capacity(u_int);
        for k in 0..u_int {
            let theta = tau * (k as f64 / u_int as f64);
            let one = sample_dir(&ring_low, theta);
            let two = sample_dir(&ring_high, theta);
            let angle = one.dot(two).clamp(-1.0, 1.0).acos();
            let dir = if angle < 1e-9 {
                one
            } else {
                let sine = angle.sin();
                (one * (((1.0 - frac) * angle).sin() / sine) + two * ((frac * angle).sin() / sine))
                    .normalized()
                    .unwrap_or(one)
            };
            let pt = centre_vector + dir * radius;
            row.push((theta, Point3::new(pt.x, pt.y, pt.z)));
        }
        rows.push(row);
    }
    rows.push(ring_high.iter().map(|(t, _, p)| (*t, *p)).collect());

    let mut triangles = Vec::with_capacity(steps * u_int * 2 + low.len() + high.len());
    for r in 0..steps {
        let a = &rows[r];
        let b_in = &rows[r + 1];
        let n_a = a.len();
        let n_b = b_in.len();
        let mut b = b_in.clone();
        let ang_dist = |x: f64, y: f64| -> f64 {
            let mut d = (x - y).abs();
            if d > std::f64::consts::PI {
                d = tau - d;
            }
            d
        };
        if let Some((best_j, _)) = b
            .iter()
            .enumerate()
            .min_by(|(_, p), (_, q)| ang_dist(p.0, a[0].0).total_cmp(&ang_dist(q.0, a[0].0)))
        {
            b.rotate_left(best_j);
        }
        while b[0].0 - a[0].0 > std::f64::consts::PI {
            for item in &mut b {
                item.0 -= tau;
            }
        }
        while a[0].0 - b[0].0 > std::f64::consts::PI {
            for item in &mut b {
                item.0 += tau;
            }
        }
        for j in 1..n_b {
            while b[j].0 < b[j - 1].0 - 1e-12 {
                b[j].0 += tau;
            }
        }
        let u_a = |i: usize| if i < n_a { a[i].0 } else { a[0].0 + tau };
        let u_b = |j: usize| if j < n_b { b[j].0 } else { b[0].0 + tau };
        let mut push_tri = |p0: Point3, p1: Point3, p2: Point3| {
            let ab = Vector3::from(p1) - Vector3::from(p0);
            let ac = Vector3::from(p2) - Vector3::from(p0);
            let cross = ab.cross(ac);
            if cross.length() <= 1e-18 {
                return;
            }
            let own = (Vector3::from(p0) - centre_vector)
                .normalized()
                .unwrap_or(axis);
            let mut tri = Triangle {
                a: p0,
                b: p1,
                c: p2,
            };
            if cross.dot(own) < 0.0 {
                std::mem::swap(&mut tri.b, &mut tri.c);
            }
            if face.sense == Sense::Reversed {
                std::mem::swap(&mut tri.b, &mut tri.c);
            }
            triangles.push(tri);
        };
        let (mut i, mut j) = (0usize, 0usize);
        while i < n_a || j < n_b {
            if i == n_a {
                push_tri(a[0].1, b[j % n_b].1, b[(j + 1) % n_b].1);
                j += 1;
            } else if j == n_b {
                push_tri(a[i % n_a].1, a[(i + 1) % n_a].1, b[0].1);
                i += 1;
            } else if u_a(i + 1) <= u_b(j + 1) {
                push_tri(a[i % n_a].1, a[(i + 1) % n_a].1, b[j % n_b].1);
                i += 1;
            } else {
                push_tri(a[i % n_a].1, b[(j + 1) % n_b].1, b[j % n_b].1);
                j += 1;
            }
        }
    }
    Ok(triangles)
}

/// Mesh a multi-loop or seam-trimmed `Sphere` face preserving exact cached boundary vertices.
fn sphere_multi_loop(
    body: &Body,
    face: &cadio_model::Face,
    centre: Point3,
    radius: f64,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let surface = SurfaceDef::Sphere { centre, radius };
    let domain = cadio_model::Domain::new(
        0.0,
        std::f64::consts::TAU,
        -std::f64::consts::FRAC_PI_2,
        std::f64::consts::FRAC_PI_2,
    );
    let rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.is_empty() {
        return Ok(parameter_grid(&surface, domain, face.sense, tolerance));
    }
    // Check if any ring wraps around world-Z (enclosing a world pole). If none wraps, or if two
    // rings form a world-Z periodic band, `trimmed_parameter_surface` handles it directly.
    let tau = std::f64::consts::TAU;
    let wraps_world_pole = rings.iter().any(|ring| {
        let mut turn = 0.0;
        for i in 0..ring.len() {
            let d0 = Vector3::from(ring[i]) - Vector3::from(centre);
            let d1 = Vector3::from(ring[(i + 1) % ring.len()]) - Vector3::from(centre);
            let u0 = d0.y.atan2(d0.x);
            let u1 = d1.y.atan2(d1.x);
            let mut du = u1 - u0;
            while du > std::f64::consts::PI {
                du -= tau;
            }
            while du < -std::f64::consts::PI {
                du += tau;
            }
            turn += du;
        }
        turn.abs() > std::f64::consts::PI
    });
    if !wraps_world_pole
        && let Some(tris) = trimmed_parameter_surface(
            body, face, &surface, domain, face.sense, edge_cache, tolerance, false,
        )?
    {
        return Ok(tris);
    }

    // Azimuthal projection about the cap pole so pole-enclosing caps with holes (including > 90 deg
    // major caps) become simple 2D polygons with no branch cut.
    let outer = &rings[0];
    let middle = outer.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, p| {
        sum + Vector3::from(*p)
    }) * (1.0 / outer.len() as f64);
    let from_centre = middle - Vector3::from(centre);
    let area_axis = polygon_area_vector(outer).normalized().map(|n| {
        if face.sense == Sense::Forward {
            n
        } else {
            n * -1.0
        }
    });
    let mut axis = area_axis
        .or_else(|| from_centre.normalized())
        .ok_or_else(|| {
            KernelError::unsupported(
                Capability::MassProperties,
                "multi-loop spherical face has degenerate outer boundary",
            )
        })?;
    // If interior hole rings exist, verify the chosen pole keeps the holes inside the outer ring
    // in azimuthal projection (a > 90 deg major cap has `middle - centre` pointing to the missing
    // pole, whereas its outer loop winding or hole side points to the active pole).
    if rings.len() > 1 {
        let hole_mid = rings[1].iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, p| {
            sum + Vector3::from(*p)
        }) * (1.0 / rings[1].len() as f64);
        let hole_dir = (hole_mid - Vector3::from(centre)).normalized();
        let outer_phi = outer
            .iter()
            .map(|p| {
                (Vector3::from(*p) - Vector3::from(centre))
                    .normalized()
                    .unwrap_or(axis)
                    .dot(axis)
                    .clamp(-1.0, 1.0)
                    .acos()
            })
            .sum::<f64>()
            / outer.len() as f64;
        if let Some(hd) = hole_dir {
            let hole_phi = hd.dot(axis).clamp(-1.0, 1.0).acos();
            if hole_phi > outer_phi {
                axis = axis * -1.0;
            }
        }
    }
    let helper = if axis.z.abs() < 0.9 {
        Vector3::new(0.0, 0.0, 1.0)
    } else {
        Vector3::new(1.0, 0.0, 0.0)
    };
    let right = axis.cross(helper).normalized().unwrap_or(helper);
    let up = axis.cross(right);
    let centre_vec = Vector3::from(centre);

    let mut projected: Vec<Vec<Point3>> = Vec::with_capacity(rings.len());
    let mut originals: BTreeMap<(i64, i64), Point3> = BTreeMap::new();
    for ring in &rings {
        let mut loop2d = Vec::with_capacity(ring.len());
        for p in ring {
            let d = (Vector3::from(*p) - centre_vec)
                .normalized()
                .unwrap_or(axis);
            let phi = d.dot(axis).clamp(-1.0, 1.0).acos();
            let x = d.dot(right);
            let y = d.dot(up);
            let planar = (x * x + y * y).sqrt();
            let (u, v) = if planar > 1e-12 {
                (phi * x / planar, phi * y / planar)
            } else {
                (0.0, 0.0)
            };
            originals.insert(parameter_key(u, v), *p);
            loop2d.push(Point3::new(u, v, 0.0));
        }
        if loop2d.len() >= 3 {
            projected.push(loop2d);
        }
    }
    if projected.is_empty() {
        return Ok(Vec::new());
    }
    let clipped = triangulate_rings(&projected, Vector3::new(0.0, 0.0, 1.0))?;
    let mut rim: BTreeSet<RimEdge> = BTreeSet::new();
    for ring in &projected {
        for index in 0..ring.len() {
            let one = parameter_key(ring[index].x, ring[index].y);
            let next = ring[(index + 1) % ring.len()];
            let two = parameter_key(next.x, next.y);
            rim.insert(if one < two { (one, two) } else { (two, one) });
        }
    }
    let (span_u, span_v) = (
        parameter_span(&projected, true),
        parameter_span(&projected, false),
    );
    let steps = (steps_for(radius, tolerance) / 4).clamp(4, 32);
    let target = (span_u * span_v / (2 * steps * steps) as f64).max(1e-300);
    let refined = refine_parameter_mesh(
        clipped.into_iter().map(|t| [t.a, t.b, t.c]).collect(),
        &rim,
        target,
    );
    let mut triangles = Vec::with_capacity(refined.len());
    for corners in refined {
        let mut placed = [Point3::new(0.0, 0.0, 0.0); 3];
        for (slot, corner) in corners.iter().enumerate() {
            let key = parameter_key(corner.x, corner.y);
            placed[slot] = match originals.get(&key) {
                Some(p) => *p,
                None => {
                    let phi = (corner.x * corner.x + corner.y * corner.y).sqrt();
                    let dir = if phi > 1e-12 {
                        let c = corner.x / phi;
                        let s = corner.y / phi;
                        axis * phi.cos() + (right * c + up * s) * phi.sin()
                    } else {
                        axis
                    };
                    let pt = centre_vec + dir * radius;
                    Point3::new(pt.x, pt.y, pt.z)
                }
            };
        }
        let ab = Vector3::from(placed[1]) - Vector3::from(placed[0]);
        let ac = Vector3::from(placed[2]) - Vector3::from(placed[0]);
        let cross = ab.cross(ac);
        if cross.length() <= 1e-18 {
            continue;
        }
        let own = (Vector3::from(placed[0]) - centre_vec)
            .normalized()
            .unwrap_or(axis);
        let mut tri = Triangle {
            a: placed[0],
            b: placed[1],
            c: placed[2],
        };
        if (cross.dot(own) > 0.0) != (face.sense == Sense::Forward) {
            std::mem::swap(&mut tri.b, &mut tri.c);
        }
        triangles.push(tri);
    }
    Ok(triangles)
}

/// Whether a face has a single loop where every edge is traversed both forward and reversed (a
/// pure seam slit on a closed periodic surface such as a whole torus).
fn is_pure_seam_loop(face: &cadio_model::Face) -> bool {
    if face.loops.len() != 1 {
        return false;
    }
    let coedges = &face.loops[0].coedges;
    if coedges.is_empty() {
        return false;
    }
    let mut seen: BTreeMap<EntityId, (bool, bool)> = BTreeMap::new();
    for c in coedges {
        let entry = seen.entry(c.edge).or_insert((false, false));
        match c.sense {
            Sense::Forward => entry.0 = true,
            Sense::Reversed => entry.1 = true,
        }
    }
    seen.values().all(|&(f, r)| f && r)
}

/// Compute a `[0, TAU] x [v_min, v_max]` parameter domain from a face's vertices and cached
/// edge samples along `axis`.
fn axial_domain(
    body: &Body,
    face: &cadio_model::Face,
    origin: Point3,
    axis: Vector3,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
) -> cadio_model::Domain {
    let unit = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let origin_vec = Vector3::from(origin);
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for l in &face.loops {
        for c in &l.coedges {
            if let Some(pts) = edge_cache.get(&c.edge) {
                for p in pts {
                    let h = (Vector3::from(*p) - origin_vec).dot(unit);
                    v_min = v_min.min(h);
                    v_max = v_max.max(h);
                }
            }
            if let Some(e) = body.edge(c.edge) {
                for vid in e.vertices {
                    if let Some(v) = body.vertex(vid) {
                        let h = (Vector3::from(v.point) - origin_vec).dot(unit);
                        v_min = v_min.min(h);
                        v_max = v_max.max(h);
                    }
                }
            }
        }
    }
    if !v_min.is_finite() || !v_max.is_finite() || (v_max - v_min).abs() < 1e-12 {
        return cadio_model::Domain::new(0.0, std::f64::consts::TAU, -1.0, 1.0);
    }
    let pad = (v_max - v_min) * 0.1 + 1e-4;
    cadio_model::Domain::new(0.0, std::f64::consts::TAU, v_min - pad, v_max + pad)
}

/// Tessellate a cone face bounded by a single circular/elliptical rim and an apex vertex.
fn cone_apex_fan(
    body: &Body,
    face: &cadio_model::Face,
    apex: Point3,
    axis: Vector3,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Option<Vec<Triangle>> {
    if face.loops.len() != 1 {
        return None;
    }
    let unit = axis.normalized()?;
    let apex_tol = tolerance.linear.max(1e-6) * 10.0;
    let mut rim_points: Vec<Point3> = Vec::new();
    let mut rim_sweep = 0.0;
    let mut apex_point: Option<Point3> = None;

    for l in &face.loops {
        for c in &l.coedges {
            let e = body.edge(c.edge)?;
            let curve = body.curve(e.curve)?;
            match curve {
                CurveDef::Circle { span, .. } | CurveDef::Ellipse { span, .. } => {
                    rim_sweep += span.abs();
                    let mut pts = edge_cache
                        .get(&e.id)
                        .cloned()
                        .or_else(|| discretize_edge(body, e, tolerance))?;
                    if c.sense == Sense::Reversed {
                        pts.reverse();
                    }
                    for p in pts {
                        if rim_points
                            .last()
                            .is_none_or(|last: &Point3| last.distance(p) > tolerance.linear)
                            && rim_points
                                .first()
                                .is_none_or(|first| first.distance(p) > tolerance.linear)
                        {
                            rim_points.push(p);
                        }
                    }
                }
                CurveDef::Line { .. } => {
                    for vid in e.vertices {
                        if let Some(v) = body.vertex(vid)
                            && v.point.distance(apex) <= apex_tol
                        {
                            apex_point = Some(v.point);
                        }
                    }
                }
                _ => return None,
            }
        }
    }
    let apex_pt = apex_point?;
    if rim_points.len() < 3 {
        return None;
    }
    let closed = (rim_sweep - std::f64::consts::TAU).abs() <= 1e-6;
    let pairs = if closed {
        rim_points.len()
    } else {
        rim_points.len() - 1
    };
    let apex_vec = Vector3::from(apex_pt);
    let mut triangles = Vec::with_capacity(pairs);
    let mut agreement = 0.0;
    for i in 0..pairs {
        let next = (i + 1) % rim_points.len();
        let (a, b, c) = (apex_pt, rim_points[i], rim_points[next]);
        let ab = Vector3::from(b) - apex_vec;
        let ac = Vector3::from(c) - apex_vec;
        let mid = (ab + ac) * 0.5;
        let radial = mid - unit * mid.dot(unit);
        agreement += ab.cross(ac).dot(radial);
        triangles.push(Triangle { a, b, c });
    }
    if (agreement > 0.0) != (face.sense == Sense::Forward) {
        for tri in &mut triangles {
            std::mem::swap(&mut tri.b, &mut tri.c);
        }
    }
    Some(triangles)
}

/// A cylindrical patch meshed in its **own parameter domain**.
///
/// A lobe face is one closed loop: along the first rim, then back along the second, and every coedge
/// carries the `(angle, height)` its segment runs over. So the face is the set
/// `{ (θ, h) : h_low(θ) ≤ h ≤ h_high(θ) }`, and the mesh is a grid over it — no rim has to be paired
/// with another rim, which is the question that could not be answered from 3D. Two faces of one lobe
/// read the same loop, so they build the same grid and the same boundary chords.
#[allow(clippy::needless_range_loop)] // the grid is written by row and column, not read in order
fn cylinder_domain_strip(
    body: &Body,
    face: &cadio_model::Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    sense: Sense,
) -> Option<Vec<Triangle>> {
    let axis = axis.normalized()?;
    let origin_vector = Vector3::from(origin);
    // The frame the face's pcurves are written in: a grid read in one basis and rims stated in another
    // would put the same band in two places (`CurveDef::basis`).
    let (right, up) = cadio_model::CurveDef::basis(axis);
    let place = |angle: f64, height: f64| -> Point3 {
        let point = origin_vector
            + right * (radius * angle.cos())
            + up * (radius * angle.sin())
            + axis * height;
        Point3::new(point.x, point.y, point.z)
    };
    // The rims, each walked in its own direction with the parameter pair its coedge records.
    // `pcurve_at` reads the rim the way the coedge runs, so the vertex beside it has to be read the same
    // way: taking `vertices[0]` unconditionally would pair a reversed coedge's first parameter with the
    // forward end of the edge it is walking backwards.
    let ends = |coedge: &cadio_model::Coedge, edge: &cadio_model::Edge| match coedge.sense {
        Sense::Forward => (edge.vertices[0], edge.vertices[1]),
        Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
    };
    let mut rims: Vec<Vec<(Point3, (f64, f64))>> = Vec::new();
    for loop_ in &face.loops {
        let mut walked: Vec<(Point3, (f64, f64))> = Vec::new();
        for coedge in &loop_.coedges {
            let edge = body.edge(coedge.edge)?;
            let (start, _) = ends(coedge, edge);
            let pair = coedge.pcurve_at(0.0)?;
            let point = body.vertex(start)?.point;
            walked.push((point, (pair.x, pair.y)));
        }
        if let Some(coedge) = loop_.coedges.last() {
            let edge = body.edge(coedge.edge)?;
            let (_, end) = ends(coedge, edge);
            let pair = coedge.pcurve_at(1.0)?;
            let point = body.vertex(end)?.point;
            walked.push((point, (pair.x, pair.y)));
        }
        rims.push(walked);
    }
    if std::env::var("CADIO_STRIP_TRACE").is_ok() {
        eprintln!(
            "domain: {} loops, {} coedges, walked {:?}, uv lens {:?}",
            face.loops.len(),
            face.loops
                .iter()
                .map(|loop_| loop_.coedges.len())
                .sum::<usize>(),
            rims.iter().map(Vec::len).collect::<Vec<usize>>(),
            rims.first()
                .map(|rim| rim.iter().map(|(_, uv)| uv.0).take(3).collect::<Vec<f64>>())
        );
    }
    // A face states its two rims as two loops, or as one loop whose `split` says where the second rim
    // starts. Both are read here, so a band bounded by two closed rims is meshed the same way a lobe
    // bounded by the two halves of one crossing curve is.
    let (first, second) = match rims.as_slice() {
        [one, two] => (one.clone(), two.clone()),
        [only] => {
            // The loop says where it turns: the coedge index at which it starts running back along the
            // other rim. Guessing the turn from the points was wrong for one of the two cylinders — its
            // farthest point sits mid-arc, not at the crossing — which is why the topology carries the
            // index.
            let turn = face.loops.first().and_then(|loop_| loop_.split)?;
            if turn == 0 || turn + 1 >= only.len() {
                return None;
            }
            (only[..=turn].to_vec(), only[turn..].to_vec())
        }
        _ => return None,
    };
    let walked = first.len() + second.len();
    if walked < 6 {
        return None;
    }
    // Both rims as (angle, height) graphs, with the angles made monotone.
    let graph = |rim: &[(Point3, (f64, f64))]| -> Option<Vec<(f64, f64)>> {
        let mut read: Vec<(f64, f64)> = rim.iter().map(|(_, uv)| *uv).collect();
        for index in 1..read.len() {
            while read[index].0 - read[index - 1].0 > std::f64::consts::PI {
                read[index].0 -= std::f64::consts::TAU;
            }
            while read[index].0 - read[index - 1].0 < -std::f64::consts::PI {
                read[index].0 += std::f64::consts::TAU;
            }
        }
        Some(read)
    };
    let mut one = graph(&first)?;
    let mut two = graph(&second)?;
    if one.len() < 2 || two.len() < 2 {
        return None;
    }
    // Both rims are brought into the same turn of the circle before one grid is taken from them: each
    // rim is read from its own crossing, so their angles can differ by whole turns.
    one.sort_by(|a, b| a.0.total_cmp(&b.0));
    two.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mid = |read: &[(f64, f64)]| read[read.len() / 2].0;
    let shift = std::f64::consts::TAU * ((mid(&one) - mid(&two)) / std::f64::consts::TAU).round();
    for entry in &mut two {
        entry.0 += shift;
    }
    // One grid for both rims: every angle either rim samples is on it, so a neighbouring face draws the
    // same boundary chords.
    let mut grid: Vec<f64> = one
        .iter()
        .chain(two.iter())
        .map(|(angle, _)| *angle)
        .collect();
    grid.sort_by(f64::total_cmp);
    grid.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
    if grid.len() < 2 {
        return None;
    }
    let at = |read: &[(f64, f64)], angle: f64| -> Option<f64> {
        let mut previous = read[0];
        for next in read.iter().skip(1) {
            if angle >= previous.0 && angle <= next.0 {
                let span = next.0 - previous.0;
                if span <= 1e-12 {
                    return Some(previous.1);
                }
                let fraction = (angle - previous.0) / span;
                return Some(previous.1 + (next.1 - previous.1) * fraction);
            }
            previous = *next;
        }
        // Outside the rim's own range the height is taken from the nearest end: the domain has no width
        // there, and clamping keeps the grid rectangular without inventing material.
        if angle < read[0].0 {
            Some(read[0].1)
        } else {
            Some(read[read.len() - 1].1)
        }
    };
    one.sort_by(|a, b| a.0.total_cmp(&b.0));
    two.sort_by(|a, b| a.0.total_cmp(&b.0));
    const ROWS: usize = 4;
    let mut points = vec![vec![Point3::new(0.0, 0.0, 0.0); grid.len()]; ROWS + 1];
    for (index, angle) in grid.iter().enumerate() {
        let (left, right) = (at(&one, *angle)?, at(&two, *angle)?);
        let (low, high) = if left <= right {
            (left, right)
        } else {
            (right, left)
        };
        for row in 0..=ROWS {
            let height = low + (high - low) * (row as f64 / ROWS as f64);
            points[row][index] = place(*angle, height);
        }
    }
    if std::env::var("CADIO_STRIP_TRACE").is_ok() {
        let h = |read: &[(f64, f64)]| {
            (
                read.iter().map(|p| p.1).fold(f64::INFINITY, f64::min),
                read.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max),
            )
        };
        eprintln!(
            "domain grid {} angles {:.2}..{:.2}, one h {:?}, two h {:?}, walked {}",
            grid.len(),
            grid[0],
            grid[grid.len() - 1],
            h(&one),
            h(&two),
            walked
        );
    }
    let mut triangles = Vec::with_capacity(grid.len() * ROWS * 2);
    for row in 0..ROWS {
        for index in 0..grid.len() - 1 {
            let (a, b) = (points[row][index], points[row][index + 1]);
            let (c, d) = (points[row + 1][index + 1], points[row + 1][index]);
            // At a crossing the band has no width, so the quad collapses to a triangle. Emitting that
            // triangle keeps each boundary chord used by the two faces that share it; skipping the quad
            // leaves chords used once and the shell open.
            let joined_start = a.distance(d) <= 1e-12;
            let joined_end = b.distance(c) <= 1e-12;
            if joined_start && joined_end {
                continue;
            }
            if joined_start {
                triangles.push(Triangle { a, b, c });
                continue;
            }
            if joined_end {
                triangles.push(Triangle { a, b: c, c: d });
                continue;
            }
            triangles.push(Triangle { a, b, c });
            triangles.push(Triangle { a, b: c, c: d });
        }
    }
    if triangles.is_empty() {
        return None;
    }
    let outward = |point: Point3| {
        let offset = Vector3::from(point) - origin_vector;
        (offset - axis * offset.dot(axis))
            .normalized()
            .unwrap_or(axis)
    };
    let agreement: f64 = triangles
        .iter()
        .map(|triangle| {
            let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
            let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
            ab.cross(ac).dot(outward(triangle.a))
        })
        .sum();
    if (agreement > 0.0) != (sense == Sense::Forward) {
        for triangle in &mut triangles {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
    }
    Some(triangles)
}

/// A cylindrical patch built from its own two rims, when they are chains of lines rather than circles.
///
/// The two rims are the patch's boundary, sampled once and shared with the face on the other cylinder;
/// the inside is the blend of them pushed onto **this** face's own surface. Two faces of one lobe
/// therefore share every boundary point and differ inside, which is what makes the lobe a solid rather
/// than one surface counted twice.
#[allow(clippy::needless_range_loop, clippy::too_many_arguments)] // the grid is written by row and column, not read in order
fn cylinder_strip(
    body: &Body,
    face: &cadio_model::Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    sense: Sense,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Option<Vec<Triangle>> {
    let rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.len() != 2 || rings[0].len() < 2 || rings[1].len() < 2 {
        return None;
    }
    let axis = axis.normalized()?;
    let origin_vector = Vector3::from(origin);
    // Both rims are walked from one crossing to the next by their own loop, so their points pair up by
    // index; reversing one of them would skew every quad across the patch.
    // A rim may carry the crossing point twice — the curve already had a sample there — and a repeated
    // point makes zero-length edges that no neighbour can pair.
    let dedupe = |ring: &Vec<Point3>| -> Vec<Point3> {
        let mut out: Vec<Point3> = Vec::new();
        for point in ring {
            if out
                .last()
                .is_none_or(|last: &Point3| last.distance(*point) > 1e-12)
            {
                out.push(*point);
            }
        }
        out
    };
    let low = dedupe(&rings[0]);
    let high = dedupe(&rings[1]);
    let (low, high) = (&low, &high);
    const ROWS: usize = 4;
    // Two arcs bound **two** regions, and which one is the face cannot be read off the rims: a face
    // whose pairing is wrong folds over itself, and a folded band is visible in its own normals — they
    // cancel. So both pairings are built and the one whose normals agree is kept, answering the
    // orientation question directly from the band itself.
    let build = |mirrored: bool| -> (Vec<Triangle>, f64) {
        let count = low.len().min(high.len());
        if count < 2 {
            return (Vec::new(), 0.0);
        }
        let sample = |rim: &[Point3], index: usize| -> Point3 {
            let last = rim.len() - 1;
            let position = index as f64 * last as f64 / (count - 1).max(1) as f64;
            let below = position.floor() as usize;
            let above = (below + 1).min(last);
            let fraction = position - below as f64;
            let point = Vector3::from(rim[below])
                + (Vector3::from(rim[above]) - Vector3::from(rim[below])) * fraction;
            Point3::new(point.x, point.y, point.z)
        };
        let mut points = vec![vec![Point3::new(0.0, 0.0, 0.0); count]; ROWS + 1];
        for index in 0..count {
            let other = if mirrored { count - 1 - index } else { index };
            let (from, to) = (sample(low, index), sample(high, other));
            points[0][index] = from;
            points[ROWS][index] = to;
            for row in 1..ROWS {
                let blend = Vector3::from(from)
                    + (Vector3::from(to) - Vector3::from(from)) * (row as f64 / ROWS as f64);
                let offset = blend - origin_vector;
                let across = offset - axis * offset.dot(axis);
                let Some(outward) = across.normalized() else {
                    points[row][index] = Point3::new(blend.x, blend.y, blend.z);
                    continue;
                };
                let pushed = blend + outward * (radius - across.length());
                points[row][index] = Point3::new(pushed.x, pushed.y, pushed.z);
            }
        }
        let mut triangles = Vec::with_capacity(count * ROWS * 2);
        for row in 0..ROWS {
            for index in 0..count - 1 {
                let (a, b) = (points[row][index], points[row][index + 1]);
                let (c, d) = (points[row + 1][index + 1], points[row + 1][index]);
                let joined_start = a.distance(d) <= 1e-12;
                let joined_end = b.distance(c) <= 1e-12;
                if joined_start && joined_end {
                    continue;
                }
                if joined_start {
                    triangles.push(Triangle { a, b, c });
                    continue;
                }
                if joined_end {
                    triangles.push(Triangle { a, b: c, c: d });
                    continue;
                }
                triangles.push(Triangle { a, b, c });
                triangles.push(Triangle { a, b: c, c: d });
            }
        }
        let agreement: f64 = triangles
            .iter()
            .map(|triangle| {
                let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
                let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
                let outward = Vector3::from(triangle.a) - origin_vector;
                let outward = (outward - axis * outward.dot(axis))
                    .normalized()
                    .unwrap_or(axis);
                ab.cross(ac).dot(outward)
            })
            .sum();
        (triangles, agreement)
    };
    let (paired, mirrored_agreement) = build(false);
    let (crossed, aligned_agreement) = build(true);
    let mut triangles = if aligned_agreement.abs() > mirrored_agreement.abs() {
        crossed
    } else {
        paired
    };
    if triangles.is_empty() {
        return None;
    }
    let outward = |point: Point3| {
        let offset = Vector3::from(point) - origin_vector;
        (offset - axis * offset.dot(axis))
            .normalized()
            .unwrap_or(axis)
    };
    let agreement: f64 = triangles
        .iter()
        .map(|triangle| {
            let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
            let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
            ab.cross(ac).dot(outward(triangle.a))
        })
        .sum();
    if std::env::var("CADIO_ASSEMBLE_TRACE").is_ok() {
        let area: f64 = triangles
            .iter()
            .map(|triangle| {
                let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
                let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
                0.5 * ab.cross(ac).length()
            })
            .sum();
        eprintln!(
            "  rims mid ({:.3},{:.3},{:.3}) / ({:.3},{:.3},{:.3}), quarter ({:.3},{:.3},{:.3}) / ({:.3},{:.3},{:.3})",
            low[low.len() / 2].x,
            low[low.len() / 2].y,
            low[low.len() / 2].z,
            high[high.len() / 2].x,
            high[high.len() / 2].y,
            high[high.len() / 2].z,
            low[low.len() / 4].x,
            low[low.len() / 4].y,
            low[low.len() / 4].z,
            high[high.len() / 4].x,
            high[high.len() / 4].y,
            high[high.len() / 4].z,
        );
        eprintln!(
            "  strip area {area:.3} at radius {radius} about ({:.2},{:.2},{:.2}) axis ({:.2},{:.2},{:.2}), {} triangles",
            origin.x,
            origin.y,
            origin.z,
            axis.x,
            axis.y,
            axis.z,
            triangles.len()
        );
    }
    if (agreement > 0.0) != (sense == Sense::Forward) {
        for triangle in &mut triangles {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
    }
    Some(triangles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::Limit;
    use crate::extrude;
    use cadio_model::{Profile, Tolerance};

    #[test]
    fn a_cylinder_band_is_two_rings() {
        let body = extrude(
            &Profile::circle(5.0),
            Limit::offset(4.0),
            Limit::offset(4.0),
            Tolerance::default(),
        )
        .expect("a cylinder");
        let triangles = tessellate(&body, Tolerance::default()).expect("meshed");
        assert!(is_closed(&triangles), "a cylinder's mesh closes");
        let volume = crate::mass::volume(&body);
        assert!(
            (mesh_volume(&triangles) - volume).abs() < volume * 1e-3,
            "the mesh is the body's volume"
        );
        // Every wall is one band between two rims of the same length, which is what pairs a
        // strip of quads rather than a fan.
        let edge_cache = discretize_edges(&body, Tolerance::default());
        let mut walls = 0;
        for face in &body.shells[0].faces {
            let Some((low, high, closed)) = band_rings(
                &body,
                face,
                Vector3::new(0.0, 0.0, 1.0),
                &edge_cache,
                Tolerance::default(),
            ) else {
                continue;
            };
            walls += 1;
            assert_eq!(low.len(), high.len(), "the two rims are sampled alike");
            assert!(closed, "a full circle's rims wrap");
        }
        assert_eq!(walls, 1, "a cylinder has one wall");
    }

    fn assert_watertight_outward(triangles: &[Triangle]) {
        use std::collections::BTreeMap;
        assert!(is_closed(triangles), "mesh must be closed");
        let key = |p: Point3| {
            (
                (p.x * 1e9).round() as i64,
                (p.y * 1e9).round() as i64,
                (p.z * 1e9).round() as i64,
            )
        };
        let mut directed: BTreeMap<EdgeKey, usize> = BTreeMap::new();
        for tri in triangles {
            let corners = [tri.a, tri.b, tri.c];
            for idx in 0..3 {
                let a = key(corners[idx]);
                let b = key(corners[(idx + 1) % 3]);
                *directed.entry((a, b)).or_default() += 1;
            }
        }
        for ((a, b), count) in &directed {
            assert_eq!(
                *count, 1,
                "directed edge ({a:?} -> {b:?}) used {count} times instead of 1"
            );
            assert_eq!(
                directed.get(&(*b, *a)).copied().unwrap_or(0),
                1,
                "directed edge ({a:?} -> {b:?}) missing opposite half-edge"
            );
        }
    }

    fn tapered_square_loft_body(offset: (f64, f64, f64)) -> Body {
        use crate::loft::{LoftSection, loft_sections};
        use cadio_model::{Plane, Point2};

        let sections = [
            LoftSection::new(
                Profile::rectangle(20.0, 20.0),
                Plane::new(
                    Point3::new(offset.0, offset.1, offset.2),
                    Vector3::new(0.0, 0.0, 1.0),
                    Vector3::new(1.0, 0.0, 0.0),
                ),
            ),
            LoftSection::new(
                Profile::rectangle(10.0, 10.0),
                Plane::new(
                    Point3::new(offset.0, offset.1, offset.2 + 15.0),
                    Vector3::new(0.0, 0.0, 1.0),
                    Vector3::new(1.0, 0.0, 0.0),
                ),
            ),
        ];
        let _ = Point2::new(0.0, 0.0);
        loft_sections(&sections, Tolerance::for_scale(20.0)).expect("tapered square loft")
    }

    #[test]
    fn tapered_square_frustum_loft_tessellates_outward_and_matches_analytic_volume() {
        let body = tapered_square_loft_body((0.0, 0.0, 0.0));
        let triangles = tessellate(&body, body.tolerance).expect("tessellates tapered square loft");
        assert_watertight_outward(&triangles);

        let a1: f64 = 20.0 * 20.0;
        let a2: f64 = 10.0 * 10.0;
        let expected_volume = 15.0 / 3.0 * (a1 + a2 + (a1 * a2).sqrt());
        let volume = mesh_volume(&triangles);
        assert!(
            (volume - expected_volume).abs() / expected_volume < 1e-4,
            "frustum volume {volume} vs analytic {expected_volume}"
        );

        let center = Point3::new(0.0, 0.0, 7.5);
        for tri in &triangles {
            let centroid = Point3::new(
                (tri.a.x + tri.b.x + tri.c.x) / 3.0,
                (tri.a.y + tri.b.y + tri.c.y) / 3.0,
                (tri.a.z + tri.b.z + tri.c.z) / 3.0,
            );
            let outward = centroid - center;
            assert!(
                tri.area_vector().dot(outward) > 0.0,
                "triangle normal {:?} points inward relative to frustum center at {centroid:?}",
                tri.area_vector()
            );
        }
    }

    #[test]
    fn offset_tapered_square_loft_far_from_origin_has_positive_volume_and_outward_winding() {
        let body = tapered_square_loft_body((50.0, 50.0, 0.0));
        let triangles = tessellate(&body, body.tolerance).expect("tessellates offset tapered loft");
        assert_watertight_outward(&triangles);

        let expected_volume = 15.0 / 3.0 * (400.0 + 100.0 + 200.0);
        let volume = mesh_volume(&triangles);
        assert!(
            volume > 0.0 && (volume - expected_volume).abs() / expected_volume < 1e-4,
            "offset frustum volume {volume} vs analytic {expected_volume}"
        );

        let center = Point3::new(50.0, 50.0, 7.5);
        for tri in &triangles {
            let centroid = Point3::new(
                (tri.a.x + tri.b.x + tri.c.x) / 3.0,
                (tri.a.y + tri.b.y + tri.c.y) / 3.0,
                (tri.a.z + tri.b.z + tri.c.z) / 3.0,
            );
            assert!(
                tri.area_vector().dot(centroid - center) > 0.0,
                "offset triangle normal {:?} points inward at {centroid:?}",
                tri.area_vector()
            );
        }
    }

    #[test]
    fn bridge_and_ear_clip_handles_vertical_yz_plane_multi_hole_ring() {
        // Vertical YZ plane (x = 5.0, normal = +X) with a 20x10 outer rectangle and two
        // holes (one square, one 32-gon circle) so raw XY projection would collapse to a line.
        let outer = vec![
            Point3::new(5.0, -10.0, -5.0),
            Point3::new(5.0, 10.0, -5.0),
            Point3::new(5.0, 10.0, 5.0),
            Point3::new(5.0, -10.0, 5.0),
        ];
        let hole_rect = vec![
            Point3::new(5.0, -7.0, -2.0),
            Point3::new(5.0, -3.0, -2.0),
            Point3::new(5.0, -3.0, 2.0),
            Point3::new(5.0, -7.0, 2.0),
        ];
        let hole_circle: Vec<Point3> = (0..32)
            .map(|k| {
                let ang = std::f64::consts::TAU * (k as f64) / 32.0;
                Point3::new(5.0, 4.0 + 2.0 * ang.cos(), 2.0 * ang.sin())
            })
            .collect();
        let outward = Vector3::new(1.0, 0.0, 0.0);
        let tris = bridge_and_ear_clip(
            &[outer.clone(), hole_rect.clone(), hole_circle.clone()],
            outward,
        )
        .expect("bridge_and_ear_clip on vertical YZ multi-hole face");
        assert!(!tris.is_empty());
        let signed_area: f64 = tris
            .iter()
            .map(|t| 0.5 * t.area_vector().dot(outward))
            .sum();
        let circle_poly_area = 0.5 * 32.0 * 4.0 * (std::f64::consts::TAU / 32.0).sin();
        let expected_area = 20.0 * 10.0 - 16.0 - circle_poly_area;
        assert!(
            (signed_area - expected_area).abs() < 1e-4,
            "YZ multi-hole area {signed_area} vs expected {expected_area}"
        );
        let pslg_tris = triangulate_rings(&[outer, hole_rect, hole_circle], outward)
            .expect("triangulate_rings on vertical YZ multi-hole face");
        let pslg_area: f64 = pslg_tris
            .iter()
            .map(|t| 0.5 * t.area_vector().dot(outward))
            .sum();
        assert!(
            (pslg_area - expected_area).abs() < 1e-4,
            "YZ multi-hole PSLG area {pslg_area} vs expected {expected_area}"
        );
    }

    #[test]
    fn bridge_and_ear_clip_bridges_touching_vertex_hole_tier0() {
        let outer = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(10.0, 10.0, 0.0),
            Point3::new(0.0, 10.0, 0.0),
        ];
        // Diamond hole touching outer corner (0.0, 0.0, 0.0) at a single shared vertex (Tier 0 splice).
        let touching_hole = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(3.0, 1.0, 0.0),
            Point3::new(4.0, 4.0, 0.0),
            Point3::new(1.0, 3.0, 0.0),
        ];
        let outward = Vector3::new(0.0, 0.0, 1.0);
        let tris = bridge_and_ear_clip(&[outer, touching_hole], outward)
            .expect("bridge_and_ear_clip should splice touching-vertex hole via Tier 0");
        let area: f64 = tris
            .iter()
            .map(|t| 0.5 * t.area_vector().dot(outward))
            .sum();
        assert!((area - (100.0 - 8.0)).abs() < 1e-6, "area={area}");
    }
}
