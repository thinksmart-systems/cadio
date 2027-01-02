//! Torus surface area and volume boundary integrals.

use super::*;

/// Whether a face's parameter box is the whole of a doubly periodic surface.
pub(super) fn whole_torus(domain: cadio_model::Domain) -> bool {
    let whole = |low: f64, high: f64| (high - low - std::f64::consts::TAU).abs() <= 1e-9;
    whole(domain.u0, domain.u1) && whole(domain.v0, domain.v1)
}

/// Exact `[v_min, v_max]` and `(v_start, v_end)` in the pcurve's continuous parameter chart
/// for an analytic `Line2`, `Circle2`, or `Ellipse2` trim, including all interior stationary
/// points (`dv/dtheta = 0`) so cusp crossings between fixed samples are never missed.
fn analytic_pcurve_v_bounds(
    pc: &cadio_model::PCurve,
    forward: bool,
) -> Option<(f64, f64, f64, f64)> {
    use cadio_model::PCurve;
    let tau = std::f64::consts::TAU;
    let pi = std::f64::consts::PI;
    match *pc {
        PCurve::Line2 { from, to } => {
            if !from.y.is_finite() || !to.y.is_finite() {
                return None;
            }
            let (v_start, v_end) = if forward {
                (from.y, to.y)
            } else {
                (to.y, from.y)
            };
            Some((v_start.min(v_end), v_start.max(v_end), v_start, v_end))
        }
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => {
            if !centre.y.is_finite()
                || !radius.is_finite()
                || !start.is_finite()
                || !span.is_finite()
            {
                return None;
            }
            let end = start + span;
            let eval_v = |theta: f64| centre.y + radius * theta.sin();
            let (v_start, v_end) = if forward {
                (eval_v(start), eval_v(end))
            } else {
                (eval_v(end), eval_v(start))
            };
            let (lo, hi) = (start.min(end), start.max(end));
            if hi - lo >= tau {
                let amp = radius.abs();
                return Some((centre.y - amp, centre.y + amp, v_start, v_end));
            }
            let mut v_min = v_start.min(v_end);
            let mut v_max = v_start.max(v_end);
            // Stationary points of `sin(theta)` occur at `theta = pi/2 + k * pi`.
            let k_start = (lo / pi - 0.5).ceil() as i64;
            let k_end = (hi / pi - 0.5).floor() as i64;
            for k in k_start..=k_end {
                let v = eval_v((k as f64 + 0.5) * pi);
                v_min = v_min.min(v);
                v_max = v_max.max(v);
            }
            Some((v_min, v_max, v_start, v_end))
        }
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            if !centre.y.is_finite()
                || !x_axis.x.is_finite()
                || !x_axis.y.is_finite()
                || !major.is_finite()
                || !minor.is_finite()
                || !start.is_finite()
                || !span.is_finite()
            {
                return None;
            }
            // `PCurve::Ellipse2` defines `y_axis = (-x_axis.y, x_axis.x)`, so
            // `v(theta) = centre.y + (x_axis.y * major) cos(theta) + (x_axis.x * minor) sin(theta)`.
            let a = x_axis.y * major;
            let b = x_axis.x * minor;
            let end = start + span;
            let eval_v = |theta: f64| centre.y + a * theta.cos() + b * theta.sin();
            let (v_start, v_end) = if forward {
                (eval_v(start), eval_v(end))
            } else {
                (eval_v(end), eval_v(start))
            };
            let (lo, hi) = (start.min(end), start.max(end));
            if hi - lo >= tau {
                let amp = a.hypot(b);
                return Some((centre.y - amp, centre.y + amp, v_start, v_end));
            }
            let mut v_min = v_start.min(v_end);
            let mut v_max = v_start.max(v_end);
            if a != 0.0 || b != 0.0 {
                // `dv/dtheta = -a sin(theta) + b cos(theta) = 0` at `theta = atan2(b, a) + k * pi`.
                let base = b.atan2(a);
                let k_start = ((lo - base) / pi).ceil() as i64;
                let k_end = ((hi - base) / pi).floor() as i64;
                for k in k_start..=k_end {
                    let v = eval_v(base + (k as f64) * pi);
                    v_min = v_min.min(v);
                    v_max = v_max.max(v);
                }
            }
            Some((v_min, v_max, v_start, v_end))
        }
        PCurve::Nurbs2(_) => None,
    }
}

