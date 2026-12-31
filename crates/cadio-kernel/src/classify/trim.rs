//! Reuses a face's sampled trim chart for containment queries.

use cadio_model::{Body, CurveDef, Domain, Face, Point3, SurfaceDef, Tolerance};

use super::{Chart, chart_of, covers_uv, linear};
use crate::surface_eval::SurfaceEval;

impl Chart {
    pub(super) fn winding_sign(period: f64, rim: &super::Rim) -> Option<f64> {
        let (a, b) = (rim.uv.first()?, rim.uv.last()?);
        let du = b.0 - a.0;
        ((du.abs() - period).abs() <= period * 0.25).then(|| du.signum())
    }

    fn is_periodic_band(&self) -> bool {
        // On a cap the collapsed row supplies the other end of the band.
        if self.polar_high.is_some() {
            return true;
        }
        let Some(period) = self.period_u else {
            return false;
        };
        self.period_v.is_none()
            && self
                .rims
                .iter()
                .filter(|r| Self::winding_sign(period, r).is_some())
                .count()
                == 2
    }

    /// Two winding boundaries enclose a band on a singly periodic surface.
    /// A sloped ray can run around a tall wall arbitrarily many times before
    /// it leaves. A fixed longitude reaches the outside in one chart and
    /// crosses any local holes on its way there.
    pub(super) fn band_contains(&self, (u, v): (f64, f64)) -> Option<bool> {
        if let Some((v_lo, v_hi)) = self.flat_band_v {
            return Some(v >= v_lo && v <= v_hi);
        }
        let period = self.period_u?;
        if !self.is_periodic_band() {
            return None;
        }
        // A single rim around a pole bounds a cap. Count from high v,
        // starting inside only when that is the collapsed end.
        let mut inside = self.polar_high.unwrap_or(false);
        let mut toggle = |a: f64, b: f64, c: f64, d: f64| {
            let x = u + (((a + c) * 0.5 - u) / period).round() * period;
            if (a > x) != (c > x) && b + (d - b) * (x - a) / (c - a) > v {
                inside = !inside;
            }
        };
        for rim in &self.rims {
            let sign = Self::winding_sign(period, rim);
            let len = rim.uv.len();
            if len < 2 {
                continue;
            }
            for (idx, edge) in rim.uv.windows(2).enumerate() {
                let (a, b) = edge[0];
                let (mut c, d) = edge[1];
                if let Some(s) = sign
                    && idx + 2 == len
                {
                    c = rim.uv[0].0 + s * period;
                }
                toggle(a, b, c, d);
            }
            if sign.is_none() && super::rim_closed(&rim.uv) {
                let (a, b) = rim.uv[len - 1];
                let (c, d) = rim.uv[0];
                if a != c || b != d {
                    toggle(a, b, c, d);
                }
            }
        }
        Some(inside)
    }

    /// On a two-rim singly periodic band, a wrapping rim is redundant with `self.domain` only
    /// when every sampled point lies on `domain.v0` or `domain.v1`. Curved winding rims (such as
    /// saddle trims or oblique ellipses) carry non-trivial geometry and must always participate
    /// in band containment even when a bounding `domain` is stamped.
    pub(super) fn rim_on_domain_v(&self, rim: &super::Rim) -> bool {
        let Some(domain) = self.domain else {
            return false;
        };
        if self.period_u.is_none() || super::rim_closed(&rim.uv) || rim.uv.is_empty() {
            return false;
        }
        if !self.is_periodic_band() {
            return true;
        }
        let slack_v = (domain.v1 - domain.v0).abs().max(1.0) * 1e-6;
        rim.uv
            .iter()
            .all(|&(_, v)| (v - domain.v0).abs() <= slack_v || (v - domain.v1).abs() <= slack_v)
    }

