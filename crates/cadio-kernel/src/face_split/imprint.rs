//! PCurve imprinting and 2D parameter-space intersection refinement.

use super::*;

// ---------------------------------------------------------------------------------------------
// Imprinting
// ---------------------------------------------------------------------------------------------

/// Cross every cut with every rim and with every other cut, recording each parameter found on both
/// sides of the meeting.
pub(super) fn imprint(cuts: &mut [Source], boundary: &mut [Source], chart: &Chart) {
    let mut hits: Vec<(bool, usize, f64)> = Vec::new();
    for (cut, source) in cuts.iter().enumerate() {
        for (rim, rim_source) in boundary.iter().enumerate() {
            for (at_cut, at_rim) in intersections(&source.pcurve, &rim_source.pcurve, chart) {
                hits.push((true, cut, at_cut));
                hits.push((false, rim, at_rim));
            }
        }
    }
    for one in 0..cuts.len() {
        for other in one + 1..cuts.len() {
            for (at_one, at_other) in intersections(&cuts[one].pcurve, &cuts[other].pcurve, chart) {
                hits.push((true, one, at_one));
                hits.push((true, other, at_other));
            }
        }
    }
    // A cut that **ends** on a rim is an incidence too. The crossing test states where two curves
    // cross, and a cut that stops on the boundary touches it without crossing it — which is the
    // ordinary shape of a cut clipped to the piece of chart a face states.
    for (cut, source) in cuts.iter().enumerate() {
        for end in [0.0, 1.0] {
            let at = source.pcurve.point_at(end);
            for (rim, rim_source) in boundary.iter().enumerate() {
                let Some(param) = nearest_parameter(&rim_source.pcurve, at, chart) else {
                    continue;
                };
                if chart.apart(rim_source.pcurve.point_at(param), at) > NODE_MERGE {
                    continue;
                }
                hits.push((true, cut, end));
                hits.push((false, rim, param));
            }
        }
    }
    // The same the other way round: a rim that ends in the middle of a cut is an incidence too, and
    // it is the ordinary shape of a rim clipped to the piece of chart the cut divides.
    for (rim, rim_source) in boundary.iter().enumerate() {
        for end in [0.0, 1.0] {
            let at = rim_source.pcurve.point_at(end);
            for (cut, source) in cuts.iter().enumerate() {
                let Some(param) = nearest_parameter(&source.pcurve, at, chart) else {
                    continue;
                };
                if chart.apart(source.pcurve.point_at(param), at) > NODE_MERGE {
                    continue;
                }
                hits.push((true, cut, param));
                hits.push((false, rim, end));
            }
        }
    }
    // The same for one cut meeting another: a cut that is the piece of a longer crossing, clipped
    // to the chart, ends on the next piece rather than crossing it.
    for one in 0..cuts.len() {
        for other in 0..cuts.len() {
            if one == other {
                continue;
            }
            for end in [0.0, 1.0] {
                let at = cuts[one].pcurve.point_at(end);
                let Some(param) = nearest_parameter(&cuts[other].pcurve, at, chart) else {
                    continue;
                };
                if chart.apart(cuts[other].pcurve.point_at(param), at) > NODE_MERGE {
                    continue;
                }
                hits.push((true, one, end));
                hits.push((true, other, param));
            }
        }
    }
    for (is_cut, index, param) in hits {
        if !(param.is_finite() && (-1e-9..=1.0 + 1e-9).contains(&param)) {
            continue;
        }
        let param = param.clamp(0.0, 1.0);
        if is_cut {
            cuts[index].params.push(param);
        } else {
            boundary[index].params.push(param);
        }
    }
}

