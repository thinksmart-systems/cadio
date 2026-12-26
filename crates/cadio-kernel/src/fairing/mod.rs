//! Pure-Rust Class-A variational NURBS fairing and G1/G2/G3 surface continuity matching.
//!
//! - [`curve::fair_curve`] minimizes bending energy `∫ ||C''(t)||^2 dt` under `C0`/`G1`/`G2`
//!   boundary locks and a strict evaluated maximum deviation bound `delta_max`, verified with
//!   `cadio_kernel::curvature_comb`.
//! - [`surface::fair_surface`] minimizes thin-plate energy
//!   `∬ (||S_uu||^2 + 2 ||S_uv||^2 + ||S_vv||^2) du dv` under `C0`/`G1`/`G2` boundary locks and
//!   strict evaluated `delta_max`, verified with `cadio_kernel::curvature_comb`.
//! - [`continuity::match_surface_continuity`] matches a target `NurbsSurface` boundary to an
//!   analytic (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`) or `NurbsSurface` reference up to
//!   `G1`, `G2`, or `G3` continuity with quantitative [`SurfaceMatchReport`] verification.

pub mod body_ops;
pub mod continuity;
pub mod curve;
mod deviation;
pub mod surface;

pub use body_ops::{match_body_faces, measure_body_face_continuity};
pub use cadio_model::{FairingBoundaryConstraint, SurfaceBoundarySide, SurfaceContinuityOrder};
pub use continuity::{
    AchievedContinuity, MatchReference, MatchSurfaceRequest, MatchSurfaceResult,
    SurfaceMatchReport, match_surface_continuity, measure_surface_continuity,
};
pub use curve::{
    FairCurveOptions, FairCurveReport, curve_bending_energy, curve_to_wire_body, fair_curve,
};
pub use surface::{
    FairSurfaceOptions, FairSurfaceReport, fair_body_face, fair_surface, surface_thin_plate_energy,
};

use cadio_model::{NurbsCurve, NurbsSurface, Point3, Vector3};

/// 6-point Gauss-Legendre quadrature nodes on `[-1, 1]` (exact for polynomials up to degree 11).
pub(super) const GAUSS6_NODES: [f64; 6] = [
    -0.932_469_514_203_152,
    -0.661_209_386_466_264_5,
    -0.238_619_186_083_196_9,
    0.238_619_186_083_196_9,
    0.661_209_386_466_264_5,
    0.932_469_514_203_152,
];

/// 6-point Gauss-Legendre quadrature weights on `[-1, 1]`.
pub(super) const GAUSS6_WEIGHTS: [f64; 6] = [
    0.171_324_492_379_170_36,
    0.360_761_573_048_138_6,
    0.467_913_934_572_691_04,
    0.467_913_934_572_691_04,
    0.360_761_573_048_138_6,
    0.171_324_492_379_170_36,
];

/// Exact 3rd-order derivatives of a rational or polynomial NURBS curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveDerivatives3 {
    pub point: Point3,
    pub d1: Vector3,
    pub d2: Vector3,
    pub d3: Vector3,
}

/// Exact 3rd-order partial derivatives of a surface at `(u, v)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceDerivatives3 {
    pub point: Point3,
    pub du: Vector3,
    pub dv: Vector3,
    pub duu: Vector3,
    pub duv: Vector3,
    pub dvv: Vector3,
    pub duuu: Vector3,
    pub duuv: Vector3,
    pub duvv: Vector3,
    pub dvvv: Vector3,
    pub normal: Vector3,
}

/// Check that a knot vector is clamped (`degree + 1` equal knots at both domain endpoints).
pub(super) fn is_clamped_knots(knots: &[f64], degree: usize, n_ctrl: usize) -> bool {
    if knots.len() != n_ctrl + degree + 1 {
        return false;
    }
    let a = knots[degree];
    let b = knots[n_ctrl];
    knots[..=degree].iter().all(|&k| (k - a).abs() <= 1e-12)
        && knots[n_ctrl..].iter().all(|&k| (k - b).abs() <= 1e-12)
}

