//! Predictor-corrector branch marching for surface-surface intersection.

use super::tangency::evaluate_d2;
use super::*;

// ---------------------------------------------------------------------------------------------
// Marching
// ---------------------------------------------------------------------------------------------

const CORRECTION_ATTEMPTS: usize = 10;
const MAX_STEPS: usize = 20_000;

pub(super) fn sample_at(a: &SurfaceDef, b: &SurfaceDef, params: Params) -> Sample {
    let frame_a = a.eval(params.get(U_A), params.get(V_A));
    let frame_b = b.eval(params.get(U_B), params.get(V_B));
    let _ = frame_b;
    Sample::new(frame_a.point, params)
}

/// The branch through a seed, walked both ways from it.
#[allow(clippy::too_many_arguments)]
pub(super) fn trace_branch(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    seed: Params,
    initial_tangent: Option<Vector3>,
    tolerance: Tolerance,
    scale: f64,
) -> Result<Trace, SsiError> {
    let seed = clamp_into(seed, a, domain_a, b, domain_b);
    let start = sample_at(a, b, seed);
    let march = |sense| {
        walk(
            a,
            domain_a,
            b,
            domain_b,
            seed,
            &start,
            sense,
            initial_tangent,
            tolerance,
            scale,
        )
    };
    let (forward, closed) = march(1.)?;
    if closed {
        let mut samples = Vec::with_capacity(forward.len() + 1);
        samples.push(start);
        samples.extend(forward);
        return Ok(Trace { samples, closed });
    }
    let (mut backward, closed) = march(-1.)?;
    backward.reverse();
    backward.push(start);
    // At a chart seam only the reverse walk may complete the loop.
    // Appending the partial forward trail would duplicate its first arc.
    if closed {
        return Ok(Trace {
            samples: backward,
            closed,
        });
    }
    backward.extend(forward);
    let min_sep = (scale * 1e-6).max(tolerance.linear() * 1e-2);
    let mut deduped: Vec<Sample> = Vec::with_capacity(backward.len());
    for (idx, sample) in backward.iter().enumerate() {
        let count = deduped.len();
        if let Some(prev) = deduped.last_mut()
            && prev.point.distance(sample.point) <= min_sep
        {
            if idx + 1 == backward.len() && count > 1 {
                *prev = *sample;
            }
            continue;
        }
        deduped.push(*sample);
    }
    if outside_shared_trim(&deduped, a, domain_a, b, domain_b, tolerance) {
        deduped.clear();
    }
    Ok(Trace {
        samples: deduped,
        closed: false,
    })
}

/// Refine at a fixed station along the section. Holding the dominant
/// physical direction keeps Newton from sliding to a different endpoint.
fn refine_station(
    a: &SurfaceDef,
    b: &SurfaceDef,
    p: Params,
    tolerance: Tolerance,
) -> Option<Params> {
    let (_, columns, sa, sb) = agreement(a, b, p);
    let rates = parameter_rates(&sa, &sb, sa.normal.cross(sb.normal));
    let held = fastest(&rates, columns.map(|v| v.length()));
    correct_holding_to_boundary(a, b, p, held, tolerance)
}

/// Clamping can leave a tiny residual at a corner well outside the actual
/// section, or stall just beyond a shallow crossing. Recover a seed one
/// linear tolerance inside the active trim. The walk finds the exact ends.
pub(super) fn trim_seed(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    p: Params,
    tolerance: Tolerance,
    close: bool,
) -> Option<Params> {
    let in_bounds = |q| outside_indices(q, a, domain_a, b, domain_b).is_empty();
    if close && let Some(q) = refine_station(a, b, p, tolerance).filter(|q| in_bounds(*q)) {
        return Some(q);
    }
    let (_, columns, _, _) = agreement(a, b, p);
    for (i, axis) in columns.iter().enumerate() {
        let bound = limits(i, a, domain_a, b, domain_b);
        if wraps(bound) {
            continue;
        }
        let step = tolerance.linear() / axis.length();
        if step >= bound.high - bound.low {
            continue;
        }
        let value = if p.get(i) == bound.low {
            bound.low + step
        } else if p.get(i) == bound.high {
            bound.high - step
        } else {
            continue;
        };
        let mut guess = p;
        guess.set(i, value);
        if let Some(seed) = correct_holding(a, b, guess, i, tolerance).filter(|q| in_bounds(*q)) {
            return Some(seed);
        }
    }
    None
}

