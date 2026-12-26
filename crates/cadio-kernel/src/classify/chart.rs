//! Parameter-space trim charts, rim sampling, periodic unwrapping, and parity containment.

use cadio_model::{Body, CurveDef, Domain, Face, PCurve, Point3, Sense, SurfaceDef, Tolerance};

use crate::spatial::Aabb3;
use crate::surface_eval::SurfaceEval;

use super::cap::Cap;
use super::point::analytic_curve_closest;
use super::trim::{closes_along, usable_domain};
use super::{PARITY_SLOPE, linear};

/// A rim's rim, sampled at the same parameters in the face's chart and in space.
pub(super) struct RimArc {
    pub(super) curve: CurveDef,
    pcurve: Option<PCurve>,
    reversed: bool,
    samples: usize,
    pub(super) bounds: Aabb3,
}

impl RimArc {
    /// The parameter the rim's own curve is read at, which a reversed coedge reads backwards.
    fn own_parameter(&self, t: f64) -> f64 {
        if self.reversed { 1.0 - t } else { t }
    }

    fn space_at(&self, t: f64) -> Point3 {
        self.curve.point_at(self.own_parameter(t))
    }

    /// The parameter pair this rim stands at, from its own pcurve when it states one and by inverting
    /// its space position when it does not — the honest fallback for a rim the build cannot describe
    /// in the chart (a sampled crossing, a quartic seam).
    pub(super) fn uv_at(
        &self,
        t: f64,
        surface: &SurfaceDef,
        domain: Option<Domain>,
        tolerance: f64,
    ) -> Option<(f64, f64)> {
        match &self.pcurve {
            Some(pcurve) => {
                let at = pcurve.point_at(self.own_parameter(t));
                Some((at.x, at.y))
            }
            None => surface.invert(self.space_at(t), domain, tolerance),
        }
    }
}

/// One loop of a face: its rims, and the two polyline readings of them the chart questions use.
///
/// The two readings are sampled at the same parameters and kept point for point, because the pairing
/// is what lets the chart say which reading it can trust.
pub(super) struct Rim {
    /// The rim in the face's own parameters, as the loop states them: unwrapped at the end.
    pub(super) uv: Vec<(f64, f64)>,
    pub(super) space: Vec<Point3>,
    pub(super) arcs: Vec<RimArc>,
    /// Whether this loop is a hole in the face rather than part of its boundary: `Loop::internal`, and
    /// for a face written before the flag existed, "not the first loop".
    pub(super) internal: bool,
}

/// A face's trim, read once: the rims in the surface's parameters and in space, the parameters that
/// wrap, and the parameter box the face is drawn over.
pub(super) struct Chart {
    pub(super) cap: Option<Cap>,
    pub(super) rims: Vec<Rim>,
    pub(super) period_u: Option<f64>,
    pub(super) period_v: Option<f64>,
    /// The piece of the surface the face was built over, when the construction stated one that has area.
    pub(super) domain: Option<Domain>,
    /// The parameters a seed, a patch and an interior point are drawn from.
    pub(super) range: ((f64, f64), (f64, f64)),
}

impl Chart {
    /// Return `true` if `point` is within `max_dist` of any trim arc, culling via arc AABBs.
    pub(super) fn rim_within(&self, point: Point3, max_dist: f64) -> bool {
        for rim in &self.rims {
            for arc in &rim.arcs {
                if !point_near_box(point, arc.bounds, max_dist) {
                    continue;
                }
                if arc_closest(arc, point).0 <= max_dist {
                    return true;
                }
            }
        }
        false
    }

    /// How far `uv` stands from the trim in the chart's own parameters, which is the clearance an
    /// interior point is chosen by.
    pub(super) fn clearance(&self, uv: (f64, f64)) -> f64 {
        let mut best = f64::INFINITY;
        for rim in &self.rims {
            if rim.uv.len() < 2 {
                continue;
            }
            // A rim that wraps the surface does not close in the chart, and joining its ends would
            // draw a chord across the face that no rim is on.
            let segments = if rim_closed(&rim.uv) {
                rim.uv.len()
            } else {
                rim.uv.len() - 1
            };
            for index in 0..segments {
                let point = rim.uv[index];
                let next = rim.uv[(index + 1) % rim.uv.len()];
                best = best.min(segment_distance(point, next, (0., 0.), uv));
                if let Some(period) = self.period_u.filter(|p| *p > 0.) {
                    let shift = ((uv.0 - point.0) / period).round() * period;
                    if shift != 0. {
                        best = best.min(segment_distance(point, next, (shift, 0.), uv));
                    }
                }
            }
        }
        best
    }
}