/// Check that a [`NurbsSurface`] has clamped knot vectors in both `u` and `v`.
pub(super) fn is_clamped_nurbs_surface(surface: &NurbsSurface) -> bool {
    !surface.control.is_empty()
        && !surface.control[0].is_empty()
        && is_clamped_knots(&surface.knots_u, surface.degree_u, surface.control.len())
        && is_clamped_knots(&surface.knots_v, surface.degree_v, surface.control[0].len())
}

/// Distinct non-empty knot spans `(u_a, u_b)` covering `[knots[degree], knots[n_ctrl]]`.
pub(super) fn knot_spans(knots: &[f64], degree: usize, n_ctrl: usize) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for i in degree..n_ctrl {
        let a = knots[i];
        let b = knots[i + 1];
        if b - a > 1e-14 {
            out.push((a, b));
        }
    }
    out
}

/// Knot span index `span` satisfying `knots[span] <= t < knots[span + 1]` (clamped to domain).
pub(super) fn find_span(knots: &[f64], degree: usize, n_ctrl: usize, t: f64) -> usize {
    if t >= knots[n_ctrl] {
        return n_ctrl - 1;
    }
    if t <= knots[degree] {
        return degree;
    }
    let mut low = degree;
    let mut high = n_ctrl;
    let mut mid = (low + high) / 2;
    while t < knots[mid] || t >= knots[mid + 1] {
        if t < knots[mid] {
            high = mid;
        } else {
            low = mid;
        }
        mid = (low + high) / 2;
        if mid == low {
            break;
        }
    }
    mid
}

