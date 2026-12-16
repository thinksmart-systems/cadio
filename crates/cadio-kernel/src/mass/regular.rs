//! Signed strips inside a regular NURBS chart.
use super::{Capability, GAUSS, KernelError, spans};
use crate::nurbs::{TrimProjection, evaluate};
use cadio_model::{Body, Face, NurbsSurface, Vector3};

// Green's theorem with a primitive integrated from u_min to the edge.
// The two partials include the Jacobian.
pub(super) fn terms(
    body: &Body,
    face: &Face,
    surface: &cadio_model::SurfaceDef,
) -> Result<Option<(f64, f64)>, KernelError> {
    let cadio_model::SurfaceDef::Nurbs(surface) = surface else {
        return Ok(None);
    };
    let [ring] = face.loops.as_slice() else {
        return Ok(None);
    };
    if ring.coedges.is_empty()
        || ring.coedges.iter().all(
            |c| matches!(c.pcurve,Some(ref trim) if !matches!(trim,cadio_model::PCurve::Nurbs2(_))),
        )
        || crate::nurbs_intersect::closes_along(surface.as_ref(), true)
        || crate::nurbs_intersect::closes_along(surface.as_ref(), false)
    {
        return Ok(None);
    }
    integrate(
        body,
        ring,
        surface,
        face.tolerance.linear.max(body.tolerance.linear),
    )
    .map(Some)
    .ok_or_else(|| {
        KernelError::unsupported(
            Capability::MassProperties,
            "a spatial trim could not be projected or integrated on its spline patch within tolerance",
        )
    })
}

fn integrate(
    body: &Body,
    ring: &cadio_model::Loop,
    surface: &NurbsSurface,
    tolerance: f64,
) -> Option<(f64, f64)> {
    let projection = TrimProjection::new(surface);
    let mut area = 0.;
    let mut term = 0.;
    for c in &ring.coedges {
        let edge = body.edge(c.edge)?;
        let curve = body.curve(edge.curve)?;
        let sign = if c.sense == body.edge_curve_sense(edge) {
            1.
        } else {
            -1.
        };
        let (a, t) = projected_terms(surface, &projection, curve, tolerance)?;
        area += sign * a;
        term += sign * t;
    }
    (area.abs() > 0.).then_some((area.abs(), term * area.signum()))
}

/// On each knot span both the projected chord and the midpoint strip
/// have a leading quadratic error. Cancel it using nested walks and
/// check convergence in physical units for both area and flux.
fn projected_terms(
    surface: &NurbsSurface,
    projection: &TrimProjection<'_>,
    curve: &cadio_model::CurveDef,
    tolerance: f64,
) -> Option<(f64, f64)> {
    for level in 0..=6 {
        let (gap, points) = projection.sample_curve(curve, 64 << level)?;
        if gap > tolerance {
            return None;
        }
        // A boundary moving by the linear tolerance sweeps a strip
        // of that width. Flux also scales with distance to the origin.
        let mut length = 0.;
        let mut reach = 0_f64;
        let mut last = None;
        for &(u, v) in points.iter().step_by(4) {
            let p = evaluate(surface, u, v).0;
            if let Some(q) = last {
                length += p.distance(q);
            }
            last = Some(p);
            reach = reach.max(Vector3::from(p).length());
        }
        let budget = length * tolerance;
        let [fine, mid, coarse] = [1, 2, 4].map(|stride| strips(surface, &points, stride));
        let extrapolate = |a: f64, b: f64| a + (a - b) / 3.;
        let area = extrapolate(fine.0, mid.0);
        let flux = extrapolate(fine.1, mid.1);
        if (area - extrapolate(mid.0, coarse.0)).abs() <= budget
            && (flux - extrapolate(mid.1, coarse.1)).abs() <= budget * reach
        {
            return Some((area, flux));
        }
    }
    None
}

fn strips(surface: &NurbsSurface, points: &[(f64, f64)], stride: usize) -> (f64, f64) {
    let mut area = 0.;
    let mut term = 0.;
    let ([start, _], _) = surface.domain();
    let mut integrate = |end: f64, v: f64, delta: f64| {
        for (a, b) in spans(&surface.knots_u, start, end) {
            let half = (b - a) * 0.5;
            for (node, w) in GAUSS {
                let u = a + half * (1. + node);
                let (p, du, dv) = evaluate(surface, u, v);
                let normal = du.cross(dv);
                let weight = delta * w * half;
                area += weight * normal.length();
                term += weight * Vector3::from(p).dot(normal) / 3.;
            }
        }
    };
    for pair in points.windows(stride + 1).step_by(stride) {
        let (u0, v0) = pair[0];
        let (u1, v1) = pair[stride];
        if v0 == v1 {
            continue;
        }
        // The Jacobian can jump at a knot in either direction.
        // Keep the sign of the walk even for a descending segment.
        for (a, b) in spans(&surface.knots_v, v0.min(v1), v0.max(v1)) {
            let v = (a + b) * 0.5;
            let u = u0 + (u1 - u0) * ((v - v0) / (v1 - v0));
            integrate(u, v, (b - a).copysign(v1 - v0));
        }
    }
    (area, term)
}