fn segment_distance(from: (f64, f64), to: (f64, f64), shift: (f64, f64), query: (f64, f64)) -> f64 {
    let from = (from.0 + shift.0, from.1 + shift.1);
    let to = (to.0 + shift.0, to.1 + shift.1);
    let along = (to.0 - from.0, to.1 - from.1);
    let length = along.0 * along.0 + along.1 * along.1;
    let offset = (query.0 - from.0, query.1 - from.1);
    let t = if length <= f64::MIN_POSITIVE {
        0.0
    } else {
        ((offset.0 * along.0 + offset.1 * along.1) / length).clamp(0.0, 1.0)
    };
    let at = (from.0 + along.0 * t, from.1 + along.1 * t);
    let (dx, dy) = (query.0 - at.0, query.1 - at.1);
    (dx * dx + dy * dy).sqrt()
}

/// Read a face's trim: one rim per loop, sampled in the chart and in space at the same parameters.
pub(super) fn chart_of(body: &Body, face: &Face, tolerance: Tolerance) -> Option<Chart> {
    let surface = body.surface(face.surface)?;
    let (period_u, period_v) = surface.period();
    let domain = usable_domain(face);
    let bound = linear(tolerance);
    // What a chart reading is measured against when asking whether it has any width: the piece the
    // face was built over, or — with no box stated — the surface's own turn.
    let reference = match domain {
        Some(domain) => ((domain.u1 - domain.u0).abs(), (domain.v1 - domain.v0).abs()),
        None => (period_u.unwrap_or(1.0), period_v.unwrap_or(1.0)),
    };
    let mut rims: Vec<Rim> = Vec::new();
    for (index, loop_) in face.loops.iter().enumerate() {
        if loop_.coedges.is_empty() {
            continue;
        }
        let mut arcs: Vec<RimArc> = Vec::new();
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            arcs.push(RimArc {
                samples: arc_samples(curve, tolerance),
                curve: curve.clone(),
                pcurve: coedge.pcurve.clone(),
                reversed: coedge.sense == Sense::Reversed,
                bounds: Aabb3::new(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
            });
        }
        if arcs.is_empty() {
            continue;
        }
        // The chart reading and the space reading are sampled at the same parameters and kept
        // aligned point for point: a seam repeats a point, and the repeat is what says the parameter
        // wrapped rather than the rim stepping somewhere.
        let mut space: Vec<Point3> = Vec::new();
        for arc in &mut arcs {
            let mut pts = Vec::with_capacity(arc.samples + 1);
            for step in 0..=arc.samples {
                let pt = arc.space_at(step as f64 / arc.samples as f64);
                pts.push(pt);
                space.push(pt);
            }
            if let Some(aabb) = Aabb3::from_points(pts) {
                arc.bounds = aabb.expanded(aabb.diagonal() * 0.05 + bound);
            }
        }
        // A rim that does not invert is a rim this chart cannot place: it still bounds the face in
        // space, so it keeps answering distance questions, but the trim is then stated by its box.
        let mut uv: Vec<(f64, f64)> = Vec::new();
        for arc in &arcs {
            let mut stated = true;
            for step in 0..=arc.samples {
                match arc.uv_at(
                    step as f64 / arc.samples as f64,
                    surface,
                    domain,
                    bound * 4.0,
                ) {
                    Some(pair) => uv.push(pair),
                    None => {
                        stated = false;
                        break;
                    }
                }
            }
            if !stated {
                uv.clear();
                break;
            }
        }
        rims.push(Rim {
            uv,
            space,
            arcs,
            internal: loop_.internal || (index > 0 && !face.states_holes()),
        });
    }
    // A surface may close over the box the face was built over without stating a period of its own:
    // a rebuilt spline patch's azimuth still runs one whole turn, and its two parameter ends are the
    // same place. Where they are, `u ± span` is one place and the chart is read that way.
    let period_u = period_u.or_else(|| {
        let domain = domain?;
        let span = (domain.u1 - domain.u0).abs();
        (span > 0.0 && closes_along(surface, domain, bound)).then_some(span)
    });
    let mut low = (f64::INFINITY, f64::INFINITY);
    let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for rim in &mut rims {
        let mut chart = std::mem::take(&mut rim.uv);
        let space = &rim.space;
        // A reading that lies on one line of the chart is not a trim: it is a rim stated across its
        // own seam without being unwrapped, which the model's contract forbids, and the line it draws
        // doubles back on itself instead of enclosing the region. The rim's own space samples are
        // read back through the surface instead — the reading a rim with no stated pcurve gets — so
        // the trim is the region rather than a line through it.
        if chart.len() >= 3 && collapsed(&chart, reference) {
            let inverted: Option<Vec<(f64, f64)>> = space
                .iter()
                .map(|point| surface.invert(*point, domain, bound * 4.0))
                .collect();
            if let Some(inverted) = inverted {
                chart = inverted;
            }
        }
        unwrap_rim(&mut chart, period_u, period_v);
        for point in &chart {
            low = (low.0.min(point.0), low.1.min(point.1));
            high = (high.0.max(point.0), high.1.max(point.1));
        }
        rim.uv = chart;
    }
    // The piece of the surface the face was built over is the range a seed and a patch are drawn
    // from when it is stated: a rim can wrap a closed surface, so the rim's own box need not span
    // the face (a latitude circle's box has no height at all).
    let cap = Cap::of(body, face);
    let range = if let Some(cap) = cap {
        cap.range()
    } else if let Some(domain) = domain {
        ((domain.u0, domain.u1), (domain.v0, domain.v1))
    } else if low.0.is_finite() && high.0 >= low.0 {
        let width = (high.0 - low.0).max(high.1 - low.1).max(1.0);
        let margin = width * 1e-6;
        (
            (low.0 - margin, high.0 + margin),
            (low.1 - margin, high.1 + margin),
        )
    } else {
        // A closed surface with no stated box: its own period is the honest range, and a parameter
        // outside the knot domain is clamped by the evaluator rather than read as another patch.
        (
            (0.0, period_u.unwrap_or(1.0)),
            (0.0, period_v.unwrap_or(1.0)),
        )
    };
    Some(Chart {
        cap,
        rims,
        period_u,
        period_v,
        domain,
        range,
    })
}