fn mean_parameters(pair: &[Sample]) -> Params {
    let start = pair[0].params();
    let end = pair[1].params();
    Params(std::array::from_fn(|i| start.get(i).midpoint(end.get(i))))
}

/// A change in parameter speed must be located on its support
/// knot, even if the unconstrained corrector would move off it.
pub(super) fn at_knot(
    a: &SurfaceDef,
    da: Domain,
    b: &SurfaceDef,
    db: Domain,
    pair: &[Sample],
    (axis, knot): (usize, f64),
    tolerance: Tolerance,
) -> Option<Sample> {
    let mut guess = mean_parameters(pair);
    guess.set(axis, knot);
    let params = correct_holding(a, b, guess, axis, tolerance)?;
    between(a, da, b, db, pair, params)
}

/// Correct the mean parameters onto the section. Keep the station
/// inside both trims and within one chord of both ends.
pub(super) fn midpoint(
    a: &SurfaceDef,
    da: Domain,
    b: &SurfaceDef,
    db: Domain,
    pair: &[Sample],
    tolerance: Tolerance,
) -> Option<Sample> {
    let params = refine_station(a, b, mean_parameters(pair), tolerance)?;
    between(a, da, b, db, pair, params)
}

fn between(
    a: &SurfaceDef,
    da: Domain,
    b: &SurfaceDef,
    db: Domain,
    pair: &[Sample],
    params: Params,
) -> Option<Sample> {
    if !outside_indices(params, a, da, b, db).is_empty() {
        return None;
    }
    let mid = sample_at(a, b, params);
    let chord = pair[0].point.distance(pair[1].point);
    pair.iter()
        .all(|p| mid.point.distance(p.point) < chord)
        .then_some(mid)
}

/// Near a grazing trim, agreement within the distance tolerance cannot
/// distinguish a real arc from isolated hits joined outside the patch.
/// Discard a trail only if every interior station, refined to parameter
/// convergence, falls beyond the same rim that holds both endpoints.
fn outside_shared_trim(
    samples: &[Sample],
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    tolerance: Tolerance,
) -> bool {
    let [first, inner @ .., last] = samples else {
        return false;
    };
    let from = first.params();
    let to = last.params();
    (0..4).any(|i| {
        let bound = limits(i, a, domain_a, b, domain_b);
        if wraps(bound) {
            return false;
        }
        let at = |p: Params| fold(p.get(i), bound);
        let both = |v: f64| {
            [from, to]
                .iter()
                .all(|p| (at(*p) - v).abs() <= slack(bound))
        };
        let low = both(bound.low);
        if !low && !both(bound.high) {
            return false;
        }
        let outside = |p| {
            refine_station(a, b, p, tolerance).is_some_and(|q| {
                if low {
                    at(q) < bound.low - slack(bound)
                } else {
                    at(q) > bound.high + slack(bound)
                }
            })
        };
        if inner.is_empty() {
            // For a single step, solve at its midpoint in a continuous chart.
            let end = unwrap_against(to, from, a, b);
            outside(Params(std::array::from_fn(|k| {
                0.5 * (from.get(k) + end.get(k))
            })))
        } else {
            inner.iter().all(|sample| outside(sample.params()))
        }
    })
}