/// Exact B-spline basis functions and derivatives up to order `n_deriv` on `span` at `t`
/// (Algorithm A2.3, Piegl & Tiller).
///
/// Returns `ders[k][j] = d^k / dt^k N_{span - degree + j, degree}(t)` for `0 <= k <= n_deriv`
/// and `0 <= j <= degree`.
pub(super) fn ders_basis_funs(
    knots: &[f64],
    degree: usize,
    span: usize,
    t: f64,
    n_deriv: usize,
) -> Vec<Vec<f64>> {
    let p = degree;
    let max_k = n_deriv.min(p);
    let mut ndu = vec![vec![0.0; p + 1]; p + 1];
    let mut left = vec![0.0; p + 1];
    let mut right = vec![0.0; p + 1];
    ndu[0][0] = 1.0;

    for j in 1..=p {
        left[j] = t - knots[span + 1 - j];
        right[j] = knots[span + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            ndu[j][r] = right[r + 1] + left[j - r];
            let temp = if ndu[j][r].abs() <= f64::MIN_POSITIVE {
                0.0
            } else {
                ndu[r][j - 1] / ndu[j][r]
            };
            ndu[r][j] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        ndu[j][j] = saved;
    }

    let mut ders = vec![vec![0.0; p + 1]; n_deriv + 1];
    for j in 0..=p {
        ders[0][j] = ndu[j][p];
    }

    let mut a = [vec![0.0; p + 1], vec![0.0; p + 1]];
    for r in 0..=p {
        let mut s1 = 0usize;
        let mut s2 = 1usize;
        a[0][0] = 1.0;
        for k in 1..=max_k {
            let mut d = 0.0;
            let rk = r as isize - k as isize;
            let pk = p as isize - k as isize;
            if r >= k {
                let denom = ndu[(pk + 1) as usize][rk as usize];
                a[s2][0] = if denom.abs() <= f64::MIN_POSITIVE {
                    0.0
                } else {
                    a[s1][0] / denom
                };
                d = a[s2][0] * ndu[rk as usize][pk as usize];
            }
            let j1 = if rk >= -1 { 1 } else { (-rk) as usize };
            let j2 = if (r as isize - 1) <= pk { k - 1 } else { p - r };
            for j in j1..=j2 {
                let idx = (rk + j as isize) as usize;
                let denom = ndu[(pk + 1) as usize][idx];
                a[s2][j] = if denom.abs() <= f64::MIN_POSITIVE {
                    0.0
                } else {
                    (a[s1][j] - a[s1][j - 1]) / denom
                };
                d += a[s2][j] * ndu[idx][pk as usize];
            }
            if (r as isize) <= pk {
                let denom = ndu[(pk + 1) as usize][r];
                a[s2][k] = if denom.abs() <= f64::MIN_POSITIVE {
                    0.0
                } else {
                    -a[s1][k - 1] / denom
                };
                d += a[s2][k] * ndu[r][pk as usize];
            }
            ders[k][r] = d;
            std::mem::swap(&mut s1, &mut s2);
        }
    }

    let mut factor = p as f64;
    for k in 1..=max_k {
        for slot in &mut ders[k] {
            *slot *= factor;
        }
        factor *= (p - k) as f64;
    }

    ders
}

/// Exact rational basis functions `(R, R', R'')` for the `p + 1` active control points on `span`.
pub(super) fn rational_curve_basis_d2(
    knots: &[f64],
    weights: &[f64],
    degree: usize,
    span: usize,
    t: f64,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let ders = ders_basis_funs(knots, degree, span, t, 2);
    let mut w0 = 0.0;
    let mut w1 = 0.0;
    let mut w2 = 0.0;
    for j in 0..=degree {
        let wi = weights[span - degree + j];
        w0 += wi * ders[0][j];
        w1 += wi * ders[1][j];
        w2 += wi * ders[2][j];
    }
    let inv_w = if w0.abs() > f64::MIN_POSITIVE {
        1.0 / w0
    } else {
        1.0
    };
    let mut r0 = vec![0.0; degree + 1];
    let mut r1 = vec![0.0; degree + 1];
    let mut r2 = vec![0.0; degree + 1];
    for j in 0..=degree {
        let wi = weights[span - degree + j];
        let b0 = wi * ders[0][j] * inv_w;
        let b1 = (wi * ders[1][j] - b0 * w1) * inv_w;
        let b2 = (wi * ders[2][j] - 2.0 * b1 * w1 - b0 * w2) * inv_w;
        r0[j] = b0;
        r1[j] = b1;
        r2[j] = b2;
    }
    (r0, r1, r2)
}

/// Exact 3rd-order derivatives of a rational or polynomial [`NurbsCurve`] at `t`.
pub fn evaluate_curve_d3(curve: &NurbsCurve, t: f64) -> CurveDerivatives3 {
    let [low, high] = curve.domain();
    let t = t.clamp(low, high);
    let p = curve.degree;
    let n = curve.control.len();
    let span = find_span(&curve.knots, p, n, t);
    let ders = ders_basis_funs(&curve.knots, p, span, t, 3);

    let mut aw = [[0.0; 4]; 4];
    for k in 0..=3 {
        for j in 0..=p {
            let idx = span - p + j;
            let b = ders[k][j];
            let w = curve.weights[idx];
            let pt = curve.control[idx];
            aw[k][0] += b * pt.x * w;
            aw[k][1] += b * pt.y * w;
            aw[k][2] += b * pt.z * w;
            aw[k][3] += b * w;
        }
    }

    let w0 = aw[0][3];
    let inv_w = if w0.abs() > f64::MIN_POSITIVE {
        1.0 / w0
    } else {
        1.0
    };
    let c0 = Vector3::new(aw[0][0], aw[0][1], aw[0][2]) * inv_w;
    let c1 = (Vector3::new(aw[1][0], aw[1][1], aw[1][2]) - c0 * aw[1][3]) * inv_w;
    let c2 = (Vector3::new(aw[2][0], aw[2][1], aw[2][2]) - c1 * (2.0 * aw[1][3]) - c0 * aw[2][3])
        * inv_w;
    let c3 = (Vector3::new(aw[3][0], aw[3][1], aw[3][2])
        - c2 * (3.0 * aw[1][3])
        - c1 * (3.0 * aw[2][3])
        - c0 * aw[3][3])
        * inv_w;

    CurveDerivatives3 {
        point: Point3::new(c0.x, c0.y, c0.z),
        d1: c1,
        d2: c2,
        d3: c3,
    }
}

/// Exact 3rd-order partial derivatives of a rational or polynomial [`NurbsSurface`] at `(u, v)`.
pub fn evaluate_surface_d3(surface: &NurbsSurface, u: f64, v: f64) -> SurfaceDerivatives3 {
    let ([u0, u1], [v0, v1]) = surface.domain();
    let u = u.clamp(u0, u1);
    let v = v.clamp(v0, v1);
    let pu = surface.degree_u;
    let pv = surface.degree_v;
    let nu = surface.control.len();
    let nv = surface.control[0].len();
    let span_u = find_span(&surface.knots_u, pu, nu, u);
    let span_v = find_span(&surface.knots_v, pv, nv, v);
    let du_b = ders_basis_funs(&surface.knots_u, pu, span_u, u, 3);
    let dv_b = ders_basis_funs(&surface.knots_v, pv, span_v, v, 3);

    // Homogeneous derivatives H[ku][kv] for ku + kv <= 3.
    let mut h = [[[0.0; 4]; 4]; 4];
    for ku in 0..=3 {
        for kv in 0..=(3 - ku) {
            let mut acc = [0.0; 4];
            for ju in 0..=pu {
                let bu = du_b[ku][ju];
                let row = span_u - pu + ju;
                for jv in 0..=pv {
                    let b = bu * dv_b[kv][jv];
                    let col = span_v - pv + jv;
                    let w = surface.weights[row][col];
                    let pt = surface.control[row][col];
                    acc[0] += b * pt.x * w;
                    acc[1] += b * pt.y * w;
                    acc[2] += b * pt.z * w;
                    acc[3] += b * w;
                }
            }
            h[ku][kv] = acc;
        }
    }

    let binom = |n: usize, k: usize| -> f64 {
        match (n, k) {
            (_, 0) => 1.0,
            (n, k) if k == n => 1.0,
            (2, 1) => 2.0,
            (3, 1) | (3, 2) => 3.0,
            _ => 0.0,
        }
    };

    let w0 = h[0][0][3];
    let inv_w = if w0.abs() > f64::MIN_POSITIVE {
        1.0 / w0
    } else {
        1.0
    };
    let mut s = [[Vector3::ZERO; 4]; 4];
    for total in 0..=3 {
        for ku in 0..=total {
            let kv = total - ku;
            let mut num = Vector3::new(h[ku][kv][0], h[ku][kv][1], h[ku][kv][2]);
            for i in 0..=ku {
                for j in 0..=kv {
                    if i == 0 && j == 0 {
                        continue;
                    }
                    let coeff = binom(ku, i) * binom(kv, j);
                    num = num - s[ku - i][kv - j] * (coeff * h[i][j][3]);
                }
            }
            s[ku][kv] = num * inv_w;
        }
    }

    let p = s[0][0];
    let du = s[1][0];
    let dv = s[0][1];
    let normal = du.cross(dv).normalized().unwrap_or(Vector3::ZERO);

    SurfaceDerivatives3 {
        point: Point3::new(p.x, p.y, p.z),
        du,
        dv,
        duu: s[2][0],
        duv: s[1][1],
        dvv: s[0][2],
        duuu: s[3][0],
        duuv: s[2][1],
        duvv: s[1][2],
        dvvv: s[0][3],
        normal,
    }
}

/// Greville abscissae for a clamped B-spline knot vector.
pub(super) fn greville_abscissae(knots: &[f64], degree: usize) -> Vec<f64> {
    let n = knots.len() - degree - 1;
    (0..n)
        .map(|i| {
            if degree == 0 {
                knots[i]
            } else {
                knots[i + 1..=i + degree].iter().sum::<f64>() / degree as f64
            }
        })
        .collect()
}

/// Full basis row `[N_{0,p}(t), ..., N_{n-1,p}(t)]` evaluated at `t`.
pub(super) fn basis_row(knots: &[f64], degree: usize, n_ctrl: usize, t: f64) -> Vec<f64> {
    let span = find_span(knots, degree, n_ctrl, t);
    let ders = ders_basis_funs(knots, degree, span, t, 0);
    let mut row = vec![0.0; n_ctrl];
    for j in 0..=degree {
        row[span - degree + j] = ders[0][j];
    }
    row
}

/// Pure-Rust deterministic Cholesky factorization (`A = L L^T`) for SPD systems with multiple RHS.
///
/// `rhs` is indexed as `rhs[col][row]`.
pub(super) fn cholesky_solve_multi(a: &[Vec<f64>], rhs: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = a.len();
    if n == 0 {
        return Some(vec![Vec::new(); rhs.len()]);
    }
    let mut l = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let mut sum = a[i][j];
            for k in 0..j {
                sum -= l[i][k] * l[j][k];
            }
            if i == j {
                if !sum.is_finite() || sum <= 1e-18 {
                    return None;
                }
                l[i][j] = sum.sqrt();
            } else {
                l[i][j] = sum / l[j][j];
            }
        }
    }

    let mut solutions = Vec::with_capacity(rhs.len());
    for b in rhs {
        if b.len() != n {
            return None;
        }
        let mut y = vec![0.0; n];
        for i in 0..n {
            let mut sum = b[i];
            for k in 0..i {
                sum -= l[i][k] * y[k];
            }
            y[i] = sum / l[i][i];
        }
        let mut x = vec![0.0; n];
        for i in (0..n).rev() {
            let mut sum = y[i];
            for k in (i + 1)..n {
                sum -= l[k][i] * x[k];
            }
            x[i] = sum / l[i][i];
        }
        solutions.push(x);
    }
    Some(solutions)
}

