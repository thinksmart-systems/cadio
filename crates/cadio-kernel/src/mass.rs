//! Boundary integrals for volume and area independent of display tolerance.

mod cylinder;
use cylinder::cylinder_patch;
pub use cylinder::patch_area_with_steps;
mod polar;
mod regular;
mod ruled;
mod shells;
pub use shells::try_shell_volumes;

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
                    axis,
                    major_radius,
                    minor_radius,
                    ..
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
                    // A spindle torus crosses its axis and has no single enclosed region.
                    if *major_radius < *minor_radius {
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
    try_volume(body).expect("a body the kernel built has only surfaces the integrator answers for")
}

/// Measure volume on an arbitrary body, including imported surfaces outside the integrator's domain.
pub fn try_volume(body: &Body) -> Result<f64, KernelError> {
    Ok(try_shell_volumes(body)?.sum())
}

/// Where the body's material balances.
///
/// A prism and a ball answer in closed form (`exact`): a circular or elliptical section swept a stated distance is
/// a second moment anyone can write down. Everything else is measured on the body's boundary by the signed
/// tetrahedra one vertex of each triangle makes with the origin, which is exact for planar faces and carries the
/// chord's error on a curved one — stated, and measured in the test that asks.
pub fn centroid(body: &Body) -> Result<Point3, KernelError> {
    Ok(moments(body)?.centroid)
}