/// One walk from the seed in the given sense, excluding the seed itself.
#[allow(clippy::too_many_arguments)]
fn walk(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    seed: Params,
    start: &Sample,
    sense: f64,
    initial_tangent: Option<Vector3>,
    tolerance: Tolerance,
    scale: f64,
) -> Result<(Vec<Sample>, bool), SsiError> {
    // The step a branch is *sampled* at, and the smallest it may fall back to: a branch that turns
    // folds back on itself, and the step that crosses a fold is as short as the fold is sharp, so
    // the floor is far below the sampling step rather than equal to it.
    let base_step = scale / 2048.0;
    let floor = base_step / 256.0;
    let max_step = scale / 24.0;
    // A trace seeds the cubic fit. The fit checks metric accuracy separately.
    // Reserve sub-sampling steps for tight bends and failed corrections.
    let mut step = base_step;
    let mut params = seed;
    let mut point = start.point;
    let mut samples = Vec::new();
    let mut traveled = 0.0;
    let mut closed = false;
    let mut last_tangent: Option<Vector3> = None;
    let mut start_tangent: Option<Vector3> = initial_tangent;
    let mut history: Option<(Params, f64)> = None;

    loop {
        if samples.len() == MAX_STEPS {
            return Err(SsiError::TraceLimit);
        }
        // Where two branches cross, the two normals coincide and their cross product has no
        // direction: the branch does not stop there, it continues along the tangent it arrived
        // with (or the asymptotic direction closest to it), and the corrector then lands on the
        // same side of the crossing it was heading for.
        let tangent = match intersection_tangent(a, b, params, tolerance) {
            Some(tangent) => {
                last_tangent = Some(tangent);
                tangent
            }
            None => {
                if samples.is_empty()
                    && let Some(t0) = initial_tangent
                {
                    last_tangent = Some(t0);
                    t0
                } else if let Some(lt) = last_tangent {
                    disambiguate_crossing_tangent(a, b, params, lt, tolerance).unwrap_or(lt)
                } else {
                    break;
                }
            }
        };
        if start_tangent.is_none() {
            start_tangent = Some(tangent);
        }
        let tangent = tangent * sense;
        let limit =
            curvature_step(a, b, params, tangent, tolerance, base_step).clamp(floor, max_step);
        let reach = step.min(limit).max(floor);
        match advance(
            a, domain_a, b, domain_b, params, point, tangent, reach, history, tolerance,
        ) {
            Some(Advanced::Inside(next)) => {
                let next_sample = sample_at(a, b, next);
                let step_length = next_sample.point.distance(point);
                traveled += step_length;
                history = Some((params, step_length));
                params = next;
                point = next_sample.point;
                samples.push(next_sample);
                step = (reach * 1.5).min(max_step);
                // A branch closes when it comes back to where it started *travelling the same
                // way*: two branches that merely cross share a point but not a tangent, and a
                // walk that closes on a crossing would report half of each.
                let heading = intersection_tangent(a, b, params, tolerance).or(last_tangent);
                let aligns = match (heading, start_tangent) {
                    (Some(here), Some(there)) => here.dot(there) >= 0.9,
                    _ => false,
                };
                // Opposite ends of a bounded chart may meet in space.
                // Walk to both rims instead of fitting across the entire chart.
                if traveled > 8.0 * reach
                    && aligns
                    && point.distance(start.point) <= 1.5 * reach
                    && !across_chart(a, domain_a, b, domain_b, params, seed)
                {
                    if samples.len() > 1 && overshot(start.point, point, heading, sense, reach) {
                        samples.pop();
                    }
                    closed = true;
                    break;
                }
            }
            Some(Advanced::Boundary(next)) => {
                let next_sample = sample_at(a, b, next);
                let min_sep = (scale * 1e-6).max(tolerance.linear() * 1e-2);
                if next_sample.point.distance(point) > min_sep || samples.is_empty() {
                    samples.push(next_sample);
                } else if let Some(last) = samples.last_mut() {
                    *last = next_sample;
                }
                break;
            }
            None => {
                let halved = reach * 0.5;
                if halved < floor {
                    break;
                }
                step = halved;
                history = None;
            }
        }
    }
    Ok((samples, closed))
}

