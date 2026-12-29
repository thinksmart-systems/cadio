//! Continuous 3D RMF sweep twist and scale law evaluation, validation, curvature fold-back checks,
//! and adaptive station sampling along normalized arc length `s in [0, 1]`.

use std::f64::consts::TAU;

use cadio_model::commands::{CubicSplinePieces, SweepLaw};
use cadio_model::{CurveDef, Point2, Profile, Segment, Vector3};

use super::{RawFrame, STATIONS, Station, closing_angle, orthogonal, seed_normal, tangent_at};
use crate::capability::Capability;
use crate::error::KernelError;

/// Compiled evaluator for a [`SweepLaw`] with optional cached cubic spline coefficients.
pub(super) struct CompiledLaw {
    law: SweepLaw,
    periodic: bool,
    cubic: Option<CubicSplinePieces>,
}

impl CompiledLaw {
    pub(super) fn compile(law: SweepLaw, periodic: bool) -> Result<Self, KernelError> {
        let cubic = law
            .cubic_pieces(periodic)
            .map_err(|_| KernelError::Degenerate {
                what: "sweep law knots are non-finite or not strictly increasing on [0, 1]",
            })?;
        Ok(Self {
            law,
            periodic,
            cubic,
        })
    }

    pub(super) fn eval(&self, s: f64) -> f64 {
        if let Some(pieces) = &self.cubic {
            pieces.eval_with_deriv(s).0
        } else {
            self.law.eval_with_mode(s, self.periodic).0
        }
    }

    pub(super) fn piecewise_linear_knots(&self) -> Vec<f64> {
        match &self.law {
            SweepLaw::PiecewiseLinear { knots } => knots.iter().map(|&(s, _)| s).collect(),
            _ => Vec::new(),
        }
    }
}

/// Arc-length lookup mapping normalized arc length `s in [0, 1]` to curve parameter `t in [0, 1]`.
pub(super) struct ArcLengthMap {
    analytic_uniform: bool,
    total_length: f64,
    samples_t: Vec<f64>,
    cum_s: Vec<f64>,
    breaks_s: Vec<f64>,
}

impl ArcLengthMap {
    pub(super) fn build(spine: &CurveDef) -> Result<Self, KernelError> {
        match spine {
            CurveDef::Line { length, .. } => {
                if !length.is_finite() || *length <= 0.0 {
                    return Err(KernelError::Degenerate {
                        what: "the spine has no length, so there is nothing to carry the profile along",
                    });
                }
                return Ok(Self {
                    analytic_uniform: true,
                    total_length: *length,
                    samples_t: Vec::new(),
                    cum_s: Vec::new(),
                    breaks_s: Vec::new(),
                });
            }
            CurveDef::Circle { radius, span, .. } => {
                let total = (radius * span.abs()).abs();
                if !total.is_finite() || total <= 0.0 {
                    return Err(KernelError::Degenerate {
                        what: "the spine has no length, so there is nothing to carry the profile along",
                    });
                }
                return Ok(Self {
                    analytic_uniform: true,
                    total_length: total,
                    samples_t: Vec::new(),
                    cum_s: Vec::new(),
                    breaks_s: Vec::new(),
                });
            }
            _ => {}
        }

        const N_ARC: usize = 256;
        let mut samples_t = Vec::with_capacity(N_ARC + 1);
        let mut cum = Vec::with_capacity(N_ARC + 1);
        samples_t.push(0.0);
        cum.push(0.0);
        let mut prev = spine.point_at(0.0);
        let mut total = 0.0;
        // A full turn can fit between two uniform probes. Integrate each
        // knot span separately and retain its end in the law's arc-length frame.
        let spans = match spine {
            CurveDef::Nurbs(curve) => {
                let [lo, hi] = curve.domain();
                crate::nurbs::spans(&curve.knots, lo, hi)
                    .into_iter()
                    .map(|(a, b)| ((a - lo) / (hi - lo), (b - lo) / (hi - lo)))
                    .collect()
            }
            _ => vec![(0., 1.)],
        };
        let mut breaks_s = Vec::with_capacity(spans.len());
        for (a, b) in spans {
            let steps = ((b - a) * N_ARC as f64).ceil().max(4.) as usize;
            for i in 1..=steps {
                let t = a + (b - a) * (i as f64 / steps as f64);
                let mid = a + (b - a) * ((i as f64 - 0.5) / steps as f64);
                let p_mid = spine.point_at(mid);
                let p = spine.point_at(t);
                total += prev.distance(p_mid) + p_mid.distance(p);
                samples_t.push(t);
                cum.push(total);
                prev = p;
            }
            breaks_s.push(total);
        }
        if !total.is_finite() || total <= 0.0 {
            return Err(KernelError::Degenerate {
                what: "the spine has no length, so there is nothing to carry the profile along",
            });
        }
        let cum_s: Vec<f64> = cum.into_iter().map(|l| l / total).collect();
        Ok(Self {
            analytic_uniform: false,
            total_length: total,
            samples_t,
            cum_s,
            breaks_s: breaks_s.into_iter().map(|l| l / total).collect(),
        })
    }

