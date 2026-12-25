//! Flux and area of ruled walls from their spatial trims.
use super::{Capability, GAUSS16, KernelError};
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
        if let CurveDef::Nurbs(spline) = curve {
            if spline.validate().is_err() {
                return None;
            }
            // Evaluate only the active `degree + 1` controls per knot span in native knot space
            // (identical to `spline_samples`), avoiding O(N_spans) whole-curve differentiation.
            for span in spline.degree..spline.control.len() {
                let a = spline.knots[span];
                let b = spline.knots[span + 1];
                if b <= a {
                    continue;
                }
                let rule = |lo: f64, hi: f64| {
                    let mut values = [0.; N];
                    let half = (hi - lo) * 0.5;
                    for (node, weight) in GAUSS16 {
                        let t = lo + half * (1. + node);
                        let (point, tangent) =
                            crate::nurbs::position_and_derivative(spline, span, t);
                        let terms = integrand(
                            Point3::new(point.x, point.y, point.z),
                            tangent * (sense * weight * half),
                        )?;
                        for i in 0..N {
                            values[i] += terms[i];
                        }
                    }
                    Some(values)
                };
                let values = refine(&rule, a, b, rule(a, b)?, 12)?;
                for i in 0..N {
                    total[i] += values[i];
                }
            }
            continue;
        }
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
        let values = refine(&rule, 0., 1., rule(0., 1.)?, 12)?;
        for i in 0..N {
            total[i] += values[i];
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{BooleanOperation, Limit};
    use crate::extrude::extrude_on;
    use crate::fuse::general_fuse;
    use crate::revolve::{plane_for, revolve, ring_profile};
    use cadio_model::{Axis, Plane, Profile, Tolerance};

    #[test]
    fn nurbs_trimmed_cone_boundary_matches_direct_curve_evaluation() {
        // Cross-drilling a tapered frustum with a transverse cylinder creates multi-span
        // NURBS intersection edges on the cone face. Verify the span-local `position_and_derivative`
        // boundary integrator matches direct `curve.point_at` + `generator_derivatives` to 1e-11.
        let tol = Tolerance::default();
        let cone = revolve(
            &ring_profile(0.0, 22.5, 17.5, 14.0),
            plane_for(Axis::Z),
            Axis::Z,
            tol,
        )
        .expect("revolve frustum");
        let bore_plane = Plane::new(
            Point3::new(0.0, 20.0, 7.0),
            Vector3::new(0.0, 1.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        );
        let bore = extrude_on(
            &Profile::circle(3.0),
            bore_plane,
            Limit::offset(20.0),
            Limit::offset(20.0),
            tol,
        )
        .expect("bore cylinder");
        let drilled = general_fuse(&cone, &bore, BooleanOperation::Removal, tol)
            .expect("drill cone")
            .body;

        let mut checked_cones = 0usize;
        for shell in &drilled.shells {
            for face in &shell.faces {
                let Some(SurfaceDef::Cone { apex, axis, slope }) = drilled.surface(face.surface)
                else {
                    continue;
                };
                if !super::super::has_fitted_trim(&drilled, face) {
                    continue;
                }
                checked_cones += 1;
                let (fast_area, fast_normal) =
                    cone_integrals(&drilled, face, *apex, *axis, *slope).expect("fast cone");

                // Reference: integrate each NURBS edge with normalized `curve.point_at` + `generator_derivatives`.
                use std::f64::consts::TAU;
                let mut ref_area = 0.0;
                let mut ref_normal = Vector3::ZERO;
                for ring in &face.loops {
                    let first = drilled.edge(ring.coedges[0].edge).expect("first edge");
                    let origin = (drilled.curve(first.curve).expect("curve").point_at(0.0) - *apex)
                        .dot(*axis);
                    let mut ring_vals = [0.0; 5];
                    for coedge in &ring.coedges {
                        let edge = drilled.edge(coedge.edge).expect("edge");
                        let curve = drilled.curve(edge.curve).expect("curve");
                        let sense = coedge.sense.sign() * drilled.edge_curve_sense(edge).sign();
                        let intervals = match curve {
                            CurveDef::Nurbs(spline) => {
                                let [lo, hi] = spline.domain();
                                crate::nurbs::spans(&spline.knots, lo, hi)
                                    .into_iter()
                                    .map(|(a, b)| ((a - lo) / (hi - lo), (b - lo) / (hi - lo)))
                                    .collect()
                            }
                            _ => vec![(0.0, 1.0)],
                        };
                        let rule = |a: f64, b: f64| {
                            let mut vals = [0.0; 5];
                            let half = (b - a) * 0.5;
                            for (node, weight) in GAUSS16 {
                                let t = a + half * (1.0 + node);
                                let point = curve.point_at(t);
                                let step =
                                    generator_derivatives(curve, t).0 * (sense * weight * half);
                                let delta = point - *apex;
                                let height = delta.dot(*axis);
                                let radial = delta - *axis * height;
                                let radius = radial.length();
                                let angle = axis.dot(radial.cross(step)) / (radius * radius);
                                let unit = radial.normalized()?;
                                let strip =
                                    -angle * *slope * (height - origin) * (height + origin) * 0.5;
                                let n = (unit - *axis * *slope) * strip;
                                let terms = [strip, n.x, n.y, n.z, angle];
                                for i in 0..5 {
                                    vals[i] += terms[i];
                                }
                            }
                            Some(vals)
                        };
                        for (a, b) in intervals {
                            let vals = refine(&rule, a, b, rule(a, b).expect("rule"), 12)
                                .expect("converged");
                            for i in 0..5 {
                                ring_vals[i] += vals[i];
                            }
                        }
                    }
                    ref_area += ring_vals[0];
                    ref_normal =
                        ref_normal + Vector3::new(ring_vals[1], ring_vals[2], ring_vals[3]);
                    let band = -0.5 * *slope * origin.powi(2) * (ring_vals[4] / TAU).round() * TAU;
                    ref_area += band;
                    ref_normal = ref_normal - *axis * (band * *slope);
                }
                let ref_area_val = ref_area.abs() * slope.hypot(1.0);
                let ref_normal_val = ref_normal * ref_area.signum();
                assert!(
                    (fast_area - ref_area_val).abs() <= 1e-11 * ref_area_val.max(1.0),
                    "cone area mismatch: fast={fast_area}, ref={ref_area_val}"
                );
                assert!(
                    (fast_normal - ref_normal_val).length()
                        <= 1e-11 * ref_normal_val.length().max(1.0),
                    "cone normal mismatch: fast={fast_normal:?}, ref={ref_normal_val:?}"
                );
            }
        }
        assert!(
            checked_cones > 0,
            "expected at least one NURBS-trimmed cone face in drilled frustum"
        );
    }
}
