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

mod axial;
mod grid;
mod periodic;
mod polar;
mod polygon;
mod refine;
mod rings;
mod sphere;
mod trimmed;

use axial::{axial_domain, cone_apex_fan, cylinder_domain_strip, cylinder_strip};
use grid::{
    ChordalPatchSampler, c0_interior_knots, max_normal_turn, normal_angle, nurbs_face_tolerance,
    nurbs_region, oriented, patch_grid_with_ring, patch_steps_of, point_to_segment_distance,
    unit_normal,
};
pub(crate) use grid::{patch_steps, uniform_positions};
use periodic::{
    trimmed_parameter_surface, trimmed_periodic_band, trimmed_revolution, trimmed_torus,
};
use polygon::triangulate_rings;
use refine::{
    RimEdge, RingRows, chordal_ring_rows, parameter_key, parameter_span, patch_band,
    refine_nurbs_parameter_mesh, refine_nurbs_parameter_mesh_with_budget, refine_parameter_mesh,
    ring_fill, signed_parameter_area, warm_start_nurbs_uv,
};
use rings::{
    band, band_rings, circle_points, domain_extent, ellipse_points, extrusion_band,
    has_spline_trim, parameter_grid, ring_of_loop_cached, rings_of_cached, simplify_chords,
    snap_corners, split_aliased_band_chords, steps_for,
};
pub(crate) use rings::{offset_mesh, ring_of_loop, rings_of, stated_domain};
pub(crate) use sphere::sphere_cap;
use sphere::{seam_split_belt_rings, sphere_multi_loop, sphere_zone, sphere_zone_rings};
pub(crate) use trimmed::trimmed_patch;
use trimmed::{patch_extent, trimmed_patch_cached};

use crate::nurbs::Region;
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
#[tracing::instrument(level = "debug", skip_all)]
pub fn tessellate(body: &Body, tolerance: Tolerance) -> Result<Vec<Triangle>, KernelError> {
    let mut triangles = Vec::new();
    for (_, face) in tessellate_faces(body, tolerance)? {
        triangles.extend(face);
    }
    debug_assert!(
        triangles.iter().all(|t| [t.a, t.b, t.c]
            .iter()
            .all(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite())),
        "tessellate produced non-finite vertex"
    );
    Ok(triangles)
}

