use super::{
    ChordalPatchSampler, Point3, Sense, Tolerance, Triangle, c0_interior_knots, uniform_positions,
};
use crate::nurbs::{PolarRim, evaluate};
use cadio_model::NurbsSurface;

/// The cached outer rim constrains only the first strip. Interior rows
/// follow the surface's angular resolution and include its crease lines.
pub(super) fn mesh(
    surface: &NurbsSurface,
    sense: Sense,
    tolerance: Tolerance,
    rim: &[Point3],
    polar: PolarRim,
) -> Vec<Triangle> {
    let (nu, nv) = ChordalPatchSampler::new(tolerance).iso_steps(surface);
    let (u, v) = surface.domain();
    let us = c0_interior_knots(&surface.knots_u, surface.degree_u, u);
    let vs = c0_interior_knots(&surface.knots_v, surface.degree_v, v);
    let (angular, count, steps, mut angles, mut rows) = if polar.along_u {
        (u, nu, nv, us, vs)
    } else {
        (v, nv, nu, vs, us)
    };
    rows.extend((1..steps).map(|i| polar.rim + (polar.pole - polar.rim) * i as f64 / steps as f64));
    rows.sort_by(f64::total_cmp);
    rows.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);
    if polar.pole < polar.rim {
        rows.reverse();
    }

    // Work in distance around one turn starting at the first cached point.
    let period = angular[1] - angular[0];
    let increasing = ((polar.pole > polar.rim) == polar.along_u) == polar.forward;
    let sign = if increasing { 1. } else { -1. };
    let start = polar.angles[0];
    let distance = |a: f64| ((a - start) * sign).rem_euclid(period);
    let outer: Vec<_> = polar.angles.iter().copied().map(distance).collect();
    angles.extend(uniform_positions(angular, count.max(4)));
    let mut samples: Vec<_> = angles
        .into_iter()
        .map(distance)
        .chain(outer.iter().copied())
        .collect();
    samples.sort_by(f64::total_cmp);
    samples.dedup_by(|a, b| (*a - *b).abs() <= 1e-12 * period);
    samples.retain(|d| period - d > 1e-12 * period);
    let point = |angle, radial| {
        let (u, v) = polar.uv(angle, radial);
        evaluate(surface, u, v).0
    };
    let apex = point(start, polar.pole);
    let mut triangles = Vec::new();
    let mut push = |a, b, c| {
        triangles.push(if polar.forward == (sense == Sense::Forward) {
            Triangle { a, b, c }
        } else {
            Triangle { a, b: c, c: b }
        });
    };
    let mut previous = rim.to_vec();
    let mut positions = &outer;
    for radial in rows {
        let inner: Vec<_> = samples
            .iter()
            .map(|d| {
                let angle = angular[0] + (start + sign * d - angular[0]).rem_euclid(period);
                point(angle, radial)
            })
            .collect();
        let mut i = 0;
        for j in 0..inner.len() {
            let next = (j + 1) % inner.len();
            let end = samples.get(j + 1).copied().unwrap_or(period);
            if positions.get(i + 1).copied().unwrap_or(period) <= end + 1e-12 * period {
                let k = (i + 1) % previous.len();
                push(previous[i], previous[k], inner[next]);
                push(previous[i], inner[next], inner[j]);
                i = k;
            } else {
                push(previous[i], inner[next], inner[j]);
            }
        }
        previous = inner;
        positions = &samples;
    }
    for i in 0..previous.len() {
        push(previous[i], previous[(i + 1) % previous.len()], apex);
    }
    triangles
}
