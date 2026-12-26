//! Exact analytic radial extrema for ISO 1101 / ASME Y14.5 / GB/T 1182 circular and total runout.
//!
//! Avoids fixed-angle rim-sampling underestimation on eccentric or tilted cylindrical, conical,
//! and revolved surfaces by solving closed-form / machine-precision radial extrema directly
//! against the datum axis while respecting partial angular arcs and trimmed boundaries.

use std::f64::consts::{PI, TAU};

use cadio_model::{Body, CurveDef, Face, NurbsCurve, Point3, SurfaceDef, Vector3};

use super::validate::{PmiViolationKind, radial_distance, radial_span};
use crate::surface_eval::SurfaceEval;

const AXIS_PARALLEL_COS: f64 = 1.0 - 1e-12;
const GOLDEN_INV: f64 = 0.618_033_988_749_894_9;

#[derive(Clone, Debug)]
enum AngularDomain {
    Full,
    /// Merged counter-clockwise `(start_rad, sweep_rad)` intervals in `[0, TAU)`.
    Arcs(Vec<(f64, f64)>),
}

impl AngularDomain {
    fn contains(&self, theta: f64) -> bool {
        match self {
            Self::Full => true,
            Self::Arcs(arcs) => {
                let a = theta.rem_euclid(TAU);
                arcs.iter().any(|&(start, sweep)| {
                    let delta = (a - start).rem_euclid(TAU);
                    delta <= sweep + 1e-9 || (TAU - delta) <= 1e-9
                })
            }
        }
    }

    fn endpoints(&self) -> Vec<f64> {
        match self {
            Self::Full => Vec::new(),
            Self::Arcs(arcs) => {
                let mut out = Vec::with_capacity(arcs.len() * 2);
                for &(start, sweep) in arcs {
                    out.push(start.rem_euclid(TAU));
                    out.push((start + sweep).rem_euclid(TAU));
                }
                out
            }
        }
    }
}

/// Measure exact circular (`total == false`) or total (`total == true`) radial deviation of `face`
/// relative to reference axis `(datum_origin, datum_dir)` (assumed unit length) — used for both
/// `Runout` (datum axis) and `Cylindricity` (the feature's own axis with `total == true`).
///
/// Analytic axis-aligned cylinders and cones are solved in closed form / to machine precision.
/// Non-analytic revolved or obliquely-trimmed faces sample generator knots and knot midpoints
/// and refuse to certify `Valid` unless a certified active control-point radial upper bound
/// is `<= tolerance_mm`.
#[allow(clippy::too_many_arguments)]
pub(super) fn measure_runout(
    frame_id: &str,
    characteristic_tag: &str,
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    samples: &[Point3],
    datum_origin: Point3,
    datum_dir: Vector3,
    total: bool,
    tolerance_mm: f64,
    mm_per_unit: f64,
) -> Result<f64, (PmiViolationKind, String)> {
    if let Some((c_orig, c_dir, radius)) = unwrap_cylinder(surface) {
        return measure_cylinder_runout(
            frame_id,
            characteristic_tag,
            body,
            face,
            samples,
            c_orig,
            c_dir,
            radius,
            datum_origin,
            datum_dir,
            total,
            tolerance_mm,
            mm_per_unit,
        );
    }
    if let SurfaceDef::Cone { apex, axis, slope } = surface
        && let Some(c_dir) = axis.normalized()
    {
        return measure_cone_runout(
            frame_id,
            characteristic_tag,
            body,
            face,
            samples,
            *apex,
            c_dir,
            *slope,
            datum_origin,
            datum_dir,
            total,
            tolerance_mm,
            mm_per_unit,
        );
    }

    measure_general_revolved_runout(
        frame_id,
        characteristic_tag,
        body,
        face,
        surface,
        samples,
        datum_origin,
        datum_dir,
        total,
        tolerance_mm,
        mm_per_unit,
    )
}

fn unwrap_cylinder(surface: &SurfaceDef) -> Option<(Point3, Vector3, f64)> {
    match surface {
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => Some((*origin, axis.normalized()?, radius.abs())),
        SurfaceDef::Offset { base, distance } => {
            let (origin, axis, radius) = unwrap_cylinder(base)?;
            let eff = radius + *distance;
            (eff > 1e-12).then_some((origin, axis, eff))
        }
        _ => None,
    }
}

/// Construct an orthonormal frame `(u, v, c_dir)` aligned with the mutual perpendicular of
/// `datum_dir` and `c_dir` when tilted, plus `q = datum_dir × u`.
fn canonical_axis_frame(c_dir: Vector3, datum_dir: Vector3) -> (Vector3, Vector3, Vector3, bool) {
    if c_dir.dot(datum_dir).abs() >= AXIS_PARALLEL_COS {
        let helper = if c_dir.x.abs() < 0.9 {
            Vector3::new(1.0, 0.0, 0.0)
        } else {
            Vector3::new(0.0, 1.0, 0.0)
        };
        let u = c_dir
            .cross(helper)
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let v = c_dir.cross(u);
        (u, v, v, true)
    } else {
        let u = datum_dir
            .cross(c_dir)
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let v = c_dir.cross(u);
        let q = datum_dir.cross(u);
        (u, v, q, false)
    }
}

