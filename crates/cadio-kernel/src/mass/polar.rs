//! Integrate a trimmed polar chart without making its volume depend on mesh rows.
use super::{Body, Face, GAUSS, spans};
use crate::nurbs;
use cadio_model::{NurbsSurface, Vector3};

/// Sweep the oriented trim to the collapsed side of the parameter rectangle.
/// Integrate the angular differential along each original trim.
/// Opposite traversals of the same strip cancel.
pub(super) fn terms(
    body: &Body,
    face: &Face,
    patch: &NurbsSurface,
    (along_u, side): (bool, usize),
) -> Option<(f64, f64)> {
    let (us, vs) = patch.domain();
    let (radial, radial_knots) = if along_u {
        (vs, &patch.knots_v)
    } else {
        (us, &patch.knots_u)
    };
    let pole = radial[side];
    let tolerance = body.tolerance.linear().max(face.tolerance.linear());
    let projection = nurbs::TrimProjection::new(patch);
    let mut area = 0.;
    let mut flux = 0.;
    let sign = if along_u {
        face.sense.sign()
    } else {
        -face.sense.sign()
    };
    let mut integrate_strip = |angle: f64, start: f64, width: f64| {
        let weight = sign * width * (pole - start).signum();
        for (low, high) in spans(radial_knots, pole.min(start), pole.max(start)) {
            let half = 0.5 * (high - low);
            for (node, w) in GAUSS {
                let r = low + half * (1. + node);
                let (u, v) = if along_u { (angle, r) } else { (r, angle) };
                let (at, du, dv) = nurbs::evaluate(patch, u, v);
                let normal = du.cross(dv);
                let scale = weight * half * w;
                area += scale * normal.length();
                flux += scale * Vector3::from(at).dot(normal);
            }
        }
    };
    for rim in &face.loops {
        boundary(body, &rim.coedges, |point, ds| {
            // Pull the directed spatial differential back into the
            // chart. Longitude itself can jump by a full turn at the
            // seam and has no value at a pole. Quadrature uses the
            // interior of each curve span, without joining longitudes.
            let (u, v) = projection.parameters(point, tolerance)?;
            let (_, du, dv) = nurbs::evaluate(patch, u, v);
            let normal = du.cross(dv);
            let denominator = normal.dot(normal);
            if denominator == 0. {
                return None;
            }
            if along_u {
                integrate_strip(u, v, ds.cross(dv).dot(normal) / denominator);
            } else {
                integrate_strip(v, u, du.cross(ds).dot(normal) / denominator);
            }
            Some(())
        })?;
    }
    (area.is_finite() && area > 0. && flux.is_finite()).then_some((area, flux / 3.))
}

fn boundary(
    body: &Body,
    coedges: &[cadio_model::Coedge],
    mut add: impl FnMut(cadio_model::Point3, Vector3) -> Option<()>,
) -> Option<()> {
    for coedge in coedges {
        let edge = body.edge(coedge.edge)?;
        let curve = body.curve(edge.curve)?;
        let sign = coedge.sense.sign() * body.edge_curve_sense(edge).sign();
        if let cadio_model::CurveDef::Nurbs(spline) = curve {
            let mut samples = super::spline_samples(spline);
            while let Some((point, tangent, weight)) = if sign < 0. {
                samples.next_back()
            } else {
                samples.next()
            } {
                add(
                    cadio_model::Point3::default() + point,
                    tangent * (sign * weight),
                )?;
            }
        } else {
            for (node, weight) in super::GAUSS16 {
                let t = (1. + sign * node) * 0.5;
                let tangent = crate::surface_eval::generator_derivatives(curve, t).0;
                add(curve.point_at(t), tangent * (sign * weight * 0.5))?;
            }
        }
    }
    Some(())
}