/// Whether the trim carries a parameter pair: inside the piece the face was built over, and inside an
/// odd number of its loops.
pub(super) fn covers_uv(chart: &Chart, uv: (f64, f64)) -> bool {
    if !(uv.0.is_finite() && uv.1.is_finite()) {
        return false;
    }
    if let Some(cap) = chart.cap {
        return cap.contains(uv);
    }
    if let Some(domain) = chart.domain {
        let (u, v) = (
            into_range(uv.0, domain.u0, domain.u1, chart.period_u),
            into_range(uv.1, domain.v0, domain.v1, chart.period_v),
        );
        let slack_u = (domain.u1 - domain.u0).abs() * 1e-9;
        let slack_v = (domain.v1 - domain.v0).abs() * 1e-9;
        if u < domain.u0 - slack_u
            || u > domain.u1 + slack_u
            || v < domain.v0 - slack_v
            || v > domain.v1 + slack_v
        {
            return false;
        }
    }
    let bounds = chart
        .rims
        .iter()
        .filter(|rim| rim.uv.len() >= 2 && !rim_wraps(rim, chart))
        .count();
    if bounds == 0 && chart.domain.is_some() {
        // The box above is the whole of the face: no loop closes a region inside it.
        return true;
    }
    crossing_parity(chart, uv)
}

/// Whether a rim wraps the surface instead of closing on itself in the chart.
///
/// A wrapping rim states no region by itself — a latitude circle bounds two bands — so a face that
/// states its own parameter box has already answered which band it is, and the rim does not answer
/// again. Without a box the rim is the only statement there is, and the crossing count reads it.
fn rim_wraps(rim: &Rim, chart: &Chart) -> bool {
    chart.rim_on_domain_v(rim)
}

