//! `Sketch3D`-driven pipe spool centerline preparation, 3D corner auto-filleting,
//! strict `min_bend_radius` verification, and validated hollow tube solid generation.

use std::f64::consts::{FRAC_PI_4, PI};

use cadio_model::{
    BendViolationEntry, Body, CurveDef, NurbsCurve, PipeSpec, Point3, Sketch3D, Tolerance,
};

use crate::loft::{SweepOptions, sweep_hollow_tube};
use crate::mass;
use crate::nurbs_ops::evaluate_curve_d2;
use crate::routing::RoutingError;
use crate::sketch3d_wire::lower_sketch3d_spine;
use crate::validate::validate;

/// 8-point Gauss-Legendre nodes and weights on `[-1, 1]` for exact adaptive spline arc length.
const GL8_NODES: [f64; 8] = [
    -0.960_289_856_497_536_3,
    -0.796_666_477_413_626_7,
    -0.525_532_409_916_329,
    -0.183_434_642_495_649_8,
    0.183_434_642_495_649_8,
    0.525_532_409_916_329,
    0.796_666_477_413_626_7,
    0.960_289_856_497_536_3,
];

const GL8_WEIGHTS: [f64; 8] = [
    0.101_228_536_290_376_26,
    0.222_381_034_453_374_48,
    0.313_706_645_877_887_3,
    0.362_683_783_378_362,
    0.362_683_783_378_362,
    0.313_706_645_877_887_3,
    0.222_381_034_453_374_48,
    0.101_228_536_290_376_26,
];

/// G1-smooth prepared 3D routing centerline with exact developed length breakdown.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedRoutingSpine {
    /// Ordered exact 3D curve segments (trimmed lines, circular auto-fillet/sketch arcs, and splines).
    pub curves: Vec<CurveDef>,
    /// Single exact composite [`CurveDef`] suitable for `sweep_hollow_tube` or `sweep_along_curve`.
    pub composite: CurveDef,
    /// Exact summed straight-run length in millimetres.
    pub straight_length_mm: f64,
    /// Exact summed circular arc bend developed length (`sum(R * theta)`) in millimetres.
    pub bend_length_mm: f64,
    /// Exact adaptive Gauss-Legendre spline arc length (`1e-9` relative) in millimetres.
    pub spline_length_mm: f64,
    /// Total centerline developed length in millimetres.
    pub total_length_mm: f64,
    /// Number of curved arc bends along the prepared centerline.
    pub bend_count: usize,
    /// Smallest radius of curvature encountered along any curved segment (`None` for purely straight runs).
    pub min_measured_bend_radius_mm: Option<f64>,
    /// Whether the centerline forms a closed loop.
    pub closed: bool,
}

/// Complete validated output of [`build_pipe_route`].
#[derive(Clone, Debug, PartialEq)]
pub struct PipeRouteResult {
    pub body: Body,
    pub spine: PreparedRoutingSpine,
    pub volume_mm3: f64,
    pub mass_kg: Option<f64>,
}

/// Cosine threshold matching `sketch3d_wire::check_g1_continuity` (`~2.5 deg` G1 smooth join).
const G1_JOIN_COS_TOL: f64 = 0.999;

/// Returns `true` when the exit tangent of `prev` aligns with the entry tangent of `next` within
/// [`G1_JOIN_COS_TOL`] (`~2.5 deg`).
fn join_is_g1(prev: &CurveDef, next: &CurveDef) -> bool {
    let (d_out, _) = crate::surface_eval::generator_derivatives(prev, 1.0);
    let (d_in, _) = crate::surface_eval::generator_derivatives(next, 0.0);
    let (Some(t_out), Some(t_in)) = (d_out.normalized(), d_in.normalized()) else {
        return false;
    };
    t_out.dot(t_in) >= G1_JOIN_COS_TOL
}