/// Minimum axial radius `R + r cos(v)` reached on a closed parameter interval `[v_min, v_max]`.
fn min_outer_radius_on_interval(
    major_radius: f64,
    minor_radius: f64,
    v_min: f64,
    v_max: f64,
) -> f64 {
    let tau = std::f64::consts::TAU;
    let pi = std::f64::consts::PI;
    if !v_min.is_finite() || !v_max.is_finite() || v_max - v_min >= tau - 1e-6 {
        return major_radius - minor_radius;
    }
    let mut min_r =
        (major_radius + minor_radius * v_min.cos()).min(major_radius + minor_radius * v_max.cos());
    let first_k = ((v_min / pi - 1.0) * 0.5).ceil();
    let v_odd = (2.0 * first_k + 1.0) * pi;
    if v_odd > v_min && v_odd < v_max {
        min_r = min_r.min(major_radius - minor_radius);
    }
    min_r
}

/// Whether a trimmed face on a spindle torus (`major_radius < minor_radius`) stays strictly on the
/// non-self-intersecting outer lobe (`R + r cos(v) > 0`), away from the cusp/inner lemon.
pub(super) fn spindle_stays_on_outer_lobe(
    body: &Body,
    face: &Face,
    centre: Point3,
    axis: Vector3,
    major_radius: f64,
    minor_radius: f64,
) -> bool {
    let Some(unit_axis) = axis.normalized() else {
        return false;
    };
    if face.loops.is_empty() || face.is_pure_seam_loop() || face.loops.iter().all(|l| l.internal) {
        return false;
    }
    let margin = (minor_radius * 1e-7).max(1e-9);
    let tau = std::f64::consts::TAU;
    let is_lemon = major_radius <= 0.0 && major_radius + minor_radius > margin;
    let outer_lobe_tol = if is_lemon {
        (body.tolerance.linear() * 100.0)
            .max(face.tolerance.linear() * 4.0)
            .max(1e-3)
            .min(minor_radius * 1e-2)
    } else {
        (body.tolerance.linear() * 10.0)
            .max(face.tolerance.linear() * 2.0)
            .max(1e-5)
            .min(minor_radius * 1e-3)
    };
    let min_allowed = if is_lemon { -outer_lobe_tol } else { margin };
    if let Some(d) = face.domain
        && d.v1 > d.v0
        && d.v1 - d.v0 < tau - 1e-6
        && min_outer_radius_on_interval(major_radius, minor_radius, d.v0, d.v1) <= min_allowed
    {
        return false;
    }
    let surface = SurfaceDef::Torus {
        centre,
        axis: unit_axis,
        major_radius,
        minor_radius,
    };
    let domain = crate::tessellate::stated_domain(&surface, face);
    if torus_is_box_patch(body, face, domain) {
        return domain.v1 > domain.v0
            && min_outer_radius_on_interval(major_radius, minor_radius, domain.v0, domain.v1)
                > min_allowed;
    }

    let unwrap = |raw: f64, prev: Option<f64>| -> f64 {
        let Some(p) = prev else {
            return raw;
        };
        raw - ((raw - p) / tau).round() * tau
    };
    // On a spindle torus (`0 < R < r`), the inner lobe has `radius = δ` with
    // `r - hypot(radius - R, h) >= 2 R δ / r`. Requiring `radius > outer_lobe_tol * r / (2 R)`
    // leaves zero gap near the cusp where an inner-lobe sample could masquerade as outer-lobe.
    // On a lemon torus (`-r < R <= 0`), the outer lobe touches the axis cleanly at its apex poles
    // without an inner self-intersecting lobe, so `radius == 0` at a pole is regular.
    let min_radius = if is_lemon {
        -1.0
    } else {
        (outer_lobe_tol * minor_radius / (2.0 * major_radius)).max(margin)
    };
    let chart_anchor = face
        .domain
        .filter(|d| d.v1 > d.v0 && d.v1 - d.v0 < tau)
        .map_or(0.0, |d| 0.5 * (d.v0 + d.v1));
    let mut saw_sample = false;
    let mut face_v_min = f64::INFINITY;
    let mut face_v_max = f64::NEG_INFINITY;

    for loop_ in &face.loops {
        if loop_.coedges.is_empty() {
            return false;
        }
        let mut prev_v = Some(chart_anchor);
        let mut v_min = f64::INFINITY;
        let mut v_max = f64::NEG_INFINITY;

        for coedge in &loop_.coedges {
            use cadio_model::PCurve;
            if let Some(
                pc @ (PCurve::Line2 { .. } | PCurve::Circle2 { .. } | PCurve::Ellipse2 { .. }),
            ) = &coedge.pcurve
            {
                let forward = coedge.sense == Sense::Forward;
                let Some((raw_min, raw_max, raw_start, raw_end)) =
                    analytic_pcurve_v_bounds(pc, forward)
                else {
                    return false;
                };
                let shifted_start = unwrap(raw_start, prev_v);
                let shift = shifted_start - raw_start;
                let seg_min = raw_min + shift;
                let seg_max = raw_max + shift;
                prev_v = Some(raw_end + shift);
                v_min = v_min.min(seg_min);
                v_max = v_max.max(seg_max);
                face_v_min = face_v_min.min(seg_min);
                face_v_max = face_v_max.max(seg_max);
                saw_sample = true;
                continue;
            }
            let Some(edge) = body.edge(coedge.edge) else {
                return false;
            };
            let Some(curve) = body.curve(edge.curve) else {
                return false;
            };
            let forward =
                (coedge.sense == Sense::Forward) == (body.edge_curve_sense(edge) == Sense::Forward);
            let samples = 64usize;
            for step in 0..=samples {
                let frac = step as f64 / samples as f64;
                let t = if forward { frac } else { 1.0 - frac };
                let p = curve.point_at(t);
                let offset = p - centre;
                let height = offset.dot(unit_axis);
                let across = offset - unit_axis * height;
                let radius = across.length();
                if !radius.is_finite() || radius <= min_radius {
                    return false;
                }
                // On the outer lobe (`R + r cos v > 0`), `(radius - R)^2 + h^2 == r^2`;
                // on the inner lobe (`R + r cos v < 0`), `(radius - R)^2 + h^2 < r^2`.
                let tube_dist = (radius - major_radius).hypot(height);
                if (tube_dist - minor_radius).abs() > outer_lobe_tol {
                    return false;
                }
                let raw_v = height.atan2(radius - major_radius);
                let v = unwrap(raw_v, prev_v);
                prev_v = Some(v);
                v_min = v_min.min(v);
                v_max = v_max.max(v);
                face_v_min = face_v_min.min(v);
                face_v_max = face_v_max.max(v);
                saw_sample = true;
            }
        }
        if !v_min.is_finite()
            || !v_max.is_finite()
            || min_outer_radius_on_interval(major_radius, minor_radius, v_min, v_max) <= min_allowed
        {
            return false;
        }
    }
    saw_sample
        && face_v_min.is_finite()
        && face_v_max.is_finite()
        && min_outer_radius_on_interval(major_radius, minor_radius, face_v_min, face_v_max)
            > min_allowed
}

