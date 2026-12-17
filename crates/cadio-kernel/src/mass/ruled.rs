//! Flux and area of ruled walls from their spatial trims.
use super::{Capability, GAUSS16, KernelError, spans};
use crate::surface_eval::{SurfaceEval, generator_derivatives};
use cadio_model::{Body, CurveDef, Face, Point3, SurfaceDef, Vector3};

pub(super) fn supported(body: &Body, face: &Face, surface: &SurfaceDef) -> bool {
    !face.loops.is_empty()
        && face.loops.iter().all(|ring| {
            !ring.coedges.is_empty()
                && ring.coedges.iter().all(|c| {
                    let Some(edge) = body.edge(c.edge) else {
                        return false;
                    };
                    let Some(curve) = body.curve(edge.curve) else {
                        return false;
                    };
                    let tol = body
                        .tolerance
                        .linear()
                        .max(edge.tolerance.linear())
                        .max(face.tolerance.linear());
                    [0., 0.25, 0.5, 0.75, 1.].into_iter().all(|t| {
                        let Some((u, v)) = surface.invert(curve.point_at(t), None, tol) else {
                            return false;
                        };
                        surface.eval(u, v).normal != Vector3::ZERO
                    })
                })
        })
}

// On a wall with unit ruling d, use coordinates (s, h) with s the
// signed arc length perpendicular to d and h = x·d. Green's theorem
// gives -∮h ds for area. For flux, curl(h (x × d)) = x - 3h d,
// with d tangent everywhere. Thus only the spatial boundary is needed,
// even when both trims vary in height and have no parameter curves.
pub(super) fn linear(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    direction: Vector3,
) -> Option<(f64, f64)> {
    let d = direction.normalized()?;
    // A local height keeps the difference between the two trims well conditioned.
    let base = face
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find_map(|c| {
            body.edge(c.edge)
                .and_then(|edge| body.vertex(edge.vertices[0]))
        })
        .map_or(0., |v| Vector3::from(v.point).dot(d));
    let (mut area, mut flux) = (0., 0.);
    for ring in &face.loops {
        let [strip, term] = boundary(body, ring, |point, step| {
            let normal = step.cross(d);
            if normal == Vector3::ZERO {
                return Some([0., 0.]);
            }
            let projection = surface.closest_point(point, None, body.tolerance.linear())?;
            let n = surface.eval(projection.u, projection.v).normal;
            let x = Vector3::from(point);
            let factor = base - x.dot(d);
            Some([
                factor * normal.length().copysign(normal.dot(n)),
                factor * x.dot(normal),
            ])
        })?;
        area += strip;
        flux += term;
    }
    // CADIO and imported loops can wind either way. Orient the flux
    // to the support normal before the shell applies the face sense.
    Some((area.abs(), flux * area.signum() / 3.))
}

pub(super) fn unresolved() -> KernelError {
    KernelError::unsupported(
        Capability::MassProperties,
        "the wall boundary integral did not converge on its support",
    )
}

// A smooth span can still contain a narrow turn (e.g. an eccentric ellipse).
// Compare all contributions with two half rules, reusing them on refinement.
fn refine<const N: usize>(
    rule: &impl Fn(f64, f64) -> Option<[f64; N]>,
    a: f64,
    b: f64,
    whole: [f64; N],
    depth: u8,
) -> Option<[f64; N]> {
    let mid = (a + b) * 0.5;
    let left = rule(a, mid)?;
    let right = rule(mid, b)?;
    let sum = std::array::from_fn(|i| left[i] + right[i]);
    if (0..N).all(|i| (sum[i] - whole[i]).abs() <= 1e-10 * (1. + left[i].abs() + right[i].abs())) {
        return Some(sum);
    }
    let remaining = depth.checked_sub(1)?;
    let left = refine(rule, a, mid, left, remaining)?;
    let right = refine(rule, mid, b, right, remaining)?;
    Some(std::array::from_fn(|i| left[i] + right[i]))
}