/// Check every curved segment (`Arc3D` and `Spline3D`) and every non-auto-filleted segment join
/// in a solved [`Sketch3D`] against `min_bend_radius_mm`, returning every offending violation
/// deterministically.
pub fn check_sketch3d_bend_radii(
    route_id: &str,
    sketch: &Sketch3D,
    min_bend_radius_mm: f64,
    tolerance: Tolerance,
) -> Result<Vec<BendViolationEntry>, RoutingError> {
    let spine =
        lower_sketch3d_spine(sketch, tolerance).map_err(|e| RoutingError::InvalidCenterline {
            route_id: route_id.to_owned(),
            reason: e.to_string(),
        })?;
    let mut violations = Vec::new();
    for (&seg_id, curve) in spine.entity_ids.iter().zip(&spine.curves) {
        if let Some(r_min) = min_curve_radius(curve)
            && (r_min <= 0.0 || r_min < min_bend_radius_mm - 1e-6)
        {
            violations.push(BendViolationEntry {
                route_id: route_id.to_owned(),
                segment_id: seg_id,
                measured_radius_mm: r_min,
                min_bend_radius_mm,
            });
        }
    }
    let n = spine.curves.len();
    let corner_count = if spine.closed { n } else { n.saturating_sub(1) };
    for c_idx in 0..corner_count {
        let i_prev = c_idx;
        let i_next = (c_idx + 1) % n;
        if !matches!(
            (&spine.curves[i_prev], &spine.curves[i_next]),
            (CurveDef::Line { .. }, CurveDef::Line { .. })
        ) && !join_is_g1(&spine.curves[i_prev], &spine.curves[i_next])
        {
            violations.push(BendViolationEntry {
                route_id: route_id.to_owned(),
                segment_id: spine.entity_ids[i_next],
                measured_radius_mm: 0.0,
                min_bend_radius_mm,
            });
        }
    }
    Ok(violations)
}