/// Inspect a cylindrical or conical face's loops to determine its angular domain in `(u, v)`
/// and whether its outer boundary consists purely of perpendicular circles and axial lines.
fn analyze_revolved_face_bounds(
    body: &Body,
    face: &Face,
    c_orig: Point3,
    c_dir: Vector3,
    u: Vector3,
    v: Vector3,
) -> (AngularDomain, bool) {
    let mut has_full = false;
    let mut all_aligned = true;
    let mut saw_edge = false;
    let mut raw_arcs: Vec<(f64, f64)> = Vec::new();

    let angle_of = |pt: Point3| {
        let d = pt - c_orig;
        d.dot(v).atan2(d.dot(u)).rem_euclid(TAU)
    };

    for ring in &face.loops {
        for coedge in &ring.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            saw_edge = true;
            match curve {
                CurveDef::Circle { normal, span, .. } => {
                    let perp_to_axis = normal
                        .normalized()
                        .is_some_and(|n| n.dot(c_dir).abs() >= 1.0 - 1e-6);
                    if !perp_to_axis {
                        if !ring.internal {
                            all_aligned = false;
                        }
                        continue;
                    }
                    if span.abs() >= TAU - 1e-6 {
                        has_full = true;
                    } else {
                        let a0 = angle_of(curve.point_at(0.0));
                        let am = angle_of(curve.point_at(0.5));
                        let a1 = angle_of(curve.point_at(1.0));
                        let ccw = |from: f64, to: f64| (to - from).rem_euclid(TAU);
                        let (start, sweep) = if ccw(a0, am) <= ccw(a0, a1) + 1e-9 {
                            (a0, ccw(a0, a1))
                        } else {
                            (a1, ccw(a1, a0))
                        };
                        if sweep > 1e-9 {
                            raw_arcs.push((start, sweep));
                        }
                    }
                }
                CurveDef::Line { direction, .. } => {
                    let parallel_to_axis = direction
                        .normalized()
                        .is_some_and(|d| d.dot(c_dir).abs() >= 1.0 - 1e-6);
                    if !parallel_to_axis && !ring.internal {
                        all_aligned = false;
                    }
                }
                CurveDef::Ellipse { span, .. } => {
                    if !ring.internal {
                        all_aligned = false;
                    }
                    if span.abs() >= TAU - 1e-6 {
                        has_full = true;
                    }
                }
                CurveDef::Nurbs(_) | CurveDef::CylinderSeam { .. } => {
                    if !ring.internal {
                        all_aligned = false;
                    }
                }
            }
        }
    }

    let domain = if has_full {
        AngularDomain::Full
    } else if !raw_arcs.is_empty() {
        merge_angular_arcs(&raw_arcs)
    } else {
        AngularDomain::Full
    };
    (domain, saw_edge && all_aligned)
}