/// Sixteen-point Gauss-Legendre nodes and weights on `[-1, 1]`.
pub(super) const GAUSS16: [(f64, f64); 16] = [
    (-0.989_400_934_991_649_9, 0.027_152_459_411_754_058),
    (-0.944_575_023_073_232_6, 0.062_253_523_938_647_776),
    (-0.865_631_202_387_831_8, 0.095_158_511_682_492_9),
    (-0.755_404_408_355_003, 0.124_628_971_255_533_95),
    (-0.617_876_244_402_643_8, 0.149_595_988_816_576_82),
    (-0.458_016_777_657_227_37, 0.169_156_519_395_002_56),
    (-0.281_603_550_779_258_9, 0.182_603_415_044_923_6),
    (-0.095_012_509_837_637_44, 0.189_450_610_455_068_47),
    (0.095_012_509_837_637_44, 0.189_450_610_455_068_47),
    (0.281_603_550_779_258_9, 0.182_603_415_044_923_6),
    (0.458_016_777_657_227_37, 0.169_156_519_395_002_56),
    (0.617_876_244_402_643_8, 0.149_595_988_816_576_82),
    (0.755_404_408_355_003, 0.124_628_971_255_533_95),
    (0.865_631_202_387_831_8, 0.095_158_511_682_492_9),
    (0.944_575_023_073_232_6, 0.062_253_523_938_647_776),
    (0.989_400_934_991_649_9, 0.027_152_459_411_754_058),
];

/// Exact area and divergence volume term `(1/3) ∬ p · (p_u × p_v) du dv` for a `SurfaceDef::Torus` face.
pub(super) fn torus_integrals(
    body: &Body,
    face: &Face,
    centre: Point3,
    axis: Vector3,
    major_radius: f64,
    minor_radius: f64,
) -> (f64, f64) {
    let surface = SurfaceDef::Torus {
        centre,
        axis,
        major_radius,
        minor_radius,
    };
    let domain = crate::tessellate::stated_domain(&surface, face);
    if torus_is_box_patch(body, face, domain) {
        torus_box_integrals(centre, axis, major_radius, minor_radius, domain)
    } else {
        torus_trimmed_integrals(body, face, centre, axis, major_radius, minor_radius)
    }
}