/// Lower a solved [`Sketch3D`] into a bend-verified, auto-filleted [`PreparedRoutingSpine`].
///
/// - Reuses [`lower_sketch3d_spine`] directly (zero duplicate 3D sketch lowering).
/// - Refuses any `Arc3D` or `Spline3D` segment whose minimum radius of curvature is strictly below
///   `min_bend_radius_mm` with [`RoutingError::BendRadiusViolation`].
/// - Automatically inserts exact tangent circular fillet arcs (`bend_radius_mm`) at sharp `Line3D`
///   corners and refuses overlapping bend tangent setbacks with [`RoutingError::OverlappingBendTangents`].
pub fn prepare_routing_spine(
    route_id: &str,
    sketch: &Sketch3D,
    min_bend_radius_mm: f64,
    bend_radius_mm: f64,
    tolerance: Tolerance,
) -> Result<PreparedRoutingSpine, RoutingError> {
    if !min_bend_radius_mm.is_finite() || min_bend_radius_mm <= 0.0 {
        return Err(RoutingError::InvalidPipeSpec {
            reason: format!("min_bend_radius_mm must be finite and > 0, got {min_bend_radius_mm}"),
        });
    }
    if !bend_radius_mm.is_finite() || bend_radius_mm <= 0.0 {
        return Err(RoutingError::InvalidPipeSpec {
            reason: format!("bend_radius_mm must be finite and > 0, got {bend_radius_mm}"),
        });
    }
    if bend_radius_mm < min_bend_radius_mm - 1e-6 {
        return Err(RoutingError::BendRadiusViolation {
            route_id: route_id.to_owned(),
            segment_id: 0,
            measured_radius_mm: bend_radius_mm,
            min_bend_radius_mm,
        });
    }

    let lowered =
        lower_sketch3d_spine(sketch, tolerance).map_err(|e| RoutingError::InvalidCenterline {
            route_id: route_id.to_owned(),
            reason: e.to_string(),
        })?;

    // 1. Strict curvature radius verification on every existing Arc3D and Spline3D.
    let mut min_measured: Option<f64> = None;
    for (&seg_id, curve) in lowered.entity_ids.iter().zip(&lowered.curves) {
        if let Some(r_min) = min_curve_radius(curve) {
            if r_min <= 0.0 || r_min < min_bend_radius_mm - 1e-6 {
                return Err(RoutingError::BendRadiusViolation {
                    route_id: route_id.to_owned(),
                    segment_id: seg_id,
                    measured_radius_mm: r_min,
                    min_bend_radius_mm,
                });
            }
            min_measured = Some(min_measured.map_or(r_min, |cur| cur.min(r_min)));
        }
    }

    // 2. Auto-fillet sharp Line3D-Line3D corners with exact tangent overlap checking.
    let n = lowered.curves.len();
    let corner_count = if lowered.closed {
        n
    } else {
        n.saturating_sub(1)
    };

    struct CornerFillet {
        index: usize,
        setback: f64,
        arc: CurveDef,
    }

    let mut corner_fillets: Vec<Option<CornerFillet>> = (0..corner_count).map(|_| None).collect();
    let mut start_setbacks = vec![0.0_f64; n];
    let mut end_setbacks = vec![0.0_f64; n];

    for c_idx in 0..corner_count {
        let i_prev = c_idx;
        let i_next = (c_idx + 1) % n;
        let (
            CurveDef::Line {
                direction: d0,
                length: l0,
                ..
            },
            CurveDef::Line {
                direction: d1,
                length: l1,
                ..
            },
        ) = (&lowered.curves[i_prev], &lowered.curves[i_next])
        else {
            if !join_is_g1(&lowered.curves[i_prev], &lowered.curves[i_next]) {
                return Err(RoutingError::BendRadiusViolation {
                    route_id: route_id.to_owned(),
                    segment_id: lowered.entity_ids[i_next],
                    measured_radius_mm: 0.0,
                    min_bend_radius_mm,
                });
            }
            continue;
        };
        let t_in = d0
            .normalized()
            .ok_or_else(|| RoutingError::InvalidCenterline {
                route_id: route_id.to_owned(),
                reason: "zero-length line segment".to_owned(),
            })?;
        let t_out = d1
            .normalized()
            .ok_or_else(|| RoutingError::InvalidCenterline {
                route_id: route_id.to_owned(),
                reason: "zero-length line segment".to_owned(),
            })?;
        let cos_theta = t_in.dot(t_out).clamp(-1.0, 1.0);
        let theta = cos_theta.acos();
        if theta <= 1e-3 {
            // Collinear continuation — no corner fillet needed.
            continue;
        }
        if theta >= PI - 1e-3 {
            return Err(RoutingError::InvalidCenterline {
                route_id: route_id.to_owned(),
                reason: format!("corner {c_idx} reverses 180 degrees and cannot be filleted"),
            });
        }
        let normal =
            t_in.cross(t_out)
                .normalized()
                .ok_or_else(|| RoutingError::InvalidCenterline {
                    route_id: route_id.to_owned(),
                    reason: "collinear corner directions".to_owned(),
                })?;
        let setback = bend_radius_mm * (0.5 * theta).tan();
        if setback > *l0 - 1e-6 {
            return Err(RoutingError::OverlappingBendTangents {
                route_id: route_id.to_owned(),
                corner_index: c_idx,
                required_leg_mm: setback,
                available_leg_mm: *l0,
            });
        }
        if setback > *l1 - 1e-6 {
            return Err(RoutingError::OverlappingBendTangents {
                route_id: route_id.to_owned(),
                corner_index: c_idx,
                required_leg_mm: setback,
                available_leg_mm: *l1,
            });
        }

        let vertex = lowered.curves[i_prev].point_at(1.0);
        let p_start = vertex + t_in * (-setback);
        let inward =
            normal
                .cross(t_in)
                .normalized()
                .ok_or_else(|| RoutingError::InvalidCenterline {
                    route_id: route_id.to_owned(),
                    reason: "degenerate bend plane normal".to_owned(),
                })?;
        let centre = p_start + inward * bend_radius_mm;
        let start_angle = CurveDef::angle_of(centre, normal, p_start);
        let arc = CurveDef::arc(centre, normal, bend_radius_mm, start_angle, theta);

        end_setbacks[i_prev] = setback;
        start_setbacks[i_next] = setback;
        corner_fillets[c_idx] = Some(CornerFillet {
            index: c_idx,
            setback,
            arc,
        });
    }

    // Verify no straight leg has overlapping start + end bend setbacks!
    for i in 0..n {
        if let CurveDef::Line { length, .. } = lowered.curves[i] {
            let req = start_setbacks[i] + end_setbacks[i];
            if req > length + 1e-6 {
                return Err(RoutingError::OverlappingBendTangents {
                    route_id: route_id.to_owned(),
                    corner_index: i,
                    required_leg_mm: req,
                    available_leg_mm: length,
                });
            }
        }
    }

    // Assemble final ordered G1-smooth curve sequence and measure exact lengths.
    let mut final_curves: Vec<CurveDef> = Vec::new();
    let mut final_lengths: Vec<f64> = Vec::new();
    let mut straight_length_mm = 0.0;
    let mut bend_length_mm = 0.0;
    let mut spline_length_mm = 0.0;
    let mut bend_count = 0usize;

    for i in 0..n {
        match &lowered.curves[i] {
            CurveDef::Line {
                origin,
                direction,
                length,
            } => {
                let rem = *length - start_setbacks[i] - end_setbacks[i];
                if rem > 1e-6 {
                    let p0 = *origin + *direction * start_setbacks[i];
                    let p1 = p0 + *direction * rem;
                    final_curves.push(CurveDef::line(p0, p1));
                    final_lengths.push(rem);
                    straight_length_mm += rem;
                }
            }
            CurveDef::Circle { radius, span, .. } => {
                let len = (radius * span.abs()).abs();
                final_curves.push(lowered.curves[i].clone());
                final_lengths.push(len);
                bend_length_mm += len;
                bend_count += 1;
            }
            CurveDef::Nurbs(nurbs) => {
                let len = exact_nurbs_arc_length(nurbs);
                final_curves.push(lowered.curves[i].clone());
                final_lengths.push(len);
                spline_length_mm += len;
            }
            other => {
                let len = sampled_curve_length(other);
                final_curves.push(other.clone());
                final_lengths.push(len);
                spline_length_mm += len;
            }
        }
        if i < corner_count
            && let Some(cf) = &corner_fillets[i]
        {
            let _ = (cf.index, cf.setback);
            if let CurveDef::Circle { radius, span, .. } = cf.arc {
                let len = (radius * span.abs()).abs();
                final_curves.push(cf.arc.clone());
                final_lengths.push(len);
                bend_length_mm += len;
                bend_count += 1;
                min_measured = Some(min_measured.map_or(radius, |cur| cur.min(radius)));
            }
        }
    }

    if final_curves.is_empty() {
        return Err(RoutingError::InvalidCenterline {
            route_id: route_id.to_owned(),
            reason: "centerline collapsed to zero segments after corner filleting".to_owned(),
        });
    }

    let composite = if final_curves.len() == 1 {
        final_curves[0].clone()
    } else {
        build_composite_nurbs_curve(&final_curves, &final_lengths)?
    };

    let total_length_mm = straight_length_mm + bend_length_mm + spline_length_mm;
    Ok(PreparedRoutingSpine {
        curves: final_curves,
        composite,
        straight_length_mm,
        bend_length_mm,
        spline_length_mm,
        total_length_mm,
        bend_count,
        min_measured_bend_radius_mm: min_measured,
        closed: lowered.closed,
    })
}

