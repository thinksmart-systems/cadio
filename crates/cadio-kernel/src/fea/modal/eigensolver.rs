//! Pure-Rust generalized symmetric eigensolver (`K * phi = omega^2 * M * phi`).
//!
//! Zero external BLAS/LAPACK, zero `unsafe`, `wasm32`-clean, K0 bit-identical deterministic:
//! - Reverse Cuthill-McKee (RCM) bandwidth reduction + exact banded Cholesky factorization
//!   `K = L * L^T` for fast machine-precision shift-invert solves (automatic SSOR-PCG fallback
//!   for wide-bandwidth 3D meshes),
//! - Deterministic shift-invert subspace iteration with two-pass M-orthonormalization and
//!   Rayleigh-Ritz dense cyclic Jacobi eigensolver.

use std::collections::VecDeque;

use super::super::solver::{CsrMatrix, solve_pcg};
use super::super::types::FeaError;

/// Maximum RCM half-bandwidth for direct banded Cholesky factorization before falling back to PCG.
const MAX_BANDED_HALF_BANDWIDTH: usize = 900;

/// Solved generalized eigenpairs and convergence diagnostics.
#[derive(Clone, Debug)]
pub(crate) struct EigenSolution {
    /// Sorted ascending generalized eigenvalues `lambda_i = omega_i^2` (`rad^2 / s^2`).
    pub eigenvalues: Vec<f64>,
    /// Corresponding M-orthonormal eigenvectors (`phi_i^T M phi_j = delta_ij`) in free DOF space.
    pub eigenvectors: Vec<Vec<f64>>,
    pub iterations: usize,
    pub max_relative_residual: f64,
    pub max_orthogonality_error: f64,
}

