//! Second-fundamental-form tangency classification and singular disambiguation.

use super::march::surface_rates;
use super::*;

// ---------------------------------------------------------------------------------------------
// Singular tangency disambiguation (second fundamental form H = II_a - II_b)
// ---------------------------------------------------------------------------------------------

pub(super) struct SurfaceD2 {
    pub(super) point: Point3,
    pub(super) du: Vector3,
    pub(super) dv: Vector3,
    pub(super) duu: Vector3,
    pub(super) duv: Vector3,
    pub(super) dvv: Vector3,
    pub(super) normal: Vector3,
}

pub(super) fn evaluate_d2(surface: &SurfaceDef, u: f64, v: f64) -> SurfaceD2 {
    match surface {
        SurfaceDef::Nurbs(nurbs) => {
            let d2 = crate::nurbs_ops::evaluate_surface_d2(nurbs, u, v);
            SurfaceD2 {
                point: d2.point,
                du: d2.du,
                dv: d2.dv,
                duu: d2.duu,
                duv: d2.duv,
                dvv: d2.dvv,
                normal: d2.normal,
            }
        }
        SurfaceDef::Plane { origin, normal } => {
            let (right, up) = CurveDef::basis(*normal);
            SurfaceD2 {
                point: *origin + right * u + up * v,
                du: right,
                dv: up,
                duu: Vector3::ZERO,
                duv: Vector3::ZERO,
                dvv: Vector3::ZERO,
                normal: normal.normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let axis = axis.normalized().unwrap_or(Vector3::ZERO);
            let (right, up) = CurveDef::basis(axis);
            let (sin, cos) = u.sin_cos();
            let radial = right * cos + up * sin;
            let du = (up * cos - right * sin) * *radius;
            let dv = axis;
            SurfaceD2 {
                point: *origin + radial * *radius + axis * v,
                du,
                dv,
                duu: radial * (-*radius),
                duv: Vector3::ZERO,
                dvv: Vector3::ZERO,
                normal: du.cross(dv).normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis = axis.normalized().unwrap_or(Vector3::ZERO);
            let (right, up) = CurveDef::basis(axis);
            let (sin, cos) = u.sin_cos();
            let radial = right * cos + up * sin;
            let tangent = up * cos - right * sin;
            let du = tangent * (*slope * v);
            let dv = axis + radial * *slope;
            SurfaceD2 {
                point: *apex + axis * v + radial * (*slope * v),
                du,
                dv,
                duu: radial * (-*slope * v),
                duv: tangent * *slope,
                dvv: Vector3::ZERO,
                normal: du.cross(dv).normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Sphere { centre, radius } => {
            let (sin_u, cos_u) = u.sin_cos();
            let (sin_v, cos_v) = v.sin_cos();
            let radial = Vector3::new(cos_v * cos_u, cos_v * sin_u, sin_v);
            let du = Vector3::new(-sin_u, cos_u, 0.0) * (*radius * cos_v);
            let dv = Vector3::new(-sin_v * cos_u, -sin_v * sin_u, cos_v) * *radius;
            SurfaceD2 {
                point: *centre + radial * *radius,
                du,
                dv,
                duu: Vector3::new(-cos_u, -sin_u, 0.0) * (*radius * cos_v),
                duv: Vector3::new(sin_u * sin_v, -cos_u * sin_v, 0.0) * *radius,
                dvv: radial * (-*radius),
                normal: du.cross(dv).normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let axis = axis.normalized().unwrap_or(Vector3::ZERO);
            let (right, up) = CurveDef::basis(axis);
            let (sin_u, cos_u) = u.sin_cos();
            let (sin_v, cos_v) = v.sin_cos();
            let radial = right * cos_u + up * sin_u;
            let tangent = up * cos_u - right * sin_u;
            let ring = *major_radius + *minor_radius * cos_v;
            let du = tangent * ring;
            let dv = (axis * cos_v - radial * sin_v) * *minor_radius;
            SurfaceD2 {
                point: *centre + radial * ring + axis * (*minor_radius * sin_v),
                du,
                dv,
                duu: radial * (-ring),
                duv: tangent * (-*minor_radius * sin_v),
                dvv: (axis * sin_v + radial * cos_v) * (-*minor_radius),
                normal: du.cross(dv).normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            let along = direction.normalized().unwrap_or(Vector3::ZERO);
            let (first, second) = crate::surface_eval::generator_derivatives(generator, u);
            let du = first;
            let dv = along;
            SurfaceD2 {
                point: generator.point_at(u) + along * v,
                du,
                dv,
                duu: second,
                duv: Vector3::ZERO,
                dvv: Vector3::ZERO,
                normal: du.cross(dv).normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            let axis = axis_dir.normalized().unwrap_or(Vector3::ZERO);
            let offset = generator.point_at(v) - *axis_origin;
            let (first, second) = crate::surface_eval::generator_derivatives(generator, v);
            let turned = rodrigues(offset, axis, u);
            let du = axis.cross(turned);
            let dv = rodrigues(first, axis, u);
            SurfaceD2 {
                point: *axis_origin + turned,
                du,
                dv,
                duu: axis.cross(du),
                duv: axis.cross(dv),
                dvv: rodrigues(second, axis, u),
                normal: du.cross(dv).normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Offset { .. } => {
            let h = 1e-5;
            let c = surface.eval(u, v);
            let up = surface.eval(u + h, v);
            let um = surface.eval(u - h, v);
            let vp = surface.eval(u, v + h);
            let vm = surface.eval(u, v - h);
            let inv2h = 0.5 / h;
            SurfaceD2 {
                point: c.point,
                du: c.du,
                dv: c.dv,
                duu: (up.du - um.du) * inv2h,
                duv: (up.dv - um.dv) * inv2h,
                dvv: (vp.dv - vm.dv) * inv2h,
                normal: c.normal,
            }
        }
    }
}

/// `offset` turned about the unit `axis` by `angle`, by Rodrigues' formula.
fn rodrigues(offset: Vector3, axis: Vector3, angle: f64) -> Vector3 {
    let (sin, cos) = angle.sin_cos();
    offset * cos + axis.cross(offset) * sin + axis * (axis.dot(offset) * (1.0 - cos))
}

#[derive(Debug)]
pub(super) enum TangencyKind {
    Elliptic { point: Point3, normal: Vector3 },
    Hyperbolic { directions: [Vector3; 2] },
    Parabolic { point: Point3, direction: Vector3 },
}

/// Second fundamental form of `d2` expressed in the orthonormal tangent basis `(e1, e2)` with
/// respect to the shared reference normal `ref_normal`.
fn second_fundamental_in_basis(
    d2: &SurfaceD2,
    e1: Vector3,
    e2: Vector3,
    ref_normal: Vector3,
) -> [[f64; 2]; 2] {
    let l = d2.duu.dot(ref_normal);
    let m = d2.duv.dot(ref_normal);
    let n = d2.dvv.dot(ref_normal);
    let (a1, b1) = surface_rates(d2.du, d2.dv, e1);
    let (a2, b2) = surface_rates(d2.du, d2.dv, e2);
    let h11 = l * a1 * a1 + 2.0 * m * a1 * b1 + n * b1 * b1;
    let h22 = l * a2 * a2 + 2.0 * m * a2 * b2 + n * b2 * b2;
    let h12 = l * a1 * a2 + m * (a1 * b2 + a2 * b1) + n * b1 * b2;
    [[h11, h12], [h12, h22]]
}

pub(super) fn classify_tangent_point(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
    tolerance: Tolerance,
) -> Option<TangencyKind> {
    classify_tangent_point_with_ang(a, b, params, tolerance.angular().max(1e-5))
}

pub(super) fn classify_tangent_point_with_ang(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
    ang_tol: f64,
) -> Option<TangencyKind> {
    let da = evaluate_d2(a, params.get(U_A), params.get(V_A));
    let db = evaluate_d2(b, params.get(U_B), params.get(V_B));
    let na = da.normal.normalized()?;
    let nb = db.normal.normalized()?;
    if na.cross(nb).length() > ang_tol {
        return None;
    }
    let (e1, e2) = CurveDef::basis(na);
    let ii_a = second_fundamental_in_basis(&da, e1, e2, na);
    let ii_b = second_fundamental_in_basis(&db, e1, e2, na);
    let h11 = ii_a[0][0] - ii_b[0][0];
    let h12 = ii_a[0][1] - ii_b[0][1];
    let h22 = ii_a[1][1] - ii_b[1][1];

    let norm_a = ii_a[0][0].abs() + ii_a[1][1].abs() + 2.0 * ii_a[0][1].abs();
    let norm_b = ii_b[0][0].abs() + ii_b[1][1].abs() + 2.0 * ii_b[0][1].abs();
    let eps = 1e-8 * (norm_a + norm_b + 1.0);

    let trace = h11 + h22;
    let diff = h11 - h22;
    let disc = (diff * diff + 4.0 * h12 * h12).max(0.0).sqrt();
    let l1 = 0.5 * (trace + disc);
    let l2 = 0.5 * (trace - disc);

    // Eigenvector for l1:
    let (ux, uy) = if h12.abs() > 1e-15 * (diff.abs() + 1.0) {
        let (vx, vy) = if h11 >= h22 {
            (l1 - h22, h12)
        } else {
            (h12, l1 - h11)
        };
        let len = vx.hypot(vy);
        (vx / len, vy / len)
    } else if h11 >= h22 {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    };
    let u1 = (e1 * ux + e2 * uy).normalized()?;
    let u2 = (e1 * (-uy) + e2 * ux).normalized()?;

    if l1 * l2 < -(eps * eps) {
        // Hyperbolic X-junction: l1 > 0 > l2, solve l1*c1^2 + l2*c2^2 = 0.
        let c1 = (-l2).max(0.0).sqrt();
        let c2 = l1.max(0.0).sqrt();
        let v_plus = (u1 * c1 + u2 * c2).normalized()?;
        let v_minus = (u1 * c1 - u2 * c2).normalized()?;
        Some(TangencyKind::Hyperbolic {
            directions: [v_plus, v_minus],
        })
    } else if l1 * l2 > eps * eps {
        Some(TangencyKind::Elliptic {
            point: da.point,
            normal: na,
        })
    } else {
        // Parabolic: direction along the near-zero eigenvalue.
        let dir = if l1.abs() <= l2.abs() { u1 } else { u2 };
        Some(TangencyKind::Parabolic {
            point: da.point,
            direction: dir,
        })
    }
}

pub(super) fn disambiguate_crossing_tangent(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
    last_tangent: Vector3,
    tolerance: Tolerance,
) -> Option<Vector3> {
    let TangencyKind::Hyperbolic {
        directions: [v_plus, v_minus],
    } = classify_tangent_point(a, b, params, tolerance)?
    else {
        return None;
    };
    let candidates = [v_plus, v_plus * -1.0, v_minus, v_minus * -1.0];
    candidates
        .into_iter()
        .max_by(|left, right| left.dot(last_tangent).total_cmp(&right.dot(last_tangent)))
}

pub(super) fn tangent_loop_center(
    a: &SurfaceDef,
    b: &SurfaceDef,
    trace: &Trace,
    tolerance: Tolerance,
) -> Option<TangencyKind> {
    let ang_tol = tolerance.angular().max(1e-3);
    let dist_tol = tolerance.linear() * 10.0;
    for s in [&trace.samples[0], &trace.samples[trace.samples.len() / 2]] {
        let da = evaluate_d2(a, s.ua, s.va);
        let db = evaluate_d2(b, s.ub, s.vb);
        if da.point.distance(db.point) > dist_tol {
            return None;
        }
        let na = da.normal.normalized()?;
        let nb = db.normal.normalized()?;
        if na.cross(nb).length() > ang_tol {
            return None;
        }
    }
    let n = trace.samples.len() as f64;
    let mut sum = [0.0; 4];
    for s in &trace.samples {
        sum[0] += s.ua;
        sum[1] += s.va;
        sum[2] += s.ub;
        sum[3] += s.vb;
    }
    let center = Params([sum[0] / n, sum[1] / n, sum[2] / n, sum[3] / n]);
    let da = evaluate_d2(a, center.get(U_A), center.get(V_A));
    let db = evaluate_d2(b, center.get(U_B), center.get(V_B));
    if da.point.distance(db.point) > tolerance.linear() * 100.0 {
        return None;
    }
    match classify_tangent_point_with_ang(a, b, center, ang_tol) {
        Some(kind @ (TangencyKind::Elliptic { .. } | TangencyKind::Parabolic { .. })) => Some(kind),
        _ => None,
    }
}

pub(super) fn parabolic_line_trace(
    a: &SurfaceDef,
    b: &SurfaceDef,
    trace: &Trace,
    tolerance: Tolerance,
) -> Option<TangencyKind> {
    let ang_tol = tolerance.angular().max(1e-3);
    let dist_tol = tolerance.linear() * 10.0;
    for s in [
        &trace.samples[0],
        &trace.samples[trace.samples.len() / 2],
        &trace.samples[trace.samples.len() - 1],
    ] {
        let da = evaluate_d2(a, s.ua, s.va);
        let db = evaluate_d2(b, s.ub, s.vb);
        if da.point.distance(db.point) > dist_tol {
            return None;
        }
        let na = da.normal.normalized()?;
        let nb = db.normal.normalized()?;
        if na.cross(nb).length() > ang_tol {
            return None;
        }
    }
    let mid = trace.samples[trace.samples.len() / 2];
    let params = mid.params();
    match classify_tangent_point_with_ang(a, b, params, ang_tol) {
        Some(kind @ TangencyKind::Parabolic { .. }) => Some(kind),
        _ => None,
    }
}