    pub(super) fn total_length(&self) -> f64 {
        self.total_length
    }

    pub(super) fn t_for_s(&self, s: f64) -> f64 {
        let s = s.clamp(0.0, 1.0);
        if self.analytic_uniform {
            return s;
        }
        if s <= 0.0 {
            return 0.0;
        }
        if s >= 1.0 {
            return 1.0;
        }
        let idx = match self.cum_s.binary_search_by(|probe| probe.total_cmp(&s)) {
            Ok(i) => return self.samples_t[i],
            Err(i) => i.saturating_sub(1).min(self.cum_s.len() - 2),
        };
        let s0 = self.cum_s[idx];
        let s1 = self.cum_s[idx + 1];
        let frac = if s1 - s0 > 1e-15 {
            (s - s0) / (s1 - s0)
        } else {
            0.0
        };
        self.samples_t[idx] + frac * (self.samples_t[idx + 1] - self.samples_t[idx])
    }
}

/// Validate [`super::SweepOptions`] (including twist/scale laws and closed-spine periodicity) and
/// return compiled evaluators `(twist_law, scale_law)`.
pub(super) fn validate_and_compile_laws(
    options: &super::SweepOptions,
    closed: bool,
) -> Result<(CompiledLaw, CompiledLaw), KernelError> {
    if !options.twist_radians.is_finite() {
        return Err(KernelError::Degenerate {
            what: "the twist is not a finite angle",
        });
    }
    if !(options.end_scale.is_finite() && options.end_scale > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the end scale must be a positive, finite factor",
        });
    }

    let twist_law = options.effective_twist_law();
    let scale_law = options.effective_scale_law();

    twist_law
        .validate("twist_law")
        .map_err(|_| KernelError::Degenerate {
            what: "twist law must be finite with strictly increasing knots on [0, 1]",
        })?;
    scale_law
        .validate_positive("scale_law", closed)
        .map_err(|_| KernelError::Degenerate {
            what: "scale law must be finite, strictly positive everywhere on [0, 1], with strictly increasing knots",
        })?;

    let twist = CompiledLaw::compile(twist_law, closed)?;
    let scale = CompiledLaw::compile(scale_law, closed)?;

    if closed {
        let delta_twist = twist.eval(1.0) - twist.eval(0.0);
        let turns = delta_twist / TAU;
        if (turns - turns.round()).abs() > 1e-9 {
            return Err(KernelError::unsupported(
                Capability::Sweep,
                "a closed spine closes only if the profile's twist law completes an integer number of turns (theta(1) - theta(0) = 2*pi*k)",
            ));
        }
        let s0 = scale.eval(0.0);
        let s1 = scale.eval(1.0);
        if (s1 - s0).abs() > 1e-9 {
            return Err(KernelError::unsupported(
                Capability::Sweep,
                "a closed spine closes only if the scale law is periodic (sigma(0) == sigma(1))",
            ));
        }
    }

    Ok((twist, scale))
}

