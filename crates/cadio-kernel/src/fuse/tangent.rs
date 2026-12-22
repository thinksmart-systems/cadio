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
    let (low, high) = crate::ssi::line_interval(
        surface_a, domain_a, surface_b, domain_b, origin, dir, tolerance,
    )?;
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