    /// A thin or concave region can miss every grid sample. Slice across a
    /// non-horizontal rim segment and test the intervals between crossings,
    /// including the boundaries of holes, against the actual trimmed region.
    pub(super) fn scan_interior(&self) -> Option<(f64, f64)> {
        let edges = || self.rims.iter().flat_map(|rim| rim.uv.windows(2));
        let span = |edge: &[(f64, f64)]| (edge[1].1 - edge[0].1).abs();
        let edge = edges().max_by(|a, b| span(a).total_cmp(&span(b)))?;
        let v = (edge[0].1 + edge[1].1) * 0.5;
        let mut cuts = Vec::new();
        for segment in edges() {
            let ((x, y), (u, w)) = (segment[0], segment[1]);
            if (y > v) != (w > v) {
                cuts.push(x + (u - x) * ((v - y) / (w - y)));
            }
        }
        cuts.sort_by(f64::total_cmp);
        cuts.windows(2)
            .map(|pair| ((pair[0] + pair[1]) * 0.5, v))
            .filter(|&uv| covers_uv(self, uv))
            .map(|uv| (uv, self.clearance(uv)))
            .filter(|&(_, room)| room > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(uv, _)| uv)
    }
}

/// The trim chart for repeated containment queries against the same face.
pub(crate) struct PreparedFaceTrim<'a> {
    pub(super) surface: &'a SurfaceDef,
    pub(super) chart: Chart,
    pub(super) bound: f64,
}

impl<'a> PreparedFaceTrim<'a> {
    pub(crate) fn new(body: &'a Body, face: &Face, tolerance: Tolerance) -> Option<Self> {
        Some(Self {
            surface: body.surface(face.surface)?,
            chart: chart_of(body, face, tolerance)?,
            bound: linear(tolerance),
        })
    }

    /// Tight `(u, v)` parameter bounding box derived from the face's actual trimmed loops.
    pub(crate) fn range(&self) -> ((f64, f64), (f64, f64)) {
        self.chart.range
    }

    /// Bound a two-sided probe by the local chart clearance. A sample on the
    /// actual rim must not acquire two inside neighbours by shrinking into
    /// the boundary tolerance, even if the sampled chords leave a small gap.
    pub(crate) fn probe_step(&self, uv: (f64, f64), step: f64) -> f64 {
        let local = self.chart.clearance(uv) * 0.5;
        if local > 0.0
            && local < step
            && !self
                .chart
                .rim_within(self.surface.eval(uv.0, uv.1).point, self.bound)
        {
            local
        } else {
            step
        }
    }

    pub(crate) fn contains_uv(&self, uv: (f64, f64)) -> bool {
        if !(uv.0.is_finite() && uv.1.is_finite()) {
            return false;
        }
        if covers_uv(&self.chart, uv) {
            return true;
        }
        let at = self.surface.eval(uv.0, uv.1).point;
        self.chart.rim_within(at, self.bound)
    }

    /// Segment parameters at trim crossings, including the two endpoints.
    pub(crate) fn segment_stops_uv(&self, a: (f64, f64), b: (f64, f64)) -> Vec<f64> {
        let mut ts = vec![0.0_f64, 1.0_f64];
        let middle = (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
        let mut push_intersections = |p0: (f64, f64), p1: (f64, f64)| {
            let shift = self
                .chart
                .shift_near((0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1)), middle);
            let p0 = (p0.0 + shift.0, p0.1 + shift.1);
            let p1 = (p1.0 + shift.0, p1.1 + shift.1);
            if let Some(t) = uv_segment_intersection_param(a, b, p0, p1)
                && t > 1e-6
                && t < 1.0 - 1e-6
            {
                ts.push(t);
            }
        };
        for rim in &self.chart.rims {
            for edge in rim.uv.windows(2) {
                push_intersections(edge[0], edge[1]);
            }
            if super::rim_closed(&rim.uv) {
                let p0 = rim.uv[rim.uv.len() - 1];
                let p1 = rim.uv[0];
                if (p0.0 - p1.0).abs() > 1e-12 || (p0.1 - p1.1).abs() > 1e-12 {
                    push_intersections(p0, p1);
                }
            }
        }
        ts.sort_by(f64::total_cmp);
        ts
    }