/// Whether a closing sample already stands past where the branch started.
///
/// A step can carry the walk over the start in one go. Keeping that sample would leave a chord from
/// it back to the first station — a hairpin the branch never makes, and one the fitted curve has to
/// double back on at `t = 1`. The sample is dropped instead, so the loop closes where it was.
pub(super) fn overshot(
    start: Point3,
    point: Point3,
    heading: Option<Vector3>,
    sense: f64,
    reach: f64,
) -> bool {
    let past = match heading {
        Some(here) => (start - point).dot(here * sense) <= 0.0,
        None => false,
    };
    past || point.distance(start) <= 0.1 * reach
}

enum Advanced {
    /// The next point of the branch, inside both patches.
    Inside(Params),
    /// The last point, where the branch leaves a patch through its boundary.
    Boundary(Params),
}

/// A collapsed boundary has no unique longitude. End the section before
/// Newton can jump to another meridian. A nearby tip can still be beyond
/// a turn, so the step must reach it in both the chart and space.
fn reached_pole(
    surface: &SurfaceDef,
    here: usize,
    params: Params,
    rates: &[f64; 4],
    point: Point3,
    tangent: Vector3,
    reach: f64,
) -> Option<(Params, Point3)> {
    let SurfaceDef::Nurbs(patch) = surface else {
        return None;
    };
    let (us, vs) = patch.domain();
    for (axis, interval, along_u) in [(here, us, false), (here + 1, vs, true)] {
        let step = rates[axis] * reach;
        let side = usize::from(step.is_sign_positive());
        let value = interval[side];
        if step == 0.
            || (value - params.get(axis)).abs() > step.abs()
            || !crate::nurbs::collapsed(patch, along_u, side)
        {
            continue;
        }
        let mut end = params;
        end.set(axis, value);
        let tip = surface.eval(end.get(here), end.get(here + 1)).point;
        let delta = tip - point;
        if delta.dot(tangent) > 0. && delta.length() <= reach {
            return Some((end, tip));
        }
    }
    None
}

