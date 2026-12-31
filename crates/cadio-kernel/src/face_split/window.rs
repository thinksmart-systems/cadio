//! Imprint both sides of a periodic seam in one parameter window.
use super::*;

/// A band can arrive as two independent winding rims (optionally curved or multi-edge) plus zero
/// or more zero-winding internal hole loops. Neither winding rim bounds a region alone. Cut both
/// rims along a hole-free (and when possible cut-free) meridian and join them with two copies of
/// that meridian in the chart, retaining all internal holes inside the opened window.
pub(super) fn open_band(
    face: &Face,
    surface: &SurfaceDef,
    splits: &[SplitCurve],
    boundary: &mut Vec<Source>,
    loops: &mut Vec<Vec<usize>>,
    chart: &mut Chart,
    tolerance: Tolerance,
) -> Option<()> {
    let period = chart.period.0?;
    if chart.period.1.is_some() || loops.len() != face.loops.len() {
        return None;
    }
    let u_eps = (chart.u_tol * 10.0).max(1e-4);

    let mut winding_loops: Vec<(usize, f64)> = Vec::new();
    let mut hole_loops: Vec<(usize, f64, f64)> = Vec::new();

    for (loop_idx, members) in loops.iter().enumerate() {
        let (first, last, u_lo, u_hi) = loop_u_stats(members, boundary, chart)?;
        let du = last.x - first.x;
        if face.loops[loop_idx].internal {
            if du.abs() > u_eps || u_hi - u_lo >= period - u_eps {
                return None;
            }
            hole_loops.push((loop_idx, u_lo, u_hi));
        } else if (du.abs() - period).abs() <= u_eps {
            winding_loops.push((loop_idx, du));
        } else {
            return None;
        }
    }
    if winding_loops.len() != 2 {
        return None;
    }

    let (rim0_idx, du0) = winding_loops[0];
    let (rim1_idx, du1) = winding_loops[1];
    let candidates = seam_candidates(
        &loops[rim0_idx],
        &loops[rim1_idx],
        &hole_loops,
        splits,
        boundary,
        period,
        u_eps,
        chart,
    );

    for u_seam in candidates {
        let Some((chain0, v0)) =
            open_winding_rim(&loops[rim0_idx], boundary, u_seam, period, du0 > 0.0, chart)
        else {
            continue;
        };
        let Some((mut chain1, v1)) =
            open_winding_rim(&loops[rim1_idx], boundary, u_seam, period, du1 > 0.0, chart)
        else {
            continue;
        };
        if (v0 - v1).abs() <= chart.v_tol * 10.0 {
            continue;
        }
        // Keep the two opened rims walking in opposite `u` directions so the meridians close one
        // continuous outer wire around the chart window.
        let rim0_pos = du0 > 0.0;
        let rim1_pos = du1 > 0.0;
        if rim0_pos == rim1_pos {
            chain1.reverse();
            for src in &mut chain1 {
                src.forward = !src.forward;
            }
        }
        let meridian = |u: f64, forward: bool| {
            let from = Point2::new(u, v0);
            let to = Point2::new(u, v1);
            let curve = CurveDef::line(surface.eval(u, v0).point, surface.eval(u, v1).point);
            let pcurve = PCurve::Line2 { from, to };
            pcurve::agrees(surface, &curve, &pcurve, tolerance.linear()).then_some(Source {
                curve,
                pcurve,
                closed: false,
                forward,
                tolerance: None,
                end_tolerances: [None, None],
                params: Vec::new(),
            })
        };
        let (first_mer_u, second_mer_u) = if rim0_pos {
            (u_seam + period, u_seam)
        } else {
            (u_seam, u_seam + period)
        };
        let (Some(mer_first), Some(mer_second)) =
            (meridian(first_mer_u, true), meridian(second_mer_u, false))
        else {
            continue;
        };

        let mut new_boundary: Vec<Source> = Vec::new();
        let mut outer_loop: Vec<usize> = Vec::new();
        for src in chain0 {
            outer_loop.push(new_boundary.len());
            new_boundary.push(src);
        }
        outer_loop.push(new_boundary.len());
        new_boundary.push(mer_first);
        for src in chain1 {
            outer_loop.push(new_boundary.len());
            new_boundary.push(src);
        }
        outer_loop.push(new_boundary.len());
        new_boundary.push(mer_second);

        let mut new_loops: Vec<Vec<usize>> = Vec::with_capacity(1 + hole_loops.len());
        new_loops.push(outer_loop);

        let mut holes_ok = true;
        for &(hole_idx, u_lo, u_hi) in &hole_loops {
            let h_mid = 0.5 * (u_lo + u_hi);
            let target_mid = u_seam + 0.5 * period;
            let shift = ((target_mid - h_mid) / period).round() * period;
            if u_lo + shift <= u_seam + chart.u_tol || u_hi + shift >= u_seam + period - chart.u_tol
            {
                holes_ok = false;
                break;
            }
            let mut ring_indices = Vec::with_capacity(loops[hole_idx].len());
            for &src_idx in &loops[hole_idx] {
                let src = &boundary[src_idx];
                ring_indices.push(new_boundary.len());
                new_boundary.push(Source {
                    curve: src.curve.clone(),
                    pcurve: shift_u(&src.pcurve, shift),
                    closed: src.closed,
                    forward: src.forward,
                    tolerance: src.tolerance,
                    end_tolerances: src.end_tolerances,
                    params: Vec::new(),
                });
            }
            new_loops.push(ring_indices);
        }
        if !holes_ok {
            continue;
        }

        *boundary = new_boundary;
        *loops = new_loops;
        chart.window.0 = u_seam;
        chart.window.1 = u_seam + period;
        if let Some((_, _, v_lo, v_hi)) = chart_extent(boundary, chart) {
            chart.window.2 = chart.window.2.min(v_lo);
            chart.window.3 = chart.window.3.max(v_hi);
        }
        return Some(());
    }
    None
}

