//! Clipping a tangency line to both trimmed faces and stating its cuts.

use super::*;

fn point_on_trimmed_face(
    trim: &crate::classify::PreparedFaceTrim<'_>,
    surface: &SurfaceDef,
    domain: Domain,
    point: Point3,
    tolerance: Tolerance,
) -> bool {
    surface
        .invert(point, Some(domain), tolerance.linear())
        .is_some_and(|uv| trim.contains_uv(uv))
}

fn patch_bounds(surface: &SurfaceDef, domain: Domain) -> Option<Aabb3> {
    const SAMPLES: usize = 5;
    let mut points = Vec::with_capacity((SAMPLES + 1) * (SAMPLES + 1));
    for row in 0..=SAMPLES {
        let u = domain.u0 + (domain.u1 - domain.u0) * (row as f64 / SAMPLES as f64);
        for column in 0..=SAMPLES {
            let v = domain.v0 + (domain.v1 - domain.v0) * (column as f64 / SAMPLES as f64);
            let point = surface.eval(u, v).point;
            if !(point.x.is_finite() && point.y.is_finite() && point.z.is_finite()) {
                return None;
            }
            points.push(point);
        }
    }
    Aabb3::from_points(points)
}

fn clip_to_box(origin: Point3, direction: Vector3, bounds: Aabb3) -> Option<(f64, f64)> {
    let component = |vector: Vector3, axis: usize| match axis {
        0 => vector.x,
        1 => vector.y,
        _ => vector.z,
    };
    let mut low = f64::NEG_INFINITY;
    let mut high = f64::INFINITY;
    for axis in 0..3 {
        let start = component(Vector3::from(origin), axis);
        let along = component(direction, axis);
        let lower = component(Vector3::from(bounds.min), axis);
        let upper = component(Vector3::from(bounds.max), axis);
        if along.abs() <= f64::EPSILON {
            if start < lower || start > upper {
                return None;
            }
            continue;
        }
        let first = (lower - start) / along;
        let second = (upper - start) / along;
        low = low.max(first.min(second));
        high = high.min(first.max(second));
    }
    (low <= high && low.is_finite() && high.is_finite()).then_some((low, high))
}

/// The stretch of a tangency line inside both patches' boxes. Each box is grown by the caller's
/// margin and a fraction of its own size, because a sampled grid misses a curved patch's extreme.
fn shared_clip(
    origin: Point3,
    direction: Vector3,
    bounds_a: Aabb3,
    bounds_b: Aabb3,
    margin: f64,
) -> Option<(f64, f64)> {
    let grown = |bounds: Aabb3| bounds.expanded(margin + 0.05 * bounds.diagonal());
    let (low_a, high_a) = clip_to_box(origin, direction, grown(bounds_a))?;
    let (low_b, high_b) = clip_to_box(origin, direction, grown(bounds_b))?;
    let low = low_a.max(low_b);
    let high = high_a.min(high_b);
    (low <= high).then_some((low, high))
}

