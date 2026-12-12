use super::{ChordalPatchSampler, Point3, Sense, Tolerance, Triangle};
use crate::nurbs::{PolarRim, evaluate};
use cadio_model::NurbsSurface;

/// Keep the neighbouring face's exact boundary samples. Follow each meridian
/// inward to one common vertex, with winding set by the UV walk and face sense.
pub(super) fn mesh(
    surface: &NurbsSurface,
    sense: Sense,
    tolerance: Tolerance,
    rim: &[Point3],
    polar: PolarRim,
) -> Vec<Triangle> {
    let (nu, nv) = ChordalPatchSampler::new(tolerance).iso_steps(surface);
    let steps = if polar.along_u { nv } else { nu }.max(1);
    let point = |angle, radial| {
        let (u, v) = polar.uv(angle, radial);
        evaluate(surface, u, v).0
    };
    let apex = point(polar.angles[0], polar.pole);
    let mut outer = rim.to_vec();
    let mut triangles = Vec::new();
    let mut push = |a, b, c| {
        triangles.push(if polar.forward == (sense == Sense::Forward) {
            Triangle { a, b, c }
        } else {
            Triangle { a, b: c, c: b }
        });
    };
    // The sampler counts straight spans, but a crease need not land on a uniform row.
    let (u, v) = surface.domain();
    let mut rows = if polar.along_u {
        super::c0_interior_knots(&surface.knots_v, surface.degree_v, v)
    } else {
        super::c0_interior_knots(&surface.knots_u, surface.degree_u, u)
    };
    rows.extend((1..steps).map(|i| polar.rim + (polar.pole - polar.rim) * i as f64 / steps as f64));
    rows.sort_by(f64::total_cmp);
    rows.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);
    if polar.pole < polar.rim {
        rows.reverse();
    }
    for radial in rows {
        let inner: Vec<_> = polar
            .angles
            .iter()
            .map(|&angle| point(angle, radial))
            .collect();
        for i in 0..outer.len() {
            let j = (i + 1) % outer.len();
            push(outer[i], outer[j], inner[j]);
            push(outer[i], inner[j], inner[i]);
        }
        outer = inner;
    }
    for i in 0..outer.len() {
        push(outer[i], outer[(i + 1) % outer.len()], apex);
    }
    triangles
}