/// Pure-Rust deterministic Jacobi-preconditioned Conjugate Gradient solver for SPD systems.
pub(super) fn pcg_solve(
    n: usize,
    matvec: impl Fn(&[f64]) -> Vec<f64>,
    diag: &[f64],
    b: &[f64],
    tol: f64,
    max_iter: usize,
) -> Vec<f64> {
    let mut x = vec![0.0; n];
    let mut r = b.to_vec();
    let b_norm = dot_slice(b, b).sqrt();
    if b_norm <= 1e-15 {
        return x;
    }
    let inv_diag: Vec<f64> = diag
        .iter()
        .map(|&d| if d > 1e-15 { 1.0 / d } else { 1.0 })
        .collect();
    let mut z: Vec<f64> = r.iter().zip(&inv_diag).map(|(&ri, &di)| ri * di).collect();
    let mut p = z.clone();
    let mut rz = dot_slice(&r, &z);

    for _ in 0..max_iter {
        let ap = matvec(&p);
        let pap = dot_slice(&p, &ap);
        if !pap.is_finite() || pap <= 1e-24 {
            break;
        }
        let alpha = rz / pap;
        for i in 0..n {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
        }
        if dot_slice(&r, &r).sqrt() <= tol * b_norm {
            break;
        }
        for i in 0..n {
            z[i] = r[i] * inv_diag[i];
        }
        let rz_new = dot_slice(&r, &z);
        if rz.abs() <= 1e-30 {
            break;
        }
        let beta = rz_new / rz;
        for i in 0..n {
            p[i] = z[i] + beta * p[i];
        }
        rz = rz_new;
    }
    x
}