fn source_ends(src: &Source) -> (Point2, Point2) {
    let a = src.pcurve.point_at(0.0);
    let b = src.pcurve.point_at(1.0);
    if src.forward { (a, b) } else { (b, a) }
}

fn loop_u_stats(
    members: &[usize],
    boundary: &[Source],
    chart: &Chart,
) -> Option<(Point2, Point2, f64, f64)> {
    let first = source_ends(&boundary[*members.first()?]).0;
    let last = source_ends(&boundary[*members.last()?]).1;
    let (mut u_lo, mut u_hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &idx in members {
        for (_, pt) in samples(&boundary[idx].pcurve, chart) {
            u_lo = u_lo.min(pt.x);
            u_hi = u_hi.max(pt.x);
        }
    }
    (u_lo.is_finite() && u_hi.is_finite()).then_some((first, last, u_lo, u_hi))
}

/// Merge periodic forbidden intervals inside `[0, period)` and return complementary open gaps
/// sorted widest-first.
fn periodic_free_gaps(intervals: &[(f64, f64)], period: f64, pad: f64) -> Vec<(f64, f64)> {
    let mut blocked: Vec<(f64, f64)> = Vec::new();
    for &(lo, hi) in intervals {
        let span = (hi - lo) + 2.0 * pad;
        if span >= period {
            return Vec::new();
        }
        let a = (lo - pad).rem_euclid(period);
        let b = a + span;
        if b <= period {
            blocked.push((a, b));
        } else {
            blocked.push((a, period));
            blocked.push((0.0, b - period));
        }
    }
    if blocked.is_empty() {
        return vec![(0.0, period)];
    }
    blocked.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (a, b) in blocked {
        if let Some(last) = merged.last_mut()
            && a <= last.1
        {
            last.1 = last.1.max(b);
        } else {
            merged.push((a, b));
        }
    }
    let mut gaps: Vec<(f64, f64)> = Vec::new();
    for pair in merged.windows(2) {
        if pair[1].0 > pair[0].1 {
            gaps.push((pair[0].1, pair[1].0));
        }
    }
    let wrap_gap = merged[0].0 + (period - merged[merged.len() - 1].1);
    if wrap_gap > 0.0 {
        gaps.push((merged[merged.len() - 1].1, merged[0].0 + period));
    }
    gaps.sort_by(|a, b| (b.1 - b.0).total_cmp(&(a.1 - a.0)));
    gaps
}

fn u_in_gaps(u: f64, gaps: &[(f64, f64)], period: f64) -> bool {
    let u_mod = u.rem_euclid(period);
    gaps.iter().any(|&(a, b)| {
        let shifted = if u_mod < a && b > period {
            u_mod + period
        } else {
            u_mod
        };
        shifted > a && shifted < b
    })
}

#[allow(clippy::too_many_arguments)]
fn seam_candidates(
    rim0: &[usize],
    rim1: &[usize],
    hole_loops: &[(usize, f64, f64)],
    splits: &[SplitCurve],
    boundary: &[Source],
    period: f64,
    pad: f64,
    chart: &Chart,
) -> Vec<f64> {
    let hole_intervals: Vec<(f64, f64)> = hole_loops.iter().map(|&(_, lo, hi)| (lo, hi)).collect();
    let hole_gaps = periodic_free_gaps(&hole_intervals, period, pad);
    if hole_gaps.is_empty() {
        return Vec::new();
    }

    let mut both_intervals = hole_intervals;
    for split in splits {
        let sampled = samples(&split.pcurve, chart);
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for (_, p) in &sampled {
            lo = lo.min(p.x);
            hi = hi.max(p.x);
        }
        if lo.is_finite() && hi.is_finite() && (hi - lo) < period * 0.9 {
            both_intervals.push((lo, hi));
        }
    }
    let clean_gaps = periodic_free_gaps(&both_intervals, period, pad);

    let mut candidates: Vec<f64> = Vec::new();
    let mut push_unique = |u: f64| {
        if !candidates.iter().any(|&c| {
            let d = (u - c).rem_euclid(period);
            d.min(period - d) <= 1e-6
        }) {
            candidates.push(u);
        }
    };

    // Prefer a longitude already shared by both rim starts (when clear of holes) so neither
    // rim needs splitting and no interior rim vertex is shifted onto a cut.
    let rim0_start = rim0.first().map(|&idx| source_ends(&boundary[idx]).0.x);
    let rim1_start = rim1.first().map(|&idx| source_ends(&boundary[idx]).0.x);
    if let (Some(u0), Some(u1)) = (rim0_start, rim1_start) {
        let d = (u0 - u1).rem_euclid(period);
        if d.min(period - d) <= chart.u_tol.max(1e-6) && u_in_gaps(u0, &hole_gaps, period) {
            push_unique(u0);
        }
    }
    let rim_starts: Vec<f64> = [rim0_start, rim1_start].into_iter().flatten().collect();
    for &u in &rim_starts {
        if u_in_gaps(u, &clean_gaps, period) {
            push_unique(u);
        }
    }
    for &(a, b) in &clean_gaps {
        push_unique(0.5 * (a + b));
    }
    for &u in &rim_starts {
        if u_in_gaps(u, &hole_gaps, period) {
            push_unique(u);
        }
    }
    for &(a, b) in &hole_gaps {
        push_unique(0.5 * (a + b));
    }
    candidates
}

/// Open a winding-`±period` rim chain at longitude `u_seam (mod period)`, returning a continuous
/// chain spanning `[u_seam, u_seam + period]` and the rim height `v` at `u_seam`.
fn open_winding_rim(
    members: &[usize],
    boundary: &[Source],
    u_seam: f64,
    period: f64,
    positive: bool,
    chart: &Chart,
) -> Option<(Vec<Source>, f64)> {
    let at_seam = |u: f64| {
        let d = (u - u_seam).rem_euclid(period);
        d.min(period - d) <= chart.u_tol.max(1e-6)
    };

    // Check if the chain already starts at an existing vertex on `u_seam`.
    let mut rotated: Option<Vec<Source>> = None;
    for (pos, &idx) in members.iter().enumerate() {
        let (start, _) = source_ends(&boundary[idx]);
        if at_seam(start.x) {
            let mut chain = Vec::with_capacity(members.len());
            for &m in members[pos..].iter().chain(&members[..pos]) {
                let s = &boundary[m];
                chain.push(Source {
                    curve: s.curve.clone(),
                    pcurve: s.pcurve.clone(),
                    closed: s.closed,
                    forward: s.forward,
                    tolerance: s.tolerance,
                    end_tolerances: s.end_tolerances,
                    params: Vec::new(),
                });
            }
            rotated = Some(chain);
            break;
        }
    }

    // Otherwise split the unique coedge crossing `u_seam (mod period)`.
    let mut chain = match rotated {
        Some(chain) => chain,
        None => {
            let mut hit: Option<(usize, f64)> = None;
            for (pos, &idx) in members.iter().enumerate() {
                let crossings = axis_crossings_u(&boundary[idx].pcurve, period, u_seam, chart);
                for t in crossings {
                    if hit.is_some() {
                        // Multiple crossings on one rim means non-monotone fold at `u_seam`.
                        return None;
                    }
                    hit = Some((pos, t));
                }
            }
            let (pos, t_hit) = hit?;
            let src = &boundary[members[pos]];
            let p0 = sub_pcurve(&src.pcurve, 0.0, t_hit).ok()?;
            let c0 = sub_curve(&src.curve, 0.0, t_hit).ok()?;
            let p1 = sub_pcurve(&src.pcurve, t_hit, 1.0).ok()?;
            let c1 = sub_curve(&src.curve, t_hit, 1.0).ok()?;
            let first_piece = Source {
                curve: c0,
                pcurve: p0,
                closed: false,
                forward: src.forward,
                tolerance: src.tolerance,
                end_tolerances: [src.end_tolerances[0], src.tolerance],
                params: Vec::new(),
            };
            let second_piece = Source {
                curve: c1,
                pcurve: p1,
                closed: false,
                forward: src.forward,
                tolerance: src.tolerance,
                end_tolerances: [src.tolerance, src.end_tolerances[1]],
                params: Vec::new(),
            };
            let (head, tail) = if src.forward {
                (second_piece, first_piece)
            } else {
                (first_piece, second_piece)
            };
            let mut out = Vec::with_capacity(members.len() + 1);
            out.push(head);
            for &m in members[pos + 1..].iter().chain(&members[..pos]) {
                let s = &boundary[m];
                out.push(Source {
                    curve: s.curve.clone(),
                    pcurve: s.pcurve.clone(),
                    closed: false,
                    forward: s.forward,
                    tolerance: s.tolerance,
                    end_tolerances: s.end_tolerances,
                    params: Vec::new(),
                });
            }
            out.push(tail);
            out
        }
    };

    // Unwrap the opened chain continuously from `u_start` (`u_seam` if positive, else `u_seam + period`).
    let target_start = if positive { u_seam } else { u_seam + period };
    let mut prev_u = target_start;
    for src in &mut chain {
        let (start, _) = source_ends(src);
        let shift = ((prev_u - start.x) / period).round() * period;
        if shift != 0.0 {
            src.pcurve = shift_u(&src.pcurve, shift);
        }
        prev_u = source_ends(src).1.x;
    }

    let first_pt = source_ends(chain.first()?).0;
    let last_pt = source_ends(chain.last()?).1;
    let target_end = if positive { u_seam + period } else { u_seam };
    if (first_pt.x - target_start).abs() > chart.u_tol * 10.0
        || (last_pt.x - target_end).abs() > chart.u_tol * 10.0
        || (first_pt.y - last_pt.y).abs() > chart.v_tol * 100.0
    {
        return None;
    }
    Some((chain, 0.5 * (first_pt.y + last_pt.y)))
}

/// Interior parameters in `(0, 1)` where `pcurve.x` crosses `u_seam + k * period`.
fn axis_crossings_u(pcurve: &PCurve, period: f64, u_seam: f64, chart: &Chart) -> Vec<f64> {
    let sampled = samples(pcurve, chart);
    if sampled.len() < 2 {
        return Vec::new();
    }
    let mut crossings = Vec::new();
    collect_axis_crossings(pcurve, &sampled, period, u_seam, |p| p.x, &mut crossings);
    crossings.sort_by(f64::total_cmp);
    crossings.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
    crossings
}

/// Two opposite uses of a seam bound opposite sides of the chart. Their
/// vertices coincide in space but must stay separate during cycle tracing.
pub(super) fn place_boundary(face: &Face, boundary: &mut [Source], chart: &Chart) -> (bool, bool) {
    let (u0, u1, v0, v1) = chart.window;
    let u = chart
        .period
        .0
        .filter(|p| (u1 - u0 - p).abs() <= chart.u_tol);
    let v = chart
        .period
        .1
        .filter(|p| (v1 - v0 - p).abs() <= chart.v_tol);
    let mut seams = (false, false);
    if u.is_none() && v.is_none() {
        for source in boundary {
            shift_into_window(&mut source.pcurve, chart);
        }
        return seams;
    }
    let mut start = 0;
    for ring in &face.loops {
        let end = start + ring.coedges.len();
        let sources = &mut boundary[start..end];
        start = end;
        let mut uses = BTreeMap::new();
        let mut cut = (false, false);
        for (edge, source) in ring.coedges.iter().zip(sources.iter()) {
            // PCurves follow the edge even on the return leg. Compare the
            // same point in the two images, independently on each axis.
            let at = source.pcurve.point_at(0.5);
            if let Some((sense, other)) = uses.insert(edge.edge, (edge.sense, at))
                && sense != edge.sense
            {
                cut.0 |= u.is_some_and(|p| ((at.x - other.x).abs() - p).abs() <= chart.u_tol);
                cut.1 |= v.is_some_and(|p| ((at.y - other.y).abs() - p).abs() <= chart.v_tol);
            }
        }
        if (cut.0 || cut.1)
            && let Some((left, right, bottom, top)) = chart_extent(sources, chart)
        {
            // Translate the continuous wire as a unit. Rounding each side
            // separately can put both images back on the same boundary.
            let du = u.map_or(0., |p| ((u0 + u1 - left - right) / (2. * p)).round() * p);
            let dv = v.map_or(0., |p| ((v0 + v1 - bottom - top) / (2. * p)).round() * p);
            if du != 0. || dv != 0. {
                for source in sources {
                    source.pcurve = shift_uv(&source.pcurve, du, dv);
                }
            }
            seams.0 |= cut.0;
            seams.1 |= cut.1;
        } else {
            for source in sources {
                shift_into_window(&mut source.pcurve, chart);
            }
        }
    }
    seams
}

/// The cuts, verified on the surface, split across periodic seams, and moved into the chart's window.
pub(super) fn cut_sources(
    splits: &[SplitCurve],
    surface: &SurfaceDef,
    chart: &Chart,
    tolerance: Tolerance,
) -> Result<Vec<Source>, FaceSplitError> {
    let mut sources = Vec::with_capacity(splits.len());
    for (index, split) in splits.iter().enumerate() {
        if !pcurve::agrees(surface, &split.curve_3d, &split.pcurve, tolerance.linear()) {
            return Err(FaceSplitError::SplitCurveOffSurface { index });
        }
        let crossings = seam_crossings(&split.pcurve, chart);
        if crossings.is_empty() {
            let mut pcurve = split.pcurve.clone();
            shift_into_window(&mut pcurve, chart);
            sources.push(Source {
                curve: split.curve_3d.clone(),
                pcurve,
                closed: split.closed,
                forward: true,
                tolerance: None,
                end_tolerances: [None, None],
                params: Vec::new(),
            });
        } else {
            let mut params = Vec::with_capacity(crossings.len() + 2);
            params.push(0.0);
            params.extend(crossings);
            params.push(1.0);
            for pair in params.windows(2) {
                let (from, to) = (pair[0], pair[1]);
                if to - from <= 1e-9 {
                    continue;
                }
                let mut pcurve = sub_pcurve(&split.pcurve, from, to)?;
                let curve = sub_curve(&split.curve_3d, from, to)?;
                shift_into_window(&mut pcurve, chart);
                sources.push(Source {
                    curve,
                    pcurve,
                    closed: false,
                    forward: true,
                    tolerance: None,
                    end_tolerances: [None, None],
                    params: Vec::new(),
                });
            }
        }
    }
    Ok(sources)
}

/// Interior parameters in `(0, 1)` where `pcurve` crosses any periodic seam `u_lo + k * period_u`
/// or `v_lo + k * period_v`.
fn seam_crossings(pcurve: &PCurve, chart: &Chart) -> Vec<f64> {
    let mut crossings = Vec::new();
    if chart.period.0.is_none() && chart.period.1.is_none() {
        return crossings;
    }
    let sampled = samples(pcurve, chart);
    if sampled.len() < 2 {
        return crossings;
    }
    if let Some(period_u) = chart.period.0 {
        collect_axis_crossings(
            pcurve,
            &sampled,
            period_u,
            chart.window.0,
            |p| p.x,
            &mut crossings,
        );
    }
    if let Some(period_v) = chart.period.1 {
        collect_axis_crossings(
            pcurve,
            &sampled,
            period_v,
            chart.window.2,
            |p| p.y,
            &mut crossings,
        );
    }
    crossings.sort_by(f64::total_cmp);
    crossings.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
    crossings
}

fn collect_axis_crossings(
    pcurve: &PCurve,
    sampled: &[(f64, Point2)],
    period: f64,
    base: f64,
    coord: fn(Point2) -> f64,
    crossings: &mut Vec<f64>,
) {
    if !(period.is_finite() && period > 0.0) {
        return;
    }
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for (_, pt) in sampled {
        let c = coord(*pt);
        lo = lo.min(c);
        hi = hi.max(c);
    }
    let k_min = ((lo - base) / period).floor() as i64 - 1;
    let k_max = ((hi - base) / period).ceil() as i64 + 1;
    for k in k_min..=k_max {
        let seam = base + (k as f64) * period;
        for (idx, &(t, pt)) in sampled.iter().enumerate() {
            if idx == 0 || idx + 1 == sampled.len() {
                continue;
            }
            let d = coord(pt) - seam;
            if d.abs() <= 1e-12 && t > 1e-9 && t < 1.0 - 1e-9 {
                let prev_sign = sampled[..idx]
                    .iter()
                    .rev()
                    .map(|(_, p)| coord(*p) - seam)
                    .find(|v| v.abs() > 1e-12);
                let next_sign = sampled[idx + 1..]
                    .iter()
                    .map(|(_, p)| coord(*p) - seam)
                    .find(|v| v.abs() > 1e-12);
                if let (Some(p), Some(n)) = (prev_sign, next_sign)
                    && ((p < 0.0 && n > 0.0) || (p > 0.0 && n < 0.0))
                {
                    crossings.push(t);
                }
            }
        }
        for pair in sampled.windows(2) {
            let (t0, p0) = pair[0];
            let (t1, p1) = pair[1];
            let d0 = coord(p0) - seam;
            let d1 = coord(p1) - seam;
            if (d0 < 0.0 && d1 > 0.0) || (d0 > 0.0 && d1 < 0.0) {
                let mut a = t0;
                let mut b = t1;
                let mut fa = d0;
                for _ in 0..52 {
                    let mid = 0.5 * (a + b);
                    let fm = coord(pcurve.point_at(mid)) - seam;
                    if fm == 0.0 {
                        a = mid;
                        b = mid;
                        break;
                    }
                    if (fa < 0.0 && fm < 0.0) || (fa > 0.0 && fm > 0.0) {
                        a = mid;
                        fa = fm;
                    } else {
                        b = mid;
                    }
                }
                let t = 0.5 * (a + b);
                if t > 1e-9 && t < 1.0 - 1e-9 {
                    crossings.push(t);
                }
            }
        }
    }
}

/// The same curve stated inside the window: a rim or a cut a whole turn away is the same curve.
fn shift_into_window(pcurve: &mut PCurve, chart: &Chart) {
    let centre = curve_centre(pcurve, chart);
    if let Some(period) = chart.period.0 {
        let middle = (chart.window.0 + chart.window.1) * 0.5;
        let turn = ((middle - centre.x) / period).round();
        if turn != 0.0 {
            *pcurve = shift_u(pcurve, turn * period);
        }
    }
    if let Some(period) = chart.period.1 {
        let middle = (chart.window.2 + chart.window.3) * 0.5;
        let turn = ((middle - centre.y) / period).round();
        if turn != 0.0 {
            *pcurve = shift_v(pcurve, turn * period);
        }
    }
}

/// The middle of a curve's own chart extent.
fn curve_centre(pcurve: &PCurve, chart: &Chart) -> Point2 {
    let points = samples(pcurve, chart);
    let mut low = points[0].1;
    let mut high = points[0].1;
    for (_, point) in &points {
        low.x = low.x.min(point.x);
        low.y = low.y.min(point.y);
        high.x = high.x.max(point.x);
        high.y = high.y.max(point.y);
    }
    Point2::new((low.x + high.x) * 0.5, (low.y + high.y) * 0.5)
}
