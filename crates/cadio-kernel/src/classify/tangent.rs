//! Curvature-based cell classification at tangent junctions between two surfaces.

use cadio_model::{Sense, SurfaceDef, Tolerance, Vector3};

use crate::surface_eval::SurfaceEval;

/// Classification of a split half-edge or sub-face cell at a tangent junction between two faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TangentCellClass {
    /// The cell curves into the interior of the other solid.
    In,
    /// The cell curves into the exterior of the other solid.
    Out,
    /// The two surfaces osculate with aligned outward normals.
    OnShared,
    /// The two surfaces osculate with opposed outward normals.
    OnAntiShared,
}

/// Classify a split half-edge / cell of surface `a` against surface `b` at a tangent junction
/// point `(u_a, v_a)` / `(u_b, v_b)` along tangent direction `direction` (pointing into the cell)
/// by comparing normal curvatures `kappa_n(A)` vs `kappa_n(B)`.
#[allow(clippy::too_many_arguments)]
pub fn classify_tangent_junction(
    a: &SurfaceDef,
    uv_a: (f64, f64),
    sense_a: Sense,
    b: &SurfaceDef,
    uv_b: (f64, f64),
    sense_b: Sense,
    direction: Vector3,
    tolerance: Tolerance,
) -> Option<TangentCellClass> {
    let dir = direction.normalized()?;
    let (na, ka) = normal_and_curvature_along(a, uv_a.0, uv_a.1, dir)?;
    let (nb, kb) = normal_and_curvature_along(b, uv_b.0, uv_b.1, dir)?;
    let out_na = if sense_a == Sense::Forward {
        na
    } else {
        na * -1.0
    };
    let out_nb = if sense_b == Sense::Forward {
        nb
    } else {
        nb * -1.0
    };
    let out_ka = if sense_a == Sense::Forward { ka } else { -ka };
    let out_kb = if sense_b == Sense::Forward { kb } else { -kb };

    let dot = out_na.dot(out_nb);
    if dot.abs() < 1.0 - tolerance.angular().max(1e-6) {
        return None;
    }
    let eps = 1e-8 * (out_ka.abs() + out_kb.abs() + 1.0);
    if dot >= 0.0 {
        let diff = out_ka - out_kb;
        if diff > eps {
            Some(TangentCellClass::Out)
        } else if diff < -eps {
            Some(TangentCellClass::In)
        } else {
            Some(TangentCellClass::OnShared)
        }
    } else {
        // Opposed outward normals: B's interior lies in direction +out_na.
        let sum = out_ka + out_kb;
        if sum > eps {
            Some(TangentCellClass::In)
        } else if sum < -eps {
            Some(TangentCellClass::Out)
        } else {
            Some(TangentCellClass::OnAntiShared)
        }
    }
}

fn normal_and_curvature_along(
    surface: &SurfaceDef,
    u: f64,
    v: f64,
    dir: Vector3,
) -> Option<(Vector3, f64)> {
    let (du, dv, duu, duv, dvv, raw_normal) = match surface {
        SurfaceDef::Nurbs(nurbs) => {
            let d2 = crate::nurbs_ops::evaluate_surface_d2(nurbs, u, v);
            (d2.du, d2.dv, d2.duu, d2.duv, d2.dvv, d2.normal)
        }
        _ => {
            let h = 1e-5;
            let c = surface.eval(u, v);
            let up = surface.eval(u + h, v);
            let um = surface.eval(u - h, v);
            let vp = surface.eval(u, v + h);
            let vm = surface.eval(u, v - h);
            let inv2h = 0.5 / h;
            (
                c.du,
                c.dv,
                (up.du - um.du) * inv2h,
                (up.dv - um.dv) * inv2h,
                (vp.dv - vm.dv) * inv2h,
                c.normal,
            )
        }
    };
    let normal = raw_normal.normalized()?;
    let first = du.dot(du);
    let cross = du.dot(dv);
    let second = dv.dot(dv);
    let det = first * second - cross * cross;
    if det.abs() <= f64::MIN_POSITIVE {
        return None;
    }
    let right = dir.dot(du);
    let left = dir.dot(dv);
    let u_dot = (right * second - left * cross) / det;
    let v_dot = (left * first - right * cross) / det;
    let l = duu.dot(normal);
    let m = duv.dot(normal);
    let n = dvv.dot(normal);
    let kappa = l * u_dot * u_dot + 2.0 * m * u_dot * v_dot + n * v_dot * v_dot;
    Some((normal, kappa))
}