/// Whether the trim carries `query` by the even-odd rule, which is what `Loop::internal` states:
/// material is inside the outer loop and outside every hole in it. Read that way a hole needs no
/// branch of its own, a hole whose direction disagrees with the outer one still subtracts, and a
/// face written before the flag existed — its first loop the boundary, the rest holes — is carried
/// by the same rule.
fn crossing_parity(chart: &Chart, query: (f64, f64)) -> bool {
    if let Some(inside) = chart.band_contains(query) {
        return inside;
    }
    // Where every rim that bounds the face wraps the surface, no loop states the face's own boundary:
    // the box the face was built over does, so the count starts inside it and each closed hole takes
    // its own region away. A face with an outer loop that closes needs no such start.
    let mut odd = chart.domain.is_some()
        && !chart
            .rims
            .iter()
            .any(|rim| !rim.internal && !rim_wraps(rim, chart));
    for rim in &chart.rims {
        if rim.uv.len() < 2 {
            continue;
        }
        let closed = rim_closed(&rim.uv);
        if rim_wraps(rim, chart) {
            continue;
        }
        let shifts: Vec<f64> = match (closed, chart.period_u) {
            // A rim that wraps the surface is not closed in the chart: its own copies, one period
            // apart, are what closes it, and the ray meets exactly one of them.
            (false, Some(period)) if period > 0.0 => {
                vec![-2.0 * period, -period, 0.0, period, 2.0 * period]
            }
            (false, _) => vec![0.0],
            // A rim closed in the chart is one loop wherever it was drawn: the copy nearest the
            // query is the one that answers, and the others are the same loop seen elsewhere.
            (true, Some(period)) if period > 0.0 => {
                let mean = rim.uv.iter().map(|point| point.0).sum::<f64>() / rim.uv.len() as f64;
                vec![((query.0 - mean) / period).round() * period]
            }
            (true, _) => vec![0.0],
        };
        let segments = if closed {
            rim.uv.len()
        } else {
            rim.uv.len().saturating_sub(1)
        };
        let count = rim.uv.len();
        for shift in shifts {
            for index in 0..segments {
                let from = (rim.uv[index].0 + shift, rim.uv[index].1);
                let to = (
                    rim.uv[(index + 1) % count].0 + shift,
                    rim.uv[(index + 1) % count].1,
                );
                if crosses_ray(from, to, query) {
                    odd = !odd;
                }
            }
        }
    }
    odd
}

/// Whether the segment `from → to` crosses the ray leaving `query` with the parity slope.
pub(super) fn crosses_ray(from: (f64, f64), to: (f64, f64), query: (f64, f64)) -> bool {
    let direction = (1.0, PARITY_SLOPE);
    let s_from = (from.1 - query.1) * direction.0 - (from.0 - query.0) * direction.1;
    let s_to = (to.1 - query.1) * direction.0 - (to.0 - query.0) * direction.1;
    if !(s_from.is_finite() && s_to.is_finite()) || (s_from > 0.0) == (s_to > 0.0) {
        return false;
    }
    let frac = s_from / (s_from - s_to);
    let hit_u = from.0 + frac * (to.0 - from.0);
    let hit_v = from.1 + frac * (to.1 - from.1);
    let along_ray = (hit_u - query.0) * direction.0 + (hit_v - query.1) * direction.1;
    along_ray > 0.0
}

/// Whether a loop's chart reading has no width in one of the chart's own directions.
fn collapsed(uv: &[(f64, f64)], reference: (f64, f64)) -> bool {
    let (mut low, mut high) = (uv[0], uv[0]);
    for point in uv {
        low = (low.0.min(point.0), low.1.min(point.1));
        high = (high.0.max(point.0), high.1.max(point.1));
    }
    let slack = 1e-6;
    (high.0 - low.0).abs() <= reference.0.abs().max(1.0) * slack
        || (high.1 - low.1).abs() <= reference.1.abs().max(1.0) * slack
}

pub(crate) struct PeriodicTrim {
    pub(crate) sense: Sense,
    pub(crate) rectangle: Option<Domain>,
}