/// Build a closed, validated hollow circular pipe spool `Body` along a solved [`Sketch3D`].
pub fn build_pipe_route(
    route_id: &str,
    sketch: &Sketch3D,
    spec: &PipeSpec,
    tolerance: Tolerance,
) -> Result<PipeRouteResult, RoutingError> {
    spec.validate()
        .map_err(|reason| RoutingError::InvalidPipeSpec { reason })?;

    let bend_r = spec.effective_bend_radius_mm();
    let spine =
        prepare_routing_spine(route_id, sketch, spec.min_bend_radius_mm, bend_r, tolerance)?;

    let outer_r = 0.5 * spec.outer_diameter_mm;
    let inner_r = outer_r - spec.wall_thickness_mm;

    let body = sweep_hollow_tube(
        outer_r,
        inner_r,
        &spine.composite,
        SweepOptions::default(),
        tolerance,
    )?;
    validate(&body).map_err(|e| {
        RoutingError::Kernel(crate::error::KernelError::InvalidTopology { check: e.check() })
    })?;

    let volume_mm3 = mass::try_volume(&body)?;
    let mass_kg = spec
        .material_density_g_cm3
        .map(|rho| volume_mm3 * rho * 1e-6);

    Ok(PipeRouteResult {
        body,
        spine,
        volume_mm3,
        mass_kg,
    })
}