/// Solve the lowest `num_modes` eigenpairs of `K * phi = lambda * M * phi` (`lambda = omega^2`).
pub(crate) fn solve_generalized_eigen(
    k: &CsrMatrix,
    m: &CsrMatrix,
    num_modes: usize,
    tolerance: f64,
    max_subspace_iters: usize,
    pcg_max_iters: usize,
) -> Result<EigenSolution, FeaError> {
    let n = k.n;
    if num_modes == 0 || num_modes > n {
        return Err(FeaError::InvalidMaterial {
            reason: format!(
                "requested `num_modes` ({num_modes}) must be in 1..={n} (free DOF count)"
            ),
        });
    }
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return Err(FeaError::SolverDidNotConverge {
            iterations: 0,
            relative_residual: f64::NAN,
            reason: "modal eigen-residual tolerance must be finite and > 0".to_owned(),
        });
    }

    let solver = LinearOp::prepare(k, pcg_max_iters)?;
    let q = (num_modes * 2 + 4).max(10).min(n);

    // Deterministic initial basis spanning low-frequency smooth spatial patterns (zero PRNG).
    let mut x: Vec<Vec<f64>> = (0..q).map(|j| deterministic_seed_vector(n, j)).collect();
    m_orthonormalize(m, &mut x)?;

    let mut y: Vec<Vec<f64>> = vec![vec![0.0_f64; n]; q];
    let mut mx = vec![0.0_f64; n];
    let mut kx = vec![0.0_f64; n];
    let mut eigenvalues = vec![0.0_f64; q];
    let mut last_residual = f64::INFINITY;
    let mut iters_done = 0usize;

    for iter in 1..=max_subspace_iters {
        iters_done = iter;

        // 1. Inverse power step: solve `K * Y_j = M * X_j` for each subspace column `j`.
        for j in 0..q {
            m.mul_vec(&x[j], &mut mx);
            y[j] = solver.solve(&mx)?;
        }

        // 2. Two-pass M-orthonormalization of `Y` -> `Q` so `Q^T M Q = I_q`.
        m_orthonormalize(m, &mut y)?;

        // 3. Rayleigh-Ritz projection: `K_red = Q^T K Q` (symmetric positive definite `q x q`).
        let mut kq: Vec<Vec<f64>> = vec![vec![0.0_f64; n]; q];
        for j in 0..q {
            k.mul_vec(&y[j], &mut kq[j]);
        }
        let mut k_red = vec![vec![0.0_f64; q]; q];
        for i in 0..q {
            for j in i..q {
                let val = dot(&y[i], &kq[j]);
                k_red[i][j] = val;
                k_red[j][i] = val;
            }
        }

        // 4. Dense symmetric cyclic Jacobi eigensolve on `K_red * Z = Z * Lambda` (ascending).
        let (ritz_vals, ritz_vecs) = jacobi_symmetric_eigen(&k_red)?;

        // 5. Rotate basis `X_new = Q * Z` (preserving exact M-orthonormality!).
        let mut x_next = vec![vec![0.0_f64; n]; q];
        for j in 0..q {
            for col in 0..q {
                let weight = ritz_vecs[col][j];
                if weight == 0.0 {
                    continue;
                }
                let q_col = &y[col];
                let dst = &mut x_next[j];
                for r in 0..n {
                    dst[r] += weight * q_col[r];
                }
            }
        }
        x = x_next;
        eigenvalues = ritz_vals;

        // 6. Compute exact relative eigen-residuals for the lowest `num_modes` modes.
        let mut max_res = 0.0_f64;
        for i in 0..num_modes {
            let lam = eigenvalues[i];
            if !lam.is_finite() || lam <= 0.0 {
                return Err(FeaError::UnderConstrained {
                    reason: format!(
                        "mode {} produced non-positive eigenvalue ({lam:.3e}); body may have an unconstrained rigid-body mode",
                        i + 1
                    ),
                });
            }
            k.mul_vec(&x[i], &mut kx);
            m.mul_vec(&x[i], &mut mx);
            let mut r_sq = 0.0_f64;
            let mut mx_sq = 0.0_f64;
            for r in 0..n {
                let diff = kx[r] - lam * mx[r];
                r_sq += diff * diff;
                mx_sq += mx[r] * mx[r];
            }
            let denom = lam * mx_sq.sqrt();
            let rel = if denom > 0.0 {
                r_sq.sqrt() / denom
            } else {
                f64::INFINITY
            };
            if rel > max_res {
                max_res = rel;
            }
        }
        last_residual = max_res;
        if max_res <= tolerance {
            break;
        }
    }

    if !last_residual.is_finite() || last_residual > tolerance {
        return Err(FeaError::SolverDidNotConverge {
            iterations: iters_done,
            relative_residual: last_residual,
            reason: format!(
                "modal subspace iteration did not reach eigen-residual tolerance {tolerance:.1e} within {max_subspace_iters} iterations"
            ),
        });
    }

    // Final M-orthonormalization & deterministic sign canonicalization for K0 bit-identity.
    let mut final_vecs: Vec<Vec<f64>> = x.into_iter().take(num_modes).collect();
    m_orthonormalize(m, &mut final_vecs)?;
    for v in &mut final_vecs {
        canonicalize_vector_sign(v);
    }

    // Verify exact mass-orthogonality `|phi_i^T M phi_j - delta_ij|`.
    let mut max_orth_err = 0.0_f64;
    for i in 0..num_modes {
        m.mul_vec(&final_vecs[i], &mut mx);
        for j in 0..num_modes {
            let target = if i == j { 1.0 } else { 0.0 };
            let err = (dot(&final_vecs[j], &mx) - target).abs();
            if err > max_orth_err {
                max_orth_err = err;
            }
        }
    }

    Ok(EigenSolution {
        eigenvalues: eigenvalues.into_iter().take(num_modes).collect(),
        eigenvectors: final_vecs,
        iterations: iters_done,
        max_relative_residual: last_residual,
        max_orthogonality_error: max_orth_err,
    })
}

enum LinearOp<'a> {
    Banded(BandedCholesky),
    Pcg { k: &'a CsrMatrix, max_iters: usize },
}

