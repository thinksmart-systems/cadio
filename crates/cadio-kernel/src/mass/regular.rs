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
        face.tolerance.linear().max(body.tolerance.linear()),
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
        let sense = body.edge_curve_sense(edge);
        let sign = if c.sense == sense { 1. } else { -1. };
        // Integrate a closed wire. A small endpoint mismatch would
        // otherwise multiply the full width of the supporting patch.
        // The walk below follows the stored curve, before coedge sense.
        let mut ends = edge.vertices;
        if sense == cadio_model::Sense::Reversed {
            ends.reverse();
        }
        let corner = |i: usize| {
            let vertex = body.vertex(ends[i])?;
            let limit = vertex.tolerance.linear();
            let end = curve.point_at(i as f64);
            // A closed curve can start anywhere along its seam.
            let shared = if ends[0] == ends[1] {
                curve.point_at(0.)
            } else {
                vertex.point
            };
            if end.distance(shared) > limit {
                return None;
            }
            projection.parameters(shared, limit)
        };
        let (a, t) = projected_terms(
            surface,
            &projection,
            curve,
            [corner(0)?, corner(1)?],
            tolerance,
        )?;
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
    ends: [(f64, f64); 2],
    tolerance: f64,
) -> Option<(f64, f64)> {
    for level in 0..=6 {
        let (gap, mut points) = projection.sample_curve(curve, 64 << level)?;
        if gap > tolerance {
            return None;
        }
        *points.first_mut()? = ends[0];
        *points.last_mut()? = ends[1];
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
        let walk = |stride| strips(surface, &points, stride, tolerance);
        let (fine, mid, coarse) = (walk(1)?, walk(2)?, walk(4)?);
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

fn strips(
    surface: &NurbsSurface,
    points: &[(f64, f64)],
    stride: usize,
    tolerance: f64,
) -> Option<(f64, f64)> {
    let mut area = 0.;
    let mut term = 0.;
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
            let (da, dt) = strip(surface, u, v, tolerance)?;
            let width = (b - a).copysign(v1 - v0);
            area += width * da;
            term += width * dt;
        }
    }
    Some((area, term))
}

// Refining the boundary alone cannot see quadrature error along u.
// Compare each primitive against its two halves. A linear displacement
// sweeps area at a rate bounded by |dv| per unit of v.
fn strip(surface: &NurbsSurface, end: f64, v: f64, tolerance: f64) -> Option<(f64, f64)> {
    let sample = |a: f64, b: f64| {
        let (mut area, mut flux) = (0., 0.);
        let half = (b - a) * 0.5;
        for (node, w) in GAUSS {
            let (p, du, dv) = evaluate(surface, a + half * (1. + node), v);
            let normal = du.cross(dv);
            area += w * half * normal.length();
            flux += w * half * Vector3::from(p).dot(normal) / 3.;
        }
        (area, flux)
    };
    let ([start, _], _) = surface.domain();
    let intervals = spans(&surface.knots_u, start, end);
    let mut area = 0.;
    let mut flux = 0.;
    let mut pending = Vec::new();
    for &(a, b) in &intervals {
        let (p, _, dv) = evaluate(surface, (a + b) * 0.5, v);
        let reach = Vector3::from(p).length().max(tolerance);
        let budget = tolerance * dv.length() / intervals.len() as f64;
        pending.push((a, b, sample(a, b), budget, 0));
        while let Some((lo, hi, whole, limit, depth)) = pending.pop() {
            let mid = (lo + hi) * 0.5;
            let left = sample(lo, mid);
            let right = sample(mid, hi);
            let da = left.0 + right.0;
            let dt = left.1 + right.1;
            if (da - whole.0).abs() <= limit && (dt - whole.1).abs() <= limit * reach {
                area += da;
                flux += dt;
            } else if depth < 16 {
                pending.push((mid, hi, right, limit * 0.5, depth + 1));
                pending.push((lo, mid, left, limit * 0.5, depth + 1));
            } else {
                return None;
            }
        }
    }
    Some((area, flux))
}