/// Parameters where a contact arc meets a trim, including its ends.
/// These delimit intervals for both clearance and retained-material queries.
pub(crate) fn contact_stops(
    body: &Body,
    face: &Face,
    trim: &crate::classify::PreparedFaceTrim<'_>,
    arc: &PCurve,
    tolerance: Tolerance,
) -> Option<Vec<f64>> {
    if let PCurve::Line2 { from, to } = arc {
        return Some(trim.segment_stops_uv((from.x, from.y), (to.x, to.y)));
    }
    let PCurve::Circle2 {
        centre,
        radius,
        start,
        span,
    } = arc
    else {
        return None;
    };
    let surface = body.surface(face.surface)?;
    let chart = Chart::new(surface, tolerance, face.domain);
    let (rims, _) = boundary_sources(body, face, surface, &chart, tolerance).ok()?;
    let mut stops = vec![0., 1.];
    // The imprint filter merges nearby nodes. It can discard both ends of
    // a shallow secant, so intersect straight spans directly for trim queries.
    let secant = |from: Point2, to: Point2, stops: &mut Vec<f64>| {
        let dx = to.x - from.x;
        let dy = to.y - from.y;
        let length = dx.hypot(dy);
        if length == 0. {
            return;
        }
        let (u, v) = (dx / length, dy / length);
        let (x, y) = (centre.x - from.x, centre.y - from.y);
        let normal = (x * v - y * u).abs();
        if normal > *radius {
            return;
        }
        let offset = ((radius - normal) * (radius + normal)).sqrt();
        let foot = x * u + y * v;
        for d in [foot - offset, foot + offset] {
            if (0.0..=length).contains(&d) {
                let angle = (d * v - y).atan2(d * u - x);
                let t = ((angle - start) * span.signum()).rem_euclid(std::f64::consts::TAU)
                    / span.abs();
                if t < 1. {
                    stops.push(t);
                }
            }
        }
    };
    for rim in rims {
        match &rim.pcurve {
            PCurve::Line2 { from, to } => secant(*from, *to, &mut stops),
            PCurve::Nurbs2(c) if c.degree == 1 => {
                for (i, pair) in c.control.windows(2).enumerate() {
                    if c.knots[i + 1] < c.knots[i + 2] {
                        secant(pair[0], pair[1], &mut stops);
                    }
                }
            }
            other => stops.extend(
                intersections(arc, other, &chart)
                    .into_iter()
                    .map(|(t, _)| t),
            ),
        }
    }
    stops.sort_by(f64::total_cmp);
    Some(stops)
}

/// Every parameter pair at which two chart curves meet.
fn intersections(one: &PCurve, other: &PCurve, chart: &Chart) -> Vec<(f64, f64)> {
    if let (
        PCurve::Circle2 {
            centre: a,
            radius: r,
            ..
        },
        PCurve::Circle2 {
            centre: b,
            radius: s,
            ..
        },
    ) = (one, other)
        && chart.period == (None, None)
    {
        let d = a.distance(*b);
        if d == 0. || d > r + s || d < (r - s).abs() {
            return vec![];
        }
        let u = (b.x - a.x) / d;
        let v = (b.y - a.y) / d;
        let along = (d + (r - s) * (r + s) / d) * 0.5;
        let height = ((r + s + d) * (r + s - d) * (d + (r - s)) * (d - (r - s))).sqrt() / (2. * d);
        let point = |h: f64| {
            let pt = Point2::new(a.x + u * along - v * h, a.y + v * along + u * h);
            let locate = |curve: &PCurve| {
                let t = nearest_parameter(curve, pt, chart)?;
                (chart.apart(pt, curve.point_at(t)) <= 1.).then_some(t)
            };
            Some((locate(one)?, locate(other)?))
        };
        let mut found = Vec::new();
        found.extend(point(height));
        if height > 0. {
            found.extend(point(-height));
        }
        return found;
    }
    let left = samples(one, chart);
    let right = samples(other, chart);
    if left.len() < 2 || right.len() < 2 {
        return Vec::new();
    }
    let left_boxes: Vec<(usize, Aabb3)> = (0..left.len() - 1)
        .map(|index| (index, segment_box(left[index].1, left[index + 1].1)))
        .collect();
    let right_boxes: Vec<(usize, Aabb3)> = (0..right.len() - 1)
        .map(|index| (index, segment_box(right[index].1, right[index + 1].1)))
        .collect();
    let pairs = Bvh::build(&left_boxes).overlap_pairs(&Bvh::build(&right_boxes));
    let mut found: Vec<(f64, f64)> = Vec::new();
    for (first, second) in pairs {
        let (from, to) = (left[first].0, left[first + 1].0);
        let (start, end) = (right[second].0, right[second + 1].0);
        let (p, q) = (left[first].1, left[first + 1].1);
        let (r, s) = (right[second].1, right[second + 1].1);
        if !segments_touch(p, q, r, s, chart) {
            continue;
        }
        let Some((along, along_other)) = segment_parameters(p, q, r, s) else {
            continue;
        };
        let seed = (
            from + (to - from) * along,
            start + (end - start) * along_other,
        );
        if let Some(meeting) = refine(one, other, seed, chart)
            && (crossing(one, other, meeting.0, chart) || crossing(other, one, meeting.1, chart))
        {
            found.push(meeting);
        }
    }
    found.sort_by(|left, right| left.0.total_cmp(&right.0).then(left.1.total_cmp(&right.1)));
    found.dedup_by(|left, right| {
        (left.0 - right.0).abs() <= 1e-9 && (left.1 - right.1).abs() <= 1e-9
    });
    found
}