fn boundary<const N: usize>(
    body: &Body,
    ring: &cadio_model::Loop,
    integrand: impl Fn(Point3, Vector3) -> Option<[f64; N]>,
) -> Option<[f64; N]> {
    let mut total = [0.; N];
    for coedge in &ring.coedges {
        let edge = body.edge(coedge.edge)?;
        let curve = body.curve(edge.curve)?;
        let sense = coedge.sense.sign() * body.edge_curve_sense(edge).sign();
        let intervals = match curve {
            CurveDef::Nurbs(spline) => {
                let [lo, hi] = spline.domain();
                spans(&spline.knots, lo, hi)
                    .into_iter()
                    .map(|(a, b)| ((a - lo) / (hi - lo), (b - lo) / (hi - lo)))
                    .collect()
            }
            _ => vec![(0., 1.)],
        };
        let rule = |a: f64, b: f64| {
            let mut values = [0.; N];
            let half = (b - a) * 0.5;
            for (node, weight) in GAUSS16 {
                let t = a + half * (1. + node);
                let point = curve.point_at(t);
                let tangent = generator_derivatives(curve, t).0;
                let terms = integrand(point, tangent * (sense * weight * half))?;
                for i in 0..N {
                    values[i] += terms[i];
                }
            }
            Some(values)
        };
        for (a, b) in intervals {
            let values = refine(&rule, a, b, rule(a, b)?, 12)?;
            for i in 0..N {
                total[i] += values[i];
            }
        }
    }
    Some(total)
}

/// On a cone the forward unit normal has constant axial component, and every tangent
/// plane contains the apex. Both the area and the divergence flux therefore follow
/// from the same vector area, including for a single sector ending at the apex.
pub(super) fn cone_integrals(
    body: &Body,
    face: &Face,
    apex: Point3,
    axis: Vector3,
    slope: f64,
) -> Result<(f64, Vector3), KernelError> {
    if slope == 0.0 {
        return Ok((0.0, Vector3::ZERO));
    }
    if super::has_fitted_trim(body, face) {
        return cone(body, face, apex, axis, slope).ok_or_else(unresolved);
    }
    let normal = super::vector_area(body, face);
    let signed_area = normal.dot(axis) * (-slope.hypot(1.0) / slope);
    Ok((signed_area.abs(), normal * signed_area.signum()))
}

// A fitted rim may miss its support by microns. Multiplying its vector
// area by a distant apex amplifies this residual. On the cone, the area
// vector is slope*h*(radial - slope*axis) dθ dh. Integrate in h from
// a nearby reference, restoring the constant only for complete turns.
fn cone(
    body: &Body,
    face: &Face,
    apex: cadio_model::Point3,
    axis: Vector3,
    slope: f64,
) -> Option<(f64, Vector3)> {
    use std::f64::consts::TAU;
    let mut area = 0.;
    let mut normal = Vector3::ZERO;
    for ring in &face.loops {
        let edge = body.edge(ring.coedges.first()?.edge)?;
        let origin = (body.curve(edge.curve)?.point_at(0.) - apex).dot(axis);
        let [area_term, x, y, z, turn] = boundary(body, ring, |point, step| {
            let delta = point - apex;
            let height = delta.dot(axis);
            let radial = delta - axis * height;
            let radius = radial.length();
            let angle = axis.dot(radial.cross(step)) / (radius * radius);
            let unit = radial.normalized()?;
            let strip = -angle * slope * (height - origin) * (height + origin) * 0.5;
            let n = (unit - axis * slope) * strip;
            Some([strip, n.x, n.y, n.z, angle])
        })?;
        area += area_term;
        normal = normal + Vector3::new(x, y, z);
        let band = -0.5 * slope * origin.powi(2) * (turn / TAU).round() * TAU;
        area += band;
        normal = normal - axis * (band * slope);
    }
    Some((area.abs() * slope.hypot(1.), normal * area.signum()))
}
