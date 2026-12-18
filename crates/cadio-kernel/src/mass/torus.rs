//! Torus surface area and volume boundary integrals.

use super::*;

/// Whether a face's parameter box is the whole of a doubly periodic surface.
pub(super) fn whole_torus(domain: cadio_model::Domain) -> bool {
    let whole = |low: f64, high: f64| (high - low - std::f64::consts::TAU).abs() <= 1e-9;
    whole(domain.u0, domain.u1) && whole(domain.v0, domain.v1)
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
    if (full_u || full_v)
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
    {
        return true;
    }
    false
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
    use cadio_model::{PCurve, Vector2};

    let unit_axis = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let (e1, e2) = CurveDef::basis(unit_axis);
    let c_vec = Vector3::from(centre);
    let c_e1 = c_vec.dot(e1);
    let c_e2 = c_vec.dot(e2);
    let c_a = c_vec.dot(unit_axis);
    let tau = std::f64::consts::TAU;

    let unwrap = |raw: f64, prev: Option<f64>| -> f64 {
        let Some(p) = prev else {
            return raw;
        };
        raw - ((raw - p) / tau).round() * tau
    };

    let invert_point = |pt: Point3| -> (f64, f64) {
        let offset = pt - centre;
        let along = offset.dot(unit_axis);
        let across = offset - unit_axis * along;
        let radial = across.length();
        let u = if radial <= f64::MIN_POSITIVE {
            0.0
        } else {
            across.dot(e2).atan2(across.dot(e1))
        };
        let v = along.atan2(radial - major_radius);
        (u, v)
    };

    let (mut total_area, mut total_vol) = (0.0, 0.0);
    let (mut periodic_uv_area, mut periodic_area, mut periodic_vol) = (0.0, 0.0, 0.0);

    for loop_ in &face.loops {
        let mut loop_du = 0.0;
        let mut uv_area = 0.0;
        let mut area_loop = 0.0;
        let mut vol_loop = 0.0;
        let mut previous_v = None;

        for coedge in &loop_.coedges {
            let reversed = coedge.sense == Sense::Reversed;
            let dir_sign = if reversed { -1.0 } else { 1.0 };
            let is_line_pcurve = matches!(coedge.pcurve, Some(PCurve::Line2 { .. }));
            let sub_intervals: usize = if is_line_pcurve { 1 } else { 4 };
            let dt = 1.0 / sub_intervals as f64;

            let curve = if coedge.pcurve.is_none() {
                body.edge(coedge.edge)
                    .and_then(|edge| body.curve(edge.curve))
            } else {
                None
            };
            if coedge.pcurve.is_none() && curve.is_none() {
                continue;
            }

            for sub in 0..sub_intervals {
                let t0 = sub as f64 * dt;
                let t1 = (sub + 1) as f64 * dt;
                let half = 0.5 * (t1 - t0);
                let mid = 0.5 * (t0 + t1);

                for &(node, weight) in &GAUSS16 {
                    let t = mid + half * node;
                    let s = if reversed { 1.0 - t } else { t };

                    let (u, v, du_dt) = match &coedge.pcurve {
                        Some(pcurve) => {
                            let pt = pcurve.point_at(s);
                            let du_ds = match pcurve {
                                PCurve::Line2 { from, to } => to.x - from.x,
                                PCurve::Circle2 {
                                    radius,
                                    start,
                                    span,
                                    ..
                                } => -radius * span * (start + span * s).sin(),
                                PCurve::Ellipse2 {
                                    x_axis,
                                    major,
                                    minor,
                                    start,
                                    span,
                                    ..
                                } => {
                                    let y_axis = Vector2::new(-x_axis.y, x_axis.x);
                                    let angle = start + span * s;
                                    (-x_axis.x * major * angle.sin()
                                        + y_axis.x * minor * angle.cos())
                                        * span
                                }
                                PCurve::Nurbs2(nurbs) => {
                                    let eps = 1e-7;
                                    (nurbs.point_at(s + eps).x - nurbs.point_at(s - eps).x)
                                        / (2.0 * eps)
                                }
                            };
                            (pt.x, pt.y, du_ds * dir_sign)
                        }
                        None => {
                            let Some(c) = curve else { continue };
                            let pt = c.point_at(s);
                            let (u, v) = invert_point(pt);
                            let eps = 1e-7;
                            let dp_ds = (c.point_at(s + eps) - c.point_at(s - eps)) * (0.5 / eps);
                            let pu = (e2 * u.cos() - e1 * u.sin())
                                * (major_radius + minor_radius * v.cos());
                            let pu_sq = pu.dot(pu);
                            let du_ds = if pu_sq > 1e-24 {
                                dp_ds.dot(pu) / pu_sq
                            } else {
                                0.0
                            };
                            (u, v, du_ds * dir_sign)
                        }
                    };

                    // The Green primitive is linear in v. Adjacent pcurves
                    // can use different periods even on a single trim loop.
                    let v = unwrap(v, previous_v);
                    previous_v = Some(v);
                    let w = weight * half * du_dt;
                    loop_du += w;
                    uv_area += -v * w;

                    let (sin_u, cos_u) = u.sin_cos();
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
                    let c_dot_rho = c_e1 * cos_u + c_e2 * sin_u;
                    let g_vol = -(minor_radius / 3.0) * (c_dot_rho * j1 + c_a * j2 + j3);
                    vol_loop += g_vol * w;
                }
            }
        }

        if !loop_.internal && loop_du.abs() > 1e-6 {
            periodic_uv_area += uv_area;
            periodic_area += area_loop;
            periodic_vol += vol_loop;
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

    if periodic_uv_area.abs() > 1e-14 {
        let orient = periodic_uv_area.signum();
        total_area += orient * periodic_area;
        total_vol += orient * periodic_vol;
    }

    (total_area.abs(), total_vol)
}