/// Whether a torus face's domain and loops represent an untrimmed rectangular `[u0, u1] × [v0, v1]` patch.
fn torus_is_box_patch(body: &Body, face: &Face, domain: cadio_model::Domain) -> bool {
    if face.loops.is_empty() {
        return true;
    }
    if face.loops.iter().any(|loop_| loop_.internal) {
        return false;
    }
    if whole_torus(domain)
        && face.loops.iter().all(|loop_| {
            loop_.coedges.is_empty()
                || (loop_.coedges.len() == 2
                    && loop_.coedges[0].edge == loop_.coedges[1].edge
                    && loop_.coedges[0].sense != loop_.coedges[1].sense)
        })
    {
        return true;
    }
    // A full turn along one axis, bounded by two circles along the other.
    let full_u = (domain.u1 - domain.u0 - std::f64::consts::TAU).abs() <= 1e-9;
    let full_v = (domain.v1 - domain.v0 - std::f64::consts::TAU).abs() <= 1e-9;
    (full_u || full_v)
        && face.loops.len() == 2
        && face.loops.iter().all(|loop_| {
            loop_.coedges.len() == 1
                && match &loop_.coedges[0].pcurve {
                    Some(cadio_model::PCurve::Line2 { from, to }) => {
                        (full_u && (from.y - to.y).abs() <= 1e-9)
                            || (full_v && (from.x - to.x).abs() <= 1e-9)
                    }
                    Some(_) => false,
                    None => body
                        .edge(loop_.coedges[0].edge)
                        .and_then(|edge| body.curve(edge.curve))
                        .is_some_and(|curve| {
                            matches!(
                                curve,
                                CurveDef::Circle { span, .. }
                                    if (span.abs() - std::f64::consts::TAU).abs() <= 1e-6
                            )
                        }),
                }
        })
}

/// Exact closed-form area and divergence volume term over `[u0, u1] × [v0, v1]` on a torus.
fn torus_box_integrals(
    centre: Point3,
    axis: Vector3,
    major_radius: f64,
    minor_radius: f64,
    domain: cadio_model::Domain,
) -> (f64, f64) {
    let unit_axis = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let (e1, e2) = CurveDef::basis(unit_axis);
    let (u0, u1, v0, v1) = (domain.u0, domain.u1, domain.v0, domain.v1);
    let du = u1 - u0;
    let dv = v1 - v0;
    let sin_v_diff = v1.sin() - v0.sin();
    let area = (du * minor_radius * (major_radius * dv + minor_radius * sin_v_diff)).abs();

    let c_vec = Vector3::from(centre);
    let sc = c_vec.dot(e1) * (u1.sin() - u0.sin()) - c_vec.dot(e2) * (u1.cos() - u0.cos());
    let sin_2v_diff = (2.0 * v1).sin() - (2.0 * v0).sin();
    let cos_v_diff = v1.cos() - v0.cos();
    let cos_2v_diff = (2.0 * v1).cos() - (2.0 * v0).cos();

    let i1 = major_radius * sin_v_diff + 0.5 * minor_radius * (dv + 0.5 * sin_2v_diff);
    let i2 = -major_radius * cos_v_diff - 0.25 * minor_radius * cos_2v_diff;
    let i3 = major_radius * minor_radius * dv
        + (major_radius * major_radius + minor_radius * minor_radius) * sin_v_diff
        + 0.5 * major_radius * minor_radius * (dv + 0.5 * sin_2v_diff);
    let volume_term = (minor_radius / 3.0) * (sc * i1 + c_vec.dot(unit_axis) * du * i2 + du * i3);
    (area, volume_term)
}