fn dot_slice(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Dense Gaussian elimination with partial pivoting for multiple RHS columns (`rhs[row][col]`).
pub(super) fn solve_dense_linear(
    mut a: Vec<Vec<f64>>,
    mut rhs: Vec<[f64; 3]>,
) -> Option<Vec<[f64; 3]>> {
    let n = a.len();
    if n == 0 || rhs.len() != n {
        return None;
    }
    for col in 0..n {
        let mut pivot = col;
        for row in (col + 1)..n {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        if !a[pivot][col].is_finite() || a[pivot][col].abs() <= 1e-15 {
            return None;
        }
        a.swap(col, pivot);
        rhs.swap(col, pivot);
        let diag = a[col][col];
        for row in (col + 1)..n {
            let factor = a[row][col] / diag;
            if factor == 0.0 {
                continue;
            }
            let (head, tail) = a.split_at_mut(row);
            for (dst, src) in tail[0].iter_mut().zip(head[col].iter()).skip(col) {
                *dst -= factor * *src;
            }
            let (r_head, r_tail) = rhs.split_at_mut(row);
            for axis in 0..3 {
                r_tail[0][axis] -= factor * r_head[col][axis];
            }
        }
    }
    for col in (0..n).rev() {
        let diag = a[col][col];
        for axis in 0..3 {
            rhs[col][axis] /= diag;
        }
        for row in 0..col {
            let factor = a[row][col];
            if factor == 0.0 {
                continue;
            }
            let (r_head, r_tail) = rhs.split_at_mut(col);
            for axis in 0..3 {
                r_head[row][axis] -= factor * r_tail[0][axis];
            }
        }
    }
    Some(rhs)
}