/// One step along the branch: predict the parameter the branch moves fastest in, hold it, and
/// solve the remaining three parameters against the two surfaces meeting.
///
/// Four unknowns and three agreement equations leave the solution one curve wide, so one parameter
/// must be stated rather than solved. Holding the *fastest* one is what keeps the three-by-three
/// system well conditioned: the branch tangent is, to first order, that parameter's own direction.
#[allow(clippy::too_many_arguments)]
fn advance(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    params: Params,
    point: Point3,
    tangent: Vector3,
    reach: f64,
    history: Option<(Params, f64)>,
    tolerance: Tolerance,
) -> Option<Advanced> {
    let (_, _, frame_a, frame_b) = agreement(a, b, params);
    let rates = parameter_rates(&frame_a, &frame_b, tangent);
    let lengths = [
        frame_a.du.length(),
        frame_a.dv.length(),
        frame_b.du.length(),
        frame_b.dv.length(),
    ];
    let held = fastest(&rates, lengths);
    for (surface, other, chart, here, there) in
        [(a, b, domain_b, U_A, U_B), (b, a, domain_a, U_B, U_A)]
    {
        if let Some((mut end, tip)) =
            reached_pole(surface, here, params, &rates, point, tangent, reach)
            && let Some((x, y)) = other.invert(tip, Some(chart), precision(tolerance))
        {
            end.set(there, x);
            end.set(there + 1, y);
            if outside_indices(end, a, domain_a, b, domain_b).is_empty() {
                return Some(Advanced::Boundary(unwrap_against(end, params, a, b)));
            }
        }
    }
    // Where two branches cross, the nearest point of the intersection is ambiguous: both branches
    // pass through it. The step that got here is the only evidence of which one the walk is on, so
    // the first prediction follows *that* step in parameter space and the corrector then lands on
    // the same branch. Where the branch turns, that step points past the turn and states no point
    // of either surface, so the tangent here — which is always the branch's own — is the second
    // prediction to try.
    let carried = match history {
        Some((previous, length)) if length > 0.0 => {
            let ratio = (reach / length).clamp(0.25, 4.0);
            let mut predicted = params;
            for index in [U_A, V_A, U_B, V_B] {
                let step = params.get(index) - previous.get(index);
                predicted.set(index, params.get(index) + step * ratio);
            }
            Some(unwrap_against(predicted, params, a, b))
        }
        _ => None,
    };
    let mut along_tangent = params;
    if frame_a.normal.cross(frame_b.normal).length() <= tolerance.angular().max(1e-12) {
        for index in [U_A, V_A, U_B, V_B] {
            along_tangent.set(index, params.get(index) + rates[index] * reach);
        }
    } else {
        along_tangent.set(held, params.get(held) + rates[held] * reach);
    }
    let along_tangent = unwrap_against(along_tangent, params, a, b);

    for predicted in carried.into_iter().chain(std::iter::once(along_tangent)) {
        if let Some(next) = correct_holding(a, b, predicted, held, tolerance) {
            let next = unwrap_against(next, params, a, b);
            let outside = outside_indices(next, a, domain_a, b, domain_b);
            // A free coordinate may drift past a trim the section follows.
            // Keep the station on the chart only if the two lifts still agree
            // there. A step through the boundary in the held coordinate ends it.
            let bounded = unwrap_against(clamp_into(next, a, domain_a, b, domain_b), next, a, b);
            if outside.is_empty() {
                return Some(Advanced::Inside(bounded));
            }
            if !outside.contains(&held) {
                let mut on_trim = params;
                for &i in &outside {
                    on_trim.set(i, bounded.get(i));
                }
                if [on_trim, bounded]
                    .into_iter()
                    .all(|p| agreement(a, b, p).0.length() <= precision(tolerance))
                {
                    return Some(Advanced::Inside(bounded));
                }
            }
            if let Some(end) = closest_boundary_hit(
                a, b, next, point, reach, tolerance, domain_a, domain_b, &outside,
            ) {
                return Some(Advanced::Boundary(end));
            }
        }
    }
    // The corrector refused, which is what a patch leaving through its own boundary looks like: a
    // clamped patch has no point past the trim to land on, so the walk stops on the trim itself.
    // A refusal while every parameter is still a whole step from its bound is not a trim at all,
    // and pinning one there would end the branch in the middle of a patch.
    let near: Vec<usize> = boundary_order(params, a, domain_a, b, domain_b)
        .into_iter()
        .filter(|index| {
            let bounds = limits(*index, a, domain_a, b, domain_b);
            let value = fold(params.get(*index), bounds);
            let gap = (value - bounds.low).min(bounds.high - value).max(0.);
            gap * lengths[*index] <= 2.0 * reach
        })
        .collect();
    closest_boundary_hit(
        a, b, params, point, reach, tolerance, domain_a, domain_b, &near,
    )
    // Only this fallback guesses a trim from proximity. Near a pole
    // that can be the rim behind us. Shorten the step and try again.
    // A solved crossing above already identified the boundary it left.
    .filter(|&end| (sample_at(a, b, end).point - point).dot(tangent) >= -precision(tolerance))
    .map(Advanced::Boundary)
}

fn sample_distance(a: &SurfaceDef, b: &SurfaceDef, params: Params, point: Point3) -> f64 {
    sample_at(a, b, params).point.distance(point)
}

/// The branch direction: the two normals' cross product, which is what both tangent planes share.
pub(super) fn intersection_tangent(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
    tolerance: Tolerance,
) -> Option<Vector3> {
    let frame_a = a.eval(params.get(U_A), params.get(V_A));
    let frame_b = b.eval(params.get(U_B), params.get(V_B));
    let cross = frame_a.normal.cross(frame_b.normal);
    let length = cross.length();
    if !length.is_finite() || length <= tolerance.angular().max(1e-12) {
        return None;
    }
    cross.normalized()
}