impl<'a> LinearOp<'a> {
    fn prepare(k: &'a CsrMatrix, pcg_max_iters: usize) -> Result<Self, FeaError> {
        let perm = reverse_cuthill_mckee(k);
        let mut inv_perm = vec![0usize; k.n];
        for (new_idx, &old_idx) in perm.iter().enumerate() {
            inv_perm[old_idx] = new_idx;
        }
        let bw = permuted_half_bandwidth(k, &inv_perm);
        if bw <= MAX_BANDED_HALF_BANDWIDTH
            && let Ok(chol) = BandedCholesky::factorize(k, perm, inv_perm, bw)
        {
            return Ok(Self::Banded(chol));
        }
        Ok(Self::Pcg {
            k,
            max_iters: pcg_max_iters,
        })
    }

    fn solve(&self, rhs: &[f64]) -> Result<Vec<f64>, FeaError> {
        match self {
            LinearOp::Banded(chol) => Ok(chol.solve(rhs)),
            LinearOp::Pcg { k, max_iters } => {
                let (sol, _) = solve_pcg(k, rhs, 1e-11, *max_iters)?;
                Ok(sol)
            }
        }
    }
}

/// Deterministic Reverse Cuthill-McKee (RCM) ordering minimizing CSR matrix half-bandwidth.
fn reverse_cuthill_mckee(a: &CsrMatrix) -> Vec<usize> {
    let n = a.n;
    if n == 0 {
        return Vec::new();
    }
    let degree = |u: usize| a.row_ptr[u + 1] - a.row_ptr[u];
    let mut visited = vec![false; n];
    let mut order = Vec::with_capacity(n);

    while order.len() < n {
        // Pick unvisited vertex of minimum degree (deterministic tie-break by lowest index).
        let Some(start) = (0..n)
            .filter(|&i| !visited[i])
            .min_by_key(|&i| (degree(i), i))
        else {
            break;
        };
        let mut queue = VecDeque::new();
        visited[start] = true;
        queue.push_back(start);

        while let Some(u) = queue.pop_front() {
            order.push(u);
            let mut neighbors: Vec<usize> = a.col_idx[a.row_ptr[u]..a.row_ptr[u + 1]]
                .iter()
                .copied()
                .filter(|&v| !visited[v])
                .collect();
            neighbors.sort_by_key(|&v| (degree(v), v));
            for v in neighbors {
                if !visited[v] {
                    visited[v] = true;
                    queue.push_back(v);
                }
            }
        }
    }

    order.reverse();
    order
}

fn permuted_half_bandwidth(a: &CsrMatrix, inv_perm: &[usize]) -> usize {
    let mut bw = 0usize;
    for r in 0..a.n {
        let nr = inv_perm[r];
        for &c in &a.col_idx[a.row_ptr[r]..a.row_ptr[r + 1]] {
            let nc = inv_perm[c];
            let diff = nr.abs_diff(nc);
            if diff > bw {
                bw = diff;
            }
        }
    }
    bw
}

/// Lower-triangular banded Cholesky factorization `P * K * P^T = L * L^T`.
struct BandedCholesky {
    n: usize,
    bw: usize,
    /// `perm[new] = old`
    perm: Vec<usize>,
    /// Stored row-by-row for `i in 0..n`, offset `d = i - j in 0..=bw` at `lower[i * (bw + 1) + d]`.
    lower: Vec<f64>,
}

impl BandedCholesky {
    fn factorize(
        k: &CsrMatrix,
        perm: Vec<usize>,
        inv_perm: Vec<usize>,
        bw: usize,
    ) -> Result<Self, FeaError> {
        let n = k.n;
        let stride = bw + 1;
        let mut lower = vec![0.0_f64; n.saturating_mul(stride)];

        for old_r in 0..n {
            let i = inv_perm[old_r];
            for idx in k.row_ptr[old_r]..k.row_ptr[old_r + 1] {
                let j = inv_perm[k.col_idx[idx]];
                if j <= i {
                    let d = i - j;
                    if d <= bw {
                        lower[i * stride + d] = k.values[idx];
                    }
                }
            }
        }

        for i in 0..n {
            let j_start = i.saturating_sub(bw);
            for j in j_start..i {
                let mut sum = lower[i * stride + (i - j)];
                let k_start = i.saturating_sub(bw);
                let row_i = i * stride;
                let row_j = j * stride;
                for m in k_start..j {
                    sum -= lower[row_i + (i - m)] * lower[row_j + (j - m)];
                }
                lower[row_i + (i - j)] = sum / lower[row_j];
            }
            let mut diag = lower[i * stride];
            let row_i = i * stride;
            for m in j_start..i {
                let l_im = lower[row_i + (i - m)];
                diag -= l_im * l_im;
            }
            if !diag.is_finite() || diag <= 1e-24 {
                return Err(FeaError::UnderConstrained {
                    reason: format!(
                        "banded Cholesky encountered non-positive pivot ({diag:.3e}) at row {i}"
                    ),
                });
            }
            lower[row_i] = diag.sqrt();
        }

        Ok(Self { n, bw, perm, lower })
    }