fn merge_angular_arcs(raw_arcs: &[(f64, f64)]) -> AngularDomain {
    // Expand wrapping intervals onto [0, TAU] so we can merge deterministically.
    let mut intervals: Vec<(f64, f64)> = Vec::new();
    for &(start, sweep) in raw_arcs {
        let s = start.rem_euclid(TAU);
        let w = sweep.clamp(0.0, TAU);
        if s + w <= TAU + 1e-9 {
            intervals.push((s, (s + w).min(TAU)));
        } else {
            intervals.push((s, TAU));
            intervals.push((0.0, (s + w - TAU).min(TAU)));
        }
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (lo, hi) in intervals {
        if let Some(last) = merged.last_mut()
            && lo <= last.1 + 1e-7
        {
            last.1 = last.1.max(hi);
        } else {
            merged.push((lo, hi));
        }
    }
    let total_sweep: f64 = merged.iter().map(|(lo, hi)| hi - lo).sum();
    if total_sweep >= TAU - 1e-5 {
        return AngularDomain::Full;
    }
    // Re-join wrap-around seam if both 0 and TAU are covered.
    if merged.len() >= 2
        && merged[0].0 <= 1e-7
        && merged.last().is_some_and(|last| last.1 >= TAU - 1e-7)
        && let Some((tail_lo, tail_hi)) = merged.pop()
    {
        let head_hi = merged[0].1;
        merged[0] = (tail_lo, (tail_hi - tail_lo) + head_hi);
        for seg in merged.iter_mut().skip(1) {
            *seg = (seg.0, seg.1 - seg.0);
        }
        return AngularDomain::Arcs(merged);
    }
    AngularDomain::Arcs(merged.into_iter().map(|(lo, hi)| (lo, hi - lo)).collect())
}

/// Exact min and max of `r(θ) = hypot(a_x + b_x cos θ, a_y + b_y sin θ)` over `θ ∈ domain`
/// satisfying `accept(θ)`, checking closed-form circular critical angles, bisected roots of
/// `d(r^2)/dθ = 0`, arc endpoints, and caller-provided `extra_angles`.
fn trig_quad_extrema<F>(
    a_x: f64,
    b_x: f64,
    a_y: f64,
    b_y: f64,
    domain: &AngularDomain,
    extra_angles: &[f64],
    accept: F,
) -> Option<(f64, f64)>
where
    F: Fn(f64) -> bool,
{
    let eval_r = |th: f64| (a_x + b_x * th.cos()).hypot(a_y + b_y * th.sin());
    let deriv = |th: f64| {
        -2.0 * a_x * b_x * th.sin()
            + 2.0 * a_y * b_y * th.cos()
            + (b_y * b_y - b_x * b_x) * (2.0 * th).sin()
    };

    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut consider = |th: f64| {
        let a = th.rem_euclid(TAU);
        if domain.contains(a) && accept(a) {
            let r = eval_r(a);
            if r.is_finite() {
                lo = lo.min(r);
                hi = hi.max(r);
            }
        }
    };

    // Exact closed-form critical angles for circles (and strong seeds for ellipses).
    let c_cos = a_x * b_x;
    let c_sin = a_y * b_y;
    if c_cos.hypot(c_sin) > 1e-18 {
        let theta0 = c_sin.atan2(c_cos);
        consider(theta0);
        consider(theta0 + PI);
    }
    for k in 0..4 {
        consider(k as f64 * (0.5 * PI));
    }
    for th in domain.endpoints() {
        consider(th);
    }
    for &th in extra_angles {
        consider(th);
    }

    // Refine all critical points of the elliptic radial distance via sign-change bisection.
    const STEPS: usize = 64;
    let dt = TAU / STEPS as f64;
    let mut prev_t = 0.0;
    let mut prev_d = deriv(prev_t);
    consider(prev_t);
    for i in 1..=STEPS {
        let cur_t = i as f64 * dt;
        let cur_d = deriv(cur_t);
        consider(cur_t);
        if prev_d.abs() <= 1e-15 {
            consider(prev_t);
        } else if (prev_d < 0.0 && cur_d > 0.0) || (prev_d > 0.0 && cur_d < 0.0) {
            let mut l = prev_t;
            let mut r = cur_t;
            let mut dl = prev_d;
            for _ in 0..60 {
                let m = 0.5 * (l + r);
                let dm = deriv(m);
                if (dl < 0.0 && dm <= 0.0) || (dl > 0.0 && dm >= 0.0) {
                    l = m;
                    dl = dm;
                } else {
                    r = m;
                }
            }
            consider(0.5 * (l + r));
        }
        prev_t = cur_t;
        prev_d = cur_d;
    }

    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

#[allow(clippy::too_many_arguments)]
fn measure_cylinder_runout(
    frame_id: &str,
    characteristic_tag: &str,
    body: &Body,
    face: &Face,
    samples: &[Point3],
    c_orig: Point3,
    c_dir: Vector3,
    radius: f64,
    datum_origin: Point3,
    datum_dir: Vector3,
    total: bool,
    tolerance_mm: f64,
    mm_per_unit: f64,
) -> Result<f64, (PmiViolationKind, String)> {
    let (u, v, q, parallel) = canonical_axis_frame(c_dir, datum_dir);
    let (domain, aligned_caps) = analyze_revolved_face_bounds(body, face, c_orig, c_dir, u, v);

    let (s_min, s_max) = axial_span(samples, c_orig, c_dir);
    if !s_min.is_finite() || !s_max.is_finite() {
        return Ok(0.0);
    }

    if !aligned_caps {
        if !total {
            return Err((
                PmiViolationKind::UnsupportedEvaluation,
                format!(
                    "frame `{frame_id}` ({characteristic_tag}) circular runout on obliquely-trimmed \
                     cylindrical face `{}` cannot evaluate exact constant-z cross-sections",
                    face.id
                ),
            ));
        }
        let sampled =
            measure_trimmed_boundary_total_runout(body, face, samples, datum_origin, datum_dir);
        return certify_sampled_runout(
            frame_id,
            characteristic_tag,
            face,
            sampled,
            None,
            tolerance_mm,
            mm_per_unit,
            "obliquely-trimmed cylindrical face",
        );
    }

    let offset = c_orig - datum_origin;
    let e_u = offset.dot(u);

    if parallel {
        let e_v = offset.dot(v);
        return Ok(
            trig_quad_extrema(e_u, radius, e_v, radius, &domain, &[], |_| true)
                .map(|(lo, hi)| (hi - lo).max(0.0))
                .unwrap_or(0.0),
        );
    }

    let y_0 = offset.dot(q);
    let z_0 = offset.dot(datum_dir);
    let c_q = c_dir.dot(q);
    let c_d = c_dir.dot(datum_dir);
    let v_q = v.dot(q);
    let v_d = v.dot(datum_dir);

    if total {
        let mut r_min = f64::INFINITY;
        let mut r_max = f64::NEG_INFINITY;
        for s in [s_min, s_max] {
            let a_y = y_0 + s * c_q;
            let b_y = radius * v_q;
            if let Some((lo, hi)) = trig_quad_extrema(e_u, radius, a_y, b_y, &domain, &[], |_| true)
            {
                r_min = r_min.min(lo);
                r_max = r_max.max(hi);
            }
        }
        // Check interior minimum along generators where `y(s, θ) == 0` inside `[s_min, s_max]`.
        if c_q.abs() > 1e-12 {
            let mut candidates = vec![0.0, PI];
            if radius > 1e-15 && (e_u / radius).abs() <= 1.0 {
                let th = (-e_u / radius).clamp(-1.0, 1.0).acos();
                candidates.push(th);
                candidates.push(TAU - th);
            }
            candidates.extend(domain.endpoints());
            for th in candidates {
                if !domain.contains(th) {
                    continue;
                }
                let s_star = -(y_0 + radius * v_q * th.sin()) / c_q;
                if s_star >= s_min - 1e-9 && s_star <= s_max + 1e-9 {
                    let s_clamped = s_star.clamp(s_min, s_max);
                    let rx = e_u + radius * th.cos();
                    let ry = y_0 + s_clamped * c_q + radius * v_q * th.sin();
                    r_min = r_min.min(rx.hypot(ry));
                }
            }
        }
        return Ok(if r_min.is_finite() && r_max.is_finite() {
            (r_max - r_min).max(0.0)
        } else {
            0.0
        });
    }

    // Circular runout on a tilted cylinder: evaluate cross-sections perpendicular to `datum_dir`.
    if c_d.abs() > 1e-6 {
        let z_a = z_0 + (s_min * c_d).min(s_max * c_d);
        let z_b = z_0 + (s_min * c_d).max(s_max * c_d);
        let r_vd = (radius * v_d).abs();
        let z_lo = z_a - r_vd;
        let z_hi = z_b + r_vd;
        let mut z_planes = Vec::with_capacity(38);
        for i in 0..=32 {
            let frac = i as f64 / 32.0;
            z_planes.push(z_lo + (z_hi - z_lo) * frac);
        }
        z_planes.push(z_a);
        z_planes.push(z_b);
        let z_full_lo = z_a + r_vd;
        let z_full_hi = z_b - r_vd;
        if z_full_lo <= z_full_hi + 1e-9 {
            z_planes.push(z_full_lo);
            z_planes.push(z_full_hi);
        }

        let mut worst = 0.0_f64;
        let b_y = radius * (v_q - v_d * c_q / c_d);
        for z in z_planes {
            let a_y = y_0 + ((z - z_0) / c_d) * c_q;
            let mut extra = Vec::new();
            if (radius * v_d).abs() > 1e-15 {
                for s_bound in [s_min, s_max] {
                    let sin_b = (z - z_0 - s_bound * c_d) / (radius * v_d);
                    if sin_b.abs() <= 1.0 + 1e-12 {
                        let a = sin_b.clamp(-1.0, 1.0).asin();
                        extra.push(a.rem_euclid(TAU));
                        extra.push((PI - a).rem_euclid(TAU));
                    }
                }
            }
            if let Some((lo, hi)) =
                trig_quad_extrema(e_u, radius, a_y, b_y, &domain, &extra, |th| {
                    let s = (z - z_0 - radius * v_d * th.sin()) / c_d;
                    s >= s_min - 1e-9 && s <= s_max + 1e-9
                })
            {
                worst = worst.max((hi - lo).max(0.0));
            }
        }
        Ok(worst)
    } else {
        // Cylinder axis nearly perpendicular to datum axis: slices cut along generator lines.
        let r_vd = (radius * v_d).abs();
        let mut worst = 0.0_f64;
        for i in 0..=32 {
            let sin_t = -1.0 + 2.0 * (i as f64 / 32.0);
            let a = sin_t.clamp(-1.0, 1.0).asin();
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for th in [a.rem_euclid(TAU), (PI - a).rem_euclid(TAU)] {
                if !domain.contains(th) || r_vd <= 1e-15 {
                    continue;
                }
                let rx = e_u + radius * th.cos();
                let mut check_s = |s: f64| {
                    let ry = y_0 + s * c_q + radius * v_q * th.sin();
                    let r = rx.hypot(ry);
                    lo = lo.min(r);
                    hi = hi.max(r);
                };
                check_s(s_min);
                check_s(s_max);
                if c_q.abs() > 1e-12 {
                    let s_star = -(y_0 + radius * v_q * th.sin()) / c_q;
                    if s_star >= s_min && s_star <= s_max {
                        check_s(s_star);
                    }
                }
            }
            if lo.is_finite() && hi.is_finite() {
                worst = worst.max((hi - lo).max(0.0));
            }
        }
        Ok(worst)
    }
}

#[allow(clippy::too_many_arguments)]
fn measure_cone_runout(
    frame_id: &str,
    characteristic_tag: &str,
    body: &Body,
    face: &Face,
    samples: &[Point3],
    apex: Point3,
    c_dir: Vector3,
    slope: f64,
    datum_origin: Point3,
    datum_dir: Vector3,
    total: bool,
    tolerance_mm: f64,
    mm_per_unit: f64,
) -> Result<f64, (PmiViolationKind, String)> {
    let (u, v, q, parallel) = canonical_axis_frame(c_dir, datum_dir);
    let (domain, aligned_caps) = analyze_revolved_face_bounds(body, face, apex, c_dir, u, v);
    let (s_min, s_max) = axial_span(samples, apex, c_dir);
    if !s_min.is_finite() || !s_max.is_finite() {
        return Ok(0.0);
    }
    if !aligned_caps {
        if !total {
            return Err((
                PmiViolationKind::UnsupportedEvaluation,
                format!(
                    "frame `{frame_id}` ({characteristic_tag}) circular runout on obliquely-trimmed \
                     conical face `{}` cannot evaluate exact constant-z cross-sections",
                    face.id
                ),
            ));
        }
        let sampled =
            measure_trimmed_boundary_total_runout(body, face, samples, datum_origin, datum_dir);
        return certify_sampled_runout(
            frame_id,
            characteristic_tag,
            face,
            sampled,
            None,
            tolerance_mm,
            mm_per_unit,
            "obliquely-trimmed conical face",
        );
    }

    let offset = apex - datum_origin;
    let e_u = offset.dot(u);

    if parallel {
        let e_v = offset.dot(v);
        let e_len = e_u.hypot(e_v);
        let mut stations = Vec::with_capacity(20);
        for i in 0..=16 {
            stations.push(s_min + (s_max - s_min) * (i as f64 / 16.0));
        }
        if slope.abs() > 1e-12 {
            for sign in [-1.0, 1.0] {
                let s_zero = sign * e_len / slope.abs();
                if s_zero >= s_min && s_zero <= s_max {
                    stations.push(s_zero);
                }
            }
        }
        let mut global_lo = f64::INFINITY;
        let mut global_hi = f64::NEG_INFINITY;
        let mut worst_circ = 0.0_f64;
        for s in stations {
            let r_s = (slope * s).abs();
            if let Some((lo, hi)) = trig_quad_extrema(e_u, r_s, e_v, r_s, &domain, &[], |_| true) {
                global_lo = global_lo.min(lo);
                global_hi = global_hi.max(hi);
                worst_circ = worst_circ.max((hi - lo).max(0.0));
            }
        }
        return Ok(if total {
            if global_lo.is_finite() && global_hi.is_finite() {
                (global_hi - global_lo).max(0.0)
            } else {
                0.0
            }
        } else {
            worst_circ
        });
    }

    let y_0 = offset.dot(q);
    let z_0 = offset.dot(datum_dir);
    let c_q = c_dir.dot(q);
    let c_d = c_dir.dot(datum_dir);
    let v_q = v.dot(q);
    let v_d = v.dot(datum_dir);

    if total {
        let mut r_min = f64::INFINITY;
        let mut r_max = f64::NEG_INFINITY;
        for s in [s_min, s_max] {
            let r_s = slope * s;
            let a_y = y_0 + s * c_q;
            let b_y = r_s * v_q;
            if let Some((lo, hi)) = trig_quad_extrema(e_u, r_s, a_y, b_y, &domain, &[], |_| true) {
                r_min = r_min.min(lo);
                r_max = r_max.max(hi);
            }
        }
        // Refine interior generator minimum across θ.
        let min_along_gen = |th: f64| {
            let gx = slope * th.cos();
            let gy = c_q + slope * v_q * th.sin();
            let denom = gx * gx + gy * gy;
            let s_star = if denom > 1e-18 {
                (-(e_u * gx + y_0 * gy) / denom).clamp(s_min, s_max)
            } else {
                s_min
            };
            (e_u + s_star * gx).hypot(y_0 + s_star * gy)
        };
        if let Some((lo_int, _)) = refine_periodic_extrema(&domain, min_along_gen) {
            r_min = r_min.min(lo_int);
        }
        return Ok(if r_min.is_finite() && r_max.is_finite() {
            (r_max - r_min).max(0.0)
        } else {
            0.0
        });
    }

    // Tilted cone circular runout: slice at planes perpendicular to `datum_dir`.
    let (z_lo, z_hi) = axial_span(samples, datum_origin, datum_dir);
    let mut worst = 0.0_f64;
    for i in 0..=32 {
        let z = z_lo + (z_hi - z_lo) * (i as f64 / 32.0);
        let eval_slice = |th: f64| -> Option<f64> {
            let denom = c_d + slope * v_d * th.sin();
            if denom.abs() <= 1e-12 {
                return None;
            }
            let s = (z - z_0) / denom;
            if s < s_min - 1e-9 || s > s_max + 1e-9 {
                return None;
            }
            let rx = e_u + slope * s * th.cos();
            let ry = y_0 + s * (c_q + slope * v_q * th.sin());
            Some(rx.hypot(ry))
        };
        if let Some((lo, hi)) = refine_optional_periodic_extrema(&domain, eval_slice) {
            worst = worst.max((hi - lo).max(0.0));
        }
    }
    Ok(worst)
}

#[allow(clippy::too_many_arguments)]
fn measure_general_revolved_runout(
    frame_id: &str,
    characteristic_tag: &str,
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    samples: &[Point3],
    datum_origin: Point3,
    datum_dir: Vector3,
    total: bool,
    tolerance_mm: f64,
    mm_per_unit: f64,
) -> Result<f64, (PmiViolationKind, String)> {
    // For `Torus` and `Revolution`, `u` is the angle of revolution around the surface's axis.
    let (v0, v1) = if let Some(fd) = face.domain {
        (fd.v0.min(fd.v1), fd.v0.max(fd.v1))
    } else if matches!(surface, SurfaceDef::Torus { .. }) {
        (0.0, TAU)
    } else {
        (0.0, 1.0)
    };
    let (u0, u1) = if let Some(fd) = face.domain {
        (fd.u0.min(fd.u1), fd.u0.max(fd.u1))
    } else {
        (0.0, TAU)
    };
    let domain = if (u1 - u0).abs() >= TAU - 1e-6 {
        AngularDomain::Full
    } else {
        AngularDomain::Arcs(vec![(u0.rem_euclid(TAU), (u1 - u0).abs())])
    };

    if !total {
        if let Some(res) = measure_parallel_monotone_revolution_circular_runout(
            frame_id,
            characteristic_tag,
            face,
            surface,
            v0,
            v1,
            &domain,
            datum_origin,
            datum_dir,
            tolerance_mm,
            mm_per_unit,
        ) {
            return res;
        }
        return Err((
            PmiViolationKind::UnsupportedEvaluation,
            format!(
                "frame `{frame_id}` ({characteristic_tag}) circular runout on non-coaxial or \
                 general revolved face `{}` requires exact constant-z cross-section slicing; \
                 refusing coarse z-bucketing",
                face.id
            ),
        ));
    }

    let base_span =
        measure_trimmed_boundary_total_runout(body, face, samples, datum_origin, datum_dir);
    if !matches!(
        surface,
        SurfaceDef::Torus { .. } | SurfaceDef::Revolution { .. }
    ) {
        return certify_sampled_runout(
            frame_id,
            characteristic_tag,
            face,
            base_span,
            None,
            tolerance_mm,
            mm_per_unit,
            "non-analytic revolved/offset surface",
        );
    }

    let v_stations = build_generator_v_stations(surface, v0, v1);

    let mut global_lo = f64::INFINITY;
    let mut global_hi = f64::NEG_INFINITY;

    for &v in &v_stations {
        if let Some((lo, hi)) = refine_periodic_extrema(&domain, |u| {
            radial_distance(surface.eval(u, v).point, datum_origin, datum_dir)
        }) {
            global_lo = global_lo.min(lo);
            global_hi = global_hi.max(hi);
        }
    }
    let surf_span = if global_lo.is_finite() && global_hi.is_finite() {
        (global_hi - global_lo).max(0.0)
    } else {
        0.0
    };
    let sampled = base_span.max(surf_span);

    let certified_upper =
        revolution_certified_radial_upper_bound(surface, v0, v1, datum_origin, datum_dir);
    let kind_label = match surface {
        SurfaceDef::Revolution { .. } => "revolved surface",
        SurfaceDef::Torus { .. } => "toroidal surface",
        _ => "non-analytic surface",
    };
    certify_sampled_runout(
        frame_id,
        characteristic_tag,
        face,
        sampled,
        certified_upper,
        tolerance_mm,
        mm_per_unit,
        kind_label,
    )
}

/// Exact circular runout for a `SurfaceDef::Revolution` whose revolution axis is parallel to
/// `datum_dir` and whose active generator control points have monotone axial `z` (total
/// positivity guarantees every perpendicular cross-section plane `z` cuts the face in a single
/// exact circle of radius `R(v)` centered on the revolution axis, with zero nominal taper leakage).
#[allow(clippy::too_many_arguments)]
fn measure_parallel_monotone_revolution_circular_runout(
    frame_id: &str,
    characteristic_tag: &str,
    face: &Face,
    surface: &SurfaceDef,
    v0: f64,
    v1: f64,
    domain: &AngularDomain,
    datum_origin: Point3,
    datum_dir: Vector3,
    tolerance_mm: f64,
    mm_per_unit: f64,
) -> Option<Result<f64, (PmiViolationKind, String)>> {
    let SurfaceDef::Revolution {
        axis_origin,
        axis_dir,
        generator,
    } = surface
    else {
        return None;
    };
    let c_dir = axis_dir.normalized()?;
    if c_dir.dot(datum_dir).abs() < AXIS_PARALLEL_COS {
        return None;
    }

    let active_pts: Vec<Point3> = match generator.as_ref() {
        CurveDef::Nurbs(curve) => active_nurbs_curve_control_points(curve, v0, v1),
        CurveDef::Line { .. } => vec![generator.point_at(v0), generator.point_at(v1)],
        _ => return None,
    };
    if active_pts.len() < 2 {
        return None;
    }

    let zs: Vec<f64> = active_pts
        .iter()
        .map(|&pt| (pt - datum_origin).dot(datum_dir))
        .collect();
    let z_span = zs.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        - zs.iter().copied().fold(f64::INFINITY, f64::min);
    if z_span <= 1e-9 {
        return None;
    }
    let non_decreasing = zs.windows(2).all(|w| w[1] >= w[0] - 1e-12);
    let non_increasing = zs.windows(2).all(|w| w[1] <= w[0] + 1e-12);
    if !non_decreasing && !non_increasing {
        return None;
    }

    let (u, v_vec, _, _) = canonical_axis_frame(c_dir, datum_dir);
    let offset = *axis_origin - datum_origin;
    let e_u = offset.dot(u);
    let e_v = offset.dot(v_vec);
    let e = e_u.hypot(e_v);

    // Coaxial axially-monotone revolution: every perpendicular cross-section is an exact circle
    // centered on the datum axis -> identically 0.0 circular runout regardless of axial taper.
    if e <= 1e-12 {
        return Some(Ok(0.0));
    }

    let r_hi_gen = active_pts
        .iter()
        .map(|&pt| radial_distance(pt, *axis_origin, c_dir))
        .fold(0.0_f64, f64::max);
    let certified_upper = 2.0 * r_hi_gen.min(e);

    let v_stations = build_generator_v_stations(surface, v0, v1);
    let mut worst_circ = 0.0_f64;
    for &v in &v_stations {
        let r_v = radial_distance(generator.point_at(v), *axis_origin, c_dir);
        if let Some((lo, hi)) = trig_quad_extrema(e_u, r_v, e_v, r_v, domain, &[], |_| true) {
            worst_circ = worst_circ.max((hi - lo).max(0.0));
        }
    }
    Some(certify_sampled_runout(
        frame_id,
        characteristic_tag,
        face,
        worst_circ,
        Some(certified_upper),
        tolerance_mm,
        mm_per_unit,
        "revolved surface",
    ))
}

#[allow(clippy::too_many_arguments)]
fn certify_sampled_runout(
    frame_id: &str,
    characteristic_tag: &str,
    face: &Face,
    sampled: f64,
    certified_upper: Option<f64>,
    tolerance_mm: f64,
    mm_per_unit: f64,
    surface_desc: &str,
) -> Result<f64, (PmiViolationKind, String)> {
    if sampled * mm_per_unit > tolerance_mm + 1e-9 {
        return Ok(sampled);
    }
    if let Some(upper) = certified_upper
        && upper * mm_per_unit <= tolerance_mm + 1e-9
    {
        return Ok(sampled);
    }
    let detail = match certified_upper {
        Some(upper) => format!(
            "certified control-polygon radial upper bound {:.6} mm exceeds tolerance {:.6} mm",
            upper * mm_per_unit,
            tolerance_mm
        ),
        None => "no closed-form/convex-hull radial upper bound is available".to_owned(),
    };
    Err((
        PmiViolationKind::UnsupportedEvaluation,
        format!(
            "frame `{frame_id}` ({characteristic_tag}) on {surface_desc} face `{}` sampled {:.6} mm within \
             tol {:.6} mm, but {detail}; refusing to certify from fixed samples",
            face.id,
            sampled * mm_per_unit,
            tolerance_mm
        ),
    ))
}

/// Build deterministic generator `v` sample stations covering uniform grid points plus every
/// active NURBS generator knot breakpoint and knot-span midpoint inside `[v0, v1]`.
fn build_generator_v_stations(surface: &SurfaceDef, v0: f64, v1: f64) -> Vec<f64> {
    let mut stations = Vec::with_capacity(32);
    for iv in 0..=16 {
        stations.push(v0 + (v1 - v0) * (iv as f64 / 16.0));
    }
    if let SurfaceDef::Revolution { generator, .. } = surface
        && let CurveDef::Nurbs(curve) = generator.as_ref()
    {
        let [k_dom0, k_dom1] = curve.domain();
        let k_span = k_dom1 - k_dom0;
        if k_span > 1e-12 {
            let k_v0 = k_dom0 + k_span * v0;
            let k_v1 = k_dom0 + k_span * v1;
            for &k in &curve.knots {
                if k >= k_v0 - 1e-12 && k <= k_v1 + 1e-12 {
                    stations.push(((k - k_dom0) / k_span).clamp(v0, v1));
                }
            }
            for pair in curve.knots.windows(2) {
                if pair[1] > pair[0] + 1e-12 {
                    let lo = pair[0].max(k_v0);
                    let hi = pair[1].min(k_v1);
                    if hi > lo + 1e-12 {
                        let mid = 0.5 * (lo + hi);
                        stations.push(((mid - k_dom0) / k_span).clamp(v0, v1));
                    }
                }
            }
        }
    }
    stations.sort_by(f64::total_cmp);
    stations.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);
    stations
}

/// Certified radial runout upper bound for a `SurfaceDef::Revolution` whose axis is parallel
/// to `datum_dir`, derived via B-spline convexity (upper radius) and linear meridian projection
/// (lower radius) over active generator control points on `[v0, v1]`.
fn revolution_certified_radial_upper_bound(
    surface: &SurfaceDef,
    v0: f64,
    v1: f64,
    datum_origin: Point3,
    datum_dir: Vector3,
) -> Option<f64> {
    let SurfaceDef::Revolution {
        axis_origin,
        axis_dir,
        generator,
    } = surface
    else {
        return None;
    };
    let c_dir = axis_dir.normalized()?;
    if c_dir.dot(datum_dir).abs() < AXIS_PARALLEL_COS {
        return None;
    }
    let e = radial_distance(*axis_origin, datum_origin, datum_dir);

    let active_pts: Vec<Point3> = match generator.as_ref() {
        CurveDef::Nurbs(curve) => active_nurbs_curve_control_points(curve, v0, v1),
        CurveDef::Line { .. } => vec![generator.point_at(v0), generator.point_at(v1)],
        _ => return None,
    };
    if active_pts.is_empty() {
        return None;
    }

    let mut r_hi_gen = 0.0_f64;
    let mut sum_rad = Vector3::ZERO;
    for &pt in &active_pts {
        let delta = pt - *axis_origin;
        let rad = delta - c_dir * delta.dot(c_dir);
        r_hi_gen = r_hi_gen.max(rad.length());
        sum_rad = sum_rad + rad;
    }
    let r_lo_gen = if let Some(u_rad) = sum_rad.normalized() {
        active_pts
            .iter()
            .map(|&pt| (pt - *axis_origin).dot(u_rad))
            .fold(f64::INFINITY, f64::min)
            .max(0.0)
    } else {
        0.0
    };
    let r_max = r_hi_gen + e;
    let r_min = (r_lo_gen - e).max(0.0);
    Some((r_max - r_min).max(0.0))
}

fn active_nurbs_curve_control_points(curve: &NurbsCurve, v0: f64, v1: f64) -> Vec<Point3> {
    let [k_dom0, k_dom1] = curve.domain();
    let k_span = k_dom1 - k_dom0;
    let k_v0 = k_dom0 + k_span * v0;
    let k_v1 = k_dom0 + k_span * v1;
    let eps = if k_v1 > k_v0 + 1e-12 {
        ((k_v1 - k_v0) * 1e-9).min(1e-9)
    } else {
        -1e-12
    };
    let mut out = Vec::new();
    for (i, &pt) in curve.control.iter().enumerate() {
        let Some(&k_lo) = curve.knots.get(i) else {
            continue;
        };
        let Some(&k_hi) = curve.knots.get(i + curve.degree + 1) else {
            continue;
        };
        let active = if k_v1 > k_v0 + 1e-12 {
            k_lo < k_v1 - eps && k_hi > k_v0 + eps
        } else {
            k_lo <= k_v1 + 1e-12 && k_hi >= k_v0 - 1e-12
        };
        if active {
            out.push(pt);
        }
    }
    out
}

/// Refine total radial extrema along every boundary edge curve of a trimmed face (64-step scan +
/// golden-section refinement to `1e-12`).
fn measure_trimmed_boundary_total_runout(
    body: &Body,
    face: &Face,
    samples: &[Point3],
    datum_origin: Point3,
    datum_dir: Vector3,
) -> f64 {
    let mut dense = samples.to_vec();
    let mut global_lo = f64::INFINITY;
    let mut global_hi = f64::NEG_INFINITY;
    for p in samples {
        let r = radial_distance(*p, datum_origin, datum_dir);
        global_lo = global_lo.min(r);
        global_hi = global_hi.max(r);
    }

    for ring in &face.loops {
        for coedge in &ring.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let f = |t: f64| radial_distance(curve.point_at(t), datum_origin, datum_dir);
            const STEPS: usize = 64;
            let mut vals = [0.0_f64; STEPS + 1];
            for (i, slot) in vals.iter_mut().enumerate() {
                let t = i as f64 / STEPS as f64;
                let pt = curve.point_at(t);
                dense.push(pt);
                let r = radial_distance(pt, datum_origin, datum_dir);
                *slot = r;
                global_lo = global_lo.min(r);
                global_hi = global_hi.max(r);
            }
            for i in 1..STEPS {
                let t_lo = (i - 1) as f64 / STEPS as f64;
                let t_hi = (i + 1) as f64 / STEPS as f64;
                if vals[i] <= vals[i - 1] && vals[i] <= vals[i + 1] {
                    let t_star = golden_section_opt(t_lo, t_hi, false, f);
                    let pt = curve.point_at(t_star);
                    dense.push(pt);
                    global_lo = global_lo.min(radial_distance(pt, datum_origin, datum_dir));
                }
                if vals[i] >= vals[i - 1] && vals[i] >= vals[i + 1] {
                    let t_star = golden_section_opt(t_lo, t_hi, true, f);
                    let pt = curve.point_at(t_star);
                    dense.push(pt);
                    global_hi = global_hi.max(radial_distance(pt, datum_origin, datum_dir));
                }
            }
        }
    }

    if global_lo.is_finite() && global_hi.is_finite() {
        (global_hi - global_lo).max(radial_span(&dense, datum_origin, datum_dir))
    } else {
        0.0
    }
}

