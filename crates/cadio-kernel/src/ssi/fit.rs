//! Synchronized 3D and parameter-space spline fitting for SSI branches.

use super::*;

// ---------------------------------------------------------------------------------------------
// Fitting the branch
// ---------------------------------------------------------------------------------------------

/// The anchor counts a fit may try, coarsest first: a branch is fitted on the fewest anchors whose
/// curve stays inside the caller's tolerance, so the resolution follows the geometry rather than a
/// guess.
///
/// The count is high because a cubic cannot do better: interpolating a circle of radius `R` with
/// `n` spans leaves about `(5/384)·h⁴·|f⁗|` with `h = 2πR/n`, which is `1e-7·R` only from a few
/// hundred spans up. A looser tolerance stops at the first budget that passes, so a plane's line
/// costs one span and a free-form branch costs what it costs.
const ANCHOR_BUDGET: [usize; 10] = [24, 48, 96, 192, 384, 768, 1536, 3072, 6144, 12288];
/// Minimum uniform coverage for the reported agreement.
const ERROR_SAMPLES: usize = 101;
/// How many trace samples one anchor-count check visits.
const CHECK_SAMPLES: usize = 2048;

fn point_of(value: [f64; 3]) -> Point3 {
    Point3::new(value[0], value[1], value[2])
}

/// The trace's own chord-length parameters: the one parameterization all three fitted curves share.
fn chord_params(samples: &[Sample]) -> Vec<f64> {
    let mut ts = vec![0.0];
    for window in samples.windows(2) {
        let last = ts.last().copied().unwrap_or(0.0);
        ts.push(last + window[0].point.distance(window[1].point));
    }
    let total = ts.last().copied().unwrap_or(0.0);
    if total.is_finite() && total > 0.0 {
        for t in ts.iter_mut() {
            *t /= total;
        }
    } else {
        let count = samples.len();
        ts = (0..count)
            .map(|index| index as f64 / (count.saturating_sub(1)).max(1) as f64)
            .collect();
    }
    ts
}

/// The anchor stations of one budget: the branch in space, in each parameter plane, and the shared
/// parameters they are stated at.
struct Stations {
    curve: Vec<[f64; 3]>,
    plane_a: Vec<[f64; 3]>,
    plane_b: Vec<[f64; 3]>,
    ts: Vec<f64>,
}

fn stations(samples: &[Sample], ts: &[f64], budget: usize) -> Stations {
    let count = samples.len();
    let budget = budget.clamp(2, count);
    let mut stations = Stations {
        curve: Vec::with_capacity(budget),
        plane_a: Vec::with_capacity(budget),
        plane_b: Vec::with_capacity(budget),
        ts: Vec::with_capacity(budget),
    };
    for step in 0..budget {
        let index = step * (count - 1) / (budget - 1);
        let sample = samples[index];
        stations
            .curve
            .push([sample.point.x, sample.point.y, sample.point.z]);
        stations.plane_a.push([sample.ua, sample.va, 0.0]);
        stations.plane_b.push([sample.ub, sample.vb, 0.0]);
        stations.ts.push(ts[index]);
    }
    stations
}

/// At a knot of full multiplicity the surface can be only C0.
/// A smooth section in space can turn sharply in just one chart.
fn breaks(surface: &SurfaceDef) -> [Vec<f64>; 2] {
    let SurfaceDef::Nurbs(patch) = surface else {
        return Default::default();
    };
    // A valid interior knot can occur at most degree times. A
    // clamped end has one more copy and cannot be crossed.
    let full = |knots: &[f64], degree: usize| {
        knots
            .chunk_by(|a, b| a == b)
            .filter(|run| run.len() == degree)
            .map(|run| run[0])
            .collect()
    };
    [
        full(&patch.knots_u, patch.degree_u),
        full(&patch.knots_v, patch.degree_v),
    ]
}