/// Read a contractible wire in a continuous periodic chart.
/// A winding rim alone cannot distinguish the sides of a band.
pub(crate) fn periodic_trim(body: &Body, face: &Face, index: usize) -> Option<PeriodicTrim> {
    // A hole encloses excluded material even on a singly periodic wall.
    // Its outer rim, however, can surround the complement at a pole.
    let (u_period, v_period) = body.surface(face.surface)?.period();
    u_period?;
    if v_period.is_none() && !face.loops.get(index)?.internal {
        return None;
    }
    let chart = chart_of(body, face, body.tolerance)?;
    if chart.rims.len() != face.loops.len() {
        return None;
    }
    let uv = &chart.rims.get(index)?.uv;
    if !rim_closed(uv) {
        return None;
    }
    // Sum about a local origin so changing the chart's seam does not
    // bury the patch area in large, nearly cancelling terms.
    let &(u, v) = uv.first()?;
    let mut bounds = Domain::new(u, u, v, v);
    let mut area = 0.;
    let mut magnitude = 0.;
    for pair in uv.windows(2) {
        let (a, b) = pair[0];
        let (c, d) = pair[1];
        bounds.u0 = bounds.u0.min(c);
        bounds.u1 = bounds.u1.max(c);
        bounds.v0 = bounds.v0.min(d);
        bounds.v1 = bounds.v1.max(d);
        let cross = (a - u) * (d - v) - (b - v) * (c - u);
        area += cross;
        magnitude += cross.abs();
    }
    let precision = f64::EPSILON * uv.len() as f64;
    if !area.is_finite() || area.abs() <= precision * magnitude {
        return None;
    }
    // A simple wire covers its bounding rectangle exactly only when it
    // follows the four sides. Area is twice the signed area in the chart.
    let full = 2. * (bounds.u1 - bounds.u0) * (bounds.v1 - bounds.v0);
    Some(PeriodicTrim {
        sense: if area > 0. {
            Sense::Forward
        } else {
            Sense::Reversed
        },
        rectangle: ((area.abs() - full).abs() <= precision * full).then_some(bounds),
    })
}

/// Whether a rim's chart polyline closes on itself rather than wrapping the surface.
pub(super) fn rim_closed(uv: &[(f64, f64)]) -> bool {
    let (Some(first), Some(last)) = (uv.first(), uv.last()) else {
        return false;
    };
    let (mut low, mut high) = (first.0, first.0);
    for point in uv {
        low = low.min(point.0);
        high = high.max(point.0);
    }
    let scale = (high - low).abs().max(1.0);
    ((first.0 - last.0).powi(2) + (first.1 - last.1).powi(2)).sqrt() <= scale * 1e-6
}

/// A rim's chart polyline, its `u` reading moved by whole periods so consecutive samples are near.
pub(crate) fn unwrap_rim(uv: &mut [(f64, f64)], period_u: Option<f64>, period_v: Option<f64>) {
    let unwrap = |uv: &mut [(f64, f64)], period: Option<f64>, along: usize| {
        let Some(period) = period.filter(|period| *period > 0.0) else {
            return;
        };
        for index in 1..uv.len() {
            let previous = if along == 0 {
                uv[index - 1].0
            } else {
                uv[index - 1].1
            };
            let current = if along == 0 { uv[index].0 } else { uv[index].1 };
            let shift = ((previous - current) / period).round() * period;
            if along == 0 {
                uv[index].0 = current + shift;
            } else {
                uv[index].1 = current + shift;
            }
        }
    };
    unwrap(uv, period_u, 0);
    unwrap(uv, period_v, 1);
}

/// `t` moved by whole periods to stand as near `[low, high]` as it can.
fn into_range(t: f64, low: f64, high: f64, period: Option<f64>) -> f64 {
    let Some(period) = period.filter(|period| *period > 0.0) else {
        return t;
    };
    if high <= low {
        return t;
    }
    let wrapped = low + (t - low).rem_euclid(period);
    let outside = |value: f64| {
        if value < low {
            low - value
        } else if value > high {
            value - high
        } else {
            0.0
        }
    };
    if outside(wrapped - period) < outside(wrapped) {
        wrapped - period
    } else {
        wrapped
    }
}

