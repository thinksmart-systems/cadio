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
    for step in 1..steps {
        let radial = polar.rim + (polar.pole - polar.rim) * step as f64 / steps as f64;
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