/// The knot lines strictly inside a step, in parameter order. A
/// station already on a line is shared by its two incident steps.
fn crossed_knots(knots: &[f64], from: f64, to: f64) -> &[f64] {
    let first = knots.partition_point(|&k| k <= from.min(to));
    let rest = &knots[first..];
    &rest[..rest.partition_point(|&k| k < from.max(to))]
}

/// A cubic B-spline that *is* the twice-differentiable spline through the stations.
///
/// The spline's second derivatives are solved once, and each span's cubic Bézier then follows from
/// its two end values and those second derivatives. The B-spline states that chain with triple
/// interior knots, which is exactly the knot vector whose spans are their own Bézier segments — so
/// no control net has to be recovered by a solve, and the curve is the spline, not an approximation
/// of it. That matters here because the same spline is read in 3D and in both parameter planes: a
/// curve fitted to a curve would leave the three disagreeing between stations.
pub(super) fn spline_curve(values: &[[f64; 3]], ts: &[f64], closed: bool) -> Option<NurbsCurve> {
    interpolate(values, ts, closed, &[])
}

/// At a full knot the parameter derivative can jump while the 3D
/// section stays smooth. Solve each side separately, joining them
/// at the same station. A trace following a knot does not cross it.
fn interpolate(
    values: &[[f64; 3]],
    ts: &[f64],
    closed: bool,
    breaks: &[Vec<f64>],
) -> Option<NurbsCurve> {
    if values.len() < 2 || ts.len() != values.len() {
        return None;
    }
    let spans = values.len() - 1;
    let mut control = Vec::with_capacity(3 * spans + 1);
    let mut start = 0;
    for end in 1..=spans {
        if end == spans
            || breaks.iter().enumerate().any(|(axis, knots)| {
                crossed_knots(knots, values[end - 1][axis], values[end + 1][axis])
                    .contains(&values[end][axis])
            })
        {
            append_controls(
                &mut control,
                &values[start..=end],
                &ts[start..=end],
                closed && start == 0 && end == spans,
            )?;
            start = end;
        }
    }
    control.push(point_of(values[spans]));

    let mut knots = vec![ts[0]; 4];
    for value in ts.iter().take(spans).skip(1) {
        knots.extend([*value; 3]);
    }
    knots.extend([ts[spans]; 4]);
    NurbsCurve::new(3, control, vec![1.0; 3 * spans + 1], knots).ok()
}

fn append_controls(
    control: &mut Vec<Point3>,
    values: &[[f64; 3]],
    ts: &[f64],
    closed: bool,
) -> Option<()> {
    let second = spline_second(values, ts, closed)?;
    let spans = values.len() - 1;
    for span in 0..spans {
        let width = ts[span + 1] - ts[span];
        if width <= 0.0 {
            return None;
        }
        let start = values[span];
        let end = values[span + 1];
        let mut first = [0.0; 3];
        let mut last = [0.0; 3];
        for axis in 0..3 {
            let secant = (end[axis] - start[axis]) / width;
            let slope_start =
                secant - width * (2.0 * second[span][axis] + second[span + 1][axis]) / 6.0;
            let slope_end =
                secant + width * (second[span][axis] + 2.0 * second[span + 1][axis]) / 6.0;
            first[axis] = start[axis] + slope_start * width / 3.0;
            last[axis] = end[axis] - slope_end * width / 3.0;
        }
        control.push(point_of(start));
        control.push(point_of(first));
        control.push(point_of(last));
    }
    Some(())
}