/// Green's-theorem 16-point Gauss-Legendre `(u, v)` boundary integration for trimmed/hole torus faces.
fn torus_trimmed_integrals(
    body: &Body,
    face: &Face,
    centre: Point3,
    axis: Vector3,
    major_radius: f64,
    minor_radius: f64,
) -> (f64, f64) {
    let unit_axis = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let c_vec = Vector3::from(centre);
    let c_a = c_vec.dot(unit_axis);
    let tau = std::f64::consts::TAU;

    let unwrap = |raw: f64, prev: Option<f64>| -> f64 {
        let Some(p) = prev else {
            return raw;
        };
        raw - ((raw - p) / tau).round() * tau
    };

    let (mut total_area, mut total_vol) = (0.0, 0.0);
    let (mut periodic_uv_area, mut periodic_area, mut periodic_vol) = (0.0, 0.0, 0.0);
    let mut periodic_du_sum = 0.0;
    let mut periodic_c_dot_rho_du = 0.0;
    let mut periodic_v_sample: Option<f64> = None;
    let mut pole_v_hint: Option<f64> = None;

    for loop_ in &face.loops {
        let mut loop_du = 0.0;
        let mut loop_c_dot_rho_du = 0.0;
        let mut uv_area = 0.0;
        let mut area_loop = 0.0;
        let mut vol_loop = 0.0;
        // A spatial angle names a point modulo one turn. A bounded
        // face interval puts both rims in the same chart, even when
        // a STEP seam has two equivalent pcurves on the same surface.
        // Without such an interval, keep the authored starting turn.
        let mut previous_v = face
            .domain
            .filter(|d| d.v1 > d.v0 && d.v1 - d.v0 < tau)
            .map(|d| (d.v0 + d.v1) * 0.5)
            .or_else(|| loop_.coedges.first()?.pcurve_at(0.).map(|p| p.y));

        let mut accumulate = |radial: Vector3, v: f64, w: f64| {
            let v = unwrap(v, previous_v);
            previous_v = Some(v);
            loop_du += w;
            uv_area += -v * w;

            let (sin_v, cos_v) = v.sin_cos();
            let sin_2v = (2.0 * v).sin();
            let cos_2v = (2.0 * v).cos();

            let g_area = -minor_radius.abs() * (major_radius * v + minor_radius * sin_v);
            area_loop += g_area * w;

            let j1 = major_radius * sin_v + 0.5 * minor_radius * (v + 0.5 * sin_2v);
            let j2 = -major_radius * cos_v - 0.25 * minor_radius * cos_2v;
            let j3 = major_radius * minor_radius * v
                + (major_radius * major_radius + minor_radius * minor_radius) * sin_v
                + 0.5 * major_radius * minor_radius * (v + 0.5 * sin_2v);
            let c_dot_rho = c_vec.dot(radial);
            loop_c_dot_rho_du += c_dot_rho * w;
            let g_vol = -(minor_radius / 3.0) * (c_dot_rho * j1 + c_a * j2 + j3);
            vol_loop += g_vol * w;
        };
        for coedge in &loop_.coedges {
            use cadio_model::PCurve;
            // A line or conic in the chart states the trim analytically.
            // A fitted pcurve may be only a polyline through stations of
            // the spatial edge. Integrate the edge itself in that case.
            if let Some(
                pc @ (PCurve::Line2 { .. } | PCurve::Circle2 { .. } | PCurve::Ellipse2 { .. }),
            ) = &coedge.pcurve
            {
                let (x, y) = CurveDef::basis(unit_axis);
                let sign = coedge.sense.sign();
                let panels = if matches!(pc, PCurve::Line2 { .. }) {
                    1
                } else {
                    4
                };
                for (t, weight) in quadrature(sign, panels) {
                    let uv = pc.point_at(t);
                    let du = match pc {
                        PCurve::Line2 { from, to } => to.x - from.x,
                        PCurve::Circle2 {
                            radius,
                            start,
                            span,
                            ..
                        } => -radius * span * (start + span * t).sin(),
                        PCurve::Ellipse2 {
                            x_axis,
                            major,
                            minor,
                            start,
                            span,
                            ..
                        } => {
                            let (sin, cos) = (start + span * t).sin_cos();
                            -span * (x_axis.x * major * sin + x_axis.y * minor * cos)
                        }
                        PCurve::Nurbs2(_) => unreachable!(),
                    };
                    accumulate(x * uv.x.cos() + y * uv.x.sin(), uv.y, du * weight);
                }
                continue;
            }
            let valid = spatial_steps(body, coedge, |point, step| {
                let offset = point - centre;
                let height = offset.dot(unit_axis);
                let across = offset - unit_axis * height;
                let radius = across.length();
                if radius <= 1e-12 {
                    pole_v_hint = Some(height.atan2(-major_radius));
                    return Some(());
                }
                let radial = across.normalized()?;
                let w = unit_axis.cross(radial).dot(step) / radius;
                accumulate(radial, height.atan2(radius - major_radius), w);
                Some(())
            });
            if valid.is_none() {
                return (f64::NAN, f64::NAN);
            }
        }

        if !loop_.internal && loop_du.abs() > 1e-6 {
            periodic_du_sum += loop_du;
            periodic_c_dot_rho_du += loop_c_dot_rho_du;
            periodic_uv_area += uv_area;
            periodic_area += area_loop;
            periodic_vol += vol_loop;
            if periodic_v_sample.is_none() {
                periodic_v_sample = previous_v;
            }
        } else if uv_area.abs() > 1e-14 {
            let orient = if loop_.internal {
                -uv_area.signum()
            } else {
                uv_area.signum()
            };
            total_area += orient * area_loop;
            total_vol += orient * vol_loop;
        }
    }

    // A lemon/spindle polar cap bounded by a single periodic latitude loop (`|periodic_du_sum| > 0`)
    // closes at its apex pole `v_pole` where `R + r cos(v_pole) == 0`; include that pole boundary's
    // constant-v antiderivative term so Green's theorem integrates `[v_rim, v_pole]` exactly.
    if major_radius <= 0.0 && major_radius + minor_radius > 0.0 && periodic_du_sum.abs() > 1e-3 {
        let pole_abs = (-major_radius / minor_radius).clamp(-1.0, 1.0).acos();
        let base_turn = periodic_v_sample.map_or(0.0, |v| (v / tau).round() * tau);
        let domain_pole_sign = face
            .domain
            .filter(|d| d.v1 > d.v0 && d.v1 - d.v0 < tau)
            .and_then(|d| {
                let touches_pos = (d.v1 - (base_turn + pole_abs)).abs() <= 1e-5;
                let touches_neg = (d.v0 - (base_turn - pole_abs)).abs() <= 1e-5;
                match (touches_pos, touches_neg) {
                    (true, false) => Some(1.0),
                    (false, true) => Some(-1.0),
                    _ => None,
                }
            });
        // Priority: (1) an explicit pole vertex touched by a face edge (`pole_v_hint`),
        // (2) an unambiguous single-pole `face.domain`, or (3) exact B-Rep orientation:
        // `periodic_du_sum * face.sense.sign() > 0` means the retained face lies toward `+v_pole`,
        // while `< 0` means it lies toward `-v_pole` regardless of the rim's height sign.
        let pole_sign = pole_v_hint
            .map(|v| if v < 0.0 { -1.0 } else { 1.0 })
            .or(domain_pole_sign)
            .unwrap_or_else(|| {
                if periodic_du_sum * face.sense.sign() > 0.0 {
                    1.0
                } else {
                    -1.0
                }
            });
        let v_pole = base_turn + pole_sign * pole_abs;
        let w = -periodic_du_sum;
        let (sin_v, cos_v) = v_pole.sin_cos();
        let sin_2v = (2.0 * v_pole).sin();
        let cos_2v = (2.0 * v_pole).cos();
        periodic_uv_area += -v_pole * w;
        periodic_area += -minor_radius.abs() * (major_radius * v_pole + minor_radius * sin_v) * w;
        let j1 = major_radius * sin_v + 0.5 * minor_radius * (v_pole + 0.5 * sin_2v);
        let j2 = -major_radius * cos_v - 0.25 * minor_radius * cos_2v;
        let j3 = major_radius * minor_radius * v_pole
            + (major_radius * major_radius + minor_radius * minor_radius) * sin_v
            + 0.5 * major_radius * minor_radius * (v_pole + 0.5 * sin_2v);
        // Because `c_vec · radial(u)` depends only on `u`, its integral along the closing pole
        // boundary (`u_1 -> u_0`) is identically `-periodic_c_dot_rho_du`, which is zero on a
        // full `2*PI` dome and exact on partial domes (such as half-domes) shifted off the origin.
        periodic_vol +=
            -(minor_radius / 3.0) * ((-periodic_c_dot_rho_du) * j1 + (c_a * j2 + j3) * w);
    }

    if periodic_uv_area.abs() > 1e-14 {
        let orient = periodic_uv_area.signum();
        total_area += orient * periodic_area;
        total_vol += orient * periodic_vol;
    }

    (total_area.abs(), total_vol)
}