/// Whether moving along `one` from `at` separates it from `other`. Probe in both orders since
/// a step on a short trim can still lie within the merging distance of a much longer one.
///
/// Two curves that share a locus meet at every point of the stretch they share, and the sampler
/// hands that pair to the exact predicates at each of its own steps: one cylinder standing on a
/// plate gave 511 imprinted nodes where there were two real ones, which is what made the partition
/// crawl. A meeting is an imprint node only when the curves stand apart just either side of it.
///
/// The curves are compared by *distance*, not by their parameters: a stretch can be walked the
/// opposite way or at a different speed and still be one locus, and stepping both curves by the
/// same amount would then call it a crossing.
fn crossing(one: &PCurve, other: &PCurve, at: f64, chart: &Chart) -> bool {
    const STEP: f64 = 1e-3;
    let mut off_stretch = 0usize;
    for toward in [-STEP, STEP] {
        let here = one.point_at((at + toward).clamp(0.0, 1.0));
        let apart = nearest_parameter(other, here, chart)
            .is_none_or(|param| chart.apart(other.point_at(param), here) > NODE_MERGE);
        if apart {
            off_stretch += 1;
        }
    }
    // One side is enough when the meeting sits at a curve's own end: a rim stops on a cut there.
    let at_end = at <= STEP || at >= 1.0 - STEP;
    off_stretch == 2 || (at_end && off_stretch == 1)
}

fn segment_box(from: Point2, to: Point2) -> Aabb3 {
    Aabb3::new(
        Point3::new(from.x.min(to.x), from.y.min(to.y), 0.0),
        Point3::new(from.x.max(to.x), from.y.max(to.y), 0.0),
    )
}

/// Whether two chart segments meet: a proper crossing, or an end that lands on the other segment
/// within the chart's own tolerance.
///
/// The exact orientations decide a crossing. They cannot decide a *touch*: a cut whose end is the
/// same point of the rim as one of the rim's own polyline samples has that end a few ulps off the
/// sample, and the four orientations then all carry one sign — the meeting exists, the sign test
/// does not see it. The end is therefore also measured against the other segment, in units of the
/// stated tolerance, and the Newton walk decides afterwards whether the two curves really meet.
fn segments_touch(p: Point2, q: Point2, r: Point2, s: Point2, chart: &Chart) -> bool {
    let first = orient2d(r, s, p);
    let second = orient2d(r, s, q);
    let third = orient2d(p, q, r);
    let fourth = orient2d(p, q, s);
    if ![first, second, third, fourth]
        .iter()
        .all(|value| value.is_finite())
    {
        return false;
    }
    if first * second <= 0.0 && third * fourth <= 0.0 {
        return true;
    }
    let near = |point: Point2, from: Point2, to: Point2| {
        chart.apart(point, nearest_on_segment(point, from, to)) <= NODE_MERGE
    };
    near(p, r, s) || near(q, r, s) || near(r, p, q) || near(s, p, q)
}

