//! Imprint tangent lines and check the retained material on both sides of each contact.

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

type ProbePair = [(f64, f64); 2];

/// Lines are imprinted. A circular contact can lie on a seam, so its sides
/// can be retained by different faces on the same supporting surface.
#[derive(Clone)]
enum Incident {
    Line {
        origins: [usize; 2],
        probes: [ProbePair; 2],
    },
    Circle(Box<([SurfaceDef; 2], CurveDef)>),
}

#[derive(Clone)]
pub(super) struct TangentContact {
    operands: [usize; 2],
    incident: Incident,
    // Parameter spans kept on either side, for each of the two operands.
    retained: [[Vec<(f64, f64)>; 2]; 2],
}

fn probes(
    surface: &SurfaceDef,
    p: Point2,
    along: Vector3,
    tol: Tolerance,
    trim: Option<&crate::classify::PreparedFaceTrim<'_>>,
) -> Option<ProbePair> {
    let sample = surface.eval(p.x, p.y);
    let (u, v) = (-along.dot(sample.dv), along.dot(sample.du));
    let length = (sample.du * u + sample.dv * v).length();
    if !length.is_finite() || length <= 0. {
        return None;
    }
    let mut step = 8. * tol.linear() / length;
    // A fixed offset can step across the rim of a narrow surviving strip.
    if let Some(trim) = trim {
        let speed = u.hypot(v);
        step = trim.probe_step((p.x, p.y), step * speed) / speed;
    }
    Some([
        (p.x - step * u, p.y - step * v),
        (p.x + step * u, p.y + step * v),
    ])
}

impl TangentContact {
    pub(super) fn line(
        operands: [usize; 2],
        origins: [usize; 2],
        (a, ca): (&SurfaceDef, &SplitCurve),
        (b, cb): (&SurfaceDef, &SplitCurve),
        tol: Tolerance,
    ) -> Option<Self> {
        let along = ca.curve_3d.point_at(1.) - ca.curve_3d.point_at(0.);
        let probes = [
            probes(a, ca.pcurve.point_at(0.5), along, tol, None)?,
            probes(b, cb.pcurve.point_at(0.5), along, tol, None)?,
        ];
        Some(Self {
            operands,
            incident: Incident::Line { origins, probes },
            retained: Default::default(),
        })
    }

    pub(super) fn circle(
        operands: [usize; 2],
        a: &SurfaceDef,
        b: &SurfaceDef,
        arc: CurveDef,
    ) -> Self {
        Self {
            operands,
            incident: Incident::Circle(Box::new(([a.clone(), b.clone()], arc))),
            retained: Default::default(),
        }
    }

    pub(super) fn mark_and_check_pinch(
        &mut self,
        operand: usize,
        origin: usize,
        body: &Body,
        face: &Face,
        tol: Tolerance,
    ) -> Option<bool> {
        let Some(i) = self.operands.iter().position(|&owner| owner == operand) else {
            return Some(false);
        };
        let side = &mut self.retained[i];
        let epsilon = match &self.incident {
            Incident::Line { origins, probes } => {
                if origins[i] != origin {
                    return Some(false);
                }
                let trim = crate::classify::PreparedFaceTrim::new(body, face, tol)?;
                for (spans, uv) in side.iter_mut().zip(probes[i]) {
                    if trim.contains_uv(uv) {
                        spans.push((0., 1.));
                    }
                }
                0.
            }
            Incident::Circle(data) => {
                let (surfaces, arc) = data.as_ref();
                let surface = &surfaces[i];
                if body.surface(face.surface)? != surface {
                    return Some(false);
                }
                let CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    span,
                    ..
                } = arc
                else {
                    return None;
                };
                let trim = crate::classify::PreparedFaceTrim::new(body, face, tol)?;
                let path = pcurve::project_within(surface, arc, tol.linear())?;
                let stops = crate::face_split::contact_stops(body, face, &trim, &path, tol)?;
                let epsilon = tol.linear() / (radius * span.abs());
                for pair in stops.windows(2) {
                    let (lo, hi) = (pair[0], pair[1]);
                    if hi - lo <= epsilon {
                        continue;
                    }
                    let t = (lo + hi) * 0.5;
                    let along = normal.cross(arc.point_at(t) - *centre);
                    for (spans, uv) in side.iter_mut().zip(probes(
                        surface,
                        path.point_at(t),
                        along,
                        tol,
                        Some(&trim),
                    )?) {
                        if trim.contains_uv(uv) {
                            spans.push((lo, hi));
                        }
                    }
                }
                epsilon
            }
        };
        // A pinch requires all four sheets over the same stretch. Its first
        // parameter must be the start of one of the retained spans.
        let sides = self.retained.iter().flatten();
        Some(sides.clone().flatten().any(|&(start, _)| {
            sides.clone().all(|spans| {
                spans
                    .iter()
                    .any(|&(lo, hi)| lo <= start && hi - start > epsilon)
            })
        }))
    }
}