/// Sample in the direction of travel. A section around a torus follows its
/// large radius, while a section across the same wall follows its small one.
fn curvature_step(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
    tangent: Vector3,
    tolerance: Tolerance,
    base_step: f64,
) -> f64 {
    let normal_curvature = |surface: &SurfaceDef, u, v| {
        let d = evaluate_d2(surface, u, v);
        let (du, dv) = surface_rates(d.du, d.dv, tangent);
        let acceleration = d.duu * (du * du) + d.duv * (2. * du * dv) + d.dvv * (dv * dv);
        acceleration.dot(d.normal).abs()
    };
    let curvature = normal_curvature(a, params.get(U_A), params.get(V_A)).max(normal_curvature(
        b,
        params.get(U_B),
        params.get(V_B),
    ));
    if curvature > 0.0 {
        let chord = (8.0 * tolerance.linear() / curvature).sqrt();
        chord.max(base_step.min(1.0 / (256.0 * curvature)))
    } else {
        f64::INFINITY
    }
}

/// How fast each of the four parameters moves per unit of arc length along the branch.
///
/// The branch tangent lies in both tangent planes, so it is a combination of each surface's own
/// partials; the coefficients of that combination are the rates.
fn parameter_rates(frame_a: &SurfaceSample, frame_b: &SurfaceSample, tangent: Vector3) -> [f64; 4] {
    let (alpha, beta) = surface_rates(frame_a.du, frame_a.dv, tangent);
    let (gamma, delta) = surface_rates(frame_b.du, frame_b.dv, tangent);
    [alpha, beta, gamma, delta]
}

pub(super) fn surface_rates(du: Vector3, dv: Vector3, tangent: Vector3) -> (f64, f64) {
    let first = du.dot(du);
    let cross = du.dot(dv);
    let second = dv.dot(dv);
    let right = tangent.dot(du);
    let left = tangent.dot(dv);
    let determinant = first * second - cross * cross;
    if determinant.abs() <= f64::MIN_POSITIVE {
        return (0.0, 0.0);
    }
    (
        (right * second - left * cross) / determinant,
        (left * first - right * cross) / determinant,
    )
}

/// The parameter the branch moves fastest in, the first on a tie.
///
/// The rates are per unit of arc length but they are stated in each parameter's own units, and a
/// radian and a millimetre cannot be compared by their numbers alone. Multiplying by the surface's
/// own `|∂S/∂p|` turns each into a length per unit of arc — the component of the branch direction
/// along that parameter — which is what decides the three-by-three system's conditioning.
pub(super) fn fastest(rates: &[f64; 4], lengths: [f64; 4]) -> usize {
    let mut chosen = 0;
    let mut best = rates[0].abs() * lengths[0];
    for index in 1..4 {
        let speed = rates[index].abs() * lengths[index];
        if speed > best {
            best = speed;
            chosen = index;
        }
    }
    chosen
}

/// Newton on the three agreement equations with one parameter held as stated: exactly determined,
/// and the only well-posed form, because agreement alone is one equation short of a point.
fn correct_holding(
    a: &SurfaceDef,
    b: &SurfaceDef,
    start: Params,
    held: usize,
    tolerance: Tolerance,
) -> Option<Params> {
    correct_holding_to(a, b, start, held, precision(tolerance))
}

fn correct_holding_to(
    a: &SurfaceDef,
    b: &SurfaceDef,
    start: Params,
    held: usize,
    target: f64,
) -> Option<Params> {
    let free: Vec<usize> = (0..4).filter(|index| *index != held).collect();
    let mut params = start;
    for _ in 0..CORRECTION_ATTEMPTS {
        let (residual, columns, _, _) = agreement(a, b, params);
        if residual.length() <= target {
            return Some(params);
        }
        let mut matrix = vec![vec![0.0; free.len()]; free.len()];
        for (row, entries) in matrix.iter_mut().enumerate() {
            for (column, index) in free.iter().enumerate() {
                entries[column] = component(columns[*index], row);
            }
        }
        let step = solve(matrix, vec![-residual.x, -residual.y, -residual.z])?;
        let mut next = params;
        for (column, index) in free.iter().enumerate() {
            next.set(*index, params.get(*index) + step[column]);
        }
        params = unwrap_against(next, params, a, b);
        params.set(held, start.get(held));
    }
    (agreement(a, b, params).0.length() <= target).then_some(params)
}

