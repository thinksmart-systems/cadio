//! Imprint both sides of a periodic seam in one parameter window.
use super::*;

/// A band can arrive as two independent winding rims. Neither one
/// bounds a region alone. Join their common meridian in the chart
/// so crossing cuts split both sides of the band in one arrangement.
pub(super) fn open_band(
    surface: &SurfaceDef,
    boundary: &mut Vec<Source>,
    loops: &mut Vec<Vec<usize>>,
    chart: &mut Chart,
    tolerance: Tolerance,
) -> Option<()> {
    let period = chart.period.0?;
    let [one, two] = boundary.as_slice() else {
        return None;
    };
    if loops.len() != 2 || !one.closed || !two.closed {
        return None;
    }
    let ends = |s: &Source| {
        let a = s.pcurve.point_at(0.);
        let b = s.pcurve.point_at(1.);
        if s.forward { (a, b) } else { (b, a) }
    };
    let (a, b) = ends(one);
    let (c, d) = ends(two);
    let shift = ((b.x - c.x) / period).round() * period;
    if ((b.x - a.x).abs() - period).abs() > chart.u_tol
        || (b.x - c.x - shift).abs() > chart.u_tol
        || (a.x - d.x - shift).abs() > chart.u_tol
        || (a.y - b.y).abs() > chart.v_tol
        || (c.y - d.y).abs() > chart.v_tol
    {
        return None;
    }
    let meridian = |u: f64, forward: bool| {
        let from = Point2::new(u, a.y);
        let to = Point2::new(u, c.y);
        let curve = CurveDef::line(surface.eval(u, a.y).point, surface.eval(u, c.y).point);
        let pcurve = PCurve::Line2 { from, to };
        pcurve::agrees(surface, &curve, &pcurve, tolerance.linear()).then_some(Source {
            curve,
            pcurve,
            closed: false,
            forward,
            params: Vec::new(),
        })
    };
    let sides = [meridian(b.x, true)?, meridian(a.x, false)?];
    boundary[1].pcurve = shift_u(&boundary[1].pcurve, shift);
    boundary.extend(sides);
    *loops = vec![vec![0, 2, 1, 3]];
    chart.window.0 = a.x.min(b.x);
    chart.window.1 = a.x.max(b.x);
    Some(())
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
    let mut collect_axis = |period: f64, base: f64, coord: fn(Point2) -> f64| {
        if !(period.is_finite() && period > 0.0) {
            return;
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for (_, pt) in &sampled {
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
    };
    if let Some(period_u) = chart.period.0 {
        collect_axis(period_u, chart.window.0, |p| p.x);
    }
    if let Some(period_v) = chart.period.1 {
        collect_axis(period_v, chart.window.2, |p| p.y);
    }
    crossings.sort_by(f64::total_cmp);
    crossings.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
    crossings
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