    fn solve(&self, rhs: &[f64]) -> Vec<f64> {
        let n = self.n;
        let stride = self.bw + 1;
        let mut z = vec![0.0_f64; n];

        // Permute RHS and forward solve `L * z = P * rhs`.
        for i in 0..n {
            let mut sum = rhs[self.perm[i]];
            let j_start = i.saturating_sub(self.bw);
            let row_i = i * stride;
            for j in j_start..i {
                sum -= self.lower[row_i + (i - j)] * z[j];
            }
            z[i] = sum / self.lower[row_i];
        }

        // Backward solve `L^T * y = z`.
        for i in (0..n).rev() {
            let mut sum = z[i];
            let k_end = (i + self.bw).min(n - 1);
            for k in (i + 1)..=k_end {
                sum -= self.lower[k * stride + (k - i)] * z[k];
            }
            z[i] = sum / self.lower[i * stride];
        }

        // Unpermute back to original free DOF ordering.
        let mut x = vec![0.0_f64; n];
        for i in 0..n {
            x[self.perm[i]] = z[i];
        }
        x
    }
}

/// Deterministic smooth spatial seed vector (zero PRNG, K0 bit-identical).
fn deterministic_seed_vector(n: usize, col: usize) -> Vec<f64> {
    let mut v = vec![0.0_f64; n];
    let comp_target = col % 3;
    let harmonic = (col / 3 + 1) as f64;
    let n_f = (n.max(1)) as f64;
    for (i, slot) in v.iter_mut().enumerate() {
        let t = (i as f64 + 0.5) / n_f;
        let base =
            (std::f64::consts::PI * harmonic * t).sin() + 0.17 * (t * (col as f64 + 1.3)).cos();
        *slot = if i % 3 == comp_target {
            base + 0.25
        } else {
            0.05 * base
        };
    }
    v
}

/// Two-pass Modified Gram-Schmidt M-orthonormalization ensuring `|v_i^T M v_j - delta_ij| <= 1e-13`.
fn m_orthonormalize(m: &CsrMatrix, vecs: &mut [Vec<f64>]) -> Result<(), FeaError> {
    let n = m.n;
    let mut mv = vec![0.0_f64; n];

    for j in 0..vecs.len() {
        // Two passes eliminate floating-point loss of orthogonality.
        for _pass in 0..2 {
            m.mul_vec(&vecs[j], &mut mv);
            for i in 0..j {
                let proj = dot(&vecs[i], &mv);
                if proj != 0.0 {
                    for r in 0..n {
                        vecs[j][r] -= proj * vecs[i][r];
                    }
                }
            }
        }
        m.mul_vec(&vecs[j], &mut mv);
        let norm_sq = dot(&vecs[j], &mv);
        if !norm_sq.is_finite() || norm_sq <= 1e-30 {
            // Re-seed deterministically with canonical unit basis vector if column became dependent.
            let pivot = (j * 7 + 3) % n;
            vecs[j].fill(0.0);
            vecs[j][pivot] = 1.0;
            for _pass in 0..2 {
                m.mul_vec(&vecs[j], &mut mv);
                for i in 0..j {
                    let proj = dot(&vecs[i], &mv);
                    for r in 0..n {
                        vecs[j][r] -= proj * vecs[i][r];
                    }
                }
            }
            m.mul_vec(&vecs[j], &mut mv);
            let retry_sq = dot(&vecs[j], &mv);
            if !retry_sq.is_finite() || retry_sq <= 1e-30 {
                return Err(FeaError::SolverDidNotConverge {
                    iterations: 0,
                    relative_residual: f64::NAN,
                    reason: "subspace basis collapsed during M-orthonormalization".to_owned(),
                });
            }
            let inv = 1.0 / retry_sq.sqrt();
            for slot in &mut vecs[j] {
                *slot *= inv;
            }
        } else {
            let inv = 1.0 / norm_sq.sqrt();
            for slot in &mut vecs[j] {
                *slot *= inv;
            }
        }
    }
    Ok(())
}