/// The second derivative of the interpolating spline at every station.
///
/// A branch that closes is solved with the seam's own continuity conditions — the second derivative
/// and the tangent both continue across it — so the curve has no seam defect to hide: the closing
/// point's parameters are one period from the opening point's, and only their derivatives meet.
fn spline_second(values: &[[f64; 3]], ts: &[f64], closed: bool) -> Option<Vec<[f64; 3]>> {
    let count = values.len();
    if count < 2 || ts.len() != count || !ts.windows(2).all(|pair| pair[1] > pair[0]) {
        return None;
    }
    let spans = count - 1;
    if spans < 2 {
        return Some(vec![[0.0; 3]; count]);
    }
    let mut lower = vec![0.0; count];
    let mut diagonal = vec![0.0; count];
    let mut upper = vec![0.0; count];
    let mut rhs = vec![[0.0; 3]; count];

    if closed {
        // The seam's span runs from the last distinct station to the closing station, which states
        // its values one drift away from the opening one.
        let drift: [f64; 3] = std::array::from_fn(|axis| values[spans][axis] - values[0][axis]);
        let seam_span = ts[spans] - ts[spans - 1];
        let seam_value: [f64; 3] =
            std::array::from_fn(|axis| values[spans - 1][axis] - drift[axis]);
        for row in 0..spans {
            let (before, previous) = if row == 0 {
                (seam_span, seam_value)
            } else {
                (ts[row] - ts[row - 1], values[row - 1])
            };
            let after = ts[row + 1] - ts[row];
            lower[row] = before;
            diagonal[row] = 2.0 * (before + after);
            upper[row] = after;
            for axis in 0..3 {
                let ahead = (values[row + 1][axis] - values[row][axis]) / after;
                let behind = (values[row][axis] - previous[axis]) / before;
                rhs[row][axis] = 6.0 * (ahead - behind);
            }
        }
        let solved = solve_cyclic(
            &lower[..spans],
            &diagonal[..spans],
            &upper[..spans],
            rhs[..spans].to_vec(),
        )?;
        let mut second = solved;
        second.push(second[0]);
        return Some(second);
    }

    for row in 1..spans {
        let before = ts[row] - ts[row - 1];
        let after = ts[row + 1] - ts[row];
        lower[row] = before;
        diagonal[row] = 2.0 * (before + after);
        upper[row] = after;
        for axis in 0..3 {
            let ahead = (values[row + 1][axis] - values[row][axis]) / after;
            let behind = (values[row][axis] - values[row - 1][axis]) / before;
            rhs[row][axis] = 6.0 * (ahead - behind);
        }
    }
    // A trim cuts a smooth section at an arbitrary point. Forcing zero
    // curvature there flattens both end spans. Use the not-a-knot condition:
    // continue the neighboring cubic across the first and last interior knots.
    if spans == 2 {
        let second = rhs[1].map(|v| v / (3. * (ts[2] - ts[0])));
        return Some(vec![second; count]);
    }
    // The second derivative varies linearly across the two spans. Eliminate
    // the endpoint from the adjacent row so the solve stays tridiagonal.
    for (i, outer, inner) in [
        (1, lower[1], upper[1]),
        (spans - 1, upper[spans - 1], lower[spans - 1]),
    ] {
        diagonal[i] = outer + 2. * inner;
        rhs[i] = rhs[i].map(|v| v * inner / (outer + inner));
        if i == 1 {
            upper[i] = inner - outer;
        } else {
            lower[i] = inner - outer;
        }
    }
    diagonal[0] = 1.;
    diagonal[spans] = 1.;
    let mut second = solve_tridiagonal(&lower, &diagonal, &upper, rhs)?;
    for (end, near, far) in [(0, 1, 2), (spans, spans - 1, spans - 2)] {
        let ratio = (ts[end] - ts[near]) / (ts[far] - ts[near]);
        second[end] = std::array::from_fn(|axis| {
            second[near][axis] + ratio * (second[far][axis] - second[near][axis])
        });
    }
    Some(second)
}