    /// Clip UV line segment `a -> b` (`t in [0, 1]`) against all trim rims and return merged
    /// parameter sub-intervals `[(t0, t1), ...]` whose interiors lie inside the trimmed face.
    pub(crate) fn clip_segment_uv(&self, a: (f64, f64), b: (f64, f64)) -> Vec<(f64, f64)> {
        let ts = self.segment_stops_uv(a, b);
        let mut valid: Vec<(f64, f64)> = Vec::new();
        for pair in ts.windows(2) {
            if pair[1] - pair[0] <= 1e-6 {
                continue;
            }
            let tm = 0.5 * (pair[0] + pair[1]);
            let uv = (a.0 + (b.0 - a.0) * tm, a.1 + (b.1 - a.1) * tm);
            if self.contains_uv(uv) {
                if let Some(last) = valid.last_mut()
                    && (pair[0] - last.1).abs() <= 1e-6
                {
                    last.1 = pair[1];
                } else {
                    valid.push((pair[0], pair[1]));
                }
            }
        }
        valid
    }

    /// Return `true` when the interior of UV line segment `a -> b` exits the trimmed face (for
    /// example by crossing a narrow internal hole or concave outer trim notch between stations).
    pub(crate) fn segment_crosses_gap_uv(&self, a: (f64, f64), b: (f64, f64)) -> bool {
        let mid = (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
        if !self.contains_uv(mid) {
            return true;
        }
        let spans = self.clip_segment_uv(a, b);
        !(spans.len() == 1 && spans[0].0 <= 1e-6 && spans[0].1 >= 1.0 - 1e-6)
    }
}

fn uv_segment_intersection_param(
    a: (f64, f64),
    b: (f64, f64),
    c: (f64, f64),
    d: (f64, f64),
) -> Option<f64> {
    let rx = b.0 - a.0;
    let ry = b.1 - a.1;
    let sx = d.0 - c.0;
    let sy = d.1 - c.1;
    let denom = rx * sy - ry * sx;
    if denom.abs() <= 1e-14 {
        return None;
    }
    let qpx = c.0 - a.0;
    let qpy = c.1 - a.1;
    let t = (qpx * sy - qpy * sx) / denom;
    let u = (qpx * ry - qpy * rx) / denom;
    if (-1e-7..=1.0 + 1e-7).contains(&t) && (-1e-7..=1.0 + 1e-7).contains(&u) {
        Some(t.clamp(0.0, 1.0))
    } else {
        None
    }
}

// A circle may have been split into arcs at its seam.
fn circle(rim: &super::Rim, tolerance: f64) -> Option<(Point3, f64)> {
    let CurveDef::Circle { centre, radius, .. } = rim.arcs.first()?.curve else {
        return None;
    };
    rim.arcs
        .iter()
        .all(|arc| {
            matches!(arc.curve, CurveDef::Circle{centre:c,radius:r,..}
            if c.distance(centre)<=tolerance && (r-radius).abs()<=tolerance)
        })
        .then_some((centre, radius))
}

/// Re-intersection can leave every edge on both carriers while an opening
/// crosses another trim. A circular boundary's sampled chords can also cut
/// through a valid web, so compare the actual disks wherever possible.
fn circular_openings_fit(body: &Body, face: &Face) -> bool {
    if face.loops.len() < 2 || !matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. }))
    {
        return true;
    }
    let Some(trim) = PreparedFaceTrim::new(body, face, body.tolerance) else {
        return false;
    };
    let tolerance = trim.bound.max(face.tolerance.linear());
    let rims = &trim.chart.rims;
    for (i, opening) in rims.iter().enumerate().filter(|(_, r)| r.internal) {
        let Some((centre, radius)) = circle(opening, tolerance) else {
            continue;
        };
        let Some(uv) = trim.surface.invert(centre, None, tolerance) else {
            return false;
        };
        let clearance = radius + tolerance;
        for (j, rim) in rims.iter().enumerate() {
            if i == j {
                continue;
            }
            if let Some((other, r)) = circle(rim, tolerance) {
                let d = centre.distance(other);
                let gap = if rim.internal { d - r } else { r - d };
                if gap <= clearance {
                    return false;
                }
                continue;
            }
            let inside = rim
                .uv
                .iter()
                .zip(rim.uv.iter().cycle().skip(1))
                .fold(false, |odd, (&a, &b)| odd ^ super::crosses_ray(a, b, uv));
            if inside == rim.internal
                || rim
                    .arcs
                    .iter()
                    .any(|arc| super::arc_closest(arc, centre).0 <= clearance)
            {
                return false;
            }
        }
    }
    true
}