/// Exact minimum radius of curvature on `curve` (`None` for straight lines with infinite radius).
pub(crate) fn min_curve_radius(curve: &CurveDef) -> Option<f64> {
    match curve {
        CurveDef::Line { .. } => None,
        CurveDef::Circle { radius, .. } => Some(radius.abs()),
        CurveDef::Ellipse { major, minor, .. } => {
            // Minimum radius of curvature of an ellipse is b^2 / a (at the major vertices).
            let a = major.abs().max(minor.abs());
            let b = major.abs().min(minor.abs());
            if a > 1e-12 {
                Some((b * b) / a)
            } else {
                Some(0.0)
            }
        }
        CurveDef::Nurbs(nurbs) => min_nurbs_bend_radius(nurbs),
        CurveDef::CylinderSeam { radius, .. } => Some(radius.abs()),
    }
}

/// Compute exact minimum radius of curvature along a NURBS curve via `evaluate_curve_d2`
/// across dense per-span samples plus golden-section refinement around local curvature maxima.
fn min_nurbs_bend_radius(nurbs: &NurbsCurve) -> Option<f64> {
    let [lo, hi] = nurbs.domain();
    if hi <= lo {
        return None;
    }
    // Collect distinct knot spans.
    let mut knots: Vec<f64> = nurbs
        .knots
        .iter()
        .copied()
        .filter(|&k| k >= lo - 1e-12 && k <= hi + 1e-12)
        .collect();
    knots.sort_by(f64::total_cmp);
    knots.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);
    if knots.len() < 2 {
        knots = vec![lo, hi];
    }

    // Check one-sided G1 tangent continuity across every internal knot so degree-1 polylines and
    // multi-knot C0 NURBS splines with sharp interior kinks report zero bend radius (`Some(0.0)`).
    for j in 1..knots.len().saturating_sub(1) {
        let w_left = knots[j] - knots[j - 1];
        let w_right = knots[j + 1] - knots[j];
        if w_left <= 1e-12 || w_right <= 1e-12 {
            continue;
        }
        let eps_left = (w_left * 1e-6).min(0.25 * w_left);
        let eps_right = (w_right * 1e-6).min(0.25 * w_right);
        let d_left = evaluate_curve_d2(nurbs, knots[j] - eps_left).d1;
        let d_right = evaluate_curve_d2(nurbs, knots[j] + eps_right).d1;
        let (Some(t_left), Some(t_right)) = (d_left.normalized(), d_right.normalized()) else {
            return Some(0.0);
        };
        if t_left.dot(t_right) < G1_JOIN_COS_TOL {
            return Some(0.0);
        }
    }

    let mut max_kappa = 0.0_f64;
    const SUB: usize = 32;

    for pair in knots.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if b - a <= 1e-12 {
            continue;
        }
        let mut vals = [0.0_f64; SUB + 1];
        let mut ts = [0.0_f64; SUB + 1];
        for i in 0..=SUB {
            let t = a + (b - a) * i as f64 / SUB as f64;
            ts[i] = t;
            vals[i] = evaluate_curve_d2(nurbs, t).curvature;
            max_kappa = max_kappa.max(vals[i]);
        }
        // Refine every local peak with 24-step golden-section search.
        for i in 1..SUB {
            if vals[i] >= vals[i - 1] && vals[i] >= vals[i + 1] && vals[i] > 1e-12 {
                let peak = refine_max_curvature(nurbs, ts[i - 1], ts[i + 1]);
                max_kappa = max_kappa.max(peak);
            }
        }
    }

    if max_kappa > 1e-12 {
        Some(1.0 / max_kappa)
    } else {
        None
    }
}