/// The Thomas algorithm, one right-hand side per axis.
fn solve_tridiagonal(
    lower: &[f64],
    diagonal: &[f64],
    upper: &[f64],
    rhs: Vec<[f64; 3]>,
) -> Option<Vec<[f64; 3]>> {
    let size = diagonal.len();
    if size == 0 || rhs.len() != size || lower.len() != size || upper.len() != size {
        return None;
    }
    let mut diagonal = diagonal.to_vec();
    let mut rhs = rhs;
    for row in 1..size {
        let pivot = diagonal[row - 1];
        if pivot.abs() <= f64::MIN_POSITIVE {
            return None;
        }
        let factor = lower[row] / pivot;
        diagonal[row] -= factor * upper[row - 1];
        let previous = rhs[row - 1];
        for (entry, value) in rhs[row].iter_mut().zip(previous) {
            *entry -= factor * value;
        }
    }
    let mut solution = vec![[0.0; 3]; size];
    for row in (0..size).rev() {
        let pivot = diagonal[row];
        if pivot.abs() <= f64::MIN_POSITIVE {
            return None;
        }
        let mut value = rhs[row];
        if row + 1 < size {
            let ahead = solution[row + 1];
            for (entry, offset) in value.iter_mut().zip(ahead) {
                *entry -= upper[row] * offset;
            }
        }
        for (entry, offset) in solution[row].iter_mut().zip(value) {
            *entry = offset / pivot;
        }
    }
    Some(solution)
}

/// The same solve for a system whose first and last unknowns also meet, as a closing branch's do.
///
/// Sherman–Morrison turns the cyclic system into one tridiagonal solve and one correction of it,
/// which keeps the cost linear in the number of stations.
fn solve_cyclic(
    lower: &[f64],
    diagonal: &[f64],
    upper: &[f64],
    rhs: Vec<[f64; 3]>,
) -> Option<Vec<[f64; 3]>> {
    let size = diagonal.len();
    if size == 0 || rhs.len() != size || lower.len() != size || upper.len() != size {
        return None;
    }
    if size == 1 {
        return Some(rhs);
    }
    let gamma = -diagonal[0];
    let bottom = lower[0];
    let top = upper[size - 1];
    let mut cut_diagonal = diagonal.to_vec();
    // The rank-one update adds `gamma` at the first unknown and `top·bottom/gamma` at the last
    // one, so both diagonal entries give that back before the tridiagonal solve.
    cut_diagonal[0] = diagonal[0] - gamma;
    cut_diagonal[size - 1] = diagonal[size - 1] - top * bottom / gamma;
    let mut cut_lower = lower.to_vec();
    cut_lower[0] = 0.0;
    let mut cut_upper = upper.to_vec();
    cut_upper[size - 1] = 0.0;

    let plain = solve_tridiagonal(&cut_lower, &cut_diagonal, &cut_upper, rhs)?;
    let mut correction_rhs = vec![[0.0; 3]; size];
    correction_rhs[0] = [gamma; 3];
    correction_rhs[size - 1] = [top; 3];
    let correction = solve_tridiagonal(&cut_lower, &cut_diagonal, &cut_upper, correction_rhs)?;

    let mut solution = vec![[0.0; 3]; size];
    for axis in 0..3 {
        let weight = (bottom / gamma) * correction[size - 1][axis] + correction[0][axis];
        let denominator = 1.0 + weight;
        if denominator.abs() <= f64::MIN_POSITIVE {
            return None;
        }
        let numerator = (bottom / gamma) * plain[size - 1][axis] + plain[0][axis];
        let factor = numerator / denominator;
        for index in 0..size {
            solution[index][axis] = plain[index][axis] - factor * correction[index][axis];
        }
    }
    Some(solution)
}

// Cubic interpolation can overshoot a run along a trim even if the
// stations all lie inside it. Bound the control polygon before measuring
// either lift. Angular coordinates may continue onto the next turn.
fn to_plane(curve: &NurbsCurve, surface: &SurfaceDef, domain: Domain) -> Option<NurbsCurve2> {
    let (pu, pv) = angular_periods(surface);
    let bounded = |value: f64, low: f64, high: f64, period: Option<f64>| {
        if period.is_some() {
            value
        } else {
            value.clamp(low, high)
        }
    };
    let control = curve
        .control
        .iter()
        .map(|point| {
            Point2::new(
                bounded(point.x, domain.u0, domain.u1, pu),
                bounded(point.y, domain.v0, domain.v1, pv),
            )
        })
        .collect();
    NurbsCurve2::new(
        curve.degree,
        control,
        curve.weights.clone(),
        curve.knots.clone(),
    )
    .ok()
}

