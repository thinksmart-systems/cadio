//! Restrict a circle of contact to both parameter boxes before reporting it.
use super::*;
use std::f64::consts::TAU;

pub(super) fn contact(
    patches: [(&SurfaceDef, Domain); 2],
    centre: Point3,
    axis: Vector3,
    radius: f64,
    tolerance: Tolerance,
) -> SsiOutcome {
    // Membership changes only at a meridian limit or a side of the
    // planar rectangle. Include narrow arcs even between sample stations.
    let mut stops = vec![0., TAU];
    let (x, y) = CurveDef::basis(axis);
    for (surface, d) in patches {
        if let SurfaceDef::Plane { origin, normal } = surface {
            let (u, v) = CurveDef::basis(*normal);
            for (dir, bounds) in [(u, [d.u0, d.u1]), (v, [d.v0, d.v1])] {
                let phase = dir.dot(y).atan2(dir.dot(x));
                for limit in bounds {
                    let distance = limit - (centre - *origin).dot(dir);
                    // A side just outside the circle can still admit its extremum
                    // within tolerance. It cannot admit the entire adjoining arc.
                    if distance.abs() <= radius + tolerance.linear() {
                        let angle = (distance / radius).clamp(-1., 1.).acos();
                        for sign in [-1., 1.] {
                            stops.push((phase + sign * angle).rem_euclid(TAU));
                        }
                    }
                }
            }
        } else {
            for u in [d.u0, d.u1] {
                let radial = surface.eval(u, d.v0).point;
                stops.push(CurveDef::angle_of(centre, axis, radial).rem_euclid(TAU));
            }
        }
    }
    stops.sort_by(f64::total_cmp);
    let shared = |p| {
        patches
            .iter()
            .all(|&(s, d)| on_patch(s, d, p, tolerance.linear()))
    };
    let mut arcs = Vec::new();
    for bounds in stops.windows(2) {
        let span = bounds[1] - bounds[0];
        let arc = CurveDef::Circle {
            centre,
            normal: axis,
            radius,
            start: bounds[0],
            span,
        };
        if span * radius > tolerance.linear() && shared(arc.point_at(0.5)) {
            arcs.push(arc);
        }
    }
    if !arcs.is_empty() {
        return SsiOutcome::TangentCircle { arcs };
    }
    let circle = CurveDef::circle(centre, axis, radius);
    for angle in stops {
        let point = circle.point_at(angle / TAU);
        if shared(point) {
            let (s, d) = patches[0];
            if let Some(p) = s.closest_point(point, Some(d), tolerance.linear()) {
                return SsiOutcome::TangentPoint {
                    point,
                    normal: s.eval(p.u, p.v).normal,
                };
            }
        }
    }
    SsiOutcome::Disjoint
}