fn refine_max_curvature(nurbs: &NurbsCurve, mut left: f64, mut right: f64) -> f64 {
    let inv_phi = 0.5 * (5.0_f64.sqrt() - 1.0);
    let mut c = right - inv_phi * (right - left);
    let mut d = left + inv_phi * (right - left);
    let mut fc = evaluate_curve_d2(nurbs, c).curvature;
    let mut fd = evaluate_curve_d2(nurbs, d).curvature;
    for _ in 0..24 {
        if fc < fd {
            left = c;
            c = d;
            fc = fd;
            d = left + inv_phi * (right - left);
            fd = evaluate_curve_d2(nurbs, d).curvature;
        } else {
            right = d;
            d = c;
            fd = fc;
            c = right - inv_phi * (right - left);
            fc = evaluate_curve_d2(nurbs, c).curvature;
        }
    }
    fc.max(fd)
}

/// Exact adaptive 8-point Gauss-Legendre arc length of a [`NurbsCurve`] to `1e-9` relative accuracy.
pub(crate) fn exact_nurbs_arc_length(nurbs: &NurbsCurve) -> f64 {
    let [lo, hi] = nurbs.domain();
    if hi <= lo {
        return 0.0;
    }
    let mut knots: Vec<f64> = nurbs
        .knots
        .iter()
        .copied()
        .filter(|&k| k >= lo - 1e-12 && k <= hi + 1e-12)
        .collect();
    knots.sort_by(f64::total_cmp);
    knots.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);
    if knots.len() < 2 {
        knots = vec![lo, hi];
    }

    let mut total = 0.0;
    for pair in knots.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if b > a + 1e-14 {
            let whole = gl8_speed_integral(nurbs, a, b);
            total += adaptive_gl8(nurbs, a, b, whole, 0);
        }
    }
    total
}

fn gl8_speed_integral(nurbs: &NurbsCurve, a: f64, b: f64) -> f64 {
    let mid = 0.5 * (a + b);
    let half = 0.5 * (b - a);
    let mut sum = 0.0;
    for i in 0..8 {
        let t = mid + half * GL8_NODES[i];
        sum += GL8_WEIGHTS[i] * evaluate_curve_d2(nurbs, t).d1.length();
    }
    half * sum
}

fn adaptive_gl8(nurbs: &NurbsCurve, a: f64, b: f64, whole: f64, depth: usize) -> f64 {
    let mid = 0.5 * (a + b);
    let left = gl8_speed_integral(nurbs, a, mid);
    let right = gl8_speed_integral(nurbs, mid, b);
    let split = left + right;
    if depth >= 12 || (split - whole).abs() <= 1e-10 * split.abs().max(1.0) {
        split
    } else {
        adaptive_gl8(nurbs, a, mid, left, depth + 1) + adaptive_gl8(nurbs, mid, b, right, depth + 1)
    }
}

fn sampled_curve_length(curve: &CurveDef) -> f64 {
    const N: usize = 128;
    let mut prev = curve.point_at(0.0);
    let mut total = 0.0;
    for i in 1..=N {
        let p = curve.point_at(i as f64 / N as f64);
        total += prev.distance(p);
        prev = p;
    }
    total
}

/// Assemble a single exact rational composite [`CurveDef::Nurbs`] across G1-joined segments.
#[derive(Clone)]
struct BezierSeg {
    degree: usize,
    hom: Vec<[f64; 4]>,
    length: f64,
}

impl BezierSeg {
    fn elevate_once(&self) -> Self {
        let p = self.degree;
        let mut next = Vec::with_capacity(p + 2);
        next.push(self.hom[0]);
        for i in 1..=p {
            let alpha = i as f64 / (p + 1) as f64;
            let a = self.hom[i - 1];
            let b = self.hom[i];
            next.push([
                alpha * a[0] + (1.0 - alpha) * b[0],
                alpha * a[1] + (1.0 - alpha) * b[1],
                alpha * a[2] + (1.0 - alpha) * b[2],
                alpha * a[3] + (1.0 - alpha) * b[3],
            ]);
        }
        next.push(self.hom[p]);
        Self {
            degree: p + 1,
            hom: next,
            length: self.length,
        }
    }

