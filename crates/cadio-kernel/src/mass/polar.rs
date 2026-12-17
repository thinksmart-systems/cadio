//! Integrate a trimmed polar chart without making its volume depend on mesh rows.
use super::{Body, Face, GAUSS, spans};
use crate::nurbs;
use cadio_model::{NurbsSurface, Vector3};

/// Sweep the oriented trim to the collapsed side of the parameter rectangle.
/// Each segment contributes a signed strip. The short angular step across a
/// seam belongs to the same strip as an ordinary interior step.
/// For loops away from the pole the overlapping strips cancel.
pub(super) fn terms(body: &Body, face: &Face, patch: &NurbsSurface) -> Option<(f64, f64)> {
    let (us, vs) = patch.domain();
    let (along_u, side) = nurbs::polar_axis(patch)?;
    let (angles, radial, knots) = if along_u {
        (us, vs, &patch.knots_v)
    } else {
        (vs, us, &patch.knots_u)
    };
    let pole = radial[side];
    let period = angles[1] - angles[0];
    let tolerance = body.tolerance.linear().max(face.tolerance.linear());
    let rings = crate::tessellate::rings_of(body, face, body.tolerance);
    if rings.len() != face.loops.len() {
        return None;
    }
    let project = |p| {
        let (u, v) = nurbs::invert(patch, p, tolerance)?;
        Some(if along_u { (u, v) } else { (v, u) })
    };

    let mut area = 0.;
    let mut flux = 0.;
    let sign = if along_u {
        face.sense.sign()
    } else {
        -face.sense.sign()
    };
    for rim in &rings {
        let mut prev = project(*rim.last()?)?;
        for &p in rim {
            let next = project(p)?;
            let delta = next.0 - prev.0;
            let step = delta - period * (delta / period).round();
            let mid = angles[0] + (prev.0 + 0.5 * step - angles[0]).rem_euclid(period);
            let start = 0.5 * (prev.1 + next.1);
            prev = next;
            let weight = sign * step * (pole - start).signum();
            for (low, high) in spans(knots, pole.min(start), pole.max(start)) {
                let half = 0.5 * (high - low);
                for (node, w) in GAUSS {
                    let r = low + half * (1. + node);
                    let (u, v) = if along_u { (mid, r) } else { (r, mid) };
                    let (at, du, dv) = nurbs::evaluate(patch, u, v);
                    let normal = du.cross(dv);
                    let scale = weight * half * w;
                    area += scale * normal.length();
                    flux += scale * Vector3::from(at).dot(normal);
                }
            }
        }
    }
    (area > 0.).then_some((area, flux / 3.))
}
