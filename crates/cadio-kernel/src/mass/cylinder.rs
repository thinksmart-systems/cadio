use super::*;

/// A cylindrical patch's area and its `∫ n dA`, both from the loop in the cylinder's own
/// `(theta, x)` coordinates.
///
/// On a cylinder `dA = r dtheta dx`, so the area is `−r ∮ x dtheta` and the normal integral is
/// `r (u ∮ sin(theta) dx - v ∮ cos(theta) dx)` by Green's theorem, with `u, v` the circle's own
/// frame. Both are closed-form line integrals over the boundary curves the face already carries;
/// the sampling is only in how finely each curve is walked.
pub(super) fn cylinder_patch(
    body: &Body,
    face: &Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
) -> Option<(f64, Vector3)> {
    cylinder_patch_with(body, face, origin, axis, radius, PATCH_STEPS)
}

/// Only non-spline edges use a sampled walk. Spline spans can be
/// arbitrarily short and must be integrated individually.
const PATCH_STEPS: usize = 8192;

fn cylinder_patch_with(
    body: &Body,
    face: &Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    steps: usize,
) -> Option<(f64, Vector3)> {
    // Integrate -z dθ along each oriented edge, including full turns. Never
    // connect independent rims or the arbitrary starts of periodic curves.
    let mut area = 0.;
    let mut normal = Vector3::ZERO;
    let steps = steps.max(4);
    for coedge in face.loops.iter().flat_map(|ring| &ring.coedges) {
        let edge = body.edge(coedge.edge)?;
        let curve = body.curve(edge.curve)?;
        let sample = |t| {
            let offset = curve.point_at(t) - origin;
            (offset.cross(axis).normalized(), offset.dot(axis))
        };
        let direction = coedge.sense.sign() * body.edge_curve_sense(edge).sign();
        if let CurveDef::Nurbs(spline) = curve {
            for (point, tangent, weight) in spline_samples(spline) {
                let offset = point - Vector3::from(origin);
                let across = offset.cross(axis);
                let unit = across.normalized()?;
                // dθ = (axis × offset) · dr / |axis × offset|².
                let dtheta = -across.dot(tangent) / across.dot(across);
                area -= direction * weight * offset.dot(axis) * dtheta;
                normal = normal + unit * (direction * weight * tangent.dot(axis));
            }
            continue;
        }
        let mut previous = sample(0.);
        for step in 1..=steps {
            let next = sample(step as f64 / steps as f64);
            let (a, b) = (previous.0?, next.0?);
            let turn = axis.dot(a.cross(b)).atan2(a.dot(b));
            area -= direction * (previous.1 + next.1) * 0.5 * turn;
            normal = normal + (a + b) * (direction * (next.1 - previous.1) * 0.5);
            previous = next;
        }
    }
    Some((radius * area.abs(), normal * (radius * area.signum())))
}

/// The area of one trimmed cylindrical face, walked at a chosen fineness, so a test can measure
/// the convergence of the path the body's mass actually takes.
#[doc(hidden)]
pub fn patch_area_with_steps(body: &Body, face: usize, steps: usize) -> Option<f64> {
    let face = body.shells.first()?.faces.get(face)?;
    let Some(SurfaceDef::Cylinder {
        origin,
        axis,
        radius,
    }) = body.surface(face.surface)
    else {
        return None;
    };
    cylinder_patch_with(body, face, *origin, *axis, *radius, steps).map(|(area, _)| area)
}
