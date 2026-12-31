//! Parameter-space trim charts, rim sampling, periodic unwrapping, and parity containment.

use cadio_model::{
    Body, CurveDef, Domain, Face, PCurve, Point3, Sense, SurfaceDef, Tolerance, Vector3,
};

use crate::spatial::{Aabb3, Bvh};
use crate::surface_eval::{SurfaceEval, wrapped_near};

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

/// Segments grouped per 2D UV chunk AABB on dense trim rims (`uv.len() > 64`).
const RIM_UV_CHUNK: usize = 32;

/// One loop of a face: its rims, and the two polyline readings of them the chart questions use.
///
/// The two readings are sampled at the same parameters and kept point for point, because the pairing
/// is what lets the chart say which reading it can trust.
pub(super) struct Rim {
    /// The rim in the face's own parameters, as the loop states them: unwrapped at the end.
    pub(super) uv: Vec<(f64, f64)>,
    pub(super) uv_bounds: Option<((f64, f64), (f64, f64))>,
    /// Optional 2D `(u, v)` chunk AABBs (every `RIM_UV_CHUNK` segments) for fast pruning on dense rims.
    pub(super) uv_chunks: Vec<((f64, f64), (f64, f64))>,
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
    /// Optional BVH over flattened `(rim_index, arc_index)` 3D bounds for multi-hole faces.
    pub(super) arc_refs: Vec<(usize, usize)>,
    pub(super) arc_bvh: Option<Bvh>,
    /// Optional 2D `(u, v, 0)` BVH over `rim.uv_bounds` for non-periodic multi-hole faces.
    pub(super) uv_bvh: Option<Bvh>,
    /// Cached topology flags for O(1) `covers_uv` / `crossing_parity` dispatch.
    pub(super) has_unwrapped_bound: bool,
    pub(super) starts_inside_domain: bool,
    /// For a single winding trim on a polar patch, does the pole lie at high v?
    pub(super) polar_high: Option<bool>,
    /// When a singly-periodic face is a pure constant-`v` band (two full-turn constant-`v` rims
    /// and no holes, e.g. circular cylindrical holes), store `(v_lo, v_hi)` for O(1) containment.
    pub(super) flat_band_v: Option<(f64, f64)>,
}