fn axial_span(points: &[Point3], origin: Point3, unit_axis: Vector3) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for p in points {
        let s = (*p - origin).dot(unit_axis);
        lo = lo.min(s);
        hi = hi.max(s);
    }
    (lo, hi)
}

fn golden_section_opt<F>(mut a: f64, mut b: f64, maximize: bool, f: F) -> f64
where
    F: Fn(f64) -> f64,
{
    let mut c = b - GOLDEN_INV * (b - a);
    let mut d = a + GOLDEN_INV * (b - a);
    let mut fc = f(c);
    let mut fd = f(d);
    for _ in 0..48 {
        let pick_left = if maximize { fc > fd } else { fc < fd };
        if pick_left {
            b = d;
            d = c;
            fd = fc;
            c = b - GOLDEN_INV * (b - a);
            fc = f(c);
        } else {
            a = c;
            c = d;
            fc = fd;
            d = a + GOLDEN_INV * (b - a);
            fd = f(d);
        }
    }
    0.5 * (a + b)
}

fn refine_periodic_extrema<F>(domain: &AngularDomain, f: F) -> Option<(f64, f64)>
where
    F: Fn(f64) -> f64,
{
    const STEPS: usize = 64;
    let dt = TAU / STEPS as f64;
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut grid = [0.0_f64; STEPS + 1];
    let mut valid = [false; STEPS + 1];

    for i in 0..=STEPS {
        let th = i as f64 * dt;
        if domain.contains(th) {
            let v = f(th);
            if v.is_finite() {
                grid[i] = v;
                valid[i] = true;
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    for th in domain.endpoints() {
        let v = f(th);
        if v.is_finite() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    for i in 1..STEPS {
        if !(valid[i - 1] && valid[i] && valid[i + 1]) {
            continue;
        }
        let a = (i - 1) as f64 * dt;
        let b = (i + 1) as f64 * dt;
        if grid[i] <= grid[i - 1] && grid[i] <= grid[i + 1] {
            let th = golden_section_opt(a, b, false, &f);
            if domain.contains(th) {
                lo = lo.min(f(th));
            }
        }
        if grid[i] >= grid[i - 1] && grid[i] >= grid[i + 1] {
            let th = golden_section_opt(a, b, true, &f);
            if domain.contains(th) {
                hi = hi.max(f(th));
            }
        }
    }
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

fn refine_optional_periodic_extrema<F>(domain: &AngularDomain, f: F) -> Option<(f64, f64)>
where
    F: Fn(f64) -> Option<f64>,
{
    const STEPS: usize = 64;
    let dt = TAU / STEPS as f64;
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut grid = [None; STEPS + 1];

    for (i, slot) in grid.iter_mut().enumerate() {
        let th = i as f64 * dt;
        if domain.contains(th)
            && let Some(v) = f(th)
            && v.is_finite()
        {
            *slot = Some(v);
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    for th in domain.endpoints() {
        if let Some(v) = f(th)
            && v.is_finite()
        {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    for i in 1..STEPS {
        let (Some(v_prev), Some(v_cur), Some(v_next)) = (grid[i - 1], grid[i], grid[i + 1]) else {
            continue;
        };
        let a = (i - 1) as f64 * dt;
        let b = (i + 1) as f64 * dt;
        if v_cur <= v_prev && v_cur <= v_next {
            let th = golden_section_opt(a, b, false, |t| f(t).unwrap_or(f64::INFINITY));
            if domain.contains(th)
                && let Some(v) = f(th)
            {
                lo = lo.min(v);
            }
        }
        if v_cur >= v_prev && v_cur >= v_next {
            let th = golden_section_opt(a, b, true, |t| f(t).unwrap_or(f64::NEG_INFINITY));
            if domain.contains(th)
                && let Some(v) = f(th)
            {
                hi = hi.max(v);
            }
        }
    }
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}