    fn elevate_to(&self, target: usize) -> Self {
        let mut cur = self.clone();
        while cur.degree < target {
            cur = cur.elevate_once();
        }
        cur
    }
}

struct CompositeSpan {
    control: Vec<Point3>,
    weights: Vec<f64>,
    interior_knots: Vec<f64>,
    length: f64,
}

fn bezier_to_span(seg: BezierSeg) -> CompositeSpan {
    let mut control = Vec::with_capacity(seg.hom.len());
    let mut weights = Vec::with_capacity(seg.hom.len());
    for h in seg.hom {
        let w = h[3];
        control.push(Point3::new(h[0] / w, h[1] / w, h[2] / w));
        weights.push(w);
    }
    CompositeSpan {
        control,
        weights,
        interior_knots: Vec::new(),
        length: seg.length,
    }
}

fn decompose_nurbs_to_beziers(curve: &NurbsCurve) -> Vec<BezierSeg> {
    let p = curve.degree;
    let [lo, hi] = curve.domain();
    let mut hom: Vec<[f64; 4]> = curve
        .control
        .iter()
        .zip(&curve.weights)
        .map(|(pt, &w)| [pt.x * w, pt.y * w, pt.z * w, w])
        .collect();
    let mut knots = curve.knots.clone();

    let mut distinct = Vec::new();
    for &k in &knots[p + 1..knots.len() - p - 1] {
        if k > lo + 1e-12
            && k < hi - 1e-12
            && distinct
                .last()
                .is_none_or(|&prev: &f64| (k - prev).abs() > 1e-12)
        {
            distinct.push(k);
        }
    }
    for u in distinct {
        let mult = knots.iter().filter(|&&k| (k - u).abs() <= 1e-12).count();
        for _ in mult..p {
            let k = knots
                .iter()
                .rposition(|&kv| kv <= u + 1e-12)
                .unwrap_or(p)
                .clamp(p, hom.len() - 1);
            let mut new_hom = Vec::with_capacity(hom.len() + 1);
            for i in 0..=hom.len() {
                if i <= k - p {
                    new_hom.push(hom[i]);
                } else if i > k {
                    new_hom.push(hom[i - 1]);
                } else {
                    let denom = knots[i + p] - knots[i];
                    let alpha = if denom.abs() > 1e-15 {
                        (u - knots[i]) / denom
                    } else {
                        0.0
                    };
                    let a = hom[i - 1];
                    let b = hom[i];
                    new_hom.push([
                        (1.0 - alpha) * a[0] + alpha * b[0],
                        (1.0 - alpha) * a[1] + alpha * b[1],
                        (1.0 - alpha) * a[2] + alpha * b[2],
                        (1.0 - alpha) * a[3] + alpha * b[3],
                    ]);
                }
            }
            knots.insert(k + 1, u);
            hom = new_hom;
        }
    }

    let n_pieces = (hom.len() - 1) / p;
    let mut pieces = Vec::with_capacity(n_pieces);
    for idx in 0..n_pieces {
        let slice = hom[idx * p..=idx * p + p].to_vec();
        let pts: Vec<Point3> = slice
            .iter()
            .map(|h| Point3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3]))
            .collect();
        let seg_len: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        pieces.push(BezierSeg {
            degree: p,
            hom: slice,
            length: seg_len.max(1e-9),
        });
    }
    pieces
}

