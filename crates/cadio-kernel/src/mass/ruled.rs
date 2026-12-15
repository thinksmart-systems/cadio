//! Flux and area of ruled walls from their spatial trims.
use super::{GAUSS16, spans};
use crate::surface_eval::{SurfaceEval, generator_derivatives};
use cadio_model::{Body, CurveDef, Face, SurfaceDef, Vector3};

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
                        .linear
                        .max(edge.tolerance.linear)
                        .max(face.tolerance.linear);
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
) -> (f64, f64) {
    let Some(d) = direction.normalized() else {
        return (f64::NAN, f64::NAN);
    };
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
        let valid = boundary(body, ring, |point, step| {
            let normal = step.cross(d);
            if normal == Vector3::ZERO {
                return Some(());
            }
            let projection = surface.closest_point(point, None, body.tolerance.linear)?;
            let n = surface.eval(projection.u, projection.v).normal;
            let x = Vector3::from(point);
            let factor = base - x.dot(d);
            area += factor * normal.length().copysign(normal.dot(n));
            flux += factor * x.dot(normal);
            Some(())
        });
        if valid.is_none() {
            return (f64::NAN, f64::NAN);
        }
    }
    // CADIO and imported loops can wind either way. Orient the flux
    // to the support normal before the shell applies the face sense.
    (area.abs(), flux * area.signum() / 3.)
}

// Integrate the oriented spatial differential on each smooth knot span.
fn boundary(
    body: &Body,
    ring: &cadio_model::Loop,
    mut add: impl FnMut(cadio_model::Point3, Vector3) -> Option<()>,
) -> Option<()> {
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
        for (a, b) in intervals {
            let half = (b - a) * 0.5;
            for (node, weight) in GAUSS16 {
                let t = a + half * (1. + node);
                let point = curve.point_at(t);
                let tangent = generator_derivatives(curve, t).0;
                add(point, tangent * (sense * weight * half))?;
            }
        }
    }
    Some(())
}

// A fitted rim may miss its support by microns. Multiplying its vector
// area by a distant apex amplifies this residual. On the cone, the area
// vector is slope*h*(radial - slope*axis) dθ dh. Integrate in h from
// a nearby reference, restoring the constant only for complete turns.
pub(super) fn cone(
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
        let mut origin = None;
        let mut turn = 0.;
        boundary(body, ring, |point, step| {
            let delta = point - apex;
            let height = delta.dot(axis);
            let radial = delta - axis * height;
            let radius = radial.length();
            let angle = axis.dot(radial.cross(step)) / (radius * radius);
            let unit = radial.normalized()?;
            let start = *origin.get_or_insert(height);
            let strip = -angle * slope * (height - start) * (height + start) * 0.5;
            area += strip;
            normal = normal + (unit - axis * slope) * strip;
            turn += angle;
            Some(())
        })?;
        let band = -0.5 * slope * origin?.powi(2) * (turn / TAU).round() * TAU;
        area += band;
        normal = normal - axis * (band * slope);
    }
    Some((area.abs() * slope.hypot(1.), normal * area.signum()))
}