/// How far the fitted 3D curve, the first surface's point and the second surface's point stand
/// apart at one parameter.
fn disagreement(
    curve_3d: &NurbsCurve,
    pcurve_a: &PCurve,
    pcurve_b: &PCurve,
    a: &SurfaceDef,
    b: &SurfaceDef,
    t: f64,
) -> f64 {
    let point = curve_3d.point_at(t);
    let left = pcurve_a.point_at(t);
    let right = pcurve_b.point_at(t);
    let on_a = a.eval(left.x, left.y).point;
    let on_b = b.eval(right.x, right.y).point;
    point
        .distance(on_a)
        .max(point.distance(on_b))
        .max(on_a.distance(on_b))
}

/// The worst disagreement over the whole trace, at the trace's own parameters: the check an anchor
/// budget has to pass before its curve is reported.
fn trace_disagreement(
    curve_3d: &NurbsCurve,
    pcurve_a: &PCurve,
    pcurve_b: &PCurve,
    samples: &[Sample],
    ts: &[f64],
    a: &SurfaceDef,
    b: &SurfaceDef,
) -> f64 {
    let stride = (samples.len() / CHECK_SAMPLES).max(1);
    let mut worst: f64 = 0.0;
    for index in (0..samples.len()).step_by(stride) {
        worst = worst.max(disagreement(curve_3d, pcurve_a, pcurve_b, a, b, ts[index]));
        worst = worst.max(samples[index].point.distance(curve_3d.point_at(ts[index])));
    }
    worst.max(
        samples[samples.len() - 1]
            .point
            .distance(curve_3d.point_at(ts[samples.len() - 1])),
    )
}

/// The reported agreement, on the curve's own parameter range.
pub(super) fn branch_error(
    curve_3d: &NurbsCurve,
    pcurve_a: &PCurve,
    pcurve_b: &PCurve,
    a: &SurfaceDef,
    b: &SurfaceDef,
) -> f64 {
    let mut worst: f64 = 0.0;
    for step in 0..ERROR_SAMPLES {
        let t = step as f64 / (ERROR_SAMPLES - 1) as f64;
        worst = worst.max(disagreement(curve_3d, pcurve_a, pcurve_b, a, b, t));
    }
    // Short trim spans can lie entirely between uniform probes. All
    // three splines share knots, so sample each such cubic in its own
    // interval as well, including both sides of its midpoint.
    let spacing = 1. / (ERROR_SAMPLES - 1) as f64;
    for pair in curve_3d.knots.windows(2) {
        let width = pair[1] - pair[0];
        if width > 0. && width < 4. * spacing {
            for fraction in [0.25, 0.5, 0.75] {
                let t = pair[0] + width * fraction;
                worst = worst.max(disagreement(curve_3d, pcurve_a, pcurve_b, a, b, t));
            }
        }
    }
    if worst.is_finite() {
        worst
    } else {
        f64::INFINITY
    }
}

/// A pole fixes a position but leaves one chart coordinate free. Approach
/// it on the same meridian as the last regular station. Only move along a
/// collapsed direction and check both surfaces against the original endpoint.
fn continue_endpoint(
    a: &SurfaceDef,
    b: &SurfaceDef,
    end: Sample,
    adjacent: Sample,
    spans: [f64; 4],
    tolerance: Tolerance,
) -> Sample {
    let mut params = end.params();
    let (_, axes, _, _) = agreement(a, b, params);
    let near = adjacent.params();
    let limit = precision(tolerance);
    for (i, axis) in axes.iter().enumerate() {
        if axis.length() * spans[i] <= limit {
            params.set(i, near.get(i));
        }
    }
    if params.0 == end.params().0 {
        return end;
    }
    let (_, _, left, right) = agreement(a, b, params);
    if left.point.distance(end.point) <= limit && right.point.distance(end.point) <= limit {
        Sample::new(end.point, params)
    } else {
        end
    }
}