fn build_composite_nurbs_curve(
    curves: &[CurveDef],
    lengths: &[f64],
) -> Result<CurveDef, RoutingError> {
    let mut target_degree = 2usize;
    for c in curves {
        if let CurveDef::Nurbs(n) = c {
            target_degree = target_degree.max(n.degree);
        }
    }

    let mut spans = Vec::new();
    for (curve, &len) in curves.iter().zip(lengths) {
        match curve {
            CurveDef::Line { .. } => {
                let p0 = curve.point_at(0.0);
                let p1 = curve.point_at(1.0);
                let seg = BezierSeg {
                    degree: 1,
                    hom: vec![[p0.x, p0.y, p0.z, 1.0], [p1.x, p1.y, p1.z, 1.0]],
                    length: len,
                };
                spans.push(bezier_to_span(seg.elevate_to(target_degree)));
            }
            CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            } => {
                let count = (span.abs() / FRAC_PI_4).ceil().max(1.0) as usize;
                let (u, v) = CurveDef::basis(*normal);
                let d_theta = *span / count as f64;
                let half = 0.5 * d_theta;
                let w1 = half.cos();
                let sec = 1.0 / w1;
                let seg_len = len / count as f64;
                for i in 0..count {
                    let a0 = start + i as f64 * d_theta;
                    let am = a0 + half;
                    let a1 = a0 + d_theta;
                    let pt = |ang: f64, r: f64| -> Point3 {
                        *centre + u * (r * ang.cos()) + v * (r * ang.sin())
                    };
                    let p0 = pt(a0, *radius);
                    let pm = pt(am, *radius * sec);
                    let p1 = pt(a1, *radius);
                    let seg = BezierSeg {
                        degree: 2,
                        hom: vec![
                            [p0.x, p0.y, p0.z, 1.0],
                            [pm.x * w1, pm.y * w1, pm.z * w1, w1],
                            [p1.x, p1.y, p1.z, 1.0],
                        ],
                        length: seg_len,
                    };
                    spans.push(bezier_to_span(seg.elevate_to(target_degree)));
                }
            }
            CurveDef::Nurbs(n) => {
                if n.degree == target_degree {
                    let [lo, hi] = n.domain();
                    let span_w = hi - lo;
                    let interior_knots: Vec<f64> = n.knots
                        [n.degree + 1..n.knots.len() - n.degree - 1]
                        .iter()
                        .map(|&k| (k - lo) / span_w)
                        .collect();
                    spans.push(CompositeSpan {
                        control: n.control.clone(),
                        weights: n.weights.clone(),
                        interior_knots,
                        length: len,
                    });
                } else {
                    let pieces = decompose_nurbs_to_beziers(n);
                    let sum_l: f64 = pieces.iter().map(|b| b.length).sum::<f64>().max(1e-12);
                    for mut b in pieces {
                        b.length = len * (b.length / sum_l);
                        spans.push(bezier_to_span(b.elevate_to(target_degree)));
                    }
                }
            }
            _ => {
                return Err(RoutingError::InvalidCenterline {
                    route_id: String::new(),
                    reason: "unsupported curve kind in routing composite spine".to_owned(),
                });
            }
        }
    }

    let total_len: f64 = spans.iter().map(|s| s.length).sum();
    if !total_len.is_finite() || total_len <= 1e-12 {
        return Err(RoutingError::InvalidCenterline {
            route_id: String::new(),
            reason: "composite routing spine has zero length".to_owned(),
        });
    }

    let mut control = Vec::new();
    let mut weights = Vec::new();
    let mut knots = vec![0.0; target_degree + 1];
    let mut acc = 0.0;

    for (idx, span) in spans.iter().enumerate() {
        let u0 = acc / total_len;
        acc += span.length;
        let u1 = if idx + 1 == spans.len() {
            1.0
        } else {
            acc / total_len
        };
        if idx == 0 {
            control.extend_from_slice(&span.control);
            weights.extend_from_slice(&span.weights);
        } else {
            control.extend_from_slice(&span.control[1..]);
            weights.extend_from_slice(&span.weights[1..]);
        }
        for &ik in &span.interior_knots {
            knots.push(u0 + ik * (u1 - u0));
        }
        if idx + 1 < spans.len() {
            for _ in 0..target_degree {
                knots.push(u1);
            }
        }
    }
    knots.extend(std::iter::repeat_n(1.0, target_degree + 1));

    let nurbs = NurbsCurve::new(target_degree, control, weights, knots).map_err(|e| {
        RoutingError::InvalidCenterline {
            route_id: String::new(),
            reason: format!("composite routing NURBS failed validation: {e}"),
        }
    })?;
    Ok(CurveDef::Nurbs(nurbs))
}