/// Exact maximum distance from the 2D profile origin `(0, 0)` across all profile segments.
pub(super) fn profile_max_radius(profile: &Profile) -> f64 {
    let mut max_r = 0.0_f64;
    let origin = Point2::new(0.0, 0.0);
    for seg in profile.segments() {
        match *seg {
            Segment::Line { from, to } => {
                max_r = max_r.max(from.distance(origin)).max(to.distance(origin));
            }
            Segment::Arc {
                centre,
                radius,
                from,
                to,
                ..
            } => {
                max_r = max_r.max(from.distance(origin)).max(to.distance(origin));
                let c_dist = centre.distance(origin);
                if c_dist <= 1e-12 {
                    max_r = max_r.max(radius);
                } else {
                    // Check if the point on the circle furthest from origin (`centre + radius * unit(centre)`)
                    // falls inside this arc's angular span.
                    let start = (from.y - centre.y).atan2(from.x - centre.x);
                    let sweep = seg.sweep();
                    let target = centre.y.atan2(centre.x);
                    let delta = if sweep >= 0.0 {
                        (target - start).rem_euclid(TAU)
                    } else {
                        (start - target).rem_euclid(TAU)
                    };
                    if delta <= sweep.abs() + 1e-9 {
                        max_r = max_r.max(c_dist + radius);
                    }
                }
            }
        }
    }
    max_r
}

/// Check local curvature fold-back constraint `max_p (sigma(s) * ||p||) * kappa(s) < 1 - eps`
/// across dense arc-length samples and chosen stations.
pub(super) fn check_curvature_foldback(
    max_profile_radius: f64,
    spine: &CurveDef,
    arc_map: &ArcLengthMap,
    scale: &CompiledLaw,
    stations_s: &[f64],
) -> Result<(), KernelError> {
    if max_profile_radius <= 0.0 || matches!(spine, CurveDef::Line { .. }) {
        return Ok(());
    }
    const EPS: f64 = 1e-4;
    const PROBES: usize = 128;

    let check_s = |s: f64| -> Result<(), KernelError> {
        let t = arc_map.t_for_s(s);
        let (d1, d2) = crate::surface_eval::generator_derivatives(spine, t);
        let speed = d1.length();
        if !speed.is_finite() || speed <= 1e-12 {
            return Ok(());
        }
        let kappa = d1.cross(d2).length() / (speed * speed * speed);
        if !kappa.is_finite() || kappa <= 0.0 {
            return Ok(());
        }
        let scaled_r = max_profile_radius * scale.eval(s);
        if scaled_r * kappa >= 1.0 - EPS {
            return Err(KernelError::Degenerate {
                what: "scaled profile radius exceeds local spine radius of curvature (curvature fold-back)",
            });
        }
        Ok(())
    };

    for k in 0..=PROBES {
        check_s(k as f64 / PROBES as f64)?;
    }
    for &s in stations_s {
        check_s(s)?;
    }
    Ok(())
}