/// A changed planar outline must still contain each circular opening.
pub(crate) fn validate_openings(
    body: &Body,
    affected: impl Fn(cadio_model::EntityId) -> bool,
) -> Result<(), crate::error::KernelError> {
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        if affected(face.id) && !circular_openings_fit(body, face) {
            return Err(crate::error::KernelError::InvalidTopology {
                check: "edit leaves no clearance around a circular opening",
            });
        }
    }
    Ok(())
}

/// Whether the surface's own two parameter ends meet along `u`, so the parameter runs a whole turn
/// over the face's box and `u ± span` addresses the same place.
pub(super) fn closes_along(surface: &SurfaceDef, domain: Domain, tolerance: f64) -> bool {
    (0..5).all(|step| {
        let v = domain.v0 + (domain.v1 - domain.v0) * step as f64 / 4.0;
        surface
            .eval(domain.u0, v)
            .point
            .distance(surface.eval(domain.u1, v).point)
            <= tolerance * 10.0
    })
}

/// The face's bounded parameter box, when the construction stated one that has area.
///
/// A box that names a single parameter in either direction is a construction's placeholder rather
/// than a piece of a surface, and a clamp into it would answer the wrong point.
pub(crate) fn usable_domain(face: &Face) -> Option<Domain> {
    let domain = face.domain?;
    let finite = [domain.u0, domain.u1, domain.v0, domain.v1]
        .iter()
        .all(|value| value.is_finite());
    (finite && domain.u1 > domain.u0 && domain.v1 > domain.v0).then_some(domain)
}

#[test]
fn both_periods_preserve_the_clipped_interval_and_rim_clearance() {
    use cadio_model::Vector3;
    use std::f64::consts::TAU;

    // A rectangle centred on the intersection of the two seams. The
    // asymmetric cut detects a swapped entry and exit when walking back.
    let surface = SurfaceDef::torus(Point3::default(), Vector3::new(0., 0., 1.), 6., 2.);
    let trim = PreparedFaceTrim {
        surface: &surface,
        chart: Chart {
            cap: None,
            rims: vec![super::Rim {
                uv: vec![
                    (-0.3, -0.2),
                    (0.3, -0.2),
                    (0.3, 0.2),
                    (-0.3, 0.2),
                    (-0.3, -0.2),
                ],
                uv_bounds: Some(((-0.3, -0.2), (0.3, 0.2))),
                uv_chunks: vec![],
                space: vec![],
                arcs: vec![],
                internal: false,
            }],
            period_u: Some(TAU),
            period_v: Some(TAU),
            domain: Some(Domain::new(-0.3, 0.3, -0.2, 0.2)),
            range: ((-0.3, 0.3), (-0.2, 0.2)),
            arc_refs: vec![],
            arc_bvh: None,
            uv_bvh: None,
            has_unwrapped_bound: true,
            starts_inside_domain: false,
            flat_band_v: None,
            polar_high: None,
        },
        bound: 1e-7,
    };
    for (u, v) in [(0., 0.), (0., TAU), (-2. * TAU, 3. * TAU), (TAU, -TAU)] {
        let (a, b) = ((u, v - 0.3), (u, v + 0.5));
        for (from, to, entry, exit) in [(a, b, 0.125, 0.625), (b, a, 0.375, 0.875)] {
            let spans = trim.clip_segment_uv(from, to);
            assert_eq!(spans.len(), 1, "{from:?} to {to:?}");
            assert!(
                (spans[0].0 - entry).abs() < 1e-12 && (spans[0].1 - exit).abs() < 1e-12,
                "{spans:?}"
            );
        }
        assert!((trim.chart.clearance((u, v)) - 0.2).abs() < 1e-12);
        assert!(
            trim.clip_segment_uv((u + 0.4, a.1), (u + 0.4, b.1))
                .is_empty()
        );
    }
}