impl Chart {
    /// Return `true` if `point` is within `max_dist` of any trim arc, culling via arc BVH/AABBs.
    pub(super) fn rim_within(&self, point: Point3, max_dist: f64) -> bool {
        if let Some(bvh) = &self.arc_bvh {
            let query = Aabb3::new(point, point).expanded(max_dist);
            let mut hit = false;
            bvh.visit_aabb(query, |flat_idx| {
                let (ri, ai) = self.arc_refs[flat_idx];
                if arc_closest(&self.rims[ri].arcs[ai], point).0 <= max_dist {
                    hit = true;
                    return false;
                }
                true
            });
            return hit;
        }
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

    /// Translate a whole rim or segment together. Moving its endpoints
    /// separately could draw a chord across either periodic seam.
    pub(super) fn shift_near(&self, centre: (f64, f64), query: (f64, f64)) -> (f64, f64) {
        let shift = |delta: f64, period: Option<f64>| {
            period
                .filter(|p| *p > 0.)
                .map_or(0., |p| (delta / p).round() * p)
        };
        (
            shift(query.0 - centre.0, self.period_u),
            shift(query.1 - centre.1, self.period_v),
        )
    }

    /// How far `uv` stands from the trim in the chart's own parameters, which is the clearance an
    /// interior point is chosen by.
    pub(super) fn clearance(&self, uv: (f64, f64)) -> f64 {
        self.clearance_above(uv, 0.0)
    }

    /// Return the exact clearance of `uv` when it exceeds `min_needed`, or `0.0` as soon as any
    /// trim segment proves the clearance is `<= min_needed`.
    pub(super) fn clearance_above(&self, uv: (f64, f64), min_needed: f64) -> f64 {
        let cutoff_sq = if min_needed > 0.0 {
            min_needed * min_needed
        } else {
            0.0
        };
        let mut best_sq = f64::INFINITY;
        let non_periodic = self.period_u.is_none() && self.period_v.is_none();
        for rim in &self.rims {
            let count = rim.uv.len();
            if count < 2 {
                continue;
            }
            if non_periodic
                && let Some((lo, hi)) = rim.uv_bounds
                && box_distance_2d_sq(lo, hi, uv) >= best_sq
            {
                continue;
            }
            // A rim that wraps the surface does not close in the chart, and joining its ends would
            // draw a chord across the face that no rim is on.
            let segments = if rim_closed(&rim.uv) {
                count
            } else {
                count - 1
            };
            if non_periodic {
                if !rim.uv_chunks.is_empty() {
                    for (ci, &(clo, chi)) in rim.uv_chunks.iter().enumerate() {
                        if box_distance_2d_sq(clo, chi, uv) >= best_sq {
                            continue;
                        }
                        let start = ci * RIM_UV_CHUNK;
                        let end = (start + RIM_UV_CHUNK).min(segments);
                        for index in start..end {
                            let point = rim.uv[index];
                            let next = rim.uv[(index + 1) % count];
                            let d2 = segment_distance_sq(point, next, (0., 0.), uv);
                            if d2 < best_sq {
                                best_sq = d2;
                                if best_sq <= cutoff_sq {
                                    return 0.0;
                                }
                            }
                        }
                    }
                } else {
                    for index in 0..segments {
                        let point = rim.uv[index];
                        let next = rim.uv[(index + 1) % count];
                        let d2 = segment_distance_sq(point, next, (0., 0.), uv);
                        if d2 < best_sq {
                            best_sq = d2;
                            if best_sq <= cutoff_sq {
                                return 0.0;
                            }
                        }
                    }
                }
            } else {
                let v_non_periodic = self.period_v.is_none();
                if v_non_periodic && let Some((lo, hi)) = rim.uv_bounds {
                    let dy = if uv.1 < lo.1 {
                        lo.1 - uv.1
                    } else if uv.1 > hi.1 {
                        uv.1 - hi.1
                    } else {
                        0.0
                    };
                    if dy * dy >= best_sq {
                        continue;
                    }
                }
                for index in 0..segments {
                    let point = rim.uv[index];
                    let next = rim.uv[(index + 1) % count];
                    let d2 = segment_distance_sq(point, next, (0., 0.), uv);
                    if d2 < best_sq {
                        best_sq = d2;
                        if best_sq <= cutoff_sq {
                            return 0.0;
                        }
                    }
                    let middle = (0.5 * (point.0 + next.0), 0.5 * (point.1 + next.1));
                    let shift = self.shift_near(middle, uv);
                    if shift != (0., 0.) {
                        let d2_shift = segment_distance_sq(point, next, shift, uv);
                        if d2_shift < best_sq {
                            best_sq = d2_shift;
                            if best_sq <= cutoff_sq {
                                return 0.0;
                            }
                        }
                    }
                }
            }
        }
        best_sq.sqrt()
    }
}

fn box_distance_2d_sq(lo: (f64, f64), hi: (f64, f64), query: (f64, f64)) -> f64 {
    let dx = if query.0 < lo.0 {
        lo.0 - query.0
    } else if query.0 > hi.0 {
        query.0 - hi.0
    } else {
        0.0
    };
    let dy = if query.1 < lo.1 {
        lo.1 - query.1
    } else if query.1 > hi.1 {
        query.1 - hi.1
    } else {
        0.0
    };
    dx * dx + dy * dy
}

fn segment_distance_sq(
    from: (f64, f64),
    to: (f64, f64),
    shift: (f64, f64),
    query: (f64, f64),
) -> f64 {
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
    dx * dx + dy * dy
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
                let pad = match arc.curve {
                    CurveDef::Line { .. } => bound,
                    _ => aabb.diagonal() * 0.05 + bound,
                };
                arc.bounds = aabb.expanded(pad);
            }
        }
        // A rim that does not invert is a rim this chart cannot place: it still bounds the face in
        // space, so it keeps answering distance questions, but the trim is then stated by its box.
        let mut uv: Vec<(f64, f64)> = Vec::new();
        let nurbs_dom = match surface {
            SurfaceDef::Nurbs(ns) => Some((ns.as_ref(), ns.domain())),
            _ => None,
        };
        let mut prev_uv: Option<(f64, f64)> = None;
        for arc in &arcs {
            let mut stated = true;
            for step in 0..=arc.samples {
                let t = step as f64 / arc.samples as f64;
                let found = if arc.pcurve.is_none()
                    && let (Some((ns, ([u0, u1], [v0, v1]))), Some(seed)) = (nurbs_dom, prev_uv)
                {
                    let pt = arc.space_at(t);
                    crate::surface_eval::refine_spline(ns, pt.into(), seed, (u0, u1), (v0, v1))
                        .and_then(|(gap, u, v)| (gap <= bound * 4.0).then_some((u, v)))
                        .or_else(|| arc.uv_at(t, surface, domain, bound * 4.0))
                } else {
                    arc.uv_at(t, surface, domain, bound * 4.0)
                };
                match found {
                    Some(pair) => {
                        prev_uv = Some(pair);
                        uv.push(pair);
                    }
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
            uv_bounds: None,
            uv_chunks: Vec::new(),
            space,
            arcs,
            internal: loop_.internal || (index > 0 && !face.states_holes()),
        });
    }
    // A surface may close over the box the face was built over without stating a period of its own:
    // a rebuilt spline patch's azimuth still runs one whole turn, and its two parameter ends are the
    // same place. Where they are, `u ± span` is one place and the chart is read that way.
    let spline_domain = match surface {
        SurfaceDef::Nurbs(ns) => {
            let ([u0, u1], [v0, v1]) = ns.domain();
            Some(Domain::new(u0, u1, v0, v1))
        }
        _ => None,
    };
    let period_u = period_u.or_else(|| {
        let domain = domain.or(spline_domain)?;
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
        rim.uv_bounds = (!chart.is_empty()).then(|| rim_bounds(&chart));
        rim.uv_chunks = if chart.len() > 64 {
            let count = chart.len();
            let segments = if rim_closed(&chart) { count } else { count - 1 };
            let mut chunks = Vec::with_capacity(segments.div_ceil(RIM_UV_CHUNK));
            let mut start = 0;
            while start < segments {
                let end = (start + RIM_UV_CHUNK).min(segments);
                let mut clo = chart[start];
                let mut chi = clo;
                for index in start..end {
                    let a = chart[index];
                    let b = chart[(index + 1) % count];
                    clo = (clo.0.min(a.0).min(b.0), clo.1.min(a.1).min(b.1));
                    chi = (chi.0.max(a.0).max(b.0), chi.1.max(a.1).max(b.1));
                }
                chunks.push((clo, chi));
                start = end;
            }
            chunks
        } else {
            Vec::new()
        };
        rim.uv = chart;
    }
    let polar_high = if let SurfaceDef::Nurbs(ns) = surface
        && let Some(period) = period_u
        && let [rim] = rims.as_slice()
        && Chart::winding_sign(period, rim).is_some()
        && let Some((true, side)) = crate::nurbs::polar_axis(ns)
    {
        Some(side == 1)
    } else {
        None
    };
    // The piece of the surface the face was built over is the range a seed and a patch are drawn
    // from when it is stated: a rim can wrap a closed surface, so the rim's own box need not span
    // the face (a latitude circle's box has no height at all).
    let cap = Cap::of(body, face);
    let range = if let Some(cap) = cap {
        cap.range()
    } else if let (Some(patch), Some(upper)) = (spline_domain, polar_high) {
        // A cap extends from its winding rim to the pole.
        // Keep the transverse range tight even for a very small cap.
        let v = if upper {
            (low.1, patch.v1)
        } else {
            (patch.v0, high.1)
        };
        ((patch.u0, patch.u1), v)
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
    let total_arcs: usize = rims.iter().map(|r| r.arcs.len()).sum();
    let (arc_refs, arc_bvh) = if total_arcs >= 16 {
        let mut refs = Vec::with_capacity(total_arcs);
        let mut items = Vec::with_capacity(total_arcs);
        for (ri, rim) in rims.iter().enumerate() {
            for (ai, arc) in rim.arcs.iter().enumerate() {
                let idx = refs.len();
                refs.push((ri, ai));
                items.push((idx, arc.bounds));
            }
        }
        (refs, Some(Bvh::build(&items)))
    } else {
        (Vec::new(), None)
    };
    let uv_bvh = if period_u.is_none() && period_v.is_none() && rims.len() >= 16 {
        let items: Vec<(usize, Aabb3)> = rims
            .iter()
            .enumerate()
            .filter_map(|(ri, rim)| {
                let (lo, hi) = rim.uv_bounds?;
                Some((
                    ri,
                    Aabb3::new(Point3::new(lo.0, lo.1, 0.0), Point3::new(hi.0, hi.1, 0.0)),
                ))
            })
            .collect();
        (!items.is_empty()).then(|| Bvh::build(&items))
    } else {
        None
    };
    let flat_band_v = if let Some(period) = period_u
        && period_v.is_none()
        && rims.len() == 2
    {
        let rim_const_v = |rim: &Rim| -> Option<f64> {
            let (first, last) = (rim.uv.first()?, rim.uv.last()?);
            let du = (last.0 - first.0).abs();
            if (du - period).abs() > period * 0.25 {
                return None;
            }
            let (lo, hi) = rim.uv_bounds?;
            let v_mid = lo.1.midpoint(hi.1);
            let tol_v = bound.max(1e-7 * v_mid.abs().max(1.0));
            (hi.1 - lo.1 <= tol_v).then_some(v_mid)
        };
        if let (Some(v0), Some(v1)) = (rim_const_v(&rims[0]), rim_const_v(&rims[1]))
            && (v1 - v0).abs() > bound
        {
            Some((v0.min(v1), v0.max(v1)))
        } else {
            None
        }
    } else {
        None
    };
    let mut chart = Chart {
        polar_high,
        cap,
        rims,
        period_u,
        period_v,
        domain,
        range,
        arc_refs,
        arc_bvh,
        uv_bvh,
        has_unwrapped_bound: false,
        starts_inside_domain: false,
        flat_band_v,
    };
    chart.has_unwrapped_bound = chart
        .rims
        .iter()
        .any(|rim| rim.uv.len() >= 2 && !rim_wraps(rim, &chart));
    chart.starts_inside_domain = chart.domain.is_some()
        && !chart
            .rims
            .iter()
            .any(|rim| !rim.internal && !rim_wraps(rim, &chart));
    Some(chart)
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
            wrapped_near(uv.0, domain.u0, domain.u1, chart.period_u),
            wrapped_near(uv.1, domain.v0, domain.v1, chart.period_v),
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
    if !chart.has_unwrapped_bound && chart.domain.is_some() {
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
    let mut odd = chart.starts_inside_domain;
    if let Some(uv_bvh) = &chart.uv_bvh {
        let origin = Point3::new(query.0, query.1, 0.0);
        let dir = Vector3::new(1.0, PARITY_SLOPE, 0.0);
        uv_bvh.visit_ray(origin, dir, f64::INFINITY, |rim_idx| {
            let rim = &chart.rims[rim_idx];
            if rim.uv.len() < 2 || rim_wraps(rim, chart) {
                return true;
            }
            let closed = rim_closed(&rim.uv);
            let segments = if closed {
                rim.uv.len()
            } else {
                rim.uv.len().saturating_sub(1)
            };
            if rim_ray_parity(rim, segments, (0.0, 0.0), query) {
                odd = !odd;
            }
            true
        });
        return odd;
    }
    for rim in &chart.rims {
        if rim.uv.len() < 2 {
            continue;
        }
        let closed = rim_closed(&rim.uv);
        if rim_wraps(rim, chart) {
            continue;
        }
        let mut shift_buf = [(0., 0.); 5];
        let shift_len = if closed && (chart.period_u.is_some() || chart.period_v.is_some()) {
            // One closed loop has just one vote, even in a doubly periodic chart.
            let (low, high) = rim.uv_bounds.unwrap_or_else(|| rim_bounds(&rim.uv));
            shift_buf[0] =
                chart.shift_near((0.5 * (low.0 + high.0), 0.5 * (low.1 + high.1)), query);
            1
        } else if !closed && let Some(p) = chart.period_u.filter(|p| *p > 0.) {
            // A winding boundary continues into the neighbouring copies.
            shift_buf = [(-2. * p, 0.), (-p, 0.), (0., 0.), (p, 0.), (2. * p, 0.)];
            5
        } else {
            1
        };
        let segments = if closed {
            rim.uv.len()
        } else {
            rim.uv.len().saturating_sub(1)
        };
        for &shift in &shift_buf[..shift_len] {
            if let Some((lo, hi)) = rim.uv_bounds
                && !box_meets_parity_ray(lo, hi, shift, query)
            {
                continue;
            }
            if rim_ray_parity(rim, segments, shift, query) {
                odd = !odd;
            }
        }
    }
    odd
}

fn box_meets_parity_ray(
    lo: (f64, f64),
    hi: (f64, f64),
    shift: (f64, f64),
    query: (f64, f64),
) -> bool {
    let lo_u = lo.0 + shift.0;
    let hi_u = hi.0 + shift.0;
    let lo_v = lo.1 + shift.1;
    let hi_v = hi.1 + shift.1;
    // Ray direction is `(1.0, PARITY_SLOPE)` with both components positive.
    if hi_u <= query.0 || hi_v <= query.1 {
        return false;
    }
    let s_max = (hi_v - query.1) - (lo_u - query.0) * PARITY_SLOPE;
    let s_min = (lo_v - query.1) - (hi_u - query.0) * PARITY_SLOPE;
    s_max > 0.0 && s_min <= 0.0
}

fn rim_ray_parity(rim: &Rim, segments: usize, shift: (f64, f64), query: (f64, f64)) -> bool {
    let count = rim.uv.len();
    let mut odd = false;
    if !rim.uv_chunks.is_empty() {
        for (ci, &(clo, chi)) in rim.uv_chunks.iter().enumerate() {
            if !box_meets_parity_ray(clo, chi, shift, query) {
                continue;
            }
            let start = ci * RIM_UV_CHUNK;
            let end = (start + RIM_UV_CHUNK).min(segments);
            for index in start..end {
                let from = (rim.uv[index].0 + shift.0, rim.uv[index].1 + shift.1);
                let to = (
                    rim.uv[(index + 1) % count].0 + shift.0,
                    rim.uv[(index + 1) % count].1 + shift.1,
                );
                if crosses_ray(from, to, query) {
                    odd = !odd;
                }
            }
        }
    } else {
        for index in 0..segments {
            let from = (rim.uv[index].0 + shift.0, rim.uv[index].1 + shift.1);
            let to = (
                rim.uv[(index + 1) % count].0 + shift.0,
                rim.uv[(index + 1) % count].1 + shift.1,
            );
            if crosses_ray(from, to, query) {
                odd = !odd;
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

fn rim_bounds(uv: &[(f64, f64)]) -> ((f64, f64), (f64, f64)) {
    let (mut low, mut high) = (uv[0], uv[0]);
    for point in uv {
        low = (low.0.min(point.0), low.1.min(point.1));
        high = (high.0.max(point.0), high.1.max(point.1));
    }
    (low, high)
}

/// Whether a loop's chart reading has no width in one of the chart's own directions.
fn collapsed(uv: &[(f64, f64)], reference: (f64, f64)) -> bool {
    let (low, high) = rim_bounds(uv);
    let slack = 1e-6;
    (high.0 - low.0).abs() <= reference.0.abs().max(1.0) * slack
        || (high.1 - low.1).abs() <= reference.1.abs().max(1.0) * slack
}

/// The face sense implied by each winding rim of a singly periodic band.
/// In the positive chart the lower rim walks toward increasing u and the
/// upper rim toward decreasing u. Neither ring closes in the unwrapped chart.
pub(crate) fn band_senses(body: &Body, face: &Face) -> Option<[Sense; 2]> {
    if face.loops.len() != 2 || face.states_holes() {
        return None;
    }
    let (Some(period), None) = body.surface(face.surface)?.period() else {
        return None;
    };
    let chart = chart_of(body, face, body.tolerance)?;
    let (low, _) = chart.flat_band_v?;
    let sense = |rim: &Rim| {
        let ((_, a), (_, b)) = rim.uv_bounds?;
        // The band stores the smaller of these two rim midpoints.
        let lower = a.midpoint(b) == low;
        let forward = Chart::winding_sign(period, rim)?.is_sign_positive();
        Some(if forward == lower {
            Sense::Forward
        } else {
            Sense::Reversed
        })
    };
    Some([sense(&chart.rims[0])?, sense(&chart.rims[1])?])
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

/// Exact `[min, max]` of `a * cos(t) + b * sin(t)` over `[min(t0, t1), max(t0, t1)]`.
fn trig_range(a: f64, b: f64, t0: f64, t1: f64) -> (f64, f64) {
    let amp = a.hypot(b);
    if !amp.is_finite() || amp == 0.0 {
        return (0.0, 0.0);
    }
    let (lo, hi) = (t0.min(t1), t0.max(t1));
    let tau = std::f64::consts::TAU;
    if !lo.is_finite() || !hi.is_finite() || hi - lo >= tau {
        return (-amp, amp);
    }
    let f = |t: f64| a * t.cos() + b * t.sin();
    let (fa, fb) = (f(lo), f(hi));
    let mut min_v = fa.min(fb);
    let mut max_v = fa.max(fb);
    let phi = b.atan2(a);
    let eps = 1e-12;
    let k_max = ((lo - phi) / tau).ceil();
    if phi + k_max * tau <= hi + eps {
        max_v = amp;
    }
    let phi_min = phi + std::f64::consts::PI;
    let k_min = ((lo - phi_min) / tau).ceil();
    if phi_min + k_min * tau <= hi + eps {
        min_v = -amp;
    }
    (min_v, max_v)
}

fn interval_mul((a0, a1): (f64, f64), (b0, b1): (f64, f64)) -> (f64, f64) {
    let p0 = a0 * b0;
    let p1 = a0 * b1;
    let p2 = a1 * b0;
    let p3 = a1 * b1;
    (p0.min(p1).min(p2.min(p3)), p0.max(p1).max(p2.max(p3)))
}

pub(crate) fn curve_conservative_bounds(curve: &CurveDef, t0: f64, t1: f64) -> Option<Aabb3> {
    match curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => Aabb3::from_points([
            *origin + *direction * (*length * t0),
            *origin + *direction * (*length * t1),
        ]),
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            let (u, v) = CurveDef::basis(*normal);
            let (a0, a1) = (*start + *span * t0, *start + *span * t1);
            let (x0, x1) = trig_range(u.x * *radius, v.x * *radius, a0, a1);
            let (y0, y1) = trig_range(u.y * *radius, v.y * *radius, a0, a1);
            let (z0, z1) = trig_range(u.z * *radius, v.z * *radius, a0, a1);
            Some(Aabb3::new(
                Point3::new(centre.x + x0, centre.y + y0, centre.z + z0),
                Point3::new(centre.x + x1, centre.y + y1, centre.z + z1),
            ))
        }
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            let y_axis = normal.cross(*x_axis);
            let (a0, a1) = (*start + *span * t0, *start + *span * t1);
            let (x0, x1) = trig_range(x_axis.x * *major, y_axis.x * *minor, a0, a1);
            let (y0, y1) = trig_range(x_axis.y * *major, y_axis.y * *minor, a0, a1);
            let (z0, z1) = trig_range(x_axis.z * *major, y_axis.z * *minor, a0, a1);
            Some(Aabb3::new(
                Point3::new(centre.x + x0, centre.y + y0, centre.z + z0),
                Point3::new(centre.x + x1, centre.y + y1, centre.z + z1),
            ))
        }
        CurveDef::Nurbs(nc) => {
            let positive_weights = !nc.control.is_empty()
                && nc.weights.len() == nc.control.len()
                && nc.weights.iter().all(|w| w.is_finite() && *w > 0.0);
            if positive_weights {
                Aabb3::from_points(nc.control.iter().copied())
            } else {
                Aabb3::from_points(
                    (0..=16).map(|k| curve.point_at(t0 + (t1 - t0) * k as f64 / 16.0)),
                )
            }
        }
        CurveDef::CylinderSeam { radius, .. } => {
            let sampled = Aabb3::from_points(
                (0..=16).map(|k| curve.point_at(t0 + (t1 - t0) * k as f64 / 16.0)),
            )?;
            Some(sampled.expanded(radius.abs()))
        }
    }
}

/// Conservative axis-aligned bounding box of `surface` over the parameter rectangle `range`.
///
/// Analytic and swept surfaces use exact interval/trigonometric bounds and NURBS surfaces use the
/// convex hull of every active control point over `range`, so interior bulges between sampling
/// stations can never be culled by a broad-phase ray or proximity query.
pub(crate) fn conservative_surface_bounds(
    surface: &SurfaceDef,
    range: ((f64, f64), (f64, f64)),
) -> Option<Aabb3> {
    let ((u0, u1), (v0, v1)) = range;
    match surface {
        SurfaceDef::Plane { .. } => Aabb3::from_points([
            surface.eval(u0, v0).point,
            surface.eval(u0, v1).point,
            surface.eval(u1, v0).point,
            surface.eval(u1, v1).point,
        ]),
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let axis = axis.normalized().unwrap_or(Vector3::ZERO);
            let (right, up) = CurveDef::basis(axis);
            let axis_bounds = |o: f64, a: f64, r_vec: f64, u_vec: f64| {
                let (r0, r1) = trig_range(r_vec * *radius, u_vec * *radius, u0, u1);
                let (a0, a1) = ((a * v0).min(a * v1), (a * v0).max(a * v1));
                (o + r0 + a0, o + r1 + a1)
            };
            let (x0, x1) = axis_bounds(origin.x, axis.x, right.x, up.x);
            let (y0, y1) = axis_bounds(origin.y, axis.y, right.y, up.y);
            let (z0, z1) = axis_bounds(origin.z, axis.z, right.z, up.z);
            Some(Aabb3::new(Point3::new(x0, y0, z0), Point3::new(x1, y1, z1)))
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis = axis.normalized().unwrap_or(Vector3::ZERO);
            let (right, up) = CurveDef::basis(axis);
            let axis_bounds = |o: f64, a: f64, r_vec: f64, u_vec: f64| {
                let (r0, r1) = trig_range(r_vec, u_vec, u0, u1);
                let corners = [
                    o + a * v0 + *slope * v0 * r0,
                    o + a * v0 + *slope * v0 * r1,
                    o + a * v1 + *slope * v1 * r0,
                    o + a * v1 + *slope * v1 * r1,
                ];
                (
                    corners[0].min(corners[1]).min(corners[2].min(corners[3])),
                    corners[0].max(corners[1]).max(corners[2].max(corners[3])),
                )
            };
            let (x0, x1) = axis_bounds(apex.x, axis.x, right.x, up.x);
            let (y0, y1) = axis_bounds(apex.y, axis.y, right.y, up.y);
            let (z0, z1) = axis_bounds(apex.z, axis.z, right.z, up.z);
            Some(Aabb3::new(Point3::new(x0, y0, z0), Point3::new(x1, y1, z1)))
        }
        SurfaceDef::Sphere { centre, radius } => {
            let cu = trig_range(1.0, 0.0, u0, u1);
            let su = trig_range(0.0, 1.0, u0, u1);
            let cv = trig_range(1.0, 0.0, v0, v1);
            let sv = trig_range(0.0, 1.0, v0, v1);
            let r = (*radius, *radius);
            let (x0, x1) = interval_mul(r, interval_mul(cv, cu));
            let (y0, y1) = interval_mul(r, interval_mul(cv, su));
            let (z0, z1) = interval_mul(r, sv);
            Some(Aabb3::new(
                Point3::new(centre.x + x0, centre.y + y0, centre.z + z0),
                Point3::new(centre.x + x1, centre.y + y1, centre.z + z1),
            ))
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let axis = axis.normalized().unwrap_or(Vector3::ZERO);
            let (right, up) = CurveDef::basis(axis);
            let cv = trig_range(1.0, 0.0, v0, v1);
            let sv = trig_range(0.0, 1.0, v0, v1);
            let m0 = *major_radius + *minor_radius * cv.0;
            let m1 = *major_radius + *minor_radius * cv.1;
            let ring = (m0.min(m1), m0.max(m1));
            let axial = interval_mul((*minor_radius, *minor_radius), sv);
            let axis_bounds = |o: f64, a: f64, r_vec: f64, u_vec: f64| {
                let rad = interval_mul(trig_range(r_vec, u_vec, u0, u1), ring);
                let ax = interval_mul((a, a), axial);
                (o + rad.0 + ax.0, o + rad.1 + ax.1)
            };
            let (x0, x1) = axis_bounds(centre.x, axis.x, right.x, up.x);
            let (y0, y1) = axis_bounds(centre.y, axis.y, right.y, up.y);
            let (z0, z1) = axis_bounds(centre.z, axis.z, right.z, up.z);
            Some(Aabb3::new(Point3::new(x0, y0, z0), Point3::new(x1, y1, z1)))
        }
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            let along = direction.normalized().unwrap_or(Vector3::ZERO);
            let gen_box = curve_conservative_bounds(generator, u0, u1)?;
            let a = along * v0;
            let b = along * v1;
            Some(Aabb3::new(
                Point3::new(
                    gen_box.min.x + a.x.min(b.x),
                    gen_box.min.y + a.y.min(b.y),
                    gen_box.min.z + a.z.min(b.z),
                ),
                Point3::new(
                    gen_box.max.x + a.x.max(b.x),
                    gen_box.max.y + a.y.max(b.y),
                    gen_box.max.z + a.z.max(b.z),
                ),
            ))
        }
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            let axis = axis_dir.normalized().unwrap_or(Vector3::ZERO);
            let gen_box = curve_conservative_bounds(generator, v0, v1)?;
            let mut min = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
            let mut max = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
            for cx in [gen_box.min.x, gen_box.max.x] {
                for cy in [gen_box.min.y, gen_box.max.y] {
                    for cz in [gen_box.min.z, gen_box.max.z] {
                        let rel = Point3::new(cx, cy, cz) - *axis_origin;
                        let h = rel.dot(axis);
                        let base = *axis_origin + axis * h;
                        let perp = rel - axis * h;
                        let cross = axis.cross(perp);
                        let (x0, x1) = trig_range(perp.x, cross.x, u0, u1);
                        let (y0, y1) = trig_range(perp.y, cross.y, u0, u1);
                        let (z0, z1) = trig_range(perp.z, cross.z, u0, u1);
                        min = Point3::new(
                            min.x.min(base.x + x0),
                            min.y.min(base.y + y0),
                            min.z.min(base.z + z0),
                        );
                        max = Point3::new(
                            max.x.max(base.x + x1),
                            max.y.max(base.y + y1),
                            max.z.max(base.z + z1),
                        );
                    }
                }
            }
            min.x.is_finite().then(|| Aabb3::new(min, max))
        }
        SurfaceDef::Nurbs(ns) => crate::nurbs::active_control_bounds(ns, (u0, u1), (v0, v1))
            .or_else(|| Aabb3::from_points(ns.control.iter().flatten().copied())),
        SurfaceDef::Offset { base, distance } => {
            conservative_surface_bounds(base, range).map(|b| b.expanded(distance.abs()))
        }
    }
}

/// Conservative bounding box covering a face's trim and its underlying surface patch.
pub(super) fn face_bounds(surface: &SurfaceDef, chart: &Chart, tolerance: Tolerance) -> Aabb3 {
    let rim_bounds =
        Aabb3::from_points(chart.rims.iter().flat_map(|rim| rim.space.iter().copied()));
    let surf_bounds = conservative_surface_bounds(surface, chart.range);
    let bounds = match (rim_bounds, surf_bounds) {
        (Some(a), Some(b)) => a.union(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => {
            let zero = Point3::new(0.0, 0.0, 0.0);
            Aabb3::new(zero, zero)
        }
    };
    let pad = bounds.diagonal() * 1e-6 + linear(tolerance) * 4.0;
    bounds.expanded(pad)
}