/// Build adaptive normalized arc-length station parameters `s in [0, 1]`.
///
/// Uses uniform span doubling so global cubic B-spline skinning stays free of step-ratio
/// oscillation across twisted/scaled rings, plus tight flanking stations around interior
/// `PiecewiseLinear` C0 corners so sharp taper kinks stay accurate. For closed spines, ensures
/// an odd number of stations (`2*k + 1`) with `stations[k] == 0.5`.
fn adaptive_station_s(
    spine: &CurveDef,
    arc_map: &ArcLengthMap,
    closed: bool,
    twist: &CompiledLaw,
    scale: &CompiledLaw,
) -> Result<Vec<f64>, KernelError> {
    let needs_refinement = |pts: &[f64]| -> bool {
        pts.windows(2).any(|w| {
            let (sa, sb) = (w[0], w[1]);
            if (sb - sa) <= 1e-4 {
                return false;
            }
            let sm = 0.5 * (sa + sb);
            let (tha, thm, thb) = (twist.eval(sa), twist.eval(sm), twist.eval(sb));
            let (sca, scm, scb) = (scale.eval(sa), scale.eval(sm), scale.eval(sb));
            let sc_min = sca.min(scm).min(scb).max(1e-9);

            let d_theta = (thb - tha).abs();
            let twist_bend = (thm - 0.5 * (tha + thb)).abs();
            let d_scale_rel = (scb - sca).abs() / sc_min;
            let scale_bend_rel = (scm - 0.5 * (sca + scb)).abs() / sc_min;
            let ta = tangent_at(spine, arc_map.t_for_s(sa));
            let tb = tangent_at(spine, arc_map.t_for_s(sb));
            let turn_cos = ta.dot(tb);

            d_theta > 0.30
                || twist_bend > 0.015
                || d_scale_rel > 0.08
                || scale_bend_rel > 0.005
                || turn_cos < 0.30_f64.cos()
        })
    };

    let build_uniform = |s_lo: f64, s_hi: f64, spans: usize| -> Vec<f64> {
        (0..=spans)
            .map(|i| s_lo + (s_hi - s_lo) * (i as f64 / spans as f64))
            .collect()
    };

    let insert_c0_knots = |pts: &mut Vec<f64>, s_lo: f64, s_hi: f64| {
        for k in twist
            .piecewise_linear_knots()
            .into_iter()
            .chain(scale.piecewise_linear_knots())
        {
            if k > s_lo + 1e-9 && k < s_hi - 1e-9 {
                pts.push(k);
                // Tight symmetric guard stations keep the global cubic skin crisp at C0 kinks.
                let eps = 0.008 * (s_hi - s_lo);
                if k - eps > s_lo + 1e-6 {
                    pts.push(k - eps);
                }
                if k + eps < s_hi - 1e-6 {
                    pts.push(k + eps);
                }
            }
        }
        pts.sort_by(f64::total_cmp);
        pts.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
    };

    if !closed {
        let mut spans = STATIONS - 1;
        let max_spans = (STATIONS - 1) * 4;
        let mut pts = build_uniform(0.0, 1.0, spans);
        while spans < max_spans && needs_refinement(&pts) {
            spans = (spans * 2).min(max_spans);
            pts = build_uniform(0.0, 1.0, spans);
        }
        if !arc_map.breaks_s.is_empty() {
            pts = spline_stations(spine, arc_map, false, spans)?;
        }
        insert_c0_knots(&mut pts, 0.0, 1.0);
        return Ok(pts);
    }

    let mut half_spans = STATIONS - 1;
    let max_half_spans = (STATIONS - 1) * 2;
    let mut first = build_uniform(0.0, 0.5, half_spans);
    let mut second = build_uniform(0.5, 1.0, half_spans);
    while half_spans < max_half_spans && (needs_refinement(&first) || needs_refinement(&second)) {
        half_spans = (half_spans * 2).min(max_half_spans);
        first = build_uniform(0.0, 0.5, half_spans);
        second = build_uniform(0.5, 1.0, half_spans);
    }
    if !arc_map.breaks_s.is_empty() {
        return spline_stations(spine, arc_map, true, half_spans * 2);
    }
    first.extend_from_slice(&second[1..]);
    Ok(first)
}

/// A global grid can miss complete turns. Keep the law's maximum step,
/// but double uniformly within each knot span so the cubic wall is not
/// fitted through alternating tiny and large steps near a knot.
fn spline_stations(
    spine: &CurveDef,
    arc_map: &ArcLengthMap,
    closed: bool,
    min_spans: usize,
) -> Result<Vec<f64>, KernelError> {
    let tangent = |s| tangent_at(spine, arc_map.t_for_s(s));
    let turns = |a, b| {
        let (start, end) = (tangent(a), tangent(b));
        // The midpoint tangent also detects an S-bend with zero net turn.
        start.dot(end) < 0.30_f64.cos()
            || (start + end)
                .normalized()
                .is_none_or(|average| tangent(0.5 * (a + b)).dot(average) < 0.002_f64.cos())
    };
    // Mirror the refinement to keep both closed panels joined at half length.
    let mut breaks = vec![0., if closed { 0.5 } else { 1. }];
    for &s in &arc_map.breaks_s {
        breaks.push(if closed { s.min(1. - s) } else { s });
    }
    breaks.sort_by(f64::total_cmp);
    breaks.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
    let mut stations = vec![0.];
    for w in breaks.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut count = 1;
        loop {
            // Each wall panel uses a dense interpolation matrix.
            if stations.len() + count > 1025 {
                return Err(KernelError::unsupported(
                    Capability::Sweep,
                    "the sweep cannot resolve the spine within the section limit",
                ));
            }
            let at = |i: usize| a + (b - a) * (i as f64 / count as f64);
            if (b - a) * min_spans as f64 <= count as f64 + 1e-9
                && (0..count).all(|i| {
                    let (lo, hi) = (at(i), at(i + 1));
                    !turns(lo, hi) && (!closed || !turns(1. - hi, 1. - lo))
                })
            {
                stations.extend((1..=count).map(at));
                break;
            }
            count *= 2;
        }
    }
    if closed {
        for index in (0..stations.len() - 1).rev() {
            stations.push(1. - stations[index]);
        }
    }
    Ok(stations)
}