/// The two cuts a tangency line states on its faces, clipped to the shared extent of both
/// trimmed charts.
#[allow(clippy::too_many_arguments)]
pub(super) fn tangent_line_cuts(
    body_a: &Body,
    face_a: &Face,
    surface_a: &SurfaceDef,
    domain_a: Domain,
    body_b: &Body,
    face_b: &Face,
    surface_b: &SurfaceDef,
    domain_b: Domain,
    origin: Point3,
    direction: Vector3,
    tolerance: Tolerance,
) -> Option<(SplitCurve, SplitCurve)> {
    let dir = direction.normalized()?;
    let bounds_a = patch_bounds(surface_a, domain_a)?;
    let bounds_b = patch_bounds(surface_b, domain_b)?;
    let (low, high) = shared_clip(origin, dir, bounds_a, bounds_b, tolerance.linear())?;
    if !(low.is_finite() && high.is_finite()) || high < low {
        return None;
    }
    let trim_a = crate::classify::PreparedFaceTrim::new(body_a, face_a, tolerance)?;
    let trim_b = crate::classify::PreparedFaceTrim::new(body_b, face_b, tolerance)?;
    let feasible = |t: f64| {
        let point = origin + dir * t;
        point_on_trimmed_face(&trim_a, surface_a, domain_a, point, tolerance)
            && point_on_trimmed_face(&trim_b, surface_b, domain_b, point, tolerance)
    };
    const SAMPLES: usize = 128;
    let at = |step: usize| low + (high - low) * (step as f64 / SAMPLES as f64);
    let mut first: Option<usize> = None;
    let mut last: Option<usize> = None;
    for step in 0..=SAMPLES {
        if feasible(at(step)) {
            if first.is_none() {
                first = Some(step);
            }
            last = Some(step);
        }
    }
    let (Some(first), Some(last)) = (first, last) else {
        return None;
    };
    let mut start_t = at(first);
    if first > 0 {
        let mut outside = at(first - 1);
        let mut inside = start_t;
        for _ in 0..64 {
            let mid = 0.5 * (outside + inside);
            if feasible(mid) {
                inside = mid;
            } else {
                outside = mid;
            }
        }
        start_t = inside;
    }
    let mut end_t = at(last);
    if last < SAMPLES {
        let mut inside = end_t;
        let mut outside = at(last + 1);
        for _ in 0..64 {
            let mid = 0.5 * (inside + outside);
            if feasible(mid) {
                inside = mid;
            } else {
                outside = mid;
            }
        }
        end_t = inside;
    }
    // Containment admits points just outside the bounded supports. Trim
    // that allowance off the cut before it becomes an imprint vertex.
    let projected = |t: f64, surface: &SurfaceDef, domain| {
        let point = origin + dir * t;
        let foot = surface.closest_point(point, Some(domain), tolerance.linear())?;
        Some((foot.point - origin).dot(dir))
    };
    for (surface, domain) in [(surface_a, domain_a), (surface_b, domain_b)] {
        start_t = start_t.max(projected(start_t, surface, domain)?);
        end_t = end_t.min(projected(end_t, surface, domain)?);
    }
    if end_t - start_t <= tolerance.linear() {
        return None;
    }
    let start = origin + dir * start_t;
    let end = origin + dir * end_t;
    let curve = CurveDef::line(start, end);
    let pcurve_on = |surface: &SurfaceDef| {
        crate::pcurve::curve_on(surface, &curve)
            .filter(|pc| crate::pcurve::agrees(surface, &curve, pc, tolerance.linear()))
            .or_else(|| super::sampled_pcurve(surface, &curve, tolerance))
    };
    let pcurve_a = pcurve_on(surface_a)?;
    let pcurve_b = pcurve_on(surface_b)?;
    Some((
        SplitCurve::new(curve.clone(), pcurve_a, false),
        SplitCurve::new(curve, pcurve_b, false),
    ))
}

/// A cut cannot leave two material walls touching along an interior line.
/// A tangency on a real rim or on a discarded cell need not pinch the stock.
pub(super) struct CutContact {
    origins: [usize; 2],
    probes: [[(f64, f64); 2]; 2],
    retained: [[bool; 2]; 2],
}

impl CutContact {
    pub(super) fn new(
        origins: [usize; 2],
        stock: (&SurfaceDef, &SplitCurve),
        tool: (&SurfaceDef, &SplitCurve),
        tol: Tolerance,
    ) -> Option<Self> {
        // The two faces can use different coordinates and scales. Pick
        // points on either side in each original chart, outside rim tolerance.
        let probes = |(surface, cut): (&SurfaceDef, &SplitCurve)| {
            let p = cut.pcurve.point_at(0.5);
            let along = cut.curve_3d.point_at(1.) - cut.curve_3d.point_at(0.);
            let sample = surface.eval(p.x, p.y);
            let (u, v) = (-along.dot(sample.dv), along.dot(sample.du));
            let length = (sample.du * u + sample.dv * v).length();
            if !length.is_finite() || length <= 0. {
                return None;
            }
            let step = 8. * tol.linear() / length;
            Some([
                (p.x - step * u, p.y - step * v),
                (p.x + step * u, p.y + step * v),
            ])
        };
        Some(Self {
            origins,
            probes: [probes(stock)?, probes(tool)?],
            retained: [[false; 2]; 2],
        })
    }

    pub(super) fn pinches(
        &mut self,
        side: Side,
        origin: usize,
        body: &Body,
        face: &Face,
        tol: Tolerance,
    ) -> Option<bool> {
        let i = usize::from(side == Side::Right);
        if self.origins[i] != origin {
            return Some(false);
        }
        // Imprinting can separate the two probes into different cells.
        let trim = crate::classify::PreparedFaceTrim::new(body, face, tol)?;
        for (covered, uv) in self.retained[i].iter_mut().zip(self.probes[i]) {
            *covered |= trim.contains_uv(uv);
        }
        Some(self.retained == [[true; 2]; 2])
    }
}
