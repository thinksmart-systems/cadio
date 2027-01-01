use super::super::fit::{branch_error, spline_curve};
use super::super::march::{fastest, overshot, surface_rates};
use super::super::tangency::disambiguate_crossing_tangent;
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn march_nurbs_branch(
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    seed: Params,
    initial_tangent: Option<Vector3>,
    tolerance: Tolerance,
    scale: f64,
) -> Result<Trace, SsiError> {
    let seed = fold_nurbs_params(seed, domain_a, period_a, domain_b, period_b);
    let start = nurbs_sample_at(surf_a, domain_a, period_a, seed);

    let (forward, closed_fwd) = walk_nurbs(
        surf_a,
        domain_a,
        period_a,
        surf_b,
        domain_b,
        period_b,
        seed,
        &start,
        1.0,
        initial_tangent,
        tolerance,
        scale,
    )?;
    if closed_fwd {
        let mut samples = Vec::with_capacity(forward.len() + 1);
        samples.push(start);
        samples.extend(forward);
        return Ok(Trace {
            samples,
            closed: true,
        });
    }

    let (mut backward, closed_bwd) = walk_nurbs(
        surf_a,
        domain_a,
        period_a,
        surf_b,
        domain_b,
        period_b,
        seed,
        &start,
        -1.0,
        initial_tangent,
        tolerance,
        scale,
    )?;
    backward.reverse();
    backward.push(start);
    if closed_bwd {
        return Ok(Trace {
            samples: backward,
            closed: true,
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
    Ok(Trace {
        samples: deduped,
        closed: false,
    })
}

enum MarchStep {
    Inside(Params),
    Boundary(Params),
}

#[allow(clippy::too_many_arguments)]
fn walk_nurbs(
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    seed: Params,
    start: &Sample,
    sense: f64,
    initial_tangent: Option<Vector3>,
    tolerance: Tolerance,
    scale: f64,
) -> Result<(Vec<Sample>, bool), SsiError> {
    let base_step = scale / 1024.0;
    let coverage = seed_reach(tolerance, scale);
    let floor = base_step / 512.0;
    let max_step = scale / 20.0;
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
        if samples.len() == MAX_MARCH_STEPS {
            return Err(SsiError::TraceLimit);
        }
        let tangent = match nurbs_tangent(
            surf_a, domain_a, period_a, surf_b, domain_b, period_b, params, tolerance,
        ) {
            Some(t) => {
                last_tangent = Some(t);
                t
            }
            None => {
                if samples.is_empty()
                    && let Some(t0) = initial_tangent
                {
                    last_tangent = Some(t0);
                    t0
                } else if let Some(lt) = last_tangent {
                    let folded = fold_nurbs_params(params, domain_a, period_a, domain_b, period_b);
                    disambiguate_crossing_tangent(surf_a, surf_b, folded, lt, tolerance)
                        .unwrap_or(lt)
                } else {
                    break;
                }
            }
        };
        if start_tangent.is_none() {
            start_tangent = Some(tangent);
        }
        let dir = tangent * sense;
        let limit = nurbs_curvature_step(
            surf_a, domain_a, period_a, surf_b, domain_b, period_b, params, dir, tolerance,
            base_step, coverage,
        )
        .clamp(floor, max_step);
        let reach = step.min(limit).max(floor);

        match advance_nurbs(
            surf_a, domain_a, period_a, surf_b, domain_b, period_b, params, point, dir, reach,
            history, tolerance,
        ) {
            Some(MarchStep::Inside(next)) => {
                let next_sample = nurbs_sample_at(surf_a, domain_a, period_a, next);
                let step_len = next_sample.point.distance(point);
                traveled += step_len;
                history = Some((params, step_len));
                params = next;
                point = next_sample.point;
                samples.push(next_sample);
                step = (reach * 1.5).min(max_step);

                let heading = nurbs_tangent(
                    surf_a, domain_a, period_a, surf_b, domain_b, period_b, params, tolerance,
                )
                .or(last_tangent);
                let aligns = match (heading, start_tangent) {
                    (Some(here), Some(there)) => here.dot(there) >= 0.9,
                    _ => false,
                };
                if traveled > 8.0 * reach && aligns && point.distance(start.point) <= 1.5 * reach {
                    if samples.len() > 1 && overshot(start.point, point, heading, sense, reach) {
                        samples.pop();
                    }
                    closed = true;
                    break;
                }
            }
            Some(MarchStep::Boundary(next)) => {
                let next_sample = nurbs_sample_at(surf_a, domain_a, period_a, next);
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

fn seed_reach(tolerance: Tolerance, scale: f64) -> f64 {
    (tolerance.linear() * 16.0).max(scale * 1e-5)
}

#[allow(clippy::too_many_arguments)]
fn nurbs_curvature_step(
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    params: Params,
    tangent: Vector3,
    tolerance: Tolerance,
    base_step: f64,
    coverage: f64,
) -> f64 {
    let kappa = |surf: &SurfaceDef, d: Domain, per: (Option<f64>, Option<f64>), u: f64, v: f64| {
        let uf = fold_axis(u, d.u0, d.u1, per.0);
        let vf = fold_axis(v, d.v0, d.v1, per.1);
        let d2 = evaluate_d2(surf, uf, vf);
        let (du, dv) = surface_rates(d2.du, d2.dv, tangent);
        let accel = d2.duu * (du * du) + d2.duv * (2.0 * du * dv) + d2.dvv * (dv * dv);
        (d2.normal, accel.dot(d2.normal))
    };
    let (na, ka) = kappa(surf_a, domain_a, period_a, params.get(U_A), params.get(V_A));
    let (nb, kb) = kappa(surf_b, domain_b, period_b, params.get(U_B), params.get(V_B));
    let k = ka.abs().max(kb.abs());
    if k.is_finite() && k > 0.0 {
        let chord = (8.0 * tolerance.linear() / k).sqrt();
        let surface_step = chord.max(base_step.min(1.0 / (256.0 * k)));
        // The section can turn much faster than either support. Its curvature
        // projects onto the normals as ka and kb. Keep chord sagitta (k ds² / 8)
        // within a quarter of the seed reach, including near the closing chord.
        let curvature = section_magnitude(na, ka, nb, kb);
        surface_step.min((2.0 * coverage / curvature).sqrt())
    } else {
        f64::INFINITY
    }
}

#[allow(clippy::too_many_arguments)]
fn advance_nurbs(
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    params: Params,
    point: Point3,
    tangent: Vector3,
    reach: f64,
    history: Option<(Params, f64)>,
    tolerance: Tolerance,
) -> Option<MarchStep> {
    let (_, _, fa, fb) = nurbs_agreement(
        surf_a, domain_a, period_a, surf_b, domain_b, period_b, params,
    );
    let (ra_u, ra_v) = surface_rates(fa.du, fa.dv, tangent);
    let (rb_u, rb_v) = surface_rates(fb.du, fb.dv, tangent);
    let rates = [ra_u, ra_v, rb_u, rb_v];
    let lengths = [
        fa.du.length(),
        fa.dv.length(),
        fb.du.length(),
        fb.dv.length(),
    ];
    let held = fastest(&rates, lengths);

    let carried = match history {
        Some((prev, len)) if len > 0.0 => {
            let ratio = (reach / len).clamp(0.25, 4.0);
            let mut pred = params;
            for i in [U_A, V_A, U_B, V_B] {
                pred.set(i, params.get(i) + (params.get(i) - prev.get(i)) * ratio);
            }
            Some(unwrap_nurbs(pred, params, period_a, period_b))
        }
        _ => None,
    };

    let mut along = params;
    for i in [U_A, V_A, U_B, V_B] {
        along.set(i, params.get(i) + rates[i] * reach);
    }
    let along = unwrap_nurbs(along, params, period_a, period_b);

    for predicted in carried.into_iter().chain(std::iter::once(along)) {
        if let Some(next) = correct_nurbs_holding(
            surf_a,
            domain_a,
            period_a,
            surf_b,
            domain_b,
            period_b,
            predicted,
            held,
            precision(tolerance),
        ) {
            let next = unwrap_nurbs(next, params, period_a, period_b);
            let outside = nurbs_outside_indices(next, domain_a, period_a, domain_b, period_b);
            if outside.is_empty() {
                return Some(MarchStep::Inside(next));
            }
            if let Some(end) = closest_nurbs_boundary(
                surf_a, domain_a, period_a, surf_b, domain_b, period_b, next, point, reach,
                tolerance, &outside,
            ) {
                return Some(MarchStep::Boundary(end));
            }
        }
    }

    let near: Vec<usize> = [U_A, V_A, U_B, V_B]
        .into_iter()
        .filter(|&i| {
            let lim = nurbs_limits(i, domain_a, period_a, domain_b, period_b);
            if wraps(lim) {
                return false;
            }
            let v = params.get(i);
            let gap = (v - lim.low).min(lim.high - v).max(0.0);
            gap * lengths[i] <= 2.5 * reach
        })
        .collect();
    closest_nurbs_boundary(
        surf_a, domain_a, period_a, surf_b, domain_b, period_b, params, point, reach, tolerance,
        &near,
    )
    .map(MarchStep::Boundary)
}

#[allow(clippy::too_many_arguments)]
fn correct_nurbs_holding(
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    start: Params,
    held: usize,
    target: f64,
) -> Option<Params> {
    let free: [usize; 3] = {
        let mut arr = [0usize; 3];
        let mut slot = 0;
        for i in 0..4 {
            if i != held {
                arr[slot] = i;
                slot += 1;
            }
        }
        arr
    };
    let mut params = start;
    for _ in 0..16 {
        let (residual, cols, a, b) = nurbs_agreement(
            surf_a, domain_a, period_a, surf_b, domain_b, period_b, params,
        );
        let len = residual.length();
        if !len.is_finite() {
            return None;
        }
        if len.max(section_offset(a.point, &a, &b)) <= target {
            return Some(params);
        }
        let mut mat = vec![vec![0.0; 3]; 3];
        for (row, entries) in mat.iter_mut().enumerate() {
            for (col, &idx) in free.iter().enumerate() {
                entries[col] = component(cols[idx], row);
            }
        }
        let step = solve(mat, vec![-residual.x, -residual.y, -residual.z])?;
        if step.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let mut alpha = 1.0;
        let mut accepted = false;
        for _ in 0..6 {
            let mut next = params;
            for (col, &idx) in free.iter().enumerate() {
                next.set(idx, params.get(idx) + alpha * step[col]);
            }
            next = unwrap_nurbs(next, params, period_a, period_b);
            next.set(held, start.get(held));
            let next_len =
                nurbs_agreement(surf_a, domain_a, period_a, surf_b, domain_b, period_b, next)
                    .0
                    .length();
            if next_len < len || next_len <= target {
                params = next;
                accepted = true;
                break;
            }
            alpha *= 0.5;
        }
        if !accepted {
            break;
        }
    }
    (nurbs_agreement(
        surf_a, domain_a, period_a, surf_b, domain_b, period_b, params,
    )
    .0
    .length()
        <= target)
        .then_some(params)
}

#[allow(clippy::too_many_arguments)]
fn correct_nurbs_on_boundary(
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    start: Params,
    fixed: usize,
    value: f64,
    tolerance: Tolerance,
) -> Option<Params> {
    let mut pinned = start;
    pinned.set(fixed, value);
    let floor = precision(tolerance);
    let free: [usize; 3] = {
        let mut arr = [0usize; 3];
        let mut slot = 0;
        for i in 0..4 {
            if i != fixed {
                arr[slot] = i;
                slot += 1;
            }
        }
        arr
    };

    let mut params = pinned;
    let mut last_step = f64::INFINITY;
    for _ in 0..48 {
        let (residual, cols, _, _) = nurbs_agreement(
            surf_a, domain_a, period_a, surf_b, domain_b, period_b, params,
        );
        let len = residual.length();
        if !len.is_finite() {
            return None;
        }
        if last_step <= 1e-12 * (1.0 + value.abs()) && len <= floor {
            break;
        }
        let mut mat = vec![vec![0.0; 3]; 3];
        for (row, entries) in mat.iter_mut().enumerate() {
            for (col, &idx) in free.iter().enumerate() {
                entries[col] = component(cols[idx], row);
            }
        }
        let Some(step) = solve(mat, vec![-residual.x, -residual.y, -residual.z]) else {
            break;
        };
        if step.iter().any(|v| !v.is_finite()) {
            break;
        }
        let mut alpha = 1.0;
        let mut accepted = false;
        for _ in 0..8 {
            let mut next = params;
            for (col, &idx) in free.iter().enumerate() {
                next.set(idx, params.get(idx) + alpha * step[col]);
            }
            next = unwrap_nurbs(next, params, period_a, period_b);
            next.set(fixed, value);
            let next_len =
                nurbs_agreement(surf_a, domain_a, period_a, surf_b, domain_b, period_b, next)
                    .0
                    .length();
            if next_len <= len || next_len <= floor {
                last_step = step
                    .iter()
                    .map(|v| (v * alpha).abs())
                    .fold(0.0_f64, f64::max);
                params = next;
                accepted = true;
                break;
            }
            alpha *= 0.5;
        }
        if !accepted {
            break;
        }
    }

    let final_len = nurbs_agreement(
        surf_a, domain_a, period_a, surf_b, domain_b, period_b, params,
    )
    .0
    .length();
    if final_len > floor * 4.0 {
        return None;
    }

    // Clamp tiny numeric overshoot on free non-periodic bounds and verify all free parameters lie
    // within their patch domains.
    for &idx in &free {
        let lim = nurbs_limits(idx, domain_a, period_a, domain_b, period_b);
        if wraps(lim) {
            continue;
        }
        let v = params.get(idx);
        let tol_p = (lim.high - lim.low).abs() * 1e-7;
        if v < lim.low - tol_p || v > lim.high + tol_p {
            return None;
        }
        if v < lim.low || v > lim.high {
            params.set(idx, v.clamp(lim.low, lim.high));
        }
    }
    let checked = nurbs_agreement(
        surf_a, domain_a, period_a, surf_b, domain_b, period_b, params,
    )
    .0
    .length();
    (checked <= tolerance.linear()).then_some(params)
}

fn nurbs_outside_indices(
    params: Params,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
) -> Vec<usize> {
    [U_A, V_A, U_B, V_B]
        .into_iter()
        .filter(|&i| {
            let lim = nurbs_limits(i, domain_a, period_a, domain_b, period_b);
            if wraps(lim) {
                return false;
            }
            let s = slack(lim);
            params.get(i) < lim.low - s || params.get(i) > lim.high + s
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn closest_nurbs_boundary(
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    params: Params,
    point: Point3,
    reach: f64,
    tolerance: Tolerance,
    indices: &[usize],
) -> Option<Params> {
    let mut best: Option<(f64, Params)> = None;
    for &idx in indices {
        let lim = nurbs_limits(idx, domain_a, period_a, domain_b, period_b);
        if wraps(lim) {
            continue;
        }
        let v = params.get(idx);
        let bound_val = if (v - lim.low).abs() <= (lim.high - v).abs() {
            lim.low
        } else {
            lim.high
        };
        let Some(end) = correct_nurbs_on_boundary(
            surf_a, domain_a, period_a, surf_b, domain_b, period_b, params, idx, bound_val,
            tolerance,
        ) else {
            continue;
        };
        let dist = nurbs_sample_at(surf_a, domain_a, period_a, end)
            .point
            .distance(point);
        if dist <= 8.0 * reach && best.is_none_or(|(d, _)| dist < d) {
            best = Some((dist, end));
        }
    }
    best.map(|(_, end)| end)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn mark_covered_seeds(
    trace: &Trace,
    seeds: &[Params],
    used: &mut [bool],
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    tolerance: Tolerance,
    scale: f64,
) {
    let reach = seed_reach(tolerance, scale);
    for (other, candidate) in seeds.iter().enumerate() {
        if used[other] {
            continue;
        }
        let pt = eval_nurbs_folded(
            surf_a,
            domain_a,
            period_a,
            candidate.get(U_A),
            candidate.get(V_A),
        )
        .point;
        let (distance, along_trail) = trail_distance(trace, pt);
        if distance > reach {
            continue;
        }
        let here = nurbs_tangent(
            surf_a, domain_a, period_a, surf_b, domain_b, period_b, *candidate, tolerance,
        );
        let same_dir = match (along_trail, here) {
            (Some(a), Some(b)) => a.dot(b).abs() >= 0.7,
            _ => true,
        };
        if same_dir {
            used[other] = true;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Periodic NURBS seam splitting (keeps every emitted PCurve::Nurbs2 inside [lo, hi])
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(super) fn split_trace_at_nurbs_seams(
    trace: Trace,
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    tolerance: Tolerance,
) -> Vec<Trace> {
    let periodic_axes: Vec<(usize, f64, f64)> = [
        (U_A, domain_a.u0, domain_a.u1, period_a.0),
        (V_A, domain_a.v0, domain_a.v1, period_a.1),
        (U_B, domain_b.u0, domain_b.u1, period_b.0),
        (V_B, domain_b.v0, domain_b.v1, period_b.1),
    ]
    .into_iter()
    .filter_map(|(axis, lo, hi, per)| {
        let p = per?;
        ((hi - lo - p).abs() <= 1e-6 * p).then_some((axis, lo, p))
    })
    .collect();

    if periodic_axes.is_empty() {
        return vec![trace];
    }

    let mut samples = trace.samples;
    if trace.closed {
        let first = samples[0];
        let last = samples[samples.len() - 1];
        let closing = unwrap_nurbs(first.params(), last.params(), period_a, period_b);
        samples.push(Sample {
            point: first.point,
            ua: closing.get(U_A),
            va: closing.get(V_A),
            ub: closing.get(U_B),
            vb: closing.get(V_B),
        });
    }

    let bucket = |val: f64, lo: f64, p: f64| -> i64 { ((val - lo) / p).floor() as i64 };
    let mut has_crossing = false;
    for pair in samples.windows(2) {
        let p0 = pair[0].params();
        let p1 = pair[1].params();
        for &(axis, lo, p) in &periodic_axes {
            if bucket(p0.get(axis), lo, p) != bucket(p1.get(axis), lo, p) {
                has_crossing = true;
                break;
            }
        }
        if has_crossing {
            break;
        }
    }

    if !has_crossing {
        // Shift whole trace by integer period multiples into [lo, hi] if needed.
        let mut shifted = if trace.closed {
            samples[..samples.len() - 1].to_vec()
        } else {
            samples
        };
        shift_trace_into_domain(&mut shifted, &periodic_axes);
        return vec![Trace {
            samples: shifted,
            closed: trace.closed,
        }];
    }

    // Split trace at every seam crossing so each piece lies strictly inside one periodic sheet.
    let mut pieces: Vec<Vec<Sample>> = Vec::new();
    let mut current: Vec<Sample> = vec![samples[0]];
    for i in 0..samples.len() - 1 {
        let s0 = samples[i];
        let s1 = samples[i + 1];
        let p0 = s0.params();
        let p1 = s1.params();
        let mut crossings: Vec<(f64, usize, f64)> = Vec::new();
        for &(axis, lo, p) in &periodic_axes {
            let b0 = bucket(p0.get(axis), lo, p);
            let b1 = bucket(p1.get(axis), lo, p);
            if b0 == b1 {
                continue;
            }
            let step = if b1 > b0 { 1 } else { -1 };
            let mut b = b0;
            while b != b1 {
                let seam = if step > 0 {
                    lo + ((b + 1) as f64) * p
                } else {
                    lo + (b as f64) * p
                };
                let denom = p1.get(axis) - p0.get(axis);
                if denom.abs() > 1e-15 {
                    let frac = ((seam - p0.get(axis)) / denom).clamp(0.0, 1.0);
                    crossings.push((frac, axis, seam));
                }
                b += step;
            }
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (frac, axis, seam) in crossings {
            let mut interp = Params([
                p0.get(0) + (p1.get(0) - p0.get(0)) * frac,
                p0.get(1) + (p1.get(1) - p0.get(1)) * frac,
                p0.get(2) + (p1.get(2) - p0.get(2)) * frac,
                p0.get(3) + (p1.get(3) - p0.get(3)) * frac,
            ]);
            interp.set(axis, seam);
            let exact = correct_nurbs_holding(
                surf_a,
                domain_a,
                period_a,
                surf_b,
                domain_b,
                period_b,
                interp,
                axis,
                precision(tolerance),
            )
            .unwrap_or(interp);
            let seam_sample = nurbs_sample_at(surf_a, domain_a, period_a, exact);
            if current.last().is_none_or(|last| {
                last.point.distance(seam_sample.point) > tolerance.linear() * 1e-3
            }) {
                current.push(seam_sample);
            }
            let piece_len: f64 = current
                .windows(2)
                .map(|w| w[0].point.distance(w[1].point))
                .sum();
            if current.len() >= 2 && piece_len > tolerance.linear() {
                pieces.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
            current.push(seam_sample);
        }
        if current
            .last()
            .is_none_or(|last| last.point.distance(s1.point) > tolerance.linear() * 1e-3)
        {
            current.push(s1);
        }
    }
    let tail_len: f64 = current
        .windows(2)
        .map(|w| w[0].point.distance(w[1].point))
        .sum();
    if current.len() >= 2 && tail_len > tolerance.linear() {
        pieces.push(current);
    }

    // If the original trace was closed and split into multiple pieces, re-join the last piece with
    // the first piece if they live in the same sheet (only happens when the start wasn't on a seam).
    if trace.closed && pieces.len() >= 2 {
        let mut first = pieces.remove(0);
        let mut last = pieces.pop().unwrap_or_default();
        if !last.is_empty() && !first.is_empty() {
            let last_end = last[last.len() - 1].params();
            let first_start = first[0].params();
            let mut delta = [0.0; 4];
            for &(axis, _lo, p) in &periodic_axes {
                delta[axis] = ((last_end.get(axis) - first_start.get(axis)) / p).round() * p;
            }
            for s in &mut first {
                s.ua += delta[0];
                s.va += delta[1];
                s.ub += delta[2];
                s.vb += delta[3];
            }
            last.extend(first.into_iter().skip(1));
            pieces.insert(0, last);
        }
    }

    let mut out = Vec::with_capacity(pieces.len());
    for mut piece in pieces {
        shift_trace_into_domain(&mut piece, &periodic_axes);
        let closes_3d = piece.len() >= 4
            && piece[0].point.distance(piece[piece.len() - 1].point) <= tolerance.linear() * 4.0;
        if closes_3d {
            // Whether the 3D loop closes in the same UV point or wraps by a full period `[u0, u1]`,
            // popping the duplicated closing sample lets `fit_nurbs_branch` unwrap the exact drift
            // and fit a C2 periodic spline (`closed = true`) with zero natural-end UV overshoot.
            piece.pop();
            out.push(Trace {
                samples: piece,
                closed: true,
            });
        } else {
            out.push(Trace {
                samples: piece,
                closed: false,
            });
        }
    }
    out
}

fn shift_trace_into_domain(samples: &mut [Sample], periodic_axes: &[(usize, f64, f64)]) {
    if samples.is_empty() {
        return;
    }
    for &(axis, lo, p) in periodic_axes {
        let mid_sum: f64 =
            samples.iter().map(|s| s.params().get(axis)).sum::<f64>() / samples.len() as f64;
        let shift = ((mid_sum - lo) / p).floor() * p;
        if shift != 0.0 {
            for s in samples.iter_mut() {
                let mut pr = s.params();
                pr.set(axis, pr.get(axis) - shift);
                s.ua = pr.get(0);
                s.va = pr.get(1);
                s.ub = pr.get(2);
                s.vb = pr.get(3);
            }
        }
        // Clamp any endpoint that sits within machine epsilon of [lo, lo + p].
        let hi = lo + p;
        for s in samples.iter_mut() {
            let mut pr = s.params();
            let v = pr.get(axis);
            if v < lo && lo - v <= 1e-7 * p {
                pr.set(axis, lo);
            } else if v > hi && v - hi <= 1e-7 * p {
                pr.set(axis, hi);
            }
            s.ua = pr.get(0);
            s.va = pr.get(1);
            s.ub = pr.get(2);
            s.vb = pr.get(3);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Adaptive synchronized fitting of 3D NurbsCurve + paired PCurve::Nurbs2
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(super) fn fit_nurbs_branch(
    trace: &Trace,
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    tolerance: Tolerance,
) -> Result<SsiBranch, SsiError> {
    let mut points = trace.samples.clone();
    if trace.closed {
        let first = trace.samples[0];
        let last = trace.samples[trace.samples.len() - 1];
        let closing = unwrap_nurbs(first.params(), last.params(), period_a, period_b);
        points.push(Sample {
            point: first.point,
            ua: closing.get(U_A),
            va: closing.get(V_A),
            ub: closing.get(U_B),
            vb: closing.get(V_B),
        });
    }

    // Remove near-duplicate interior samples on open traces to prevent ill-conditioned knots.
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
            for &s in &points[1..points.len() - 1] {
                if s.point.distance(filtered[filtered.len() - 1].point) > min_gap {
                    filtered.push(s);
                }
            }
            while filtered.len() > 1
                && last.point.distance(filtered[filtered.len() - 1].point) <= min_gap
            {
                filtered.pop();
            }
            filtered.push(last);
            if filtered.len() >= 2 {
                points = filtered;
            }
        }
    }

    if points.len() < 2 {
        return Err(SsiError::Fitting("a branch of fewer than two samples"));
    }

    // Start with a compact anchor subset and adaptively insert anchors only on failing spans.
    let initial_count = if !trace.closed && points.len() >= 2 {
        points.len().min(17)
    } else {
        points.len().min(25)
    };
    let mut anchors: Vec<Sample> = (0..initial_count)
        .map(|k| points[k * (points.len() - 1) / (initial_count - 1).max(1)])
        .collect();

    let target = tolerance.linear();
    // Fit with a 4x safety margin below `target` so downstream trim re-sampling (e.g. Green's
    // theorem boundary quadrature and sub-curve splitting) stays strictly inside `tol(F)`.
    let fit_target = target * 0.25;
    // Try straight single span first for open branches.
    if !trace.closed && anchors.len() > 2 {
        let two = vec![points[0], points[points.len() - 1]];
        if let Some(branch) = try_build_synchronized(&two, false, surf_a, surf_b)
            && branch.max_error <= fit_target
            && trace_fits(&branch, &points, target)
            && crate::pcurve::agrees(
                surf_a,
                &CurveDef::Nurbs(branch.curve_3d.clone()),
                &branch.pcurve_a,
                fit_target,
            )
            && crate::pcurve::agrees(
                surf_b,
                &CurveDef::Nurbs(branch.curve_3d.clone()),
                &branch.pcurve_b,
                fit_target,
            )
        {
            return Ok(branch);
        }
    }

    for _round in 0..18 {
        let Some(branch) = try_build_synchronized(&anchors, trace.closed, surf_a, surf_b) else {
            return Err(SsiError::Fitting("synchronized cubic spline solve failed"));
        };
        let ts = chord_params_nurbs(&anchors);
        let mut max_error = branch.max_error;
        let mut worst_overall = max_error;
        let mut bad_spans: Vec<usize> = Vec::new();
        let active_goal = if anchors.len() > MAX_FIT_ANCHORS / 2 {
            target
        } else {
            fit_target
        };

        for span in 0..anchors.len() - 1 {
            let t0 = ts[span];
            let t1 = ts[span + 1];
            let mut span_err = 0.0_f64;
            for frac in [0.2, 0.4, 0.5, 0.6, 0.8] {
                let t = t0 + (t1 - t0) * frac;
                let (gap, offset) = fit_errors(&branch, surf_a, surf_b, t);
                max_error = max_error.max(gap);
                span_err = span_err.max(gap).max(offset);
            }
            worst_overall = worst_overall.max(span_err);
            if span_err > active_goal * 0.85 {
                bad_spans.push(span);
            }
        }

        if worst_overall <= active_goal
            && trace_fits(&branch, &points, target)
            && crate::pcurve::agrees(
                surf_a,
                &CurveDef::Nurbs(branch.curve_3d.clone()),
                &branch.pcurve_a,
                active_goal,
            )
            && crate::pcurve::agrees(
                surf_b,
                &CurveDef::Nurbs(branch.curve_3d.clone()),
                &branch.pcurve_b,
                active_goal,
            )
        {
            return Ok(SsiBranch {
                max_error,
                ..branch
            });
        }

        if bad_spans.is_empty() {
            // Identify which spans actually contain a failing trace point or pcurve mismatch.
            bad_spans =
                failing_trace_spans(&branch, &anchors, &ts, &points, surf_a, surf_b, target);
            if bad_spans.is_empty() {
                bad_spans = (0..anchors.len() - 1).collect();
            }
        }
        if anchors.len() + bad_spans.len() > MAX_FIT_ANCHORS {
            return Err(SsiError::Fitting(
                "NURBS intersection curve exceeded fitting precision budget",
            ));
        }

        // Insert exact midpoint samples into each failing span.
        let mut next_anchors = Vec::with_capacity(anchors.len() + bad_spans.len());
        let mut bad_iter = bad_spans.iter().copied().peekable();
        for span in 0..anchors.len() - 1 {
            next_anchors.push(anchors[span]);
            if bad_iter.peek() == Some(&span) {
                bad_iter.next();
                if let Some(mid) = midpoint_sample(
                    anchors[span],
                    anchors[span + 1],
                    surf_a,
                    domain_a,
                    period_a,
                    surf_b,
                    domain_b,
                    period_b,
                    tolerance,
                ) {
                    next_anchors.push(mid);
                }
            }
        }
        next_anchors.push(anchors[anchors.len() - 1]);
        if next_anchors.len() == anchors.len() {
            break;
        }
        anchors = next_anchors;
    }

    Err(SsiError::Fitting(
        "NURBS intersection curve exceeded fitting precision budget",
    ))
}

#[allow(clippy::too_many_arguments)]
fn midpoint_sample(
    s0: Sample,
    s1: Sample,
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    tolerance: Tolerance,
) -> Option<Sample> {
    let mid_guess = Params([
        0.5 * (s0.ua + s1.ua),
        0.5 * (s0.va + s1.va),
        0.5 * (s0.ub + s1.ub),
        0.5 * (s0.vb + s1.vb),
    ]);
    let d_params = [
        (s1.ua - s0.ua).abs(),
        (s1.va - s0.va).abs(),
        (s1.ub - s0.ub).abs(),
        (s1.vb - s0.vb).abs(),
    ];
    let held = (0..4)
        .max_by(|&i, &j| d_params[i].total_cmp(&d_params[j]))
        .unwrap_or(0);
    let corrected = correct_nurbs_holding(
        surf_a,
        domain_a,
        period_a,
        surf_b,
        domain_b,
        period_b,
        mid_guess,
        held,
        precision(tolerance),
    )
    .or_else(|| {
        refine_nurbs_seed(
            surf_a, domain_a, period_a, surf_b, domain_b, period_b, mid_guess, tolerance,
        )
    })?;
    let sample = nurbs_sample_at(surf_a, domain_a, period_a, corrected);
    let min_sep = s0.point.distance(s1.point) * 1e-4;
    if sample.point.distance(s0.point) <= min_sep || sample.point.distance(s1.point) <= min_sep {
        return None;
    }
    Some(sample)
}

fn chord_params_nurbs(samples: &[Sample]) -> Vec<f64> {
    let mut ts = vec![0.0];
    for w in samples.windows(2) {
        let last = *ts.last().unwrap_or(&0.0);
        ts.push(last + w[0].point.distance(w[1].point));
    }
    let total = *ts.last().unwrap_or(&0.0);
    if total.is_finite() && total > 0.0 {
        for t in &mut ts {
            *t /= total;
        }
    } else {
        let n = samples.len().saturating_sub(1).max(1) as f64;
        ts = (0..samples.len()).map(|i| i as f64 / n).collect();
    }
    ts
}

fn try_build_synchronized(
    anchors: &[Sample],
    closed: bool,
    surf_a: &SurfaceDef,
    surf_b: &SurfaceDef,
) -> Option<SsiBranch> {
    let ts = chord_params_nurbs(anchors);
    let curve_pts: Vec<[f64; 3]> = anchors
        .iter()
        .map(|s| [s.point.x, s.point.y, s.point.z])
        .collect();
    let uv_a: Vec<[f64; 3]> = anchors.iter().map(|s| [s.ua, s.va, 0.0]).collect();
    let uv_b: Vec<[f64; 3]> = anchors.iter().map(|s| [s.ub, s.vb, 0.0]).collect();

    let curve_3d = spline_curve(&curve_pts, &ts, closed)?;
    let pa_3d = spline_curve(&uv_a, &ts, closed)?;
    let pb_3d = spline_curve(&uv_b, &ts, closed)?;

    let to_2d = |c: &NurbsCurve| -> Option<PCurve> {
        let control = c.control.iter().map(|p| Point2::new(p.x, p.y)).collect();
        NurbsCurve2::new(c.degree, control, c.weights.clone(), c.knots.clone())
            .ok()
            .map(PCurve::Nurbs2)
    };
    let pcurve_a = to_2d(&pa_3d)?;
    let pcurve_b = to_2d(&pb_3d)?;
    let max_error = branch_error(&curve_3d, &pcurve_a, &pcurve_b, surf_a, surf_b);
    Some(SsiBranch {
        curve_3d,
        pcurve_a,
        pcurve_b,
        closed,
        max_error,
    })
}

/// Report the measured curve disagreement separately from the estimated
/// displacement of the section. Both constrain refinement.
fn fit_errors(branch: &SsiBranch, surf_a: &SurfaceDef, surf_b: &SurfaceDef, t: f64) -> (f64, f64) {
    let p = branch.curve_3d.point_at(t);
    let pa = branch.pcurve_a.point_at(t);
    let pb = branch.pcurve_b.point_at(t);
    let a = surf_a.eval(pa.x, pa.y);
    let b = surf_b.eval(pb.x, pb.y);
    let gap = p
        .distance(a.point)
        .max(p.distance(b.point))
        .max(a.point.distance(b.point));
    (gap, section_offset(p, &a, &b))
}

/// Project `point` onto `curve` starting at parameter `t0` via 3 Gauss–Newton steps so tangential
/// reparameterization between the marched polyline and the adaptively refined spline never looks
/// like a geometric discrepancy.
fn geometric_distance_near(curve: &NurbsCurve, point: Point3, t0: f64) -> f64 {
    let mut t = t0.clamp(0.0, 1.0);
    let mut best = curve.point_at(t).distance(point);
    let dt_eps = 1e-6;
    for _ in 0..4 {
        let p = curve.point_at(t);
        let diff = Vector3::from(p) - Vector3::from(point);
        let t_lo = (t - dt_eps).max(0.0);
        let t_hi = (t + dt_eps).min(1.0);
        if t_hi <= t_lo {
            break;
        }
        let deriv = (Vector3::from(curve.point_at(t_hi)) - Vector3::from(curve.point_at(t_lo)))
            * (1.0 / (t_hi - t_lo));
        let denom = deriv.dot(deriv);
        if denom <= 1e-24 {
            break;
        }
        let step = diff.dot(deriv) / denom;
        let next = (t - step).clamp(0.0, 1.0);
        let dist = curve.point_at(next).distance(point);
        if dist < best {
            best = dist;
            t = next;
        } else {
            break;
        }
        if step.abs() <= 1e-12 {
            break;
        }
    }
    best
}

fn trace_fits(branch: &SsiBranch, points: &[Sample], target: f64) -> bool {
    let ts = chord_params_nurbs(points);
    let stride = (points.len() / 256).max(1);
    for idx in (0..points.len()).step_by(stride) {
        if geometric_distance_near(&branch.curve_3d, points[idx].point, ts[idx]) > target * 2.0 {
            return false;
        }
    }
    points[points.len() - 1]
        .point
        .distance(branch.curve_3d.point_at(1.0))
        <= target
}

fn failing_trace_spans(
    branch: &SsiBranch,
    anchors: &[Sample],
    ts: &[f64],
    points: &[Sample],
    surf_a: &SurfaceDef,
    surf_b: &SurfaceDef,
    target: f64,
) -> Vec<usize> {
    let mut flagged = vec![false; anchors.len().saturating_sub(1)];
    // Check dense samples of pcurve::agrees / branch_error to pinpoint failing spans.
    let checks = (anchors.len() * 4).clamp(64, 512);
    for k in 0..=checks {
        let t = k as f64 / checks as f64;
        let (gap, offset) = fit_errors(branch, surf_a, surf_b, t);
        if gap.max(offset) > target * 0.85 {
            let span = ts
                .partition_point(|&v| v <= t)
                .saturating_sub(1)
                .min(flagged.len().saturating_sub(1));
            flagged[span] = true;
        }
    }
    let pts_ts = chord_params_nurbs(points);
    let stride = (points.len() / 256).max(1);
    for idx in (0..points.len()).step_by(stride) {
        if geometric_distance_near(&branch.curve_3d, points[idx].point, pts_ts[idx]) > target * 2.0
        {
            let span = ts
                .partition_point(|&v| v <= pts_ts[idx])
                .saturating_sub(1)
                .min(flagged.len().saturating_sub(1));
            flagged[span] = true;
        }
    }
    flagged
        .into_iter()
        .enumerate()
        .filter_map(|(i, bad)| bad.then_some(i))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_oblique_parabolic_section_obeys_the_tighter_chord_limit() {
        // z=(x+2y)^2/2. The line x=3s/5, y=4s/5 cuts the roof in a
        // parabola with second derivative (11/5)^2 at its horizontal vertex.
        let coords = [-1., 0., 1.];
        let squares = [1., -1., 1.];
        let mut net = Vec::new();
        for (i, &x) in coords.iter().enumerate() {
            let mut column = Vec::new();
            for (j, &y) in coords.iter().enumerate() {
                column.push(Point3::new(
                    x,
                    y,
                    0.5 * squares[i] + 2. * x * y + 2. * squares[j],
                ));
            }
            net.push(column);
        }
        let knots = vec![0., 0., 0., 1., 1., 1.];
        let roof = SurfaceDef::nurbs(
            NurbsSurface::new(2, 2, net, vec![vec![1.; 3]; 3], knots.clone(), knots)
                .expect("oblique roof"),
        );
        let domain = Domain::new(0., 1., 0., 1.);
        let tangent = Vector3::new(0.6, 0.8, 0.);
        let k = 121. / 25.;
        let tol = Tolerance::for_scale(1.);
        for (sine, tol, expected) in [
            (1_f64, tol, 1. / (256. * k)),
            (0.025, tol, (2. * 1e-5 * 0.025_f64 / k).sqrt()),
            (1., Tolerance::for_scale(100.), (8. * 1e-5_f64 / k).sqrt()),
        ] {
            let reach = seed_reach(tol, 1.);
            let plane = SurfaceDef::Plane {
                origin: Point3::new(0., 0., 0.),
                normal: Vector3::new(-0.8 * sine, 0.6 * sine, (1. - sine * sine).sqrt()),
            };
            let step = nurbs_curvature_step(
                &roof,
                domain,
                (None, None),
                &plane,
                domain,
                (None, None),
                Params([0.5, 0.5, 0., 0.]),
                tangent,
                tol,
                1. / 1024.,
                reach,
            );
            assert!(
                (step - expected).abs() < 1e-12,
                "{sine} {step} vs {expected}"
            );
        }
    }

    #[test]
    fn parallel_supports_constrain_only_the_common_normal() {
        let z = Vector3::new(0., 0., 1.);
        // The tangent test treats this whole range as parallel.
        for sine in [0., 1e-12] {
            let opposite = Vector3::new(0., sine, -1.);
            assert_eq!(section_magnitude(z, 0.5, opposite, -3.), 3.);
            assert_eq!(section_magnitude(opposite, -3., z, 0.5), 3.);
        }
    }

    #[test]
    fn seed_coverage_tracks_the_model_scale_and_the_requested_accuracy() {
        let tol = Tolerance::for_scale(10.);
        assert!((seed_reach(tol, 10.) - 1e-4).abs() < 1e-14);
        assert!((seed_reach(tol, 0.01) - 1.6e-5).abs() < 1e-14);
    }
    #[test]
    fn only_the_spans_where_a_trim_drifts_need_new_stations() {
        // Two trims on one plane. The second drifts linearly away from
        // the first. Only intervals crossing the refinement limit need work.
        let plane = SurfaceDef::Plane {
            origin: Point3::new(0., 0., 0.),
            normal: Vector3::new(0., 0., 1.),
        };
        let failing = |end: f64| {
            let ts = [0., 0.25, 0.5, 0.75, 1.];
            let anchors =
                ts.map(|u| Sample::new(plane.eval(u, 0.).point, Params([u, 0., u, u * end])));
            let branch =
                try_build_synchronized(&anchors, false, &plane, &plane).expect("linear trims");
            failing_trace_spans(&branch, &anchors, &ts, &anchors, &plane, &plane, 1.)
        };
        assert!(failing(0.85).is_empty());
        assert_eq!(failing(1.), [3]);
        assert_eq!(failing(1.5), [2, 3]);
    }
}