pub(super) fn fit_branch(
    trace: &Trace,
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    tolerance: Tolerance,
) -> Result<SsiBranch, SsiError> {
    let mut points = trace.samples.clone();
    if trace.closed {
        // A closed branch is one curve: its last span runs back into its first point. The closing
        // station keeps the *parameters* the trail arrived at, not the ones it started from — on a
        // closing direction those differ by one period, and a parameter curve that jumped back
        // would tear the very seam the branch closes across.
        let first = trace.samples[0];
        let last = trace.samples[trace.samples.len() - 1];
        let closing = unwrap_against(first.params(), last.params(), a, b);
        points.push(Sample::new(first.point, closing));
    }
    if !trace.closed && points.len() >= 3 {
        let total: f64 = points
            .windows(2)
            .map(|w| w[0].point.distance(w[1].point))
            .sum();
        let min_gap = total * 1e-7;
        if min_gap > 0.0 {
            let last = points[points.len() - 1];
            let mut filtered = Vec::with_capacity(points.len());
            filtered.push(points[0]);
            for &sample in &points[1..points.len() - 1] {
                if sample.point.distance(filtered[filtered.len() - 1].point) > min_gap {
                    filtered.push(sample);
                }
            }
            while filtered.len() > 1
                && last.point.distance(filtered[filtered.len() - 1].point) <= min_gap
            {
                filtered.pop();
            }
            filtered.push(last);
            if filtered.len() >= 3 {
                points = filtered;
            }
        }
    }
    if points.len() < 2 {
        return Err(SsiError::Fitting("a branch of fewer than two samples"));
    }
    let last = points.len() - 1;
    if !trace.closed {
        let spans = chart_spans(domain_a, domain_b);
        points[0] = continue_endpoint(a, b, points[0], points[1], spans, tolerance);
        points[last] = continue_endpoint(a, b, points[last], points[last - 1], spans, tolerance);
    }
    // A bounded chart can end at two distinct parameter images of
    // the same spatial point. It needs no extra closing spline span.
    let closed = trace.closed
        || (last > 1
            && points[0].point.distance(points[last].point) <= precision(tolerance)
            && across_chart(
                a,
                domain_a,
                b,
                domain_b,
                points[0].params(),
                points[last].params(),
            ));
    let (left, right) = (breaks(a), breaks(b));
    // Alignment with support knots precedes error-driven refinement.
    // A short parameter interval may still carry a long section arc.
    if left.iter().chain(&right).flatten().next().is_some() {
        let mut aligned = Vec::with_capacity(points.len());
        aligned.push(points[0]);
        let mut hits = Vec::new();
        for pair in points.windows(2) {
            let start = pair[0].params();
            let end = pair[1].params();
            for (axis, knots) in left.iter().chain(&right).enumerate() {
                for &k in crossed_knots(knots, start.get(axis), end.get(axis)) {
                    if let Some(hit) =
                        march::at_knot(a, domain_a, b, domain_b, pair, (axis, k), tolerance)
                    {
                        hits.push(hit);
                    }
                }
            }
            // A single step can cross both families of knot lines.
            // Follow the section in space, counting a shared corner once.
            let distance = |p: &Sample| p.point.distance(pair[0].point);
            hits.sort_by(|x, y| distance(x).total_cmp(&distance(y)));
            hits.dedup_by(|a, b| a.point.distance(b.point) <= precision(tolerance));
            aligned.append(&mut hits);
            aligned.push(pair[1]);
        }
        points = aligned;
    }
    let mut ts = chord_params(&points);
    let mut fallback: Option<SsiBranch> = None;
    let mut previous = 0;
    // Try one span on open traces before interpolating noisy interior
    // samples. It must agree with the trace and both lifts like any fit.
    for budget in (!trace.closed)
        .then_some(2)
        .into_iter()
        .chain(ANCHOR_BUDGET)
    {
        let selected = budget.clamp(2, points.len());
        if selected == previous {
            break;
        }
        previous = selected;
        let stations = stations(&points, &ts, selected);
        let Some(curve_3d) = spline_curve(&stations.curve, &stations.ts, trace.closed) else {
            continue;
        };
        let (Some(plane_a), Some(plane_b)) = (
            interpolate(&stations.plane_a, &stations.ts, trace.closed, &left),
            interpolate(&stations.plane_b, &stations.ts, trace.closed, &right),
        ) else {
            continue;
        };
        let (Some(pcurve_a), Some(pcurve_b)) = (
            to_plane(&plane_a, a, domain_a),
            to_plane(&plane_b, b, domain_b),
        ) else {
            continue;
        };
        let pcurve_a = PCurve::Nurbs2(pcurve_a);
        let pcurve_b = PCurve::Nurbs2(pcurve_b);
        let measured = trace_disagreement(&curve_3d, &pcurve_a, &pcurve_b, &points, &ts, a, b)
            .max(branch_error(&curve_3d, &pcurve_a, &pcurve_b, a, b));
        let mut branch = SsiBranch {
            curve_3d,
            pcurve_a,
            pcurve_b,
            closed,
            max_error: measured,
        };
        // Preserve a straight generator if the trace confirms it. For
        // curved trims, coarsening down to the full tolerance can accumulate
        // volume drift along the edge. Aim for the marcher's precision.
        let target = if trace.closed || selected == 2 {
            tolerance.linear()
        } else {
            precision(tolerance)
        };
        if measured <= target {
            return Ok(branch);
        }
        if points.len() == 2 {
            return Err(SsiError::Fitting(
                "short section exceeds the agreement tolerance",
            ));
        }
        // Match the NURBS marcher's margin for peaks between probes.
        // Add corrected stations only once every trace sample is in use.
        let goal = tolerance.linear() * 0.85;
        if selected == points.len()
            && measured > goal
            && budget < ANCHOR_BUDGET[ANCHOR_BUDGET.len() - 1]
        {
            let mut next = Vec::with_capacity(points.len());
            next.push(points[0]);
            for (pair, range) in points.windows(2).zip(ts.windows(2)) {
                let mut gap = 0_f64;
                for i in 1..8 {
                    let t = range[0] + (range[1] - range[0]) * f64::from(i) / 8.;
                    gap = gap.max(disagreement(
                        &branch.curve_3d,
                        &branch.pcurve_a,
                        &branch.pcurve_b,
                        a,
                        b,
                        t,
                    ));
                }
                branch.max_error = branch.max_error.max(gap);
                if gap > goal
                    && let Some(mid) = march::midpoint(a, domain_a, b, domain_b, pair, tolerance)
                {
                    next.push(mid);
                }
                next.push(pair[1]);
            }
            if next.len() > points.len() {
                points = next;
                ts = chord_params(&points);
            }
        }
        if fallback
            .as_ref()
            .is_none_or(|best| branch.max_error < best.max_error)
        {
            fallback = Some(branch);
        }
    }
    // A budget the geometry outran is reported with the error it has rather than dropped: the
    // caller reads `max_error` and decides, and a missing branch would be a lie about topology.
    fallback.ok_or(SsiError::Fitting(
        "a branch no cubic spline could represent",
    ))
}