/// Compare straight runs in one lift of the chart. On a periodic
/// surface two complementary arcs can be straight in UV and share
/// both nodes, yet travel different distances or in opposite directions.
pub(super) fn same_chord(a: &PCurve, b: &PCurve, same: bool, chart: &Chart) -> bool {
    let (start, end) = (a.point_at(0.), a.point_at(1.));
    let (other, last) = if same {
        (b.point_at(0.), b.point_at(1.))
    } else {
        (b.point_at(1.), b.point_at(0.))
    };
    let du = (end.x - start.x) - (last.x - other.x);
    let dv = (end.y - start.y) - (last.y - other.y);
    if (du / chart.u_tol).hypot(dv / chart.v_tol) > 2. {
        return false;
    }
    let straight = |curve: &PCurve| match curve {
        PCurve::Line2 { .. } => true,
        PCurve::Nurbs2(spline) => {
            let from = curve.point_at(0.);
            let to = curve.point_at(1.);
            spline.control.iter().all(|&p| {
                let q = nearest_on_segment(p, from, to);
                ((p.x - q.x) / chart.u_tol).hypot((p.y - q.y) / chart.v_tol) <= 1.
            })
        }
        _ => false,
    };
    straight(a) && straight(b)
}

/// The point of a segment nearest `point`.
fn nearest_on_segment(point: Point2, from: Point2, to: Point2) -> Point2 {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = dx * dx + dy * dy;
    if !(length.is_finite() && length > 0.0) {
        return from;
    }
    let along = (((point.x - from.x) * dx + (point.y - from.y) * dy) / length).clamp(0.0, 1.0);
    Point2::new(from.x + dx * along, from.y + dy * along)
}

/// The parameters of the segment intersection inside each segment, clamped into it.
fn segment_parameters(p: Point2, q: Point2, r: Point2, s: Point2) -> Option<(f64, f64)> {
    let along = (q.x - p.x, q.y - p.y);
    let across = (s.x - r.x, s.y - r.y);
    let determinant = along.0 * across.1 - along.1 * across.0;
    if !determinant.is_finite() || determinant.abs() <= f64::MIN_POSITIVE {
        return None;
    }
    let offset = (r.x - p.x, r.y - p.y);
    let one = (offset.0 * across.1 - offset.1 * across.0) / determinant;
    let other = (offset.0 * along.1 - offset.1 * along.0) / determinant;
    if !one.is_finite() || !other.is_finite() {
        return None;
    }
    Some((one.clamp(0.0, 1.0), other.clamp(0.0, 1.0)))
}

/// The nearest exact meeting of two chart curves to a seed, by damped two-dimensional Newton on
/// `A(t) = B(s)`, accepted only where the two curves agree to within ten tolerances.
fn refine(one: &PCurve, other: &PCurve, seed: (f64, f64), chart: &Chart) -> Option<(f64, f64)> {
    let (mut at, mut other_at) = (seed.0.clamp(0.0, 1.0), seed.1.clamp(0.0, 1.0));
    let mut best = (f64::INFINITY, at, other_at);
    for _ in 0..24 {
        let left = one.point_at(at);
        let right = other.point_at(other_at);
        // The residual is measured on the surface, so a periodic parameter is folded by its period
        // exactly as `apart` folds it: a longitude a whole turn away is the same point, not a gap.
        let residual = (
            chart.wrapped(chart.period.0, left.x - right.x),
            chart.wrapped(chart.period.1, left.y - right.y),
        );
        let measure = chart.apart(left, right);
        if measure < best.0 {
            best = (measure, at, other_at);
        }
        if measure <= 1e-3 {
            break;
        }
        let along = tangent(one, at);
        let across = tangent(other, other_at);
        let determinant = along.0 * across.1 - across.0 * along.1;
        if !determinant.is_finite() || determinant.abs() <= f64::MIN_POSITIVE {
            break;
        }
        // A'(t)·dt − B'(s)·ds = −residual, so the right-hand side carries one minus and Cramer's
        // rule puts it on the first unknown's numerator: dropping it walks the wrong way along the
        // first curve and only damping hides that.
        let mut step = (
            -(residual.0 * across.1 - across.0 * residual.1) / determinant,
            (along.0 * residual.1 - residual.0 * along.1) / determinant,
        );
        if !step.0.is_finite() || !step.1.is_finite() {
            break;
        }
        let reach = step.0.abs().max(step.1.abs());
        if reach > 0.25 {
            step.0 *= 0.25 / reach;
            step.1 *= 0.25 / reach;
        }
        let mut accepted = false;
        for _ in 0..8 {
            let next = (
                (at + step.0).clamp(0.0, 1.0),
                (other_at + step.1).clamp(0.0, 1.0),
            );
            let next_measure = chart.apart(one.point_at(next.0), other.point_at(next.1));
            if next_measure < measure {
                at = next.0;
                other_at = next.1;
                accepted = true;
                break;
            }
            step.0 *= 0.5;
            step.1 *= 0.5;
        }
        if !accepted {
            break;
        }
    }
    (best.0 <= 10.0).then_some((best.1, best.2))
}