/// A boundary pin solved until its parameter step vanishes, so two faces meeting at a seam agree
/// on the endpoint even where the surfaces are tangent and the residual approaches zero
/// quadratically.
fn correct_holding_to_boundary(
    a: &SurfaceDef,
    b: &SurfaceDef,
    start: Params,
    held: usize,
    tolerance: Tolerance,
) -> Option<Params> {
    let free: Vec<usize> = (0..4).filter(|index| *index != held).collect();
    let floor = precision(tolerance);
    let mut params = start;
    let mut last_step = f64::INFINITY;
    for _ in 0..64 {
        let (residual, columns, _, _) = agreement(a, b, params);
        let length = residual.length();
        if !length.is_finite() {
            return None;
        }
        // Near a tangency the residual approaches zero quadratically, so stopping on a residual
        // bound would leave the parameter short of the seam. Stop once the Newton step itself has
        // vanished; a regular point reaches that in one extra iteration after its residual lands.
        if last_step <= 1e-12 * (1.0 + params.get(held).abs()) {
            return (length <= floor).then_some(params);
        }
        let mut matrix = vec![vec![0.0; free.len()]; free.len()];
        for (row, entries) in matrix.iter_mut().enumerate() {
            for (column, index) in free.iter().enumerate() {
                entries[column] = component(columns[*index], row);
            }
        }
        let step = solve(matrix, vec![-residual.x, -residual.y, -residual.z])?;
        if step.iter().any(|value| !value.is_finite()) {
            return None;
        }
        let mut next = params;
        for (column, index) in free.iter().enumerate() {
            next.set(*index, params.get(*index) + step[column]);
        }
        params = unwrap_against(next, params, a, b);
        params.set(held, start.get(held));
        last_step = step.iter().map(|value| value.abs()).fold(0.0_f64, f64::max);
    }
    (agreement(a, b, params).0.length() <= floor).then_some(params)
}

/// Newton with one parameter held on a domain boundary, so the endpoint lands on the trim rather
/// than past it, and only when the free parameters stayed inside their own patches.
#[allow(clippy::too_many_arguments)]
fn correct_on_boundary(
    a: &SurfaceDef,
    b: &SurfaceDef,
    start: Params,
    fixed: usize,
    value: f64,
    tolerance: Tolerance,
    domain_a: Domain,
    domain_b: Domain,
) -> Option<Params> {
    let mut pinned = start;
    pinned.set(fixed, value);
    // Solve boundary endpoints to near machine precision so adjacent seam-patched faces meet at
    // the exact same point regardless of which side the march approached the seam from. Near a
    // tangency the agreement residual vanishes quadratically, so convergence is judged by the
    // parameter step rather than by the residual floor alone.
    let end = correct_holding_to_boundary(a, b, pinned, fixed, tolerance)
        .or_else(|| correct_holding(a, b, pinned, fixed, tolerance))?;
    for index in (0..4).filter(|index| *index != fixed) {
        let bounds = limits(index, a, domain_a, b, domain_b);
        if !inside(end.get(index), bounds) {
            return None;
        }
    }
    Some(end)
}

/// The parameters standing outside their own domains, in index order.
fn outside_indices(
    params: Params,
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
) -> Vec<usize> {
    [U_A, V_A, U_B, V_B]
        .into_iter()
        .filter(|index| {
            let bounds = limits(*index, a, domain_a, b, domain_b);
            !inside(params.get(*index), bounds)
        })
        .collect()
}