// ---------------------------------------------------------------------------------------------
// A point on a bounded patch
// ---------------------------------------------------------------------------------------------

pub(super) fn on_patch(
    surface: &SurfaceDef,
    domain: Domain,
    point: Point3,
    tolerance: f64,
) -> bool {
    surface
        .closest_point(point, Some(domain), tolerance)
        .is_some_and(|projection| projection.distance <= tolerance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_adds_only_interior_knots_in_either_direction() {
        // One station already lies on a knot. Neither adjacent step may
        // reinsert it, including on the return path after a turn.
        let knots = [11., 11.25, 12.5, 12.75, 13., 14.];
        for (a, b) in [(11., 13.), (13., 11.)] {
            assert_eq!(crossed_knots(&knots, a, b), &[11.25, 12.5, 12.75]);
        }
        assert!(crossed_knots(&knots, 13., 14.).is_empty());
        assert!(crossed_knots(&knots, 12.5, 12.5).is_empty());
    }

    #[test]
    fn a_straight_section_needs_two_paired_stations() {
        let points = [[1., 2., 3.], [3., 0., 5.]];
        assert!(spline_curve(&[], &[], false).is_none());
        assert!(spline_curve(&points[..1], &[0.], false).is_none());
        assert!(spline_curve(&points, &[0.], false).is_none());
        let line = spline_curve(&points, &[0., 1.], false).unwrap();
        assert!(line.point_at(0.5).distance(Point3::new(2., 1., 4.)) < 1e-12);
    }

    #[test]
    fn closing_a_section_does_not_smooth_its_internal_knot() {
        // A periodic parameter advances by one turn. The height has a
        // common tangent at the seam but a corner halfway round the turn.
        let path = |t: f64| [t, t.min(1. - t).powi(2), 0.];
        let ts = [0., 0.25, 0.5, 0.75, 1.];
        let breaks = [vec![0.5], vec![]];
        for closed in [false, true] {
            let curve = interpolate(&ts.map(path), &ts, closed, &breaks).unwrap();
            for i in 0..=32 {
                let t = f64::from(i) / 32.;
                assert!(curve.point_at(t).distance(point_of(path(t))) < 1e-12);
            }
        }
    }

    #[test]
    fn a_section_crossing_two_knot_lines_counts_each_spatial_station_once() {
        // Two planes share the x axis. Their parameter speeds change at
        // either the same spatial station or two different ones.
        let plane = |axis: Vector3, split| {
            let control = [0., split, 1.]
                .map(|x| {
                    let centre = Point3::new(x, 0., 0.);
                    [-1., 1.].map(|v| centre + axis * v).to_vec()
                })
                .to_vec();
            let patch = cadio_model::NurbsSurface::new(
                1,
                1,
                control,
                vec![vec![1.; 2]; 3],
                vec![0., 0., 0.25, 1., 1.],
                vec![0., 0., 1., 1.],
            )
            .unwrap();
            SurfaceDef::Nurbs(Box::new(patch))
        };
        let a = plane(Vector3::new(0., 1., 0.), 0.5);
        let domain = Domain::new(0., 1., 0., 1.);
        for split in [0.5, 0.75] {
            let b = plane(Vector3::new(0., 0., 1.), split);
            for ends in [[0., 1.], [1., 0.]] {
                let trace = Trace {
                    samples: ends
                        .map(|t| march::sample_at(&a, &b, Params([t, 0.5, t, 0.5])))
                        .to_vec(),
                    closed: false,
                };
                let branch =
                    fit_branch(&trace, &a, domain, &b, domain, Tolerance::for_scale(1.)).unwrap();
                for i in 0..=32 {
                    let t = f64::from(i) / 32.;
                    let x = ends[0] + (ends[1] - ends[0]) * t;
                    let expected = Point3::new(x, 0., 0.);
                    assert!(branch.curve_3d.point_at(t).distance(expected) < 1e-10);
                    for (surface, uv) in [
                        (&a, branch.pcurve_a.point_at(t)),
                        (&b, branch.pcurve_b.point_at(t)),
                    ] {
                        assert!(surface.eval(uv.x, uv.y).point.distance(expected) < 1e-10);
                    }
                }
            }
        }
    }
}