/// How many chords a rim's own curve is sampled in.
///
/// shortcut: the count is capped at 512, so a large arc's chord sag exceeds the body's linear
/// tolerance; containment therefore judges a near-rim point in space through the rim's own curve
/// rather than through these chords. Raise the cap if a chord itself is ever asked for a distance.
fn arc_samples(curve: &CurveDef, tolerance: Tolerance) -> usize {
    let sag = (linear(tolerance) * 1e-2).max(f64::MIN_POSITIVE);
    let steps = |radius: f64, sweep: f64| -> usize {
        let radius = radius.abs().max(f64::MIN_POSITIVE);
        let ratio = (1.0 - (sag / radius).min(1.0)).clamp(-1.0, 1.0);
        let step = 2.0 * ratio.acos();
        let count = if step <= 1e-9 {
            512
        } else {
            (sweep.abs() / step).ceil() as usize
        };
        count.clamp(4, 512)
    };
    match curve {
        CurveDef::Line { .. } => 1,
        CurveDef::Circle { radius, span, .. } => steps(*radius, *span),
        CurveDef::Ellipse {
            major, minor, span, ..
        } => steps(major.max(*minor), *span),
        CurveDef::Nurbs(_) => 64,
        CurveDef::CylinderSeam { .. } => 32,
    }
}

fn point_near_box(point: Point3, aabb: Aabb3, margin: f64) -> bool {
    point.x >= aabb.min.x - margin
        && point.x <= aabb.max.x + margin
        && point.y >= aabb.min.y - margin
        && point.y <= aabb.max.y + margin
        && point.z >= aabb.min.z - margin
        && point.z <= aabb.max.z + margin
}

/// The nearest point of a rim arc to `point`, solved analytically for lines and circles or refined
/// on the arc's own curve after a scan seeds it.
pub(super) fn arc_closest(arc: &RimArc, point: Point3) -> (f64, Point3, f64) {
    if let Some((distance, at, own_t)) = analytic_curve_closest(&arc.curve, point) {
        let t = if arc.reversed { 1.0 - own_t } else { own_t };
        return (distance, at, t);
    }
    let mut best = (f64::INFINITY, arc.space_at(0.0), 0.0);
    for step in 0..=arc.samples {
        let t = step as f64 / arc.samples as f64;
        let at = arc.space_at(t);
        let distance = at.distance(point);
        if distance < best.0 {
            best = (distance, at, t);
        }
    }
    let width = 1.0 / arc.samples as f64;
    let t = golden_min(
        |t| arc.space_at(t).distance(point),
        (best.2 - width).max(0.0),
        (best.2 + width).min(1.0),
    );
    let at = arc.space_at(t);
    (at.distance(point), at, t)
}

/// The parameter that minimises `f`, by golden section.
fn golden_min(f: impl Fn(f64) -> f64, mut low: f64, mut high: f64) -> f64 {
    const RATIO: f64 = 0.618_033_988_749_894_8;
    let mut c = high - RATIO * (high - low);
    let mut d = low + RATIO * (high - low);
    let (mut at_c, mut at_d) = (f(c), f(d));
    for _ in 0..90 {
        if high - low <= 1e-15 * (1.0 + low.abs() + high.abs()) {
            break;
        }
        if at_c < at_d {
            high = d;
            d = c;
            at_d = at_c;
            c = high - RATIO * (high - low);
            at_c = f(c);
        } else {
            low = c;
            c = d;
            at_c = at_d;
            d = low + RATIO * (high - low);
            at_d = f(d);
        }
    }
    (low + high) * 0.5
}

/// The box a face covers, from its trim and a sample of its own surface.
pub(super) fn face_bounds(surface: &SurfaceDef, chart: &Chart, tolerance: Tolerance) -> Aabb3 {
    let mut points: Vec<Point3> = chart
        .rims
        .iter()
        .flat_map(|rim| rim.space.iter().copied())
        .collect();
    let ((u0, u1), (v0, v1)) = chart.range;
    for i in 0..=4 {
        for j in 0..=4 {
            let u = u0 + (u1 - u0) * i as f64 / 4.0;
            let v = v0 + (v1 - v0) * j as f64 / 4.0;
            points.push(surface.eval(u, v).point);
        }
    }
    let bounds = Aabb3::from_points(points).unwrap_or(Aabb3::new(
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(0.0, 0.0, 0.0),
    ));
    // The sampled box under-states a curved face's bulge by a few percent of its own size, and the
    // box is a broad phase: over-stating it costs one projection, under-stating it loses an answer.
    bounds.expanded(bounds.diagonal() * 0.05 + linear(tolerance) * 4.0)
}