/// Where the branch leaves a trim, given which parameters ran outside: each one is pinned to its
/// own bound in turn and the rest solved, and the nearest of those endpoints to `point` is the stop.
///
/// One parameter is the usual case; two at once is a branch leaving through the corner of a patch,
/// where pinning only the first found would state an endpoint that is not the closest one.
#[allow(clippy::too_many_arguments)]
fn closest_boundary_hit(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
    point: Point3,
    reach: f64,
    tolerance: Tolerance,
    domain_a: Domain,
    domain_b: Domain,
    indices: &[usize],
) -> Option<Params> {
    let mut best: Option<(f64, Params)> = None;
    for &index in indices {
        let bounds = limits(index, a, domain_a, b, domain_b);
        if wraps(bounds) {
            // The end of a whole turn is the seam the branch crosses, not a place it can stop.
            continue;
        }
        // A failed corrector retries from the last *interior* station.
        // Clamping that value would pin the march to itself and leave a gap.
        let value = fold(params.get(index), bounds);
        let value = if value - bounds.low <= bounds.high - value {
            bounds.low
        } else {
            bounds.high
        };
        let Some(end) =
            correct_on_boundary(a, b, params, index, value, tolerance, domain_a, domain_b)
        else {
            continue;
        };
        let distance = sample_distance(a, b, end, point);
        if distance <= 8.0 * reach && best.as_ref().is_none_or(|(closest, _)| distance < *closest) {
            best = Some((distance, end));
        }
    }
    best.map(|(_, end)| end)
}

/// The four boundaries, the one the walk is closest to leaving through first: a fraction of each
/// parameter's own range, so a wide parameter and a narrow one are compared on the same footing.
fn boundary_order(
    params: Params,
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
) -> [usize; 4] {
    let mut indices = [U_A, V_A, U_B, V_B];
    let distance = |index: usize| {
        let bounds = limits(index, a, domain_a, b, domain_b);
        let extent = (bounds.high - bounds.low).max(f64::MIN_POSITIVE);
        let value = fold(params.get(index), bounds);
        (value - bounds.low).min(bounds.high - value).abs() / extent
    };
    indices.sort_by(|left, right| {
        distance(*left)
            .total_cmp(&distance(*right))
            .then(left.cmp(right))
    });
    indices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nearby_pole_can_still_be_beyond_a_bend() {
        // A quadratic ribbon shrinks to (0,0,0). At u=1/2 the
        // centreline is exactly one chord away from the tip.
        let reached = |middle, last| {
            let control = [(0., 0.), middle, last]
                .map(|(x, z)| [-1., 1.].map(|v| Point3::new(x, v * x, z)).to_vec())
                .to_vec();
            let patch = cadio_model::NurbsSurface::new(
                2,
                1,
                control,
                vec![vec![1.; 2]; 3],
                vec![0., 0., 0., 1., 1., 1.],
                vec![0., 0., 1., 1.],
            )
            .unwrap();
            let surface = SurfaceDef::Nurbs(Box::new(patch));
            let frame = surface.eval(0.5, 0.5);
            let tangent = frame.du * (-1. / frame.du.length());
            let (u, v) = surface_rates(frame.du, frame.dv, tangent);
            let p = Params([0.5, 0.5, 0., 0.]);
            reached_pole(
                &surface,
                U_A,
                p,
                &[u, v, 0., 0.],
                frame.point,
                tangent,
                0.25,
            )
        };
        let (end, tip) = reached((0.25, 0.), (0.5, 0.)).unwrap();
        assert_eq!(end.get(U_A), 0.);
        assert_eq!(tip, Point3::default());
        // The tangent prediction ends inside the chart.
        assert!(reached((0., 0.125), (1., -0.25)).is_none());
        // The predictor reaches the end but the tip is sideways.
        assert!(reached((0.5, 0.125), (0., -0.25)).is_none());
    }
}