/// Pure-Rust dense symmetric cyclic Jacobi eigensolver returning ascending `(eigenvalues, eigenvectors)`.
fn jacobi_symmetric_eigen(matrix: &[Vec<f64>]) -> Result<(Vec<f64>, Vec<Vec<f64>>), FeaError> {
    let q = matrix.len();
    let mut a = matrix.to_vec();
    let mut v = vec![vec![0.0_f64; q]; q];
    for (i, row) in v.iter_mut().enumerate() {
        row[i] = 1.0;
    }

    let max_sweeps = 120usize;
    for _sweep in 0..max_sweeps {
        let mut max_off = 0.0_f64;
        for p in 0..q {
            for r in (p + 1)..q {
                let off = a[p][r].abs();
                if off > max_off {
                    max_off = off;
                }
            }
        }
        let diag_scale = (0..q).map(|i| a[i][i].abs()).fold(1.0_f64, f64::max);
        if max_off <= 1e-14 * diag_scale {
            break;
        }

        for p in 0..q {
            for r in (p + 1)..q {
                let apr = a[p][r];
                if apr.abs() <= 1e-16 * diag_scale {
                    continue;
                }
                let app = a[p][p];
                let arr = a[r][r];
                let tau = (arr - app) / (2.0 * apr);
                let t = if tau >= 0.0 {
                    1.0 / (tau + (1.0 + tau * tau).sqrt())
                } else {
                    -1.0 / (-tau + (1.0 + tau * tau).sqrt())
                };
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = t * c;

                a[p][p] = app - t * apr;
                a[r][r] = arr + t * apr;
                a[p][r] = 0.0;
                a[r][p] = 0.0;

                for k in 0..q {
                    if k == p || k == r {
                        continue;
                    }
                    let akp = a[k][p];
                    let akr = a[k][r];
                    a[k][p] = c * akp - s * akr;
                    a[p][k] = a[k][p];
                    a[k][r] = s * akp + c * akr;
                    a[r][k] = a[k][r];
                }

                for row in &mut v {
                    let vp = row[p];
                    let vr = row[r];
                    row[p] = c * vp - s * vr;
                    row[r] = s * vp + c * vr;
                }
            }
        }
    }

    let mut order: Vec<usize> = (0..q).collect();
    order.sort_by(|&i, &j| a[i][i].total_cmp(&a[j][j]).then_with(|| i.cmp(&j)));

    let vals: Vec<f64> = order.iter().map(|&i| a[i][i]).collect();
    let mut vecs = vec![vec![0.0_f64; q]; q];
    for row in 0..q {
        for (new_col, &old_col) in order.iter().enumerate() {
            vecs[row][new_col] = v[row][old_col];
        }
    }
    Ok((vals, vecs))
}

fn canonicalize_vector_sign(v: &mut [f64]) {
    let mut best_idx = 0usize;
    let mut best_abs = 0.0_f64;
    for (i, &val) in v.iter().enumerate() {
        let a = val.abs();
        if a > best_abs {
            best_abs = a;
            best_idx = i;
        }
    }
    if best_abs > 0.0 && v[best_idx] < 0.0 {
        for slot in v.iter_mut() {
            *slot = -*slot;
        }
    }
}

#[inline]
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut sum = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        sum += x * y;
    }
    sum
}