/// A body's balance point and its inertia, measured in one pass.
///
/// Both come from the same decomposition, so a caller that wants both — a report, a panel — should
/// ask once: each call walks every face to say whether it is a plane and then triangulates it.
pub fn moments(body: &Body) -> Result<Moments, KernelError> {
    // A prism and a ball are integrated exactly: their second moments are closed forms, and a chord
    // approximation of them would be a measurement that moves with the display tolerance.
    refuse_unanswerable_face(body)?;
    if let Some(moments) = exact::moments(body) {
        return Ok(moments);
    }
    let (total, sums) = tetra_moments(body)?;
    if total.abs() < body.tolerance.resolution.powi(3) {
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
        centroid,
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
    try_area(body).expect("a body the kernel built has only surfaces the integrator answers for")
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
fn volume_term(body: &Body, face: &Face, surface: &SurfaceDef) -> f64 {
    match surface {
        SurfaceDef::Plane { normal, .. } => {
            let Some(point) = any_boundary_point(body, face) else {
                return 0.0;
            };
            (normal.dot(Vector3::from(point)) * surface_area(body, face, surface)) / 3.0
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
            } else {
                (2.0 / 3.0)
                    * std::f64::consts::PI
                    * radius
                    * radius
                    * rim_span(body, face).unwrap_or(0.0)
            }
        }
        // The face sense is applied by the caller. Compute forward flux
        // using the actual arcs before trying a great-circle polygon.
        SurfaceDef::Sphere { centre, radius } => {
            if let Some((_, term)) = spherical_arc_terms(body, face, *centre, *radius) {
                return term;
            }
            let corners = corner_points(body, face);
            let Some(area) = crate::sphere::patch_area(*centre, *radius, &corners) else {
                return 0.0;
            };
            let Some(integral) = crate::sphere::patch_normal_integral(*centre, *radius, &corners)
            else {
                return 0.0;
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
            let (_, normal) = cone_integrals(body, face, *apex, *axis, *slope);
            Vector3::from(*apex).dot(normal) / 3.0
        }
        SurfaceDef::Extrusion { direction, .. } => ruled::linear(body, face, surface, *direction).1,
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
    }
}

pub(crate) fn try_face_area(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
) -> Result<f64, KernelError> {
    if let Some((area, _)) = regular::terms(body, face, surface)? {
        return Ok(area);
    }
    Ok(surface_area(body, face, surface))
}

fn surface_area(body: &Body, face: &Face, surface: &SurfaceDef) -> f64 {
    match surface {
        SurfaceDef::Extrusion { direction, .. } => ruled::linear(body, face, surface, *direction).0,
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
                return belt_area;
            }
            if let Some((area, _)) = spherical_arc_terms(body, face, *centre, *radius) {
                return area;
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
            cone_integrals(body, face, *apex, *axis, *slope).0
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
    }
}

/// Whether a face's parameter box is the whole of a doubly periodic surface.
fn whole_torus(domain: cadio_model::Domain) -> bool {
    let whole = |low: f64, high: f64| (high - low - std::f64::consts::TAU).abs() <= 1e-9;
    whole(domain.u0, domain.u1) && whole(domain.v0, domain.v1)
}

/// Sixteen-point Gauss-Legendre nodes and weights on `[-1, 1]`.
const GAUSS16: [(f64, f64); 16] = [
    (-0.989_400_934_991_649_9, 0.027_152_459_411_754_058),
    (-0.944_575_023_073_232_6, 0.062_253_523_938_647_776),
    (-0.865_631_202_387_831_8, 0.095_158_511_682_492_9),
    (-0.755_404_408_355_003, 0.124_628_971_255_533_95),
    (-0.617_876_244_402_643_8, 0.149_595_988_816_576_82),
    (-0.458_016_777_657_227_37, 0.169_156_519_395_002_56),
    (-0.281_603_550_779_258_9, 0.182_603_415_044_923_6),
    (-0.095_012_509_837_637_44, 0.189_450_610_455_068_47),
    (0.095_012_509_837_637_44, 0.189_450_610_455_068_47),
    (0.281_603_550_779_258_9, 0.182_603_415_044_923_6),
    (0.458_016_777_657_227_37, 0.169_156_519_395_002_56),
    (0.617_876_244_402_643_8, 0.149_595_988_816_576_82),
    (0.755_404_408_355_003, 0.124_628_971_255_533_95),
    (0.865_631_202_387_831_8, 0.095_158_511_682_492_9),
    (0.944_575_023_073_232_6, 0.062_253_523_938_647_776),
    (0.989_400_934_991_649_9, 0.027_152_459_411_754_058),
];

/// Exact area and divergence volume term `(1/3) ∬ p · (p_u × p_v) du dv` for a `SurfaceDef::Torus` face.
fn torus_integrals(
    body: &Body,
    face: &Face,
    centre: Point3,
    axis: Vector3,
    major_radius: f64,
    minor_radius: f64,
) -> (f64, f64) {
    let surface = SurfaceDef::Torus {
        centre,
        axis,
        major_radius,
        minor_radius,
    };
    let domain = crate::tessellate::stated_domain(&surface, face);
    if torus_is_box_patch(body, face, domain) {
        torus_box_integrals(centre, axis, major_radius, minor_radius, domain)
    } else {
        torus_trimmed_integrals(body, face, centre, axis, major_radius, minor_radius)
    }
}

/// Whether a torus face's domain and loops represent an untrimmed rectangular `[u0, u1] × [v0, v1]` patch.
fn torus_is_box_patch(body: &Body, face: &Face, domain: cadio_model::Domain) -> bool {
    if face.loops.is_empty() {
        return true;
    }
    if face.loops.iter().any(|loop_| loop_.internal) {
        return false;
    }
    if whole_torus(domain)
        && face.loops.iter().all(|loop_| {
            loop_.coedges.is_empty()
                || (loop_.coedges.len() == 2
                    && loop_.coedges[0].edge == loop_.coedges[1].edge
                    && loop_.coedges[0].sense != loop_.coedges[1].sense)
        })
    {
        return true;
    }
    // A full turn along one axis, bounded by two circles along the other.
    let full_u = (domain.u1 - domain.u0 - std::f64::consts::TAU).abs() <= 1e-9;
    let full_v = (domain.v1 - domain.v0 - std::f64::consts::TAU).abs() <= 1e-9;
    if (full_u || full_v)
        && face.loops.len() == 2
        && face.loops.iter().all(|loop_| {
            loop_.coedges.len() == 1
                && match &loop_.coedges[0].pcurve {
                    Some(cadio_model::PCurve::Line2 { from, to }) => {
                        (full_u && (from.y - to.y).abs() <= 1e-9)
                            || (full_v && (from.x - to.x).abs() <= 1e-9)
                    }
                    Some(_) => false,
                    None => body
                        .edge(loop_.coedges[0].edge)
                        .and_then(|edge| body.curve(edge.curve))
                        .is_some_and(|curve| {
                            matches!(
                                curve,
                                CurveDef::Circle { span, .. }
                                    if (span.abs() - std::f64::consts::TAU).abs() <= 1e-6
                            )
                        }),
                }
        })
    {
        return true;
    }
    false
}

/// Exact closed-form area and divergence volume term over `[u0, u1] × [v0, v1]` on a torus.
fn torus_box_integrals(
    centre: Point3,
    axis: Vector3,
    major_radius: f64,
    minor_radius: f64,
    domain: cadio_model::Domain,
) -> (f64, f64) {
    let unit_axis = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let (e1, e2) = CurveDef::basis(unit_axis);
    let (u0, u1, v0, v1) = (domain.u0, domain.u1, domain.v0, domain.v1);
    let du = u1 - u0;
    let dv = v1 - v0;
    let sin_v_diff = v1.sin() - v0.sin();
    let area = (du * minor_radius * (major_radius * dv + minor_radius * sin_v_diff)).abs();

    let c_vec = Vector3::from(centre);
    let sc = c_vec.dot(e1) * (u1.sin() - u0.sin()) - c_vec.dot(e2) * (u1.cos() - u0.cos());
    let sin_2v_diff = (2.0 * v1).sin() - (2.0 * v0).sin();
    let cos_v_diff = v1.cos() - v0.cos();
    let cos_2v_diff = (2.0 * v1).cos() - (2.0 * v0).cos();

    let i1 = major_radius * sin_v_diff + 0.5 * minor_radius * (dv + 0.5 * sin_2v_diff);
    let i2 = -major_radius * cos_v_diff - 0.25 * minor_radius * cos_2v_diff;
    let i3 = major_radius * minor_radius * dv
        + (major_radius * major_radius + minor_radius * minor_radius) * sin_v_diff
        + 0.5 * major_radius * minor_radius * (dv + 0.5 * sin_2v_diff);
    let volume_term = (minor_radius / 3.0) * (sc * i1 + c_vec.dot(unit_axis) * du * i2 + du * i3);
    (area, volume_term)
}

/// Green's-theorem 16-point Gauss-Legendre `(u, v)` boundary integration for trimmed/hole torus faces.
fn torus_trimmed_integrals(
    body: &Body,
    face: &Face,
    centre: Point3,
    axis: Vector3,
    major_radius: f64,
    minor_radius: f64,
) -> (f64, f64) {
    use cadio_model::{PCurve, Vector2};

    let unit_axis = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let (e1, e2) = CurveDef::basis(unit_axis);
    let c_vec = Vector3::from(centre);
    let c_e1 = c_vec.dot(e1);
    let c_e2 = c_vec.dot(e2);
    let c_a = c_vec.dot(unit_axis);
    let tau = std::f64::consts::TAU;

    let unwrap = |raw: f64, prev: Option<f64>| -> f64 {
        let Some(p) = prev else {
            return raw;
        };
        raw - ((raw - p) / tau).round() * tau
    };

    let invert_point = |pt: Point3| -> (f64, f64) {
        let offset = pt - centre;
        let along = offset.dot(unit_axis);
        let across = offset - unit_axis * along;
        let radial = across.length();
        let u = if radial <= f64::MIN_POSITIVE {
            0.0
        } else {
            across.dot(e2).atan2(across.dot(e1))
        };
        let v = along.atan2(radial - major_radius);
        (u, v)
    };

    let (mut total_area, mut total_vol) = (0.0, 0.0);
    let (mut periodic_uv_area, mut periodic_area, mut periodic_vol) = (0.0, 0.0, 0.0);

    for loop_ in &face.loops {
        let mut loop_du = 0.0;
        let mut uv_area = 0.0;
        let mut area_loop = 0.0;
        let mut vol_loop = 0.0;
        let mut previous_v = None;

        for coedge in &loop_.coedges {
            let reversed = coedge.sense == Sense::Reversed;
            let dir_sign = if reversed { -1.0 } else { 1.0 };
            let is_line_pcurve = matches!(coedge.pcurve, Some(PCurve::Line2 { .. }));
            let sub_intervals: usize = if is_line_pcurve { 1 } else { 4 };
            let dt = 1.0 / sub_intervals as f64;

            let curve = if coedge.pcurve.is_none() {
                body.edge(coedge.edge)
                    .and_then(|edge| body.curve(edge.curve))
            } else {
                None
            };
            if coedge.pcurve.is_none() && curve.is_none() {
                continue;
            }

            for sub in 0..sub_intervals {
                let t0 = sub as f64 * dt;
                let t1 = (sub + 1) as f64 * dt;
                let half = 0.5 * (t1 - t0);
                let mid = 0.5 * (t0 + t1);

                for &(node, weight) in &GAUSS16 {
                    let t = mid + half * node;
                    let s = if reversed { 1.0 - t } else { t };

                    let (u, v, du_dt) = match &coedge.pcurve {
                        Some(pcurve) => {
                            let pt = pcurve.point_at(s);
                            let du_ds = match pcurve {
                                PCurve::Line2 { from, to } => to.x - from.x,
                                PCurve::Circle2 {
                                    radius,
                                    start,
                                    span,
                                    ..
                                } => -radius * span * (start + span * s).sin(),
                                PCurve::Ellipse2 {
                                    x_axis,
                                    major,
                                    minor,
                                    start,
                                    span,
                                    ..
                                } => {
                                    let y_axis = Vector2::new(-x_axis.y, x_axis.x);
                                    let angle = start + span * s;
                                    (-x_axis.x * major * angle.sin()
                                        + y_axis.x * minor * angle.cos())
                                        * span
                                }
                                PCurve::Nurbs2(nurbs) => {
                                    let eps = 1e-7;
                                    (nurbs.point_at(s + eps).x - nurbs.point_at(s - eps).x)
                                        / (2.0 * eps)
                                }
                            };
                            (pt.x, pt.y, du_ds * dir_sign)
                        }
                        None => {
                            let c = curve.expect("checked above");
                            let pt = c.point_at(s);
                            let (u, v) = invert_point(pt);
                            let eps = 1e-7;
                            let dp_ds = (c.point_at(s + eps) - c.point_at(s - eps)) * (0.5 / eps);
                            let pu = (e2 * u.cos() - e1 * u.sin())
                                * (major_radius + minor_radius * v.cos());
                            let pu_sq = pu.dot(pu);
                            let du_ds = if pu_sq > 1e-24 {
                                dp_ds.dot(pu) / pu_sq
                            } else {
                                0.0
                            };
                            (u, v, du_ds * dir_sign)
                        }
                    };

                    // The Green primitive is linear in v. Adjacent pcurves
                    // can use different periods even on a single trim loop.
                    let v = unwrap(v, previous_v);
                    previous_v = Some(v);
                    let w = weight * half * du_dt;
                    loop_du += w;
                    uv_area += -v * w;

                    let (sin_u, cos_u) = u.sin_cos();
                    let (sin_v, cos_v) = v.sin_cos();
                    let sin_2v = (2.0 * v).sin();
                    let cos_2v = (2.0 * v).cos();

                    let g_area = -minor_radius.abs() * (major_radius * v + minor_radius * sin_v);
                    area_loop += g_area * w;

                    let j1 = major_radius * sin_v + 0.5 * minor_radius * (v + 0.5 * sin_2v);
                    let j2 = -major_radius * cos_v - 0.25 * minor_radius * cos_2v;
                    let j3 = major_radius * minor_radius * v
                        + (major_radius * major_radius + minor_radius * minor_radius) * sin_v
                        + 0.5 * major_radius * minor_radius * (v + 0.5 * sin_2v);
                    let c_dot_rho = c_e1 * cos_u + c_e2 * sin_u;
                    let g_vol = -(minor_radius / 3.0) * (c_dot_rho * j1 + c_a * j2 + j3);
                    vol_loop += g_vol * w;
                }
            }
        }

        if !loop_.internal && loop_du.abs() > 1e-6 {
            periodic_uv_area += uv_area;
            periodic_area += area_loop;
            periodic_vol += vol_loop;
        } else if uv_area.abs() > 1e-14 {
            let orient = if loop_.internal {
                -uv_area.signum()
            } else {
                uv_area.signum()
            };
            total_area += orient * area_loop;
            total_vol += orient * vol_loop;
        }
    }

    if periodic_uv_area.abs() > 1e-14 {
        let orient = periodic_uv_area.signum();
        total_area += orient * periodic_area;
        total_vol += orient * periodic_vol;
    }

    (total_area.abs(), total_vol)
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
) -> impl Iterator<Item = (Vector3, Vector3, f64)> + '_ {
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

/// On a cone the forward unit normal has constant axial component, and every tangent
/// plane contains the apex. Both the area and the divergence flux therefore follow
/// from the same vector area, including for a single sector ending at the apex.
fn cone_integrals(
    body: &Body,
    face: &Face,
    apex: Point3,
    axis: Vector3,
    slope: f64,
) -> (f64, Vector3) {
    if slope == 0.0 {
        return (0.0, Vector3::ZERO);
    }
    if has_fitted_trim(body, face)
        && let Some(terms) = ruled::cone(body, face, apex, axis, slope)
    {
        return terms;
    }
    let normal = vector_area(body, face);
    let signed_area = normal.dot(axis) * (-slope.hypot(1.0) / slope);
    (signed_area.abs(), normal * signed_area.signum())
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

/// `∫∫ f du dv` over the patch's own domain, eight Gauss nodes per knot span in each direction.
fn per_span(
    surface: &cadio_model::NurbsSurface,
    f: impl Fn(Point3, Vector3, Vector3) -> f64,
) -> f64 {
    let (domain_u, domain_v) = surface.domain();
    let mut total = 0.0;
    for (u0, u1) in spans(&surface.knots_u, domain_u[0], domain_u[1]) {
        for (v0, v1) in spans(&surface.knots_v, domain_v[0], domain_v[1]) {
            let mut cell = 0.0;
            for (node_u, weight_u) in GAUSS {
                let u = 0.5 * (u0 + u1) + 0.5 * (u1 - u0) * node_u;
                for (node_v, weight_v) in GAUSS {
                    let v = 0.5 * (v0 + v1) + 0.5 * (v1 - v0) * node_v;
                    let (point, du, dv) = crate::nurbs::evaluate(surface, u, v);
                    cell += weight_u * weight_v * f(point, du, dv);
                }
            }
            total += cell * 0.25 * (u1 - u0) * (v1 - v0);
        }
    }
    total
}

/// `∫∫ |S_u × S_v| du dv` over the patch's own domain, by Gauss-Legendre quadrature.
fn nurbs_area(surface: &cadio_model::NurbsSurface) -> f64 {
    per_span(surface, |_, du, dv| du.cross(dv).length())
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
        body.tolerance.linear.max(face.tolerance.linear),
    )
}

fn nurbs_volume_term(surface: &cadio_model::NurbsSurface, origin: Vector3) -> f64 {
    per_span(surface, |point, du, dv| {
        (Vector3::from(point) - origin).dot(du.cross(dv))
    }) / 3.0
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
    let linear = body.tolerance.linear.max(face.tolerance.linear);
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

/// Closed forms for the bodies whose second moments are their own geometry.
///
/// A ball, a ring, a lens, a cap, a body of revolution and a prism are the shapes this kernel builds whose
/// inertia is a formula, and the formula is the only answer that does not move when the display tolerance does.
/// A body that is none of them is left to the mesh path, which says what its error is.
mod exact {
    use super::*;
    use cadio_model::EntityId;

    /// The body's moments when its own geometry states them, otherwise `None`.
    ///
    /// The order matters: a whole ring also answers to "a body of revolution", and a lens also answers to
    /// nothing but a lens, so each recogniser is asked before the more general one that could also describe it.
    pub fn moments(body: &Body) -> Option<crate::mass::Moments> {
        ball(body)
            .or_else(|| torus(body))
            .or_else(|| lens(body))
            .or_else(|| spherical_cap(body))
            .or_else(|| revolved(body))
            .or_else(|| prism(body))
    }

    /// Every edge used exactly twice, once each way: the body is a closed shell, which is the least a moment can
    /// be measured on. An open patch has no enclosed volume, and answering one with a full ball's numbers is how
    /// this module lied before.
    fn closed(body: &Body) -> bool {
        use std::collections::BTreeMap;
        let mut uses: BTreeMap<u64, (usize, usize)> = BTreeMap::new();
        for shell in &body.shells {
            for face in &shell.faces {
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        let entry = uses.entry(coedge.edge.value()).or_default();
                        match coedge.sense {
                            Sense::Forward => entry.0 += 1,
                            Sense::Reversed => entry.1 += 1,
                        }
                    }
                }
            }
        }
        !uses.is_empty()
            && uses
                .values()
                // Twice per edge is the closure a moment needs: an open patch has edges used once.
                .all(|(forward, reversed)| forward + reversed == 2)
    }

    /// Every face on one sphere (Forward): the body is that ball; or two concentric shells
    /// (outer Forward, inner Reversed) about one centre: a hollow sphere.
    fn ball(body: &Body) -> Option<crate::mass::Moments> {
        if !closed(body) {
            return None;
        }
        let mut forward: Option<(Point3, f64)> = None;
        let mut reversed: Option<(Point3, f64)> = None;
        for shell in &body.shells {
            for face in &shell.faces {
                match body.surface(face.surface)? {
                    SurfaceDef::Sphere { centre, radius } => {
                        let slot = match face.sense {
                            Sense::Forward => &mut forward,
                            Sense::Reversed => &mut reversed,
                        };
                        if let Some((known, known_radius)) = *slot {
                            if known.distance(*centre) > 1e-12
                                || (known_radius - radius).abs() > 1e-12
                            {
                                return None;
                            }
                        } else {
                            *slot = Some((*centre, *radius));
                        }
                    }
                    _ => return None,
                }
            }
        }
        let (centre, outer_r) = forward?;
        let (mass, diagonal) = match reversed {
            None => {
                let mass = 4.0 / 3.0 * std::f64::consts::PI * outer_r.powi(3);
                (mass, 2.0 / 5.0 * mass * outer_r * outer_r)
            }
            Some((inner_c, inner_r)) => {
                if inner_c.distance(centre) > 1e-12 || inner_r >= outer_r || inner_r <= 0.0 {
                    return None;
                }
                let factor = 4.0 / 3.0 * std::f64::consts::PI;
                let mass = factor * (outer_r.powi(3) - inner_r.powi(3));
                let diagonal = 2.0 / 5.0 * factor * (outer_r.powi(5) - inner_r.powi(5));
                (mass, diagonal)
            }
        };
        if mass <= 0.0 {
            return None;
        }
        Some(crate::mass::Moments {
            centroid: centre,
            inertia: [
                [diagonal, 0.0, 0.0],
                [0.0, diagonal, 0.0],
                [0.0, 0.0, diagonal],
            ],
        })
    }

    /// A swept body whose section is one circle or one ellipse: the section's own second moment, times the sweep.
    /// The whole-turn circle or ellipse a cap's outer loop is, as `(centre, a, b, e1, e2)`.
    ///
    /// A ring drawn as arcs is still a ring: the arcs must be the same circle or ellipse and their spans must add up
    /// to one turn.
    fn section_of(
        body: &Body,
        face: &Face,
        normal: Vector3,
    ) -> Option<(Point3, f64, f64, Vector3, Vector3)> {
        let outer = face.outer_loop()?;
        if face.loops.len() != 1 {
            return None;
        }
        let mut found: Option<(Point3, f64, f64, Vector3, Vector3)> = None;
        let mut turned = 0.0;
        for coedge in &outer.coedges {
            let edge = body.edge(coedge.edge)?;
            let (centre, a, b, e1, e2, span) = match body.curve(edge.curve)? {
                CurveDef::Circle {
                    centre,
                    radius,
                    span,
                    ..
                } => {
                    let (u, v) = CurveDef::basis(normal);
                    (*centre, *radius, *radius, u, v, *span)
                }
                CurveDef::Ellipse {
                    centre,
                    x_axis,
                    major,
                    minor,
                    span,
                    ..
                } => {
                    let along = x_axis.normalized()?;
                    (*centre, *major, *minor, along, normal.cross(along), *span)
                }
                CurveDef::Line { .. } | CurveDef::CylinderSeam { .. } | CurveDef::Nurbs(_) => {
                    return None;
                }
            };
            match found {
                Some((known, known_a, known_b, _, _)) => {
                    let offset = Vector3::from(centre) - Vector3::from(known);
                    let across = offset - normal * offset.dot(normal);
                    if across.length() > a * 1e-9
                        || (known_a - a).abs() > a * 1e-9
                        || (known_b - b).abs() > b * 1e-9
                    {
                        return None;
                    }
                }
                None => found = Some((centre, a, b, e1, e2)),
            }
            turned += span.abs();
        }
        if (turned - std::f64::consts::TAU).abs() > 1e-9 {
            return None;
        }
        found
    }

    /// A prism: **one** shell, exactly two parallel planar caps that are the same whole-turn section, and walls
    /// that are that section swept.
    ///
    /// The earlier version scanned every planar face for a whole-turn circle, which is how a plate with a bore was
    /// measured as its bore, and it did not require a single shell, so two disjoint coaxial cylinders would have
    /// been answered as one. A body is a prism only when all of that is true; anything else declines and takes the
    /// mesh path with its error stated.
    fn prism(body: &Body) -> Option<crate::mass::Moments> {
        if !closed(body) || body.shells.len() != 1 {
            return None;
        }
        let shell = &body.shells[0];
        let mut caps = Vec::new();
        let mut walls = Vec::new();
        for face in &shell.faces {
            if face.loops.is_empty() || face.loops.len() > 2 {
                return None;
            }
            if face.states_holes() || face.loops.iter().any(|loop_| loop_.internal) {
                return None;
            }
            match body.surface(face.surface)? {
                SurfaceDef::Plane { normal, .. } => caps.push((face, *normal)),
                SurfaceDef::Cylinder { .. } | SurfaceDef::Extrusion { .. } => walls.push(face),
                _ => return None,
            }
        }
        if caps.len() != 2 || walls.is_empty() {
            return None;
        }
        let normal = caps[0].1.normalized()?;
        let other = caps[1].1.normalized()?;
        if normal.cross(other).length() > 1e-9 {
            return None;
        }
        let (centre, a, b, e1, e2) = section_of(body, caps[0].0, normal)?;
        let (other_centre, other_a, other_b, _, _) = section_of(body, caps[1].0, normal)?;
        if (a - other_a).abs() > a * 1e-9 || (b - other_b).abs() > b * 1e-9 {
            return None;
        }
        let across = Vector3::from(other_centre) - Vector3::from(centre);
        if (across - normal * across.dot(normal)).length() > a * 1e-9 {
            return None;
        }
        // Every wall is the section swept: its rims are the section's own curves, and nothing else bounds it.
        for face in walls {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let edge = body.edge(coedge.edge)?;
                    let matches_section = match body.curve(edge.curve)? {
                        CurveDef::Circle {
                            centre: at, radius, ..
                        } => {
                            let offset = Vector3::from(*at) - Vector3::from(centre);
                            (offset - normal * offset.dot(normal)).length() <= a * 1e-9
                                && (radius - a).abs() <= a * 1e-9
                        }
                        CurveDef::Ellipse {
                            centre: at,
                            major,
                            minor,
                            ..
                        } => {
                            let offset = Vector3::from(*at) - Vector3::from(centre);
                            (offset - normal * offset.dot(normal)).length() <= a * 1e-9
                                && (major - a).abs() <= a * 1e-9
                                && (minor - b).abs() <= b * 1e-9
                        }
                        // A band carries a **seam** where its rim closes, and that seam is a straight line along
                        // the sweep: it bounds the wall without being part of the section.
                        CurveDef::Line { direction, .. } => {
                            direction.cross(normal).length() <= 1e-9
                        }
                        CurveDef::CylinderSeam { .. } | CurveDef::Nurbs(_) => false,
                    };
                    if !matches_section {
                        return None;
                    }
                }
            }
        }
        // The height is the body's own extent along the normal: the caps are its two ends.
        let (mut low, mut high) = (f64::MAX, f64::MIN);
        for vertex in &body.vertices {
            let along = Vector3::from(vertex.point).dot(normal);
            low = low.min(along);
            high = high.max(along);
        }
        if low > high {
            return None;
        }
        let height = high - low;
        if height <= 0.0 {
            return None;
        }
        let mass = std::f64::consts::PI * a * b * height;
        let axial = mass * (a * a + b * b) / 4.0;
        let across_one = mass * (3.0 * b * b + height * height) / 12.0;
        let across_other = mass * (3.0 * a * a + height * height) / 12.0;
        let middle = (low + high) / 2.0 - Vector3::from(centre).dot(normal);
        let centroid = Point3::new(
            centre.x + normal.x * middle,
            centre.y + normal.y * middle,
            centre.z + normal.z * middle,
        );
        // `inertia[i][i]` is the moment *about* axis `i`, so the first diagonal entry belongs to `e1`.
        let axes = [e1, e2, normal];
        let diagonal = [across_one, across_other, axial];
        let mut inertia = [[0.0f64; 3]; 3];
        let components = [
            [axes[0].x, axes[1].x, axes[2].x],
            [axes[0].y, axes[1].y, axes[2].y],
            [axes[0].z, axes[1].z, axes[2].z],
        ];
        for row in 0..3 {
            for column in 0..3 {
                inertia[row][column] = (0..3)
                    .map(|k| components[row][k] * diagonal[k] * components[column][k])
                    .sum();
            }
        }
        Some(crate::mass::Moments { centroid, inertia })
    }

    /// The inertia tensor of anything with one symmetry axis: `across` about every direction perpendicular to
    /// `axis` and `axial` about it, written in world components.
    fn symmetric_tensor(axis: Vector3, across: f64, axial: f64) -> [[f64; 3]; 3] {
        let direction = [axis.x, axis.y, axis.z];
        let mut inertia = [[0.0f64; 3]; 3];
        for row in 0..3 {
            for column in 0..3 {
                let flat = if row == column { across } else { 0.0 };
                inertia[row][column] = flat + (axial - across) * direction[row] * direction[column];
            }
        }
        inertia
    }

    /// A whole ring: `2 π² R r²` of material, `M (R² + 3 r²/4)` about its own axis and `M (R²/2 + 5 r²/8)`
    /// about any diameter of it.
    ///
    /// Both come from integrating `ρ` and `ρ² + z²` over the tube: `dV = ρ (R + ρ cos v) dρ dv dφ` leaves only
    /// the even powers of `cos v` behind, so the answer is the closed form rather than a quadrature.
    fn torus(body: &Body) -> Option<crate::mass::Moments> {
        if !closed(body) || body.shells.len() != 1 || body.shells[0].faces.len() != 1 {
            return None;
        }
        let face = &body.shells[0].faces[0];
        let surface = body.surface(face.surface)?;
        let SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } = surface
        else {
            return None;
        };
        if !super::whole_torus(crate::tessellate::stated_domain(surface, face)) {
            return None;
        }
        // A spindle torus passes through itself and bounds no region, which `volume` refuses by name.
        if !major_radius.is_finite()
            || !minor_radius.is_finite()
            || *minor_radius <= 0.0
            || *major_radius < *minor_radius
        {
            return None;
        }
        let unit = axis.normalized()?;
        let pi = std::f64::consts::PI;
        let mass = 2.0 * pi * pi * major_radius * minor_radius * minor_radius;
        let axial = mass * (major_radius * major_radius + 3.0 * minor_radius * minor_radius / 4.0);
        let across =
            mass * (major_radius * major_radius / 2.0 + 5.0 * minor_radius * minor_radius / 8.0);
        Some(crate::mass::Moments {
            centroid: *centre,
            inertia: symmetric_tensor(unit, across, axial),
        })
    }

    /// The integrals a spherical cap's mass properties need, from the sphere's radius and the cap's height.
    ///
    /// `z` is measured along the cap's own axis from the sphere's centre, and the cap stands on `z = R − h`:
    ///
    /// - `volume = π h² (3R − h) / 3`
    /// - `first = ∫ z dV = π h² (R − h/2)²`
    /// - `second = ∫ z² dV`
    /// - `axial = ∫ (x² + y²) dV`
    ///
    /// Each is a polynomial in `h` after the substitution `z = R − w`: written in `R` and `δ = R − h` instead,
    /// `R³ − δ³` would cancel the sphere's own terms away and a cap a thousandth of its radius high would lose
    /// every digit of its answer.
    struct Cap {
        volume: f64,
        first: f64,
        second: f64,
        axial: f64,
    }

    fn cap(radius: f64, height: f64) -> Cap {
        let (radius, height) = (radius, height);
        let pi = std::f64::consts::PI;
        let square = pi * height * height;
        Cap {
            volume: square * (3.0 * radius - height) / 3.0,
            first: square * (radius - height / 2.0).powi(2),
            second: square
                * (radius * radius * radius - 5.0 / 3.0 * radius * radius * height
                    + radius * height * height
                    - height * height * height / 5.0),
            axial: square
                * height
                * (2.0 * radius * radius / 3.0 - radius * height / 2.0 + height * height / 10.0),
        }
    }

    /// The one closed circular rim two faces share, and nothing else: the boundary a lens or a cap has.
    fn shared_rim(body: &Body, faces: &[&Face]) -> Option<(Point3, Vector3, f64)> {
        let mut shared: Option<EntityId> = None;
        for face in faces {
            if face.loops.len() != 1 || face.loops[0].coedges.len() != 1 {
                return None;
            }
            let edge = face.loops[0].coedges[0].edge;
            match shared {
                Some(known) if known != edge => return None,
                _ => shared = Some(edge),
            }
        }
        let curve = body.curve(body.edge(shared?)?.curve)?;
        let CurveDef::Circle {
            centre,
            normal,
            radius,
            span,
            ..
        } = curve
        else {
            return None;
        };
        if (span.abs() - std::f64::consts::TAU).abs() > 1e-9 {
            return None;
        }
        Some((*centre, normal.normalized()?, *radius))
    }

    /// The direction the middle of a sphere face's stated box stands in, and the box's own latitude span.
    ///
    /// A sphere's parameters are `(u, v)` with `v` the latitude, so the box a face states names the piece of
    /// the sphere it is; a face that states none names no piece and cannot be told from its complement.
    fn patch_side(face: &Face) -> Option<(Vector3, f64)> {
        let domain = face.domain?;
        let span = (domain.v1 - domain.v0).abs();
        if !(span > 0.0 && span < std::f64::consts::PI) {
            return None;
        }
        let (sin_v, cos_v) = ((domain.v1 + domain.v0) * 0.5).sin_cos();
        let (sin_u, cos_u) = ((domain.u0 + domain.u1) * 0.5).sin_cos();
        let side = Vector3::new(cos_v * cos_u, cos_v * sin_u, sin_v).normalized()?;
        Some((side, span))
    }

    /// Two spheres meeting at one rim: the lens is the material inside both, so each sphere contributes the cap
    /// that reaches toward the other one.
    fn lens(body: &Body) -> Option<crate::mass::Moments> {
        if !closed(body) || body.shells.len() != 1 || body.shells[0].faces.len() != 2 {
            return None;
        }
        let faces: Vec<&Face> = body.shells[0].faces.iter().collect();
        let mut spheres = Vec::with_capacity(2);
        let mut sides = Vec::with_capacity(2);
        for face in &faces {
            let SurfaceDef::Sphere { centre, radius } = body.surface(face.surface)? else {
                return None;
            };
            if face.sense != Sense::Forward || *radius <= 0.0 {
                return None;
            }
            spheres.push((*centre, *radius));
            sides.push(patch_side(face)?.0);
        }
        let (first, second) = (spheres[0], spheres[1]);
        let unit = (second.0 - first.0).normalized()?;
        let (rim_centre, rim_normal, rim_radius) = shared_rim(body, &faces)?;
        if rim_normal.cross(unit).length() > 1e-9 {
            return None;
        }
        // The rim has to be the circle the two spheres really meet in, or the two caps do not close.
        let on_sphere = |centre: Point3, radius: f64| {
            (rim_radius * rim_radius + centre.distance(rim_centre).powi(2) - radius * radius).abs()
                <= radius * radius * 1e-9
        };
        if !on_sphere(first.0, first.1) || !on_sphere(second.0, second.1) {
            return None;
        }
        // A lens is the material *inside both* balls, so each sphere contributes the cap reaching toward
        // the other centre — and the face's own stated box has to say so. A union of two spheres is the
        // same two surfaces and the same rim with the opposite caps, and without this question its
        // moments would be answered with the intersection's.
        for (index, side) in sides.iter().enumerate() {
            let toward = if index == 0 { unit } else { unit * -1.0 };
            if side.dot(toward) <= 0.0 {
                return None;
            }
        }
        let mut volume = 0.0;
        let mut first_moment = 0.0;
        let mut second_moment = 0.0;
        let mut axial = 0.0;
        for ((centre, radius), direction) in [(first, unit), (second, unit * -1.0)] {
            // `cap` is exact for every height in `(0, 2R)`, so a cap taller than its own radius — one
            // whose cut plane stands beyond the sphere's centre — is answered rather than refused.
            let reach = (Vector3::from(rim_centre) - Vector3::from(centre)).dot(direction);
            let height = radius - reach;
            if height <= 0.0 || height >= 2.0 * radius {
                return None;
            }
            let piece = cap(radius, height);
            let side = direction.dot(unit);
            let shift = (Vector3::from(centre) - Vector3::from(rim_centre)).dot(unit);
            volume += piece.volume;
            first_moment += side * piece.first + shift * piece.volume;
            second_moment +=
                piece.second + 2.0 * side * shift * piece.first + shift * shift * piece.volume;
            axial += piece.axial;
        }
        if volume <= 0.0 {
            return None;
        }
        let middle = first_moment / volume;
        let across = second_moment + axial / 2.0 - volume * middle * middle;
        Some(crate::mass::Moments {
            centroid: rim_centre + unit * middle,
            inertia: symmetric_tensor(unit, across, axial),
        })
    }

    /// A cap closed by one plane disc: the piece of a ball on one side of its rim, which is what a dome is.
    ///
    /// The plane's outward normal says which side the material is **not** on, so the cap's axis and height both
    /// follow from the rim and the plane rather than from the loop's winding.
    fn spherical_cap(body: &Body) -> Option<crate::mass::Moments> {
        if !closed(body) || body.shells.len() != 1 || body.shells[0].faces.len() != 2 {
            return None;
        }
        let faces: Vec<&Face> = body.shells[0].faces.iter().collect();
        let mut sphere: Option<(Point3, f64)> = None;
        let mut outward: Option<Vector3> = None;
        for face in &faces {
            match body.surface(face.surface)? {
                SurfaceDef::Sphere { centre, radius } => {
                    if face.sense != Sense::Forward || sphere.is_some() || *radius <= 0.0 {
                        return None;
                    }
                    sphere = Some((*centre, *radius));
                }
                SurfaceDef::Plane { normal, .. } => {
                    let normal = match face.sense {
                        Sense::Forward => *normal,
                        Sense::Reversed => *normal * -1.0,
                    };
                    outward = Some(normal.normalized()?);
                }
                _ => return None,
            }
        }
        let (centre, radius) = sphere?;
        let (rim_centre, _, _) = shared_rim(body, &faces)?;
        // The material is opposite the plane's outward normal, so the cap stands along its negation.
        let direction = outward? * -1.0;
        // The cap's height is all that matters, and `cap` is exact for every one in `(0, 2R)`: a plane
        // standing beyond the sphere's centre is a cap taller than its radius, not a body without an answer.
        let reach = (Vector3::from(rim_centre) - Vector3::from(centre)).dot(direction);
        let height = radius - reach;
        if height <= 0.0 || height >= 2.0 * radius {
            return None;
        }
        let piece = cap(radius, height);
        let middle = piece.first / piece.volume;
        let across = piece.axial / 2.0 + piece.second - piece.volume * middle * middle;
        Some(crate::mass::Moments {
            centroid: centre + direction * middle,
            inertia: symmetric_tensor(direction, across, piece.axial),
        })
    }

    /// One corner of a body of revolution's profile: a circle an orbit sweeps, or the axis a disc cap or a
    /// cone's apex reaches it at.
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Corner {
        Rim(EntityId),
        /// Keyed by the face that reaches the axis, so two faces that touch it at different heights stay apart.
        Axis(EntityId),
    }

    /// A body of revolution about one axis: its moments are the profile region's four integrals, revolved.
    ///
    /// The profile is read from the body itself — one corner per orbit circle, one segment per face — and walked
    /// into the one closed contour a solid of revolution has. Every face must be a plane perpendicular to the
    /// axis or a cylinder or cone about it, which is exactly the closure `revolve` builds and the reason a
    /// profile made of curves is refused rather than approximated.
    fn revolved(body: &Body) -> Option<crate::mass::Moments> {
        use std::collections::BTreeMap;
        if !closed(body) || body.shells.len() != 1 {
            return None;
        }
        let shell = &body.shells[0];
        if shell.faces.is_empty() || body.edges.is_empty() {
            return None;
        }
        // The axis is the first lateral face's own; every other face has to agree with it.
        let mut found: Option<(Vector3, Point3)> = None;
        for face in &shell.faces {
            match body.surface(face.surface)? {
                SurfaceDef::Cylinder { origin, axis, .. } => {
                    found = Some((axis.normalized()?, *origin));
                    break;
                }
                SurfaceDef::Cone { apex, axis, .. } => {
                    found = Some((axis.normalized()?, *apex));
                    break;
                }
                _ => {}
            }
        }
        let (unit, through) = found?;
        let slack = 1e-9 * body.extent().max(1.0);
        let on_axis = |point: Point3| {
            let offset = Vector3::from(point) - Vector3::from(through);
            (offset - unit * offset.dot(unit)).length() <= slack
        };
        for face in &shell.faces {
            match body.surface(face.surface)? {
                SurfaceDef::Plane { normal, .. } => {
                    if normal.normalized()?.cross(unit).length() > 1e-9 {
                        return None;
                    }
                }
                SurfaceDef::Cylinder { origin, axis, .. } => {
                    if axis.normalized()?.cross(unit).length() > 1e-9 || !on_axis(*origin) {
                        return None;
                    }
                }
                SurfaceDef::Cone { apex, axis, .. } => {
                    if axis.normalized()?.cross(unit).length() > 1e-9 || !on_axis(*apex) {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        // A profile corner is the circle an orbit sweeps, or the axis itself where a face reaches it: a
        // disc cap ends at `(0, z)` and a cone's apex at `(0, z_apex)`.
        let axial = |point: Point3| (Vector3::from(point) - Vector3::from(through)).dot(unit);
        let mut corners: BTreeMap<Corner, (f64, f64)> = BTreeMap::new();
        for edge in &body.edges {
            let CurveDef::Circle {
                centre,
                normal,
                radius,
                ..
            } = body.curve(edge.curve)?
            else {
                return None;
            };
            if normal.normalized()?.cross(unit).length() > 1e-9 || *radius <= 0.0 {
                return None;
            }
            corners.insert(Corner::Rim(edge.id), (*radius, axial(*centre)));
        }
        // One segment per face, and the two corners it joins. A face with one orbit reaches the axis: a
        // disc cap stands in the plane its orbit already names, and a cone reaches its own apex.
        let mut neighbours: BTreeMap<Corner, Vec<(Corner, EntityId)>> = BTreeMap::new();
        for face in &shell.faces {
            let surface = body.surface(face.surface)?;
            let mut ends: Vec<EntityId> = face
                .loops
                .iter()
                .flat_map(|loop_| loop_.coedges.iter().map(|coedge| coedge.edge))
                .collect();
            ends.sort_unstable();
            ends.dedup();
            let ends = match ends.len() {
                2 => [Corner::Rim(ends[0]), Corner::Rim(ends[1])],
                1 => {
                    let rim = Corner::Rim(ends[0]);
                    let height = match surface {
                        SurfaceDef::Plane { .. } => corners.get(&rim)?.1,
                        SurfaceDef::Cone { apex, .. } => axial(*apex),
                        _ => return None,
                    };
                    let axis = Corner::Axis(face.id);
                    corners.insert(axis, (0.0, height));
                    [rim, axis]
                }
                _ => return None,
            };
            neighbours
                .entry(ends[0])
                .or_default()
                .push((ends[1], face.id));
            neighbours
                .entry(ends[1])
                .or_default()
                .push((ends[0], face.id));
        }
        // An orbit is shared by exactly two faces and the axis by exactly one, and every corner is used.
        for (corner, ends) in &neighbours {
            let wanted = match corner {
                Corner::Rim(_) => 2,
                Corner::Axis(_) => 1,
            };
            if ends.len() != wanted {
                return None;
            }
        }
        if neighbours.len() != corners.len() {
            return None;
        }
        // Walk the contour: from an axis end when the profile closes along the axis (a solid frustum, a
        // pointed cone), otherwise round the closed chain of orbits a hollow body draws.
        let axis_ends: Vec<Corner> = corners
            .keys()
            .copied()
            .filter(|corner| matches!(corner, Corner::Axis(_)))
            .collect();
        let start = match axis_ends.len() {
            0 => *corners.keys().next()?,
            2 => axis_ends[0],
            _ => return None,
        };
        let mut profile: Vec<(f64, f64)> = Vec::new();
        let mut used: std::collections::BTreeSet<EntityId> = std::collections::BTreeSet::new();
        let mut came_along: Option<EntityId> = None;
        let mut current = start;
        loop {
            profile.push(*corners.get(&current)?);
            let ends = neighbours.get(&current)?;
            let Some((next, face)) = ends
                .iter()
                .find(|(_, face)| Some(*face) != came_along)
                .copied()
            else {
                break;
            };
            if !used.insert(face) {
                break;
            }
            came_along = Some(face);
            current = next;
            if current == start {
                break;
            }
            if used.len() > shell.faces.len() {
                return None;
            }
        }
        if used.len() != shell.faces.len() {
            return None;
        }
        let (mut radial, mut along, mut cubic, mut lifted) = profile_integrals(&profile);
        // `∬ r dA` is the profile's area weighted by its own distance from the axis, so a contour walked the
        // other way is the same region with every integral negated rather than a body this cannot state.
        if radial < 0.0 {
            radial = -radial;
            along = -along;
            cubic = -cubic;
            lifted = -lifted;
        }
        if !(radial > 0.0 && along.is_finite() && cubic.is_finite() && lifted.is_finite()) {
            return None;
        }
        let tau = std::f64::consts::TAU;
        let volume = tau * radial;
        let middle = along / radial;
        let axial = tau * cubic;
        let across = std::f64::consts::PI * cubic + tau * lifted - volume * middle * middle;
        Some(crate::mass::Moments {
            centroid: through + unit * middle,
            inertia: symmetric_tensor(unit, across, axial),
        })
    }

    /// Three-point Gauss-Legendre nodes and weights on `[0, 1]`: exact for a polynomial of degree five.
    const PROFILE_GAUSS: [(f64, f64); 3] = [
        (0.112_701_665_379_258_3, 5.0 / 18.0),
        (0.5, 8.0 / 18.0),
        (0.887_298_334_620_741_7, 5.0 / 18.0),
    ];

    /// `∬ r dA`, `∬ z r dA`, `∬ r³ dA` and `∬ z² r dA` over the profile polygon, signed by its own winding.
    ///
    /// A fan of signed triangles sums to the polygon's integral for any simple polygon — concave and stepped
    /// profiles included — and each triangle is integrated in the collapsed parameter square
    /// `(s, u) → p₀ + s·e₁ + (1 − s)·u·e₂`. The Jacobian's `(1 − s)` leaves a polynomial of degree four in `s`
    /// and three in `u`, which three Gauss nodes in each direction integrate exactly.
    fn profile_integrals(profile: &[(f64, f64)]) -> (f64, f64, f64, f64) {
        let (mut radial, mut along, mut cubic, mut lifted) = (0.0, 0.0, 0.0, 0.0);
        for index in 1..profile.len().saturating_sub(1) {
            let (r0, z0) = profile[0];
            let (r1, z1) = profile[index];
            let (r2, z2) = profile[index + 1];
            let (first_r, first_z) = (r1 - r0, z1 - z0);
            let (second_r, second_z) = (r2 - r0, z2 - z0);
            let determinant = first_r * second_z - first_z * second_r;
            for (s, weight_s) in PROFILE_GAUSS {
                for (u, weight_u) in PROFILE_GAUSS {
                    let scale = (1.0 - s) * weight_s * weight_u * determinant;
                    let r = r0 + s * first_r + (1.0 - s) * u * second_r;
                    let z = z0 + s * first_z + (1.0 - s) * u * second_z;
                    radial += scale * r;
                    along += scale * z * r;
                    cubic += scale * r * r * r;
                    lifted += scale * z * z * r;
                }
            }
        }
        (radial, along, cubic, lifted)
    }
}