/// The mesh of every face, in the body's own order, each with the face it belongs to.
#[tracing::instrument(level = "debug", skip_all)]
pub fn tessellate_faces(
    body: &Body,
    tolerance: Tolerance,
) -> Result<Vec<(EntityId, Vec<Triangle>)>, KernelError> {
    let mut edge_cache = discretize_edges(body, tolerance);
    let conforming = grid::conforming_faces(body, &mut edge_cache, tolerance);
    let mut meshes = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            meshes.push((
                face.id,
                face_triangles(
                    body,
                    face,
                    &edge_cache,
                    tolerance,
                    conforming.contains(&face.id),
                )?,
            ));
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

/// Discretize only the distinct `Edge`s in `edge_ids` (avoiding `O(|body.edges|)` full-body
/// discretization on single-loop or single-face queries such as `ring_of_loop` and `trimmed_patch`).
fn discretize_edges_for(
    body: &Body,
    edge_ids: impl IntoIterator<Item = EntityId>,
    tolerance: Tolerance,
) -> BTreeMap<EntityId, Vec<Point3>> {
    let mut cache = BTreeMap::new();
    for id in edge_ids {
        if cache.contains_key(&id) {
            continue;
        }
        if let Some(edge) = body.edge(id)
            && let Some(points) = discretize_edge(body, edge, tolerance)
        {
            cache.insert(id, points);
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
            snap_corners(edge, &mut pts, body);
            simplify_chords(&mut pts, tolerance);
            return Some(pts);
        }
        CurveDef::Nurbs(spline) => {
            let [low, high] = spline.domain();
            let mut pts =
                adaptive_curve_points(|t| spline.point_at(t), low, high, 32, tolerance.linear(), 6);
            snap_corners(edge, &mut pts, body);
            simplify_chords(&mut pts, tolerance);
            return Some(pts);
        }
        CurveDef::CylinderSeam { .. } => {
            let mut pts =
                adaptive_curve_points(|t| curve.point_at(t), 0.0, 1.0, 32, tolerance.linear(), 5);
            snap_corners(edge, &mut pts, body);
            simplify_chords(&mut pts, tolerance);
            return Some(pts);
        }
    };
    snap_corners(edge, &mut sampled, body);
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
    conforming: bool,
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
            if !low.is_finite() || !high.is_finite() || (high - low).abs() <= tolerance.linear() {
                return Err(KernelError::unsupported(
                    crate::capability::Capability::Sweep,
                    "a swept face's vertices do not span the sweep, so the face is not a wall",
                ));
            }
            if generator.is_closed()
                && let Some(strip) =
                    extrusion_band(body, face, surface, unit, edge_cache, tolerance)
            {
                triangles.extend(strip);
                return Ok(triangles);
            }
            // Route loop-trimmed extruded walls through `trimmed_parameter_surface` so shared
            // boundary edges consume the exact `edge_cache` vertices drawn by adjacent faces.
            if !face.loops.is_empty() {
                let (mut gen_lo, mut gen_hi) = (f64::INFINITY, f64::NEG_INFINITY);
                for step in 0..=16 {
                    let along = unit.dot(Vector3::from(generator.point_at(step as f64 / 16.0)));
                    gen_lo = gen_lo.min(along);
                    gen_hi = gen_hi.max(along);
                }
                if gen_lo.is_finite() && gen_hi.is_finite() {
                    let pad = (high - low).abs() * 0.1 + 1e-4;
                    let domain =
                        cadio_model::Domain::new(0.0, 1.0, low - gen_hi - pad, high - gen_lo + pad);
                    if let Some(trimmed) = trimmed_parameter_surface(
                        body, face, surface, domain, face.sense, edge_cache, tolerance, false,
                    )? {
                        triangles.extend(trimmed);
                        return Ok(triangles);
                    }
                }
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
                        tolerance.linear(),
                        6,
                    );
                    if generator.is_closed()
                        && pts.len() > 2
                        && pts
                            .first()
                            .zip(pts.last())
                            .is_some_and(|(a, b)| a.distance(*b) <= tolerance.linear())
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
                    tolerance.linear(),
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
        SurfaceDef::Cylinder { origin, axis, .. }
        | SurfaceDef::Cone {
            apex: origin, axis, ..
        } => {
            if !has_spline_trim(body, face) {
                if let Some((low, high, closed)) =
                    band_rings(body, face, *axis, edge_cache, tolerance)
                {
                    let mut strip = band(&low, &high, *origin, *axis, face.sense, closed);
                    if !strip.is_empty() {
                        if closed {
                            split_aliased_band_chords(body, face, &mut strip);
                        }
                        return Ok(strip);
                    }
                }
                let strip = if let SurfaceDef::Cylinder { radius, .. } = surface {
                    cylinder_domain_strip(body, face, *origin, *axis, *radius, face.sense)
                        .filter(|strip| !strip.is_empty())
                        .or_else(|| {
                            cylinder_strip(
                                body, face, *origin, *axis, *radius, face.sense, edge_cache,
                                tolerance,
                            )
                        })
                } else {
                    cone_apex_fan(body, face, *origin, *axis, edge_cache, tolerance)
                };
                if let Some(strip) = strip.filter(|strip| !strip.is_empty()) {
                    return Ok(strip);
                }
            }
            if !face.loops.is_empty() {
                let domain = axial_domain(body, face, *origin, *axis, edge_cache);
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
            let seam_only = face.is_pure_seam_loop();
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
            if face.is_pure_seam_loop() {
                triangles.extend(patch_grid_with_ring(
                    surface,
                    face.sense,
                    tolerance,
                    None,
                    false,
                    face.tolerance.linear().max(body.tolerance.linear()),
                ));
                return Ok(triangles);
            }
            let rings = rings_of_cached(body, face, edge_cache, tolerance);
            let region = nurbs_region(body, face, surface, &rings, tolerance);
            let folded = crate::nurbs::folds(surface);
            if !folded && let Region::Polar(rim) = region {
                triangles.extend(polar::mesh(surface, face.sense, tolerance, &rings[0], rim));
                return Ok(triangles);
            }
            if !rings.is_empty()
                && (matches!(region, Region::Trimmed)
                    || folded
                    || (grid::wraps(surface) && (conforming || rings.len() >= 2)))
            {
                triangles.extend(trimmed_patch_cached(
                    body, face, surface, face.sense, edge_cache, tolerance,
                )?);
                return Ok(triangles);
            }
            if rings.is_empty() && folded {
                return Err(KernelError::unsupported(
                    Capability::MassProperties,
                    "the free-form face folds through itself: its control net turns the \
                     surface back on itself, which needs a mesh this closure does not \
                     build",
                ));
            }
            let outer_ring = (rings.len() == 1).then(|| rings[0].as_slice());
            triangles.extend(patch_grid_with_ring(
                surface,
                face.sense,
                tolerance,
                outer_ring,
                conforming,
                nurbs_face_tolerance(body, face),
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

/// Sum a signed triangle fan about a ring vertex. Cross products of world
/// positions can lose the entire area when a small trim is far from the origin.
fn polygon_area_vector(points: &[Point3]) -> Vector3 {
    let mut total = Vector3::new(0.0, 0.0, 0.0);
    if let Some((&origin, rest)) = points.split_first() {
        for pair in rest.windows(2) {
            total = total + (pair[0] - origin).cross(pair[1] - origin);
        }
    }
    total * 0.5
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
    let mut edges: Vec<EdgeKey> = Vec::with_capacity(triangles.len() * 3);
    for triangle in triangles {
        let k0 = key(triangle.a);
        let k1 = key(triangle.b);
        let k2 = key(triangle.c);
        for (one, two) in [(k0, k1), (k1, k2), (k2, k0)] {
            edges.push(if one < two { (one, two) } else { (two, one) });
        }
    }
    if !edges.len().is_multiple_of(2) {
        return false;
    }
    edges.sort_unstable();
    let mut i = 0usize;
    while i < edges.len() {
        let current = edges[i];
        if edges[i + 1] != current {
            return false;
        }
        if i + 2 < edges.len() && edges[i + 2] == current {
            return false;
        }
        i += 2;
    }
    true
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
        .any(|point| plane_distance(point).abs() > tolerance.linear())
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

#[cfg(test)]
mod tests {
    use super::polygon::bridge_and_ear_clip;
    use super::*;
    use crate::capability::Limit;
    use crate::extrude;
    use cadio_model::{Profile, Tolerance};

    #[test]
    fn knot_insertion_cannot_coarsen_a_curved_strip() {
        use crate::nurbs_ops::insert_surface_knot_u;
        use cadio_model::{NurbsSurface, Sense};

        // S(u,v) = (u,u²,v). Simple knots change only its representation.
        let control = [(0., 0.), (0.5, 0.), (1., 1.)]
            .into_iter()
            .map(|(x, y)| vec![Point3::new(x, y, 0.), Point3::new(x, y, 1.)])
            .collect();
        let mut strip = NurbsSurface::new(
            2,
            1,
            control,
            vec![vec![1.; 2]; 3],
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
        )
        .expect("quadratic strip");
        let tolerance = Tolerance::for_scale(1000.);
        for count in [0, 32] {
            for i in 1..=count {
                strip = insert_surface_knot_u(&strip, i as f64 / 1000., 1)
                    .expect("insert a simple knot");
            }
            let mesh = patch_grid_with_ring(&strip, Sense::Forward, tolerance, None, false, 0.);
            assert!(!mesh.is_empty());
            for triangle in mesh {
                let [a, b, c] = [triangle.a, triangle.b, triangle.c];
                for (p, q) in [(a, b), (b, c), (c, a)] {
                    let x = (p.x + q.x) * 0.5;
                    let error = ((p.y + q.y) * 0.5 - x * x).abs();
                    assert!(
                        error <= tolerance.linear(),
                        "{count} knots: chord error {error} at {x}"
                    );
                }
            }
        }
    }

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
