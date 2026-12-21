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

    for loop_ in &face.loops {
        let mut loop_du = 0.0;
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
fn spatial_steps(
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
}
