//! Boundary integrals for volume and area independent of display tolerance.

mod cylinder;
use cylinder::cylinder_patch;
pub use cylinder::patch_area_with_steps;
mod polar;
mod regular;
mod ruled;
mod shells;
pub use shells::try_shell_volumes;
mod exact;
mod sphere;
use sphere::sphere_trimmed_integrals;
mod torus;
use torus::{GAUSS16, torus_integrals, whole_torus};

use crate::nurbs::{Region, spans};
use cadio_model::{Body, CurveDef, Face, Point3, Sense, SurfaceDef, Vector3};

use crate::capability::Capability;
use crate::error::KernelError;
use crate::tessellate::{is_closed, tessellate};

/// Refuse a body carrying a surface the integrator cannot answer for, before any number is produced.
fn refuse_unanswerable_face(body: &Body) -> Result<(), KernelError> {
    for shell in &body.shells {
        for face in &shell.faces {
            let surface = body
                .surface(face.surface)
                .ok_or(KernelError::InvalidTopology {
                    check: "surface for mass integral",
                })?;
            match surface {
                SurfaceDef::Extrusion { direction, .. }
                    if direction.normalized().is_none()
                        || !ruled::supported(body, face, surface) =>
                {
                    return Err(KernelError::unsupported(
                        Capability::MassProperties,
                        "a swept face needs regular trims on its supporting surface",
                    ));
                }
                SurfaceDef::Torus {
                    centre,
                    axis,
                    major_radius,
                    minor_radius,
                } => {
                    if axis.normalized().is_none()
                        || !major_radius.is_finite()
                        || !minor_radius.is_finite()
                        || *major_radius <= 0.0
                        || *minor_radius <= 0.0
                    {
                        return Err(KernelError::unsupported(
                            Capability::MassProperties,
                            "a torus without an axis and two positive, finite radii encloses \
                             nothing to measure",
                        ));
                    }
                    // A spindle torus crosses its axis on the inner lobe, but a trimmed patch that
                    // remains strictly on the regular outer lobe (`R + r cos(v) > 0`) integrates
                    // cleanly without self-intersection.
                    if *major_radius < *minor_radius
                        && !torus::spindle_stays_on_outer_lobe(
                            body,
                            face,
                            *centre,
                            *axis,
                            *major_radius,
                            *minor_radius,
                        )
                    {
                        return Err(KernelError::unsupported(
                            Capability::MassProperties,
                            "a spindle torus has a minor radius larger than its major one, so it \
                             intersects itself and bounds no region whose volume this build states",
                        ));
                    }
                }
                SurfaceDef::Revolution {
                    axis_dir,
                    generator,
                    ..
                } => {
                    let start = generator.point_at(0.0);
                    let end = generator.point_at(1.0);
                    let finite = |point: Point3| {
                        point.x.is_finite() && point.y.is_finite() && point.z.is_finite()
                    };
                    if axis_dir.normalized().is_none() || !finite(start) || !finite(end) {
                        return Err(KernelError::unsupported(
                            Capability::MassProperties,
                            "a surface of revolution needs an axis and a finite generator, and this \
                             one states neither a direction nor a generator this build can read",
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Signed boundary integral. Only a closed region defines a volume.
pub fn volume(body: &Body) -> f64 {
    try_volume(body).unwrap_or_else(|e| panic!("volume failed on kernel body: {e}"))
}

/// Measure volume on an arbitrary body, including imported surfaces outside the integrator's domain.
pub fn try_volume(body: &Body) -> Result<f64, KernelError> {
    Ok(try_shell_volumes(body)?.sum())
}

/// Where the body's material balances.
///
/// Closed forms and complete spline panels are measured independently of display tolerance.
/// For other boundaries, signed mesh tetrahedra carry the chord error of curved faces.
pub fn centroid(body: &Body) -> Result<Point3, KernelError> {
    Ok(moments(body)?.centroid)
}

/// A body's balance point and its inertia, measured in one pass.
///
/// Both come from the same integration, so a caller that wants both should ask once.
pub fn moments(body: &Body) -> Result<Moments, KernelError> {
    // A prism and a ball are integrated exactly: their second moments are closed forms, and a chord
    // approximation of them would be a measurement that moves with the display tolerance.
    refuse_unanswerable_face(body)?;
    if let Some(moments) = exact::moments(body) {
        return Ok(moments);
    }
    let (total, sums, origin) = if let Some(integrals) = regular::full_patch_moments(body)? {
        integrals
    } else {
        let (total, sums) = tetra_moments(body)?;
        (total, sums, Vector3::ZERO)
    };
    if total.abs() < body.tolerance.resolution().powi(3) {
        return Err(KernelError::Degenerate {
            what: "a body with no volume has neither a centroid nor an inertia",
        });
    }
    let centroid = Point3::new(
        sums.first[0] / total,
        sums.first[1] / total,
        sums.first[2] / total,
    );
    Ok(Moments {
        centroid: centroid + origin,
        inertia: inertia_from(total, centroid, sums),
    })
}

/// The body's inertia tensor about its own centroid, for unit density.
pub fn inertia(body: &Body) -> Result<[[f64; 3]; 3], KernelError> {
    Ok(moments(body)?.inertia)
}

/// Where a body balances, and how it resists turning, in that order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moments {
    pub centroid: Point3,
    pub inertia: [[f64; 3]; 3],
}

/// Second moments about the origin, shifted to the centroid by the parallel-axis term, then read as
/// an inertia tensor: `trace · I - M`.
fn inertia_from(total: f64, centre: Point3, sums: Sums) -> [[f64; 3]; 3] {
    let axis = [centre.x, centre.y, centre.z];
    let mut second = [[0.0f64; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            second[row][column] = sums.second[row][column] - total * axis[row] * axis[column];
        }
    }
    let trace = second[0][0] + second[1][1] + second[2][2];
    let mut tensor = [[0.0f64; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            tensor[row][column] = if row == column {
                trace - second[row][column]
            } else {
                -second[row][column]
            };
        }
    }
    tensor
}

fn tetra_moments(body: &Body) -> Result<(f64, Sums), KernelError> {
    // Non-analytic moments carry the tessellation's chord error.
    let triangles = tessellate(body, body.tolerance)?;
    // An open mesh does not enclose a region.
    if !is_closed(&triangles) {
        return Err(KernelError::unsupported(
            Capability::MassProperties,
            "a centroid and an inertia tensor are measured on a closed body; this one's mesh leaves edges \
             open, so the sum would be over a boundary that does not exist"
                .to_owned(),
        ));
    }
    let mut total = 0.0;
    let mut moments = Sums::default();
    for triangle in &triangles {
        // From the origin, so a point and its position vector are the same three numbers.
        let of = |point: Point3| Vector3::new(point.x, point.y, point.z);
        let a = of(triangle.a);
        let b = of(triangle.b);
        let c = of(triangle.c);
        let volume = a.dot(b.cross(c)) / 6.0;
        total += volume;
        // A tetrahedron whose four vertices are the origin, a, b and c: its centroid is a quarter
        // of the sum, and its second moment about the origin is `V/20` times the sum of the outer
        // products of the four vertices — the origin contributing nothing.
        let corners = [[a.x, a.y, a.z], [b.x, b.y, b.z], [c.x, c.y, c.z]];
        let sum = [a.x + b.x + c.x, a.y + b.y + c.y, a.z + b.z + c.z];
        for (moment, along) in moments.first.iter_mut().zip(sum) {
            *moment += volume * along / 4.0;
        }
        for row in 0..3 {
            for column in 0..3 {
                let mut outer = sum[row] * sum[column];
                for corner in corners {
                    outer += corner[row] * corner[column];
                }
                moments.second[row][column] += volume * outer / 20.0;
            }
        }
    }
    Ok((total, moments))
}

#[derive(Default)]
struct Sums {
    first: [f64; 3],
    second: [[f64; 3]; 3],
}

/// Total surface area of the body.
pub fn area(body: &Body) -> f64 {
    try_area(body).unwrap_or_else(|e| panic!("area failed on kernel body: {e}"))
}

/// Measure the bounded surface area of a single face when its surface and trims are inside the
/// integrator's domain, returning `None` otherwise.
pub fn face_area(body: &Body, face: &Face) -> Option<f64> {
    let surface = body.surface(face.surface)?;
    try_face_area(body, face, surface).ok()
}

/// Measure the bounded arc length of a single edge over its curve parameter interval `[0, 1]`.
pub fn edge_length(body: &Body, edge: &cadio_model::Edge) -> f64 {
    match body.curve(edge.curve) {
        Some(CurveDef::Line { length, .. }) => *length,
        Some(CurveDef::Circle { radius, span, .. }) => radius * span.abs(),
        Some(CurveDef::Nurbs(nurbs)) => {
            let end = nurbs.knots.len().saturating_sub(nurbs.degree);
            let domain_knots = &nurbs.knots[nurbs.degree.min(end)..end];
            let linear = nurbs.degree == 1 && nurbs.is_polynomial();
            let mut total = 0.0;
            for span in domain_knots.windows(2) {
                let (u0, u1) = (span[0], span[1]);
                if u1 <= u0 {
                    continue;
                }
                let p0 = nurbs.point_at(u0);
                let p1 = nurbs.point_at(u1);
                total += if linear {
                    p0.distance(p1)
                } else {
                    adaptive_arc_length(&|u| nurbs.point_at(u), u0, u1, p0, p1, 0)
                };
            }
            total
        }
        Some(curve) => {
            let p0 = curve.point_at(0.0);
            let p1 = curve.point_at(1.0);
            adaptive_arc_length(&|t| curve.point_at(t), 0.0, 1.0, p0, p1, 0)
        }
        None => {
            let start = body
                .vertex(edge.vertices[0])
                .map(|v| v.point)
                .unwrap_or(Point3::new(0.0, 0.0, 0.0));
            let end = body
                .vertex(edge.vertices[1])
                .map(|v| v.point)
                .unwrap_or(start);
            start.distance(end)
        }
    }
}

fn adaptive_arc_length(
    eval: &impl Fn(f64) -> Point3,
    t0: f64,
    t1: f64,
    p0: Point3,
    p1: Point3,
    depth: u8,
) -> f64 {
    let tm = 0.5 * (t0 + t1);
    let pm = eval(tm);
    let coarse = p0.distance(p1);
    let fine = p0.distance(pm) + pm.distance(p1);
    let tol = 1e-7 * (1.0 + fine);
    if depth >= 10 || (depth >= 2 && (fine - coarse).abs() <= tol) {
        fine
    } else {
        adaptive_arc_length(eval, t0, tm, p0, pm, depth + 1)
            + adaptive_arc_length(eval, tm, t1, pm, p1, depth + 1)
    }
}

/// Compute the axis-aligned bounding box `[min, max]` of a single edge over its bounded curve.
pub fn edge_bbox(body: &Body, edge: &cadio_model::Edge) -> [[f64; 3]; 2] {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    extend_edge_bbox(&mut min, &mut max, body, edge);
    finalize_bbox(min, max)
}

/// Compute the axis-aligned bounding box `[min, max]` of a face from its bounding curves
/// and the interior extrema of a circularly trimmed sphere.
pub fn face_bbox(body: &Body, face: &Face) -> [[f64; 3]; 2] {
    if let Some(cap) = crate::classify::Cap::of(body, face) {
        return cap.bounds();
    }
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for lp in &face.loops {
        for coedge in &lp.coedges {
            if let Some(edge) = body.edge(coedge.edge) {
                extend_edge_bbox(&mut min, &mut max, body, edge);
            }
        }
    }
    finalize_bbox(min, max)
}

fn extend_edge_bbox(min: &mut [f64; 3], max: &mut [f64; 3], body: &Body, edge: &cadio_model::Edge) {
    for vid in edge.vertices {
        if let Some(v) = body.vertex(vid) {
            extend_bbox_point(min, max, v.point);
        }
    }
    match body.curve(edge.curve) {
        None | Some(CurveDef::Line { .. }) => {}
        Some(CurveDef::Nurbs(nurbs)) => {
            let end = nurbs.knots.len().saturating_sub(nurbs.degree);
            let domain_knots = &nurbs.knots[nurbs.degree.min(end)..end];
            let linear = nurbs.degree == 1 && nurbs.is_polynomial();
            for span in domain_knots.windows(2) {
                let (u0, u1) = (span[0], span[1]);
                if u1 <= u0 {
                    continue;
                }
                extend_bbox_point(min, max, nurbs.point_at(u0));
                extend_bbox_point(min, max, nurbs.point_at(u1));
                if !linear {
                    const SPAN_SAMPLES: usize = 16;
                    for step in 1..SPAN_SAMPLES {
                        let u = u0 + (u1 - u0) * (step as f64 / SPAN_SAMPLES as f64);
                        extend_bbox_point(min, max, nurbs.point_at(u));
                    }
                }
            }
        }
        Some(curve) => {
            const SAMPLES: usize = 32;
            for step in 0..=SAMPLES {
                let t = step as f64 / SAMPLES as f64;
                extend_bbox_point(min, max, curve.point_at(t));
            }
        }
    }
}

fn extend_bbox_point(min: &mut [f64; 3], max: &mut [f64; 3], p: Point3) {
    let coords = [p.x, p.y, p.z];
    for i in 0..3 {
        if coords[i] < min[i] {
            min[i] = coords[i];
        }
        if coords[i] > max[i] {
            max[i] = coords[i];
        }
    }
}

fn finalize_bbox(min: [f64; 3], max: [f64; 3]) -> [[f64; 3]; 2] {
    if min[0].is_finite() {
        [min, max]
    } else {
        [[0.0; 3], [0.0; 3]]
    }
}

/// Measure area on an arbitrary body, including imported surfaces outside the integrator's domain.
pub fn try_area(body: &Body) -> Result<f64, KernelError> {
    refuse_unanswerable_face(body)?;
    let mut total = 0.0;
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(surface) = body.surface(face.surface) else {
                continue;
            };
            total += try_face_area(body, face, surface)?;
        }
    }
    Ok(total)
}

/// Gauss–Bonnet for a spherical patch bounded by circular arcs. Each arc
/// contributes its signed sweep times the height of its plane on the unit
/// sphere. Corners alone lose small circles and antipodal endpoints.
fn spherical_arc_terms(
    body: &Body,
    face: &Face,
    centre: Point3,
    radius: f64,
) -> Option<(f64, f64)> {
    use std::f64::consts::TAU;
    let [ring] = face.loops.as_slice() else {
        return None;
    };
    let arc = |c: &cadio_model::Coedge| {
        let edge = body.edge(c.edge)?;
        let CurveDef::Circle {
            centre: origin,
            normal,
            span,
            ..
        } = *body.curve(edge.curve)?
        else {
            return None;
        };
        let reversed = c.sense == Sense::Reversed;
        let point = body.vertex(edge.vertices[usize::from(reversed)])?.point;
        let sweep = span * c.sense.sign() * body.edge_curve_sense(edge).sign();
        Some((point, origin, normal * sweep.signum(), sweep.abs()))
    };
    let (_, mut last_origin, mut last_axis, _) = arc(ring.coedges.last()?)?;
    let mut turning = 0.;
    for c in &ring.coedges {
        let (point, origin, axis, angle) = arc(c)?;
        let before = last_axis.cross(point - last_origin).normalized()?;
        let after = axis.cross(point - origin).normalized()?;
        let outward = (point - centre).normalized()?;
        turning += outward.dot(before.cross(after)).atan2(before.dot(after));
        turning += angle * (origin - centre).dot(axis) / radius;
        last_axis = axis;
        last_origin = origin;
    }
    let direction = if face.sense == Sense::Forward {
        1.
    } else {
        -1.
    };
    let area = radius * radius * (TAU - direction * turning).rem_euclid(2. * TAU);
    let integral = loop_vector_area(body, ring) * direction;
    Some((
        area,
        (Vector3::from(centre).dot(integral) + radius * area) / 3.,
    ))
}

/// `(1/3) * surface integral of x . n dA` for one face.
fn volume_term(body: &Body, face: &Face, surface: &SurfaceDef) -> Result<f64, KernelError> {
    Ok(match surface {
        SurfaceDef::Plane { normal, .. } => {
            let Some(point) = any_boundary_point(body, face) else {
                return Ok(0.0);
            };
            (normal.dot(Vector3::from(point)) * surface_area(body, face, surface)?) / 3.0
        }
        SurfaceDef::Sphere { radius, .. } if face.is_pure_seam_loop() => {
            4. * std::f64::consts::PI * radius.powi(3) / 3.
        }
        // A belt between two rims is not a cap: on a sphere `x · n = R + centre · n` and a belt's
        // area is `2 π R h`. The sense is the caller's: `volume` already turns a face round by it,
        // and taking it in here as well would count it twice.
        SurfaceDef::Sphere { centre, radius }
            if face.loops.len() > 1
                || sphere_belt_terms(body, face, *centre, *radius).is_some() =>
        {
            if let Some((_, term)) = sphere_belt_terms(body, face, *centre, *radius) {
                term
            } else if let Some((_, term)) = sphere_trimmed_integrals(body, face, *centre, *radius) {
                term
            } else {
                (2.0 / 3.0)
                    * std::f64::consts::PI
                    * radius
                    * radius
                    * rim_span(body, face).unwrap_or(0.0)
            }
        }
        // The face sense is applied by the caller. Compute forward flux
        // using the actual arcs before trying general Stokes' boundary quadrature or
        // a great-circle polygon.
        SurfaceDef::Sphere { centre, radius } => {
            if let Some((_, term)) = spherical_arc_terms(body, face, *centre, *radius) {
                return Ok(term);
            }
            if let Some((_, term)) = sphere_trimmed_integrals(body, face, *centre, *radius) {
                return Ok(term);
            }
            let corners = corner_points(body, face);
            let Some(area) = crate::sphere::patch_area(*centre, *radius, &corners) else {
                return Ok(0.0);
            };
            let Some(integral) = crate::sphere::patch_normal_integral(*centre, *radius, &corners)
            else {
                return Ok(0.0);
            };
            let mid = corners
                .iter()
                .filter_map(|point| (*point - *centre).normalized())
                .fold(Vector3::ZERO, |sum, unit| sum + unit);
            let integral = if mid.length() > 1e-12 && integral.dot(mid) < 0.0 {
                integral * -1.0
            } else {
                integral
            };
            (Vector3::from(*centre).dot(integral) + *radius * area) / 3.0
        }
        // A free-form patch: no closed form, so the divergence integral is taken by
        // quadrature over the patch's own parameters. This is stated in the capability
        // closure as "converges", not as "exact".
        SurfaceDef::Nurbs(surface) => {
            match patch_region(body, face, surface) {
                Region::Full => nurbs_volume_term(surface, Vector3::ZERO),
                Region::Polar(rim) => {
                    // Integrate near the pole. Only the boundary flux translates,
                    // so distance from the origin cannot amplify quadrature error.
                    let (u, v) = rim.uv(rim.angles[0], rim.pole);
                    let origin = Vector3::from(crate::nurbs::evaluate(surface, u, v).0);
                    let sign = if rim.forward { 1. } else { -1. };
                    nurbs_volume_term(surface, origin)
                        + sign * origin.dot(vector_area(body, face)) / 3.
                }
                Region::Trimmed => trimmed_terms(body, face, surface)
                    .map(|(_, term)| term)
                    .unwrap_or(0.0),
            }
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let (area, normal) = cylinder_integrals(body, face, *origin, *axis, *radius);
            (radius * area + Vector3::from(*origin).dot(normal)) / 3.0
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let (_, normal) = ruled::cone_integrals(body, face, *apex, *axis, *slope)?;
            Vector3::from(*apex).dot(normal) / 3.0
        }
        SurfaceDef::Extrusion { direction, .. } => {
            ruled::linear(body, face, surface, *direction)
                .ok_or_else(ruled::unresolved)?
                .1
        }
        // A torus: exact closed-form over rectangular patches (including whole rings and
        // periodic bands), or Green's-theorem 16-point Gauss-Legendre boundary integration over
        // trimmed/hole `(u, v)` loops.
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => torus_integrals(body, face, *centre, *axis, *major_radius, *minor_radius).1,
        // A surface of revolution has no closed form in the generator's own parameter: its term is
        // the same divergence integral over the same box.
        SurfaceDef::Revolution { .. } => parameter_integrals(surface, face).1 * (1.0 / 3.0),
        SurfaceDef::Offset { .. } => offset_integrals(body, face, surface).1,
    })
}

pub(crate) fn try_face_area(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
) -> Result<f64, KernelError> {
    if let Some((area, _)) = regular::terms(body, face, surface)? {
        return Ok(area);
    }
    surface_area(body, face, surface)
}

fn surface_area(body: &Body, face: &Face, surface: &SurfaceDef) -> Result<f64, KernelError> {
    Ok(match surface {
        SurfaceDef::Extrusion { direction, .. } => {
            ruled::linear(body, face, surface, *direction)
                .ok_or_else(ruled::unresolved)?
                .0
        }
        SurfaceDef::Plane { normal, .. } => {
            // The first loop bounds the face; every loop after it is a hole, so
            // its area is subtracted rather than added. Each loop is integrated over
            // its curves — lines and arcs both — so a rounded boundary is exact.
            let mut area = 0.0;
            for (index, loop_) in face.loops.iter().enumerate() {
                let bounded = loop_vector_area(body, loop_).dot(*normal).abs();
                // A face that states its holes is read by its statement; one written before the flag existed is
                // read by the old convention, "the first loop bounds it and the rest are holes", until the
                // builder that made it has been migrated.
                let hole = if face.states_holes() {
                    loop_.internal
                } else {
                    index > 0
                };
                if hole {
                    area -= bounded;
                } else {
                    area += bounded;
                }
            }
            area
        }
        SurfaceDef::Nurbs(surface) => {
            if !matches!(patch_region(body, face, surface), Region::Trimmed) {
                nurbs_area(surface)
            } else {
                trimmed_terms(body, face, surface)
                    .map(|(area, _)| area)
                    .unwrap_or(0.0)
            }
        }
        SurfaceDef::Sphere { radius, .. } if face.is_pure_seam_loop() => {
            4. * std::f64::consts::PI * radius.powi(2)
        }
        // Use the same boundary classification as the volume integral.
        SurfaceDef::Sphere { centre, radius } => {
            if let Some((belt_area, _)) = sphere_belt_terms(body, face, *centre, *radius) {
                return Ok(belt_area);
            }
            if let Some((area, _)) = spherical_arc_terms(body, face, *centre, *radius) {
                return Ok(area);
            }
            if let Some((area, _)) = sphere_trimmed_integrals(body, face, *centre, *radius) {
                return Ok(area);
            }
            let corners = corner_points(body, face);
            crate::sphere::patch_area(*centre, *radius, &corners).unwrap_or(0.0)
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => cylinder_integrals(body, face, *origin, *axis, *radius).0,
        SurfaceDef::Cone { apex, axis, slope } => {
            ruled::cone_integrals(body, face, *apex, *axis, *slope)?.0
        }
        // A torus's area: exact closed-form over rectangular patches, or Green's-theorem
        // 16-point Gauss-Legendre boundary integration over trimmed/hole `(u, v)` loops.
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => torus_integrals(body, face, *centre, *axis, *major_radius, *minor_radius).0,
        SurfaceDef::Revolution { .. } => parameter_integrals(surface, face).0,
        SurfaceDef::Offset { .. } => offset_integrals(body, face, surface).0,
    })
}

/// How many steps each parameter of a closed-parameter face is integrated in.
///
/// The integrand is analytic, so this is far past what a smooth surface needs: the test that asks
/// for a trimmed torus's area measures the residual, and it is the chord error of nothing.
const PARAMETER_STEPS: usize = 128;

/// The area and the divergence integral `∬ p · (∂_u p × ∂_v p) du dv` over the parameter box a face
/// states, by the midpoint rule.
fn offset_integrals(body: &Body, face: &Face, surface: &SurfaceDef) -> (f64, f64) {
    if face.loops.is_empty() {
        let (area, term) = parameter_integrals(surface, face);
        return (area, term * (1.0 / 3.0));
    }
    let Ok(triangles) =
        crate::tessellate::offset_mesh(body, face, surface, Sense::Forward, body.tolerance)
    else {
        let (area, term) = parameter_integrals(surface, face);
        return (area, term * (1.0 / 3.0));
    };
    let mut area = 0.0;
    let mut term = 0.0;
    for triangle in triangles {
        let cross = (triangle.b - triangle.a).cross(triangle.c - triangle.a);
        let doubled = cross.length();
        if doubled <= 0.0 {
            continue;
        }
        area += doubled / 2.0;
        let sum = Vector3::from(triangle.a) + Vector3::from(triangle.b) + Vector3::from(triangle.c);
        term += cross.dot(sum) / 18.0;
    }
    (area, term)
}

fn parameter_integrals(surface: &SurfaceDef, face: &Face) -> (f64, f64) {
    use crate::surface_eval::SurfaceEval;
    let domain = crate::tessellate::stated_domain(surface, face);
    let width_u = (domain.u1 - domain.u0) / PARAMETER_STEPS as f64;
    let width_v = (domain.v1 - domain.v0) / PARAMETER_STEPS as f64;
    let cell = width_u * width_v;
    let (mut area, mut term) = (0.0, 0.0);
    for i in 0..PARAMETER_STEPS {
        let u = domain.u0 + (i as f64 + 0.5) * width_u;
        for j in 0..PARAMETER_STEPS {
            let v = domain.v0 + (j as f64 + 0.5) * width_v;
            let sample = surface.eval(u, v);
            let cross = sample.du.cross(sample.dv);
            area += cross.length() * cell;
            term += Vector3::from(sample.point).dot(cross) * cell;
        }
    }
    (area, term)
}

/// Integrate each smooth span independently, including nonuniform and repeated knots.
fn spline_samples(
    curve: &cadio_model::NurbsCurve,
) -> impl DoubleEndedIterator<Item = (Vector3, Vector3, f64)> + '_ {
    crate::nurbs::integration_intervals(curve).flat_map(move |(span, start, half)| {
        GAUSS16.into_iter().map(move |(node, weight)| {
            let t = start + (1. + node) * half;
            let (point, tangent) = crate::nurbs::position_and_derivative(curve, span, t);
            (point, tangent, weight * half)
        })
    })
}

/// The vector area one loop bounds: `½∮ r × dr`, summed over its curves.
///
/// Basis-free and exact for both segment kinds, so a face's area is right whether it
/// is a horizontal cap, a vertical wall of a box, or a rounded boundary with arcs in
/// it. A reversed coedge integrates the other way round, so a clockwise loop's vector
/// area points against the face normal.
pub fn loop_vector_area(body: &Body, loop_: &cadio_model::Loop) -> Vector3 {
    let mut total = Vector3::new(0.0, 0.0, 0.0);
    for coedge in &loop_.coedges {
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        let Some(curve) = body.curve(edge.curve) else {
            continue;
        };
        total = total + curve_vector_area(body, edge, curve) * coedge.sense.sign();
    }
    total
}

/// `½∫ r × dr` for one curve.
fn curve_vector_area(body: &Body, edge: &cadio_model::Edge, curve: &CurveDef) -> Vector3 {
    // The chord already follows the edge. Only curve integrals and angular
    // spans need the stored curve's direction relative to that edge.
    let sense = body.edge_curve_sense(edge).sign();
    let chord = || {
        let [a, b] = edge.vertices.map(|id| body.vertex(id));
        match (a, b) {
            (Some(a), Some(b)) => b.point - a.point,
            _ => Vector3::ZERO,
        }
    };
    match *curve {
        CurveDef::Nurbs(ref spline) => {
            let mut total = Vector3::ZERO;
            for (point, tangent, weight) in spline_samples(spline) {
                total = total + point.cross(tangent) * (weight * 0.5);
            }
            total * sense
        }
        CurveDef::CylinderSeam { .. } => {
            let mut total = Vector3::ZERO;
            let mut previous = curve.point_at(0.0);
            for index in 1..=256 {
                let point = curve.point_at(index as f64 / 256.);
                total = total + Vector3::from(previous).cross(point - previous) * 0.5;
                previous = point;
            }
            total * sense
        }
        CurveDef::Line {
            origin,
            direction,
            length,
        } => Vector3::from(origin).cross(direction * length) * (0.5 * sense),
        CurveDef::Circle {
            centre,
            radius,
            span,
            normal,
            ..
        } => {
            // ½ ∫ (c + R) × (R' dθ) = ½ [ c × (R₁ − R₀) + r² θ n ]
            let centre = Vector3::from(centre);
            let n = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            (centre.cross(chord()) + n * (radius * radius * span * sense)) * 0.5
        }
        CurveDef::Ellipse {
            centre,
            normal,
            major,
            minor,
            span,
            ..
        } => {
            // ½ ∫ (c + a cos t u + b sin t v) × d(...) = ½ [ c × (r₁ − r₀) + a b Δt n ]
            let centre = Vector3::from(centre);
            let n = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            (centre.cross(chord()) + n * (major * minor * span * sense)) * 0.5
        }
    }
}

/// The vector area of a face is ½ ∮ p × dp (Stokes' theorem).
fn vector_area(body: &Body, face: &Face) -> Vector3 {
    face.loops
        .iter()
        .map(|ring| loop_vector_area(body, ring))
        .fold(Vector3::ZERO, |a, b| a + b)
}

fn has_fitted_trim(body: &Body, face: &Face) -> bool {
    face.loops
        .iter()
        .flat_map(|ring| &ring.coedges)
        .any(|coedge| {
            body.edge(coedge.edge)
                .and_then(|edge| body.curve(edge.curve))
                .is_some_and(|c| matches!(c, CurveDef::CylinderSeam { .. } | CurveDef::Nurbs(_)))
        })
}

/// Cylinders with spline or quartic trims use quadrature in the cylinder's parameters.
fn cylinder_integrals(
    body: &Body,
    face: &Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
) -> (f64, Vector3) {
    if has_fitted_trim(body, face) {
        return cylinder_patch(body, face, origin, axis, radius).unwrap_or((0.0, Vector3::ZERO));
    }
    cylinder_rim_integrals(body, face, origin, axis, radius)
}

/// In cylindrical coordinates (θ,z), forward area is r dθ dz, or −r ∮ z dθ.
/// A generator contributes no angle. A planar section projects to a circle about
/// the axis, so its angle advances uniformly and its height varies sinusoidally.
fn cylinder_rim_integrals(
    body: &Body,
    face: &Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
) -> (f64, Vector3) {
    let mut area = 0.0;
    let mut normal = Vector3::ZERO;
    let mut winding = 0;
    let mut add = |angle: f64, height: f64, vector: Vector3| {
        // A periodic band's two complete rims can be traversed alike, whether stored
        // as two loops or joined by a seam. Orient complete rims in opposition.
        let turns = (angle / std::f64::consts::TAU).round() as i32;
        let direction = if winding * turns > 0 { -1 } else { 1 };
        winding += direction * turns;
        area -= f64::from(direction) * radius * height;
        normal = normal + vector * f64::from(direction);
    };
    for ring in &face.loops {
        let boundary = |c: &cadio_model::Coedge| {
            let edge = body.edge(c.edge)?;
            Some((edge, body.curve(edge.curve)?))
        };
        // Start at a generator so a complete rim split into multiple arcs stays together.
        let generator = ring
            .coedges
            .iter()
            .position(|c| matches!(boundary(c), Some((_, CurveDef::Line { .. }))));
        let start = generator.unwrap_or(0);
        let (mut angle, mut height, mut vector) = (0., 0., Vector3::ZERO);
        let (mut first, mut last) = (None, None);
        for c in ring.coedges[start..].iter().chain(&ring.coedges[..start]) {
            let Some((edge, curve)) = boundary(c) else {
                continue;
            };
            let sign = c.sense.sign();
            let edge_vector = curve_vector_area(body, edge, curve) * sign;
            match curve {
                CurveDef::Circle {
                    centre,
                    normal,
                    span,
                    ..
                }
                | CurveDef::Ellipse {
                    centre,
                    normal,
                    span,
                    ..
                } => {
                    let i = usize::from(c.sense == Sense::Reversed);
                    first.get_or_insert(edge.vertices[i]);
                    last = Some(edge.vertices[1 - i]);
                    let turn =
                        sign * body.edge_curve_sense(edge).sign() * normal.dot(axis).signum();
                    angle += turn * span;
                    // The oscillating part of the height integrates to its midpoint
                    // value times 2 sin(span/2); the constant is the centre's height.
                    height += turn
                        * ((*centre - origin).dot(axis) * span
                            + (curve.point_at(0.5) - *centre).dot(axis)
                                * (2. * (span * 0.5).sin()));
                    vector = vector + edge_vector;
                }
                _ => {
                    add(if first == last { angle } else { 0. }, height, vector);
                    add(0., 0., edge_vector);
                    (angle, height, vector) = (0., 0., Vector3::ZERO);
                    (first, last) = (None, None);
                }
            }
        }
        add(
            if generator.is_none() || first == last {
                angle
            } else {
                0.
            },
            height,
            vector,
        );
    }
    (area.abs(), normal * area.signum())
}

/// One loop's corner points, in traversal order.
///
/// The coedge's sense decides which vertex it starts at: taking the edge's first
/// vertex regardless would put a reversed coedge's corner in the wrong place and
/// quietly fold the boundary.
fn corner_points(body: &Body, face: &Face) -> Vec<Point3> {
    let mut points = Vec::new();
    if let Some(loop_) = face.outer_loop() {
        points.extend(loop_corners(body, loop_));
    }
    // A face bounded by one **closed** edge has one vertex where its boundary has a whole ring: the corners
    // of such a face are the ring's own samples, the same ones the mesher draws. Without this a hemisphere
    // drawn as one circular loop had two corners, its spherical term came back `None`, and a ball of two
    // hemispheres weighed nothing.
    if points.len() < 3
        && let Some(ring) = crate::tessellate::rings_of(body, face, body.tolerance).first()
    {
        points = ring.clone();
    }
    points
}

fn loop_corners(body: &Body, loop_: &cadio_model::Loop) -> Vec<Point3> {
    let mut points = Vec::new();
    {
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let start = match coedge.sense {
                Sense::Forward => edge.vertices[0],
                Sense::Reversed => edge.vertices[1],
            };
            let Some(vertex) = body.vertex(start) else {
                continue;
            };
            points.push(vertex.point);
        }
    }
    points
}

fn any_boundary_point(body: &Body, face: &Face) -> Option<Point3> {
    corner_points(body, face).into_iter().next()
}

/// Eight-point Gauss-Legendre nodes and weights on `[-1, 1]`.
const GAUSS: [(f64, f64); 8] = [
    (-0.960_289_856_497_536_3, 0.101_228_536_290_376_3),
    (-0.796_666_477_413_626_7, 0.222_381_034_453_374_5),
    (-0.525_532_409_916_329, 0.313_706_645_877_887_3),
    (-0.183_434_642_495_649_8, 0.362_683_783_378_362_03),
    (0.183_434_642_495_649_8, 0.362_683_783_378_362_03),
    (0.525_532_409_916_329, 0.313_706_645_877_887_3),
    (0.796_666_477_413_626_7, 0.222_381_034_453_374_5),
    (0.960_289_856_497_536_3, 0.101_228_536_290_376_3),
];

/// The area of one free-form patch, by quadrature over its own domain.
///
/// Public because a patch is not a body: a caller checking a surface against an analytic one
/// has no body to measure, and the same number is what the face area uses.
pub fn patch_area(surface: &cadio_model::NurbsSurface) -> f64 {
    nurbs_area(surface)
}

/// Quadrature in one parameter. Bound the weight change along each active
/// row independently so a steep arc does not refine the extrusion axis.
fn patch_samples(
    surface: &cadio_model::NurbsSurface,
    along_u: bool,
    order: usize,
) -> Vec<(f64, f64)> {
    let (knots, degree, across) = if along_u {
        (&surface.knots_u, surface.degree_u, surface.weights[0].len())
    } else {
        (&surface.knots_v, surface.degree_v, surface.weights.len())
    };
    // A degree-p patch has polynomial flux degree at most 3p - 1.
    // Each extra coordinate in a moment adds up to p in this parameter.
    // Above the largest rule, use composite quadrature with the same
    // node budget per degree. Subdivision is numerical, not exact.
    let terms = (3 + order) * degree;
    let pieces = terms.div_ceil(2 * GAUSS16.len());
    let mut samples = Vec::new();
    for span in degree..knots.len() - degree - 1 {
        let (start, end) = (knots[span], knots[span + 1]);
        if start == end {
            continue;
        }
        let ratio = (0..across)
            .map(|j| {
                crate::nurbs::weight_ratio((span - degree..=span).map(|i| {
                    if along_u {
                        surface.weights[i][j]
                    } else {
                        surface.weights[j][i]
                    }
                }))
            })
            .fold(1., f64::max);
        let rule: &[_] = if ratio > 1. || terms > 2 * GAUSS.len() {
            &GAUSS16
        } else {
            &GAUSS
        };
        for (a, half) in crate::nurbs::integration_panels(start, end, ratio) {
            let step = half / pieces as f64;
            for i in 0..pieces {
                let left = a + 2. * i as f64 * step;
                samples.extend(
                    rule.iter()
                        .map(|&(node, w)| (left + step * (1. + node), step * w)),
                );
            }
        }
    }
    samples
}

/// Evaluate the patch once per node, with the oriented area vector and quadrature weight.
fn per_span(
    surface: &cadio_model::NurbsSurface,
    order: usize,
    mut visit: impl FnMut(Point3, Vector3, f64),
) {
    let vs = patch_samples(surface, false, order);
    for (u, wu) in patch_samples(surface, true, order) {
        for &(v, wv) in &vs {
            let (point, du, dv) = crate::nurbs::evaluate(surface, u, v);
            visit(point, du.cross(dv), wu * wv);
        }
    }
}

fn nurbs_area(surface: &cadio_model::NurbsSurface) -> f64 {
    let mut area = 0.;
    per_span(surface, 0, |_, normal, w| area += w * normal.length());
    area
}

/// `(1/3) ∫∫ S · (S_u × S_v) du dv` over the patch's own domain.
/// A free-form face's area and its share of the divergence integral, taken over the **trimmed**
/// region.
///
/// The whole-patch quadrature is exact for a face whose loop traces its patch; it is silently wrong
/// for one whose loop covers part of it, which is what a trimmed free-form face is. The region meshed
/// here is the same one the tessellator draws, so the picture and the number cannot disagree.
fn trimmed_terms(
    body: &Body,
    face: &Face,
    surface: &cadio_model::NurbsSurface,
) -> Option<(f64, f64)> {
    if let Some(terms) = polar::terms(body, face, surface) {
        return Some(terms);
    }
    // Pass `face.sense` so `trimmed_patch` (specifically `patch_band`) selects the face's
    // own side of the trim, then undo `face.sense` once because `mass::volume` applies
    // `face.sense` uniformly to every `volume_term` result.
    let triangles =
        crate::tessellate::trimmed_patch(body, face, surface, face.sense, body.tolerance).ok()?;
    let mut area = 0.0;
    let mut term = 0.0;
    for triangle in triangles {
        let cross = (triangle.b - triangle.a).cross(triangle.c - triangle.a);
        let doubled = cross.length();
        if doubled <= 0.0 {
            continue;
        }
        area += doubled / 2.0;
        // The divergence integral over one triangle: `(cross/2) · (a + b + c)/3`, divided by three.
        let sum = Vector3::from(triangle.a) + Vector3::from(triangle.b) + Vector3::from(triangle.c);
        term += cross.dot(sum) / 18.0;
    }
    let sign = match face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    Some((area, sign * term))
}

fn patch_region(body: &Body, face: &Face, surface: &cadio_model::NurbsSurface) -> Region {
    let rings = crate::tessellate::rings_of(body, face, body.tolerance);
    crate::nurbs::region(
        face,
        surface,
        &rings,
        body.tolerance.linear().max(face.tolerance.linear()),
    )
}

fn nurbs_volume_term(surface: &cadio_model::NurbsSurface, origin: Vector3) -> f64 {
    let mut total = 0.;
    per_span(surface, 0, |point, normal, w| {
        total += w * (Vector3::from(point) - origin).dot(normal);
    });
    total / 3.
}

/// Exact `(area, forward_volume_term)` for a spherical belt bounded by two parallel circular rims
/// (either two separate loops or a single seam-split loop).
fn sphere_belt_terms(body: &Body, face: &Face, centre: Point3, radius: f64) -> Option<(f64, f64)> {
    let mut edge_counts: std::collections::BTreeMap<u64, usize> = std::collections::BTreeMap::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            *edge_counts.entry(coedge.edge.value()).or_insert(0) += 1;
        }
    }
    // Each trimming circle can be partitioned at any number of seams
    // on the neighboring supports. Count complete turns, not edge records.
    let mut rims: Vec<(Point3, Vector3, f64)> = Vec::new();
    let linear = body.tolerance.linear().max(face.tolerance.linear());
    for coedge in face.loops.iter().flat_map(|ring| &ring.coedges) {
        if edge_counts.get(&coedge.edge.value()).copied()? > 1 {
            continue;
        }
        let edge = body.edge(coedge.edge)?;
        let CurveDef::Circle {
            centre: c,
            normal,
            span,
            ..
        } = body.curve(edge.curve)?
        else {
            return None;
        };
        let axis = normal.normalized()?;
        let turn = span * coedge.sense.sign() * body.edge_curve_sense(edge).sign();
        if let Some((_, n, total)) = rims.iter_mut().find(|(at, _, _)| at.distance(*c) <= linear) {
            if n.dot(axis).abs() < 1. - 1e-6 {
                return None;
            }
            *total += turn * n.dot(axis).signum();
        } else {
            rims.push((*c, axis, turn));
        }
    }
    let [(c1, n1, _), (c2, n2, _)] = *rims.as_slice() else {
        return None;
    };
    if rims
        .iter()
        .any(|(_, _, t)| (t.abs() - std::f64::consts::TAU).abs() > 1e-6)
    {
        return None;
    }
    if n1.dot(n2).abs() < 1.0 - 1e-6 {
        return None;
    }
    let delta = Vector3::from(c2) - Vector3::from(c1);
    let axis = delta.normalized()?;
    let h = delta.dot(axis).abs();
    let z1 = (Vector3::from(c1) - Vector3::from(centre)).dot(axis);
    let z2 = (Vector3::from(c2) - Vector3::from(centre)).dot(axis);
    let belt_area = 2.0 * std::f64::consts::PI * radius * h;
    let term = (Vector3::from(centre).dot(axis) * std::f64::consts::PI * (z2 * z2 - z1 * z1)
        + radius * belt_area)
        / 3.0;
    Some((belt_area, term))
}

/// How far apart a face's two rims stand, from their own middles: the `h` a belt's closed form needs.
fn rim_span(body: &Body, face: &Face) -> Option<f64> {
    let middle_of = |loop_: &cadio_model::Loop| -> Option<Vector3> {
        let corners: Vec<Vector3> = loop_
            .coedges
            .iter()
            .filter_map(|coedge| body.edge(coedge.edge))
            .filter_map(|edge| {
                body.vertices
                    .iter()
                    .find(|vertex| vertex.id == edge.vertices[0])
            })
            .map(|vertex| Vector3::from(vertex.point))
            .collect();
        (!corners.is_empty()).then(|| {
            let count = corners.len() as f64;
            corners
                .into_iter()
                .fold(Vector3::new(0.0, 0.0, 0.0), |sum, one| sum + one)
                * (1.0 / count)
        })
    };
    let middles: Vec<Vector3> = face.loops.iter().filter_map(middle_of).collect();
    (middles.len() == 2).then(|| (middles[1] - middles[0]).length())
}

#[cfg(test)]
mod tests {
    use super::{edge_bbox, edge_length};
    use cadio_model::{
        Body, BodyKind, CurveDef, CurveRef, Edge, EntityId, NurbsCurve, Point3, Tolerance, Vertex,
    };

    #[test]
    fn second_moment_of_a_trapezoid_is_independent_of_parameter_speed() {
        for degree in [5, 16, 32] {
            // x = 0.01u + 0.99u^p. The plane at z = 1 spans 0 <= y <= 1 + x.
            let patch = cadio_model::NurbsSurface {
                degree_u: degree,
                degree_v: 1,
                control: (0..=degree)
                    .map(|i| {
                        let x = if i == degree {
                            1.
                        } else {
                            0.01 * i as f64 / degree as f64
                        };
                        vec![Point3::new(x, 0., 1.), Point3::new(x, 1. + x, 1.)]
                    })
                    .collect(),
                weights: vec![vec![1.; 2]; degree + 1],
                knots_u: [vec![0.; degree + 1], vec![1.; degree + 1]].concat(),
                knots_v: vec![0., 0., 1., 1.],
            };
            let mut xx = 0.;
            super::per_span(&patch, 2, |p, n, w| xx += w * n.z * p.x * p.x);
            // Integral from 0 to 1 of x^2 (1+x) dx.
            assert!((xx - 7. / 12.).abs() < 1e-13, "degree {degree}: {xx}");
        }
    }

    #[test]
    fn nonuniform_knot_nurbs_edge_length_and_bbox_visit_every_knot_span() {
        let nurbs = NurbsCurve::new(
            1,
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.5, 10.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(2.0, 0.0, 0.0),
            ],
            vec![1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.001, 0.002, 1.0, 1.0],
        )
        .expect("valid nonuniform degree-1 NURBS");

        let v0 = EntityId::new(2);
        let v1 = EntityId::new(3);
        let edge = Edge {
            id: EntityId::new(4),
            curve: CurveRef(0),
            vertices: [v0, v1],
            tolerance: Tolerance::default(),
        };
        let body = Body {
            id: EntityId::new(1),
            kind: BodyKind::default(),
            sweep: None,
            shells: Vec::new(),
            edges: vec![edge.clone()],
            vertices: vec![
                Vertex {
                    id: v0,
                    point: Point3::new(0.0, 0.0, 0.0),
                    tolerance: Tolerance::default(),
                },
                Vertex {
                    id: v1,
                    point: Point3::new(2.0, 0.0, 0.0),
                    tolerance: Tolerance::default(),
                },
            ],
            surfaces: Vec::new(),
            curves: vec![CurveDef::Nurbs(nurbs)],
            tolerance: Tolerance::default(),
        };

        let expected_len = 2.0 * (0.25_f64 + 100.0).sqrt() + 1.0;
        let len = edge_length(&body, &edge);
        assert!(
            (len - expected_len).abs() < 1e-6,
            "expected nonuniform NURBS length {expected_len}, got {len}"
        );

        let bbox = edge_bbox(&body, &edge);
        assert!((bbox[0][0] - 0.0).abs() < 1e-9);
        assert!((bbox[1][0] - 2.0).abs() < 1e-9);
        assert!((bbox[0][1] - 0.0).abs() < 1e-9);
        assert!((bbox[1][1] - 10.0).abs() < 1e-9);
    }
}