/// The curve's direction at `t`, by a central difference kept inside its domain.
fn tangent(curve: &PCurve, t: f64) -> (f64, f64) {
    let step = 1e-6;
    let low = (t - step).max(0.0);
    let high = (t + step).min(1.0);
    let span = high - low;
    if span <= 0.0 {
        return (0.0, 0.0);
    }
    let one = curve.point_at(low);
    let other = curve.point_at(high);
    ((other.x - one.x) / span, (other.y - one.y) / span)
}

/// A curve's polyline, subdivided until each chord stands within a few tolerances of the curve.
pub(super) fn samples(curve: &PCurve, chart: &Chart) -> Vec<(f64, Point2)> {
    let mut steps = match curve {
        PCurve::Line2 { .. } if chart.period.0.is_none() && chart.period.1.is_none() => 1,
        _ => 8,
    };
    loop {
        let points: Vec<(f64, Point2)> = (0..=steps)
            .map(|step| {
                let t = step as f64 / steps as f64;
                (t, curve.point_at(t))
            })
            .collect();
        let flat = points.windows(2).all(|pair| {
            let (from, to) = (pair[0], pair[1]);
            let chord = Point2::new((from.1.x + to.1.x) * 0.5, (from.1.y + to.1.y) * 0.5);
            let middle = curve.point_at((from.0 + to.0) * 0.5);
            chart.apart(chord, middle) <= 4.0
        });
        if flat || steps >= 512 {
            return points;
        }
        steps *= 2;
    }
}

/// The parameter on a chart curve nearest a point of the chart, by its own samples and a
/// golden-section refinement down to parameter precision. A fixed step count can move the end of a long edge.
pub(super) fn nearest_parameter(curve: &PCurve, at: Point2, chart: &Chart) -> Option<f64> {
    let sampled = samples(curve, chart);
    let step = 1.0 / (sampled.len() as f64 - 1.0).max(1.0);
    let (best, _) = sampled
        .into_iter()
        .min_by(|one, other| chart.apart(one.1, at).total_cmp(&chart.apart(other.1, at)))?;
    let mut low = (best - step).clamp(0.0, 1.0);
    let mut high = (best + step).clamp(0.0, 1.0);
    let ratio = (5.0_f64.sqrt() - 1.0) * 0.5;
    while high - low > f64::EPSILON {
        let one = high - (high - low) * ratio;
        let two = low + (high - low) * ratio;
        if chart.apart(curve.point_at(one), at) <= chart.apart(curve.point_at(two), at) {
            high = two;
        } else {
            low = one;
        }
    }
    Some((low + high) * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_model::Vector3;
    use std::f64::consts::{PI, TAU};

    #[test]
    fn circular_imprints_count_only_meetings_on_both_arcs() {
        let plane = SurfaceDef::plane(Point3::default(), Vector3::new(0., 0., 1.));
        let chart = Chart::new(&plane, Tolerance::default(), None);
        let arc = |x, radius, start, span| PCurve::Circle2 {
            centre: Point2::new(x, 0.),
            radius,
            start,
            span,
        };
        let outer = arc(0., 5., PI, TAU);
        for (x, count) in [(2.99, 0), (3., 1), (3.01, 2), (6.99, 2), (7., 1), (7.01, 0)] {
            let inner = arc(x, 2., 0.3, -TAU);
            let hits = intersections(&outer, &inner, &chart);
            assert_eq!(hits.len(), count, "offset {x}");
            for (u, v) in hits {
                let p = outer.point_at(u);
                assert!(p.distance(inner.point_at(v)) < 1e-10);
                if count == 1 {
                    assert!(p.distance(Point2::new(5., 0.)) < 1e-10);
                }
            }
        }
        let opposite = arc(0., 5., PI * 0.5, PI);
        assert!(intersections(&opposite, &arc(3., 2., PI, TAU), &chart).is_empty());
    }
}