/// Analytic derivatives still enter a trigonometric integrand. Subdivide
/// nonlinear trims and visit the panels and nodes in the wire's direction.
fn quadrature(sign: f64, panels: u32) -> impl Iterator<Item = (f64, f64)> {
    let half = 0.5 / f64::from(panels);
    (0..panels).flat_map(move |panel| {
        GAUSS16.into_iter().map(move |(node, weight)| {
            let t = (2. * f64::from(panel) + 1. + node) * half;
            (if sign < 0. { 1. - t } else { t }, sign * weight * half)
        })
    })
}

/// Integrate the spatial differential in wire order, including when a
/// coedge runs against its curve. Stateful angle lifts need this order.
pub(super) fn spatial_steps(
    body: &Body,
    coedge: &cadio_model::Coedge,
    mut add: impl FnMut(Point3, Vector3) -> Option<()>,
) -> Option<()> {
    let edge = body.edge(coedge.edge)?;
    let curve = body.curve(edge.curve)?;
    let sign = coedge.sense.sign() * body.edge_curve_sense(edge).sign();
    if let CurveDef::Nurbs(spline) = curve {
        let mut samples = spline_samples(spline);
        while let Some((point, tangent, weight)) = if sign < 0. {
            samples.next_back()
        } else {
            samples.next()
        } {
            add(Point3::default() + point, tangent * (sign * weight))?;
        }
    } else {
        for (t, weight) in quadrature(sign, 4) {
            let tangent = crate::surface_eval::generator_derivatives(curve, t).0;
            add(curve.point_at(t), tangent * weight)?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_model::{PCurve, Point2, Tolerance, Vector2};
    use std::f64::consts::{PI, TAU};

    #[test]
    fn conic_trims_match_direct_surface_integration_in_both_directions() {
        let body = crate::torus::torus(6., 2., Tolerance::default()).expect("ring");
        let mut face = body.shells[0].faces[0].clone();
        face.loops[0].coedges.truncate(1);
        let centre = Point2::new(PI, 0.);
        for (b, curve) in [
            (
                2.5,
                PCurve::Circle2 {
                    centre,
                    radius: 2.5,
                    start: 0.,
                    span: TAU,
                },
            ),
            (
                2.,
                PCurve::Ellipse2 {
                    centre,
                    x_axis: Vector2::new(1., 0.),
                    major: 2.5,
                    minor: 2.,
                    start: 0.,
                    span: TAU,
                },
            ),
        ] {
            // Integrate horizontal strips of the UV disk directly. At v=b sin(t)
            // each strip has width 5 cos(t) and height b cos(t) dt.
            let mut area = 0.;
            let mut flux = 0.;
            let dt = PI / 128.;
            for i in 0..128 {
                let (sin, cos) = ((f64::from(i) + 0.5) * dt - PI / 2.).sin_cos();
                let cv = (b * sin).cos();
                let da = 5. * b * cos * cos * dt * 2. * (6. + 2. * cv);
                area += da;
                flux += da * (2. + 6. * cv) / 3.;
            }
            face.loops[0].coedges[0].pcurve = Some(curve);
            for sense in [Sense::Forward, Sense::Reversed] {
                face.loops[0].coedges[0].sense = sense;
                let (a, v) = torus_trimmed_integrals(
                    &body,
                    &face,
                    Point3::default(),
                    Vector3::new(0., 0., 1.),
                    6.,
                    2.,
                );
                assert!((a - area).abs() < 1e-9, "area {a} vs {area}");
                assert!((v - flux).abs() < 1e-9, "flux {v} vs {flux}");
            }
        }
    }

    #[test]
    fn spindle_torus_outer_lobe_is_admitted_while_whole_and_inner_lobe_are_refused() {
        let mut body = crate::torus::torus(6., 2., Tolerance::default()).expect("ring");
        let centre = Point3::default();
        let axis = Vector3::new(0., 0., 1.);
        let (major, minor) = (2.0, 5.0);
        body.surfaces[0] = SurfaceDef::Torus {
            centre,
            axis,
            major_radius: major,
            minor_radius: minor,
        };

        // Untrimmed whole spindle torus must be refused by both predicate and try_volume.
        assert!(!spindle_stays_on_outer_lobe(
            &body,
            &body.shells[0].faces[0],
            centre,
            axis,
            major,
            minor
        ));
        assert!(crate::mass::try_volume(&body).is_err());

        // Trimmed circular UV disk strictly on the outer lobe (`v in [-0.6, 0.6]`,
        // `R + r cos(v) >= 2 + 5 * cos(0.6) > 6.12 > 0`) must be admitted and integrate accurately.
        let mut face = body.shells[0].faces[0].clone();
        face.domain = None;
        face.loops[0].coedges.truncate(1);
        face.loops[0].coedges[0].pcurve = Some(PCurve::Circle2 {
            centre: Point2::new(PI, 0.0),
            radius: 0.6,
            start: 0.0,
            span: TAU,
        });
        assert!(spindle_stays_on_outer_lobe(
            &body, &face, centre, axis, major, minor
        ));
        let (area, flux) = torus_trimmed_integrals(&body, &face, centre, axis, major, minor);
        let mut expected_area = 0.0;
        let mut expected_flux = 0.0;
        let dt = PI / 128.0;
        for i in 0..128 {
            let (sin, cos) = ((f64::from(i) + 0.5) * dt - PI / 2.0).sin_cos();
            let cv = (0.6 * sin).cos();
            let da = 2.0 * 0.6 * 0.6 * cos * cos * dt * minor * (major + minor * cv);
            expected_area += da;
            expected_flux += da * (minor + major * cv) / 3.0;
        }
        assert!(
            (area - expected_area).abs() < 1e-9,
            "{area} vs {expected_area}"
        );
        assert!(
            (flux - expected_flux).abs() < 1e-9,
            "{flux} vs {expected_flux}"
        );

        // Trimmed patch crossing the cusp (`v_cusp = acos(-2/5) ~= 1.9823`) must be refused.
        face.loops[0].coedges[0].pcurve = Some(PCurve::Circle2 {
            centre: Point2::new(PI, 1.5),
            radius: 0.7,
            start: 0.0,
            span: TAU,
        });
        assert!(!spindle_stays_on_outer_lobe(
            &body, &face, centre, axis, major, minor
        ));

        // Trimmed patch on the inner lemon (`v` centred at `PI`) must be refused.
        face.loops[0].coedges[0].pcurve = Some(PCurve::Circle2 {
            centre: Point2::new(PI, PI),
            radius: 0.4,
            start: 0.0,
            span: TAU,
        });
        assert!(!spindle_stays_on_outer_lobe(
            &body, &face, centre, axis, major, minor
        ));

        // Hole-only face (complement covers the whole spindle including the inner lobe) must fail.
        face.loops[0].internal = true;
        face.loops[0].coedges[0].pcurve = Some(PCurve::Circle2 {
            centre: Point2::new(PI, 0.0),
            radius: 0.4,
            start: 0.0,
            span: TAU,
        });
        assert!(!spindle_stays_on_outer_lobe(
            &body, &face, centre, axis, major, minor
        ));

        // Exact conic extrema guard: a full Circle2 of radius 2.0 rotated by pi/16 crosses the
        // cusp at v_cusp = acos(-2/5) ~= 1.98231 between fixed 16-station samples (which only
        // reach +-1.96157), and must be strictly refused.
        face.loops[0].internal = false;
        face.loops[0].coedges[0].pcurve = Some(PCurve::Circle2 {
            centre: Point2::new(PI, 0.0),
            radius: 2.0,
            start: PI / 16.0,
            span: TAU,
        });
        assert!(!spindle_stays_on_outer_lobe(
            &body, &face, centre, axis, major, minor
        ));

        // Same for a rotated Ellipse2 whose true v-extremum exceeds v_cusp between sample stations.
        face.loops[0].coedges[0].pcurve = Some(PCurve::Ellipse2 {
            centre: Point2::new(PI, 0.0),
            x_axis: Vector2::new(0.0, 1.0),
            major: 2.0,
            minor: 0.5,
            start: PI / 16.0,
            span: TAU,
        });
        assert!(!spindle_stays_on_outer_lobe(
            &body, &face, centre, axis, major, minor
        ));

        // A partial Circle2 arc of radius 2.0 whose span stays strictly inside (-v_cusp, +v_cusp)
        // is legitimately outer-lobe and must be admitted.
        face.loops[0].coedges[0].pcurve = Some(PCurve::Circle2 {
            centre: Point2::new(PI, 0.0),
            radius: 2.0,
            start: -0.5,
            span: 1.0,
        });
        assert!(spindle_stays_on_outer_lobe(
            &body, &face, centre, axis, major, minor
        ));

        // A partial Circle2 arc whose endpoints both stay below v_cusp (`2 * sin(pi/2 - 0.2) ~=
        // 1.9601 < 1.9823`) but passes through its interior stationary point `theta = pi/2`
        // (`v = 2.0 > v_cusp`) must be refused.
        face.loops[0].coedges[0].pcurve = Some(PCurve::Circle2 {
            centre: Point2::new(PI, 0.0),
            radius: 2.0,
            start: PI * 0.5 - 0.2,
            span: 0.4,
        });
        assert!(!spindle_stays_on_outer_lobe(
            &body, &face, centre, axis, major, minor
        ));

        // Same for a partial rotated Ellipse2 arc crossing its stationary point `theta = 0`
        // (`v = 2.0 > v_cusp`) while both endpoints stay below v_cusp.
        face.loops[0].coedges[0].pcurve = Some(PCurve::Ellipse2 {
            centre: Point2::new(PI, 0.0),
            x_axis: Vector2::new(0.0, 1.0),
            major: 2.0,
            minor: 0.5,
            start: -0.2,
            span: 0.4,
        });
        assert!(!spindle_stays_on_outer_lobe(
            &body, &face, centre, axis, major, minor
        ));

        // A Line2 whose endpoints both sit on the outer lobe (v = 0.5 and v = 5.5) but crosses
        // v = PI continuously in the UV chart must be refused.
        face.loops[0].coedges[0].pcurve = Some(PCurve::Line2 {
            from: Point2::new(0.0, 0.5),
            to: Point2::new(1.0, 5.5),
        });
        assert!(!spindle_stays_on_outer_lobe(
            &body, &face, centre, axis, major, minor
        ));
    }
}