/// Compute rotation-minimizing frames at arbitrary curve parameters `t_params` in `[0, 1]`.
fn raw_frames_at_params(spine: &CurveDef, t_params: &[f64]) -> Result<Vec<RawFrame>, KernelError> {
    let count = t_params.len();
    let mut points = Vec::with_capacity(count);
    let mut tangents = Vec::with_capacity(count);
    for &t in t_params {
        points.push(spine.point_at(t));
        tangents.push(tangent_at(spine, t));
    }
    for pair in tangents.windows(2) {
        if pair[0].dot(pair[1]) <= 0.0 {
            return Err(KernelError::Unsupported {
                capability: Capability::Sweep,
                reason: "the spine doubles back on itself: a frame cannot be carried through a \
                         turn of a half circle between two stations"
                    .into(),
            });
        }
    }
    let mut normals = Vec::with_capacity(count);
    normals.push(seed_normal(tangents[0]));
    for index in 1..count {
        let step = Vector3::from(points[index]) - Vector3::from(points[index - 1]);
        let square = step.dot(step);
        let mut normal = normals[index - 1];
        if square > f64::MIN_POSITIVE {
            let factor = 2.0 / square;
            let across = normal - step * (factor * step.dot(normal));
            let turned = tangents[index - 1] - step * (factor * step.dot(tangents[index - 1]));
            let second = tangents[index] - turned;
            let width = second.dot(second);
            normal = if width > f64::MIN_POSITIVE {
                across - second * (2.0 / width * second.dot(across))
            } else {
                across
            };
        }
        normals.push(orthogonal(normal, tangents[index]));
    }
    Ok((0..count)
        .map(|index| RawFrame {
            point: points[index],
            tangent: tangents[index],
            normal: normals[index],
            binormal: tangents[index].cross(normals[index]),
        })
        .collect())
}

/// Build validated, adaptively sampled 3D RMF [`Station`] frames modulated by `twist_law` and
/// `scale_law` along `spine`, enforcing curvature fold-back against `max_profile_radius`.
pub(super) fn build_law_stations(
    spine: &CurveDef,
    closed: bool,
    options: &super::SweepOptions,
    max_profile_radius: f64,
) -> Result<Vec<Station>, KernelError> {
    let (twist, scale) = validate_and_compile_laws(options, closed)?;
    let arc_map = ArcLengthMap::build(spine)?;
    if !arc_map.total_length().is_finite() || arc_map.total_length() <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "the spine has no length, so there is nothing to carry the profile along",
        });
    }

    let s_params = adaptive_station_s(spine, &arc_map, closed, &twist, &scale)?;
    check_curvature_foldback(max_profile_radius, spine, &arc_map, &scale, &s_params)?;

    let t_params: Vec<f64> = s_params.iter().map(|&s| arc_map.t_for_s(s)).collect();
    let frames = raw_frames_at_params(spine, &t_params)?;
    let correction = if closed { -closing_angle(&frames) } else { 0.0 };

    let mut stations = Vec::with_capacity(frames.len());
    for (frame, &s) in frames.iter().zip(&s_params) {
        let angle = twist.eval(s) + correction * s;
        let (sin, cos) = angle.sin_cos();
        let x = frame.normal * cos + frame.binormal * sin;
        let y = frame.tangent.cross(x);
        stations.push(Station {
            centre: frame.point,
            x,
            y,
            scale: scale.eval(s),
        });
    }
    if closed && let Some(first) = stations.first().copied() {
        let last = stations.len() - 1;
        stations[last] = first;
    }
    Ok(stations)
}
