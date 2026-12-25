//! Deterministic pure-Rust thin Singular Value Decomposition (`A = U * Sigma * V^T`).
//!
//! Uses one-sided Hestenes-Jacobi orthogonalization with fixed cyclic sweep ordering so small
//! singular values keep full relative precision (unlike normal-equation `A^T A` methods), with
//! zero external BLAS/LAPACK dependencies, zero `unsafe`, and full `wasm32` compatibility.

use super::linalg::{DenseMatrix, dot, norm};

const MAX_JACOBI_SWEEPS: usize = 60;
const JACOBI_ORTHO_TOL: f64 = 1e-15;
const ZERO_SV_TOL: f64 = 1e-14;

/// Default relative singular-value rank threshold `1e-8 * max(m, n)` per Wave 3B design.
pub fn default_svd_rel_tol(rows: usize, cols: usize) -> f64 {
    1e-8 * (rows.max(cols).max(1) as f64)
}

/// Thin SVD factorization `A = U * diag(singular_values) * V^T` of an `m x n` matrix.
///
/// With `k = min(m, n)`:
/// - `u` has shape `m x k` with orthonormal columns (`U^T U = I_k`)
/// - `singular_values` has length `k` sorted descending (`sigma_0 >= sigma_1 >= ... >= 0`)
/// - `v` has shape `n x k` with orthonormal columns (`V^T V = I_k`)
#[derive(Clone, Debug, PartialEq)]
pub struct ThinSvd {
    pub u: DenseMatrix,
    pub singular_values: Vec<f64>,
    pub v: DenseMatrix,
    pub rows: usize,
    pub cols: usize,
}

impl ThinSvd {
    /// Compute the deterministic thin SVD of `matrix`.
    pub fn decompose(matrix: &DenseMatrix) -> Self {
        thin_svd(matrix)
    }

    /// Numerical rank `|{ i : sigma_i > rel_tol * sigma_max }|`.
    pub fn rank(&self, rel_tol: f64) -> usize {
        let Some(&smax) = self.singular_values.first() else {
            return 0;
        };
        if !smax.is_finite() || smax <= ZERO_SV_TOL {
            return 0;
        }
        let cutoff = rel_tol.max(0.0) * smax;
        self.singular_values
            .iter()
            .filter(|&&sigma| sigma > cutoff)
            .count()
    }

    /// Numerical rank using [`default_svd_rel_tol`].
    pub fn default_rank(&self) -> usize {
        self.rank(default_svd_rel_tol(self.rows, self.cols))
    }

    /// Absolute singular-value cutoff `rel_tol * sigma_max` used for rank classification.
    pub fn cutoff(&self, rel_tol: f64) -> f64 {
        self.singular_values
            .first()
            .copied()
            .filter(|s| s.is_finite() && *s > ZERO_SV_TOL)
            .map_or(0.0, |smax| rel_tol.max(0.0) * smax)
    }

    /// Condition number `sigma_max / sigma_min_nonzero` over numerically active singular values.
    pub fn condition_number(&self, rel_tol: f64) -> Option<f64> {
        let r = self.rank(rel_tol);
        if r == 0 {
            return None;
        }
        let smax = self.singular_values[0];
        let smin = self.singular_values[r - 1];
        if smin > 0.0 && smax.is_finite() {
            Some(smax / smin)
        } else {
            None
        }
    }

    /// Orthonormal basis of the right nullspace `ker(A) <= R^cols` (dimension `cols - rank`).
    pub fn right_nullspace(&self, rel_tol: f64) -> Vec<Vec<f64>> {
        let r = self.rank(rel_tol);
        complete_orthonormal_complement(&self.v, self.cols, r)
    }

    /// Orthonormal basis of the left nullspace `ker(A^T) <= R^rows` (dimension `rows - rank`).
    pub fn left_nullspace(&self, rel_tol: f64) -> Vec<Vec<f64>> {
        let r = self.rank(rel_tol);
        complete_orthonormal_complement(&self.u, self.rows, r)
    }

    /// Tikhonov-damped least-squares solution `sum_i (sigma_i / (sigma_i^2 + damping)) (u_i^T rhs) v_i`.
    pub fn solve_damped(&self, rhs: &[f64], damping: f64) -> Vec<f64> {
        assert_eq!(
            rhs.len(),
            self.rows,
            "SVD rhs length does not match matrix row count"
        );
        let mut out = vec![0.0; self.cols];
        let k = self.singular_values.len();
        let lambda = damping.max(0.0);
        let cutoff = if lambda == 0.0 {
            self.cutoff(default_svd_rel_tol(self.rows, self.cols))
        } else {
            0.0
        };
        for (i, &sigma) in self.singular_values.iter().enumerate().take(k) {
            if sigma <= cutoff || sigma == 0.0 {
                continue;
            }
            let u_dot_b: f64 = (0..self.rows).map(|r| self.u.get(r, i) * rhs[r]).sum();
            let weight = (sigma / (sigma * sigma + lambda)) * u_dot_b;
            for (c, slot) in out.iter_mut().enumerate() {
                *slot += weight * self.v.get(c, i);
            }
        }
        out
    }

    /// Minimum-norm pseudoinverse product `A^+ rhs` dropping singular values `<= rel_tol * sigma_max`.
    pub fn pseudoinverse_mul(&self, rhs: &[f64], rel_tol: f64) -> Vec<f64> {
        assert_eq!(
            rhs.len(),
            self.rows,
            "SVD rhs length does not match matrix row count"
        );
        let mut out = vec![0.0; self.cols];
        let r = self.rank(rel_tol);
        for i in 0..r {
            let sigma = self.singular_values[i];
            let u_dot_b: f64 = (0..self.rows)
                .map(|row| self.u.get(row, i) * rhs[row])
                .sum();
            let coeff = u_dot_b / sigma;
            for (c, slot) in out.iter_mut().enumerate() {
                *slot += coeff * self.v.get(c, i);
            }
        }
        out
    }

    /// Minimum-norm least-squares solution of `A^T y = rhs` (used for KKT dual multipliers).
    pub fn solve_transpose_least_squares(&self, rhs: &[f64], rel_tol: f64) -> Vec<f64> {
        assert_eq!(
            rhs.len(),
            self.cols,
            "SVD transpose rhs length does not match matrix column count"
        );
        let mut out = vec![0.0; self.rows];
        let r = self.rank(rel_tol);
        for i in 0..r {
            let sigma = self.singular_values[i];
            let v_dot_b: f64 = (0..self.cols)
                .map(|col| self.v.get(col, i) * rhs[col])
                .sum();
            let coeff = v_dot_b / sigma;
            for (row, slot) in out.iter_mut().enumerate() {
                *slot += coeff * self.u.get(row, i);
            }
        }
        out
    }

    /// Reconstruct `U * Sigma * V^T` for numerical verification.
    pub fn reconstruct(&self) -> DenseMatrix {
        let mut out = DenseMatrix::zeros(self.rows, self.cols);
        let k = self.singular_values.len();
        for row in 0..self.rows {
            for col in 0..self.cols {
                let mut sum = 0.0;
                for (i, &sigma) in self.singular_values.iter().enumerate().take(k) {
                    sum += self.u.get(row, i) * sigma * self.v.get(col, i);
                }
                out.set(row, col, sum);
            }
        }
        out
    }
}

/// Compute the deterministic pure-Rust thin SVD `A = U * Sigma * V^T` of `matrix`.
pub fn thin_svd(matrix: &DenseMatrix) -> ThinSvd {
    let rows = matrix.rows();
    let cols = matrix.cols();
    if rows == 0 || cols == 0 {
        return ThinSvd {
            u: DenseMatrix::zeros(rows, 0),
            singular_values: Vec::new(),
            v: DenseMatrix::zeros(cols, 0),
            rows,
            cols,
        };
    }

    if rows >= cols {
        let (u, singular_values, v) = jacobi_tall(matrix);
        ThinSvd {
            u,
            singular_values,
            v,
            rows,
            cols,
        }
    } else {
        let transposed = matrix.transpose();
        let (v, singular_values, u) = jacobi_tall(&transposed);
        ThinSvd {
            u,
            singular_values,
            v,
            rows,
            cols,
        }
    }
}

/// One-sided Hestenes-Jacobi SVD for a matrix `A` with `rows >= cols`.
/// Returns `(U: rows x cols, singular_values: len cols, V: cols x cols)`.
fn jacobi_tall(matrix: &DenseMatrix) -> (DenseMatrix, Vec<f64>, DenseMatrix) {
    let m = matrix.rows();
    let n = matrix.cols();
    debug_assert!(m >= n);

    let scale = matrix.max_abs();
    if !scale.is_finite() || scale == 0.0 {
        let mut u = DenseMatrix::zeros(m, n);
        for i in 0..n {
            u.set(i, i, 1.0);
        }
        return (u, vec![0.0; n], DenseMatrix::identity(n));
    }

    let inv_scale = 1.0 / scale;
    let mut b_cols: Vec<Vec<f64>> = (0..n)
        .map(|col| (0..m).map(|row| matrix.get(row, col) * inv_scale).collect())
        .collect();
    let mut v_cols: Vec<Vec<f64>> = (0..n)
        .map(|col| {
            let mut v = vec![0.0; n];
            v[col] = 1.0;
            v
        })
        .collect();

    for _sweep in 0..MAX_JACOBI_SWEEPS {
        let mut rotated = false;
        for p in 0..n {
            for q in (p + 1)..n {
                let alpha = dot(&b_cols[p], &b_cols[p]);
                let beta = dot(&b_cols[q], &b_cols[q]);
                let gamma = dot(&b_cols[p], &b_cols[q]);
                let denom = (alpha * beta).sqrt();
                if denom == 0.0 || gamma.abs() <= JACOBI_ORTHO_TOL * denom {
                    continue;
                }
                rotated = true;
                let zeta = (beta - alpha) / (2.0 * gamma);
                let t = if zeta >= 0.0 {
                    1.0 / (zeta + (1.0 + zeta * zeta).sqrt())
                } else {
                    -1.0 / (-zeta + (1.0 + zeta * zeta).sqrt())
                };
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = c * t;

                let (left_b, right_b) = b_cols.split_at_mut(q);
                apply_givens_columns(&mut left_b[p], &mut right_b[0], c, s);
                let (left_v, right_v) = v_cols.split_at_mut(q);
                apply_givens_columns(&mut left_v[p], &mut right_v[0], c, s);
            }
        }
        if !rotated {
            break;
        }
    }

    // Sort columns deterministically by descending singular value, breaking ties by column index.
    let mut order: Vec<(usize, f64)> = (0..n)
        .map(|j| {
            let s_scaled = norm(&b_cols[j]);
            (j, s_scaled * scale)
        })
        .collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let sigma_max = order.first().map_or(0.0, |&(_, s)| s);
    let active_cutoff = 1e-15 * sigma_max;

    let mut singular_values = Vec::with_capacity(n);
    let mut u_cols: Vec<Vec<f64>> = Vec::with_capacity(n);
    let mut v_mat = DenseMatrix::zeros(n, n);

    for (k, &(orig_col, sigma)) in order.iter().enumerate() {
        singular_values.push(sigma);
        for row in 0..n {
            v_mat.set(row, k, v_cols[orig_col][row]);
        }
        if sigma > active_cutoff && sigma > 0.0 {
            let s_unscaled = sigma * inv_scale;
            let mut u_vec: Vec<f64> = b_cols[orig_col].iter().map(|&x| x / s_unscaled).collect();
            // One deterministic MGS pass preserves full orthogonality for tiny nonzero singular values.
            for prev in &u_cols {
                let proj = dot(&u_vec, prev);
                for (ui, &pi) in u_vec.iter_mut().zip(prev) {
                    *ui -= proj * pi;
                }
            }
            let un = norm(&u_vec);
            if un > 1e-12 {
                for ui in &mut u_vec {
                    *ui /= un;
                }
                u_cols.push(u_vec);
            } else {
                u_cols.push(next_orthonormal_vector(m, &u_cols));
            }
        } else {
            u_cols.push(next_orthonormal_vector(m, &u_cols));
        }
    }

    let mut u_mat = DenseMatrix::zeros(m, n);
    for (col, u_vec) in u_cols.iter().enumerate() {
        for (row, &val) in u_vec.iter().enumerate() {
            u_mat.set(row, col, val);
        }
    }

    (u_mat, singular_values, v_mat)
}

fn apply_givens_columns(col_p: &mut [f64], col_q: &mut [f64], c: f64, s: f64) {
    for (p, q) in col_p.iter_mut().zip(col_q.iter_mut()) {
        let old_p = *p;
        let old_q = *q;
        *p = c * old_p - s * old_q;
        *q = s * old_p + c * old_q;
    }
}

/// Complete an orthonormal basis of the orthogonal complement of the first `rank` columns of
/// `factor` inside `R^dim`.
fn complete_orthonormal_complement(factor: &DenseMatrix, dim: usize, rank: usize) -> Vec<Vec<f64>> {
    if dim == 0 || rank >= dim {
        return Vec::new();
    }
    let k = factor.cols().min(dim);
    let mut occupied: Vec<Vec<f64>> = (0..rank).map(|c| factor.column(c)).collect();
    let expected = dim - rank;
    let mut nullspace = Vec::with_capacity(expected);

    // Reuse any already-computed trailing orthonormal columns from the thin factor first.
    for col in rank..k {
        if nullspace.len() >= expected {
            break;
        }
        let mut w = factor.column(col);
        two_pass_mgs(&mut w, &occupied);
        let n = norm(&w);
        if n > 1e-8 {
            for wi in &mut w {
                *wi /= n;
            }
            occupied.push(w.clone());
            nullspace.push(w);
        }
    }

    // Complete remaining complement directions deterministically from standard basis vectors.
    for axis in 0..dim {
        if nullspace.len() >= expected {
            break;
        }
        let mut w = vec![0.0; dim];
        w[axis] = 1.0;
        two_pass_mgs(&mut w, &occupied);
        let n = norm(&w);
        if n > 1e-8 {
            for wi in &mut w {
                *wi /= n;
            }
            occupied.push(w.clone());
            nullspace.push(w);
        }
    }
    nullspace
}

fn next_orthonormal_vector(dim: usize, existing: &[Vec<f64>]) -> Vec<f64> {
    for axis in 0..dim {
        let mut w = vec![0.0; dim];
        w[axis] = 1.0;
        two_pass_mgs(&mut w, existing);
        let n = norm(&w);
        if n > 1e-8 {
            for wi in &mut w {
                *wi /= n;
            }
            return w;
        }
    }
    vec![0.0; dim]
}

fn two_pass_mgs(w: &mut [f64], basis: &[Vec<f64>]) {
    for _ in 0..2 {
        for q in basis {
            let proj = dot(w, q);
            for (wi, &qi) in w.iter_mut().zip(q) {
                *wi -= proj * qi;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frobenius_diff(a: &DenseMatrix, b: &DenseMatrix) -> f64 {
        assert_eq!(a.rows(), b.rows());
        assert_eq!(a.cols(), b.cols());
        let mut sum = 0.0;
        for r in 0..a.rows() {
            for c in 0..a.cols() {
                let d = a.get(r, c) - b.get(r, c);
                sum += d * d;
            }
        }
        sum.sqrt()
    }

    fn assert_orthonormal_cols(m: &DenseMatrix, tol: f64) {
        let k = m.cols();
        for i in 0..k {
            let ci = m.column(i);
            for j in 0..k {
                let cj = m.column(j);
                let expected = if i == j { 1.0 } else { 0.0 };
                let err = (dot(&ci, &cj) - expected).abs();
                assert!(err <= tol, "col({i}) . col({j}) err = {err}");
            }
        }
    }

    #[test]
    fn svd_reconstructs_tall_wide_and_rank_deficient_matrices() {
        let tall = DenseMatrix::from_rows(&[
            vec![3.0, 2.0, 2.0],
            vec![2.0, 3.0, -2.0],
            vec![1.0, -1.0, 4.0],
            vec![0.0, 2.0, 1.0],
        ]);
        let svd_t = thin_svd(&tall);
        assert_orthonormal_cols(&svd_t.u, 1e-12);
        assert_orthonormal_cols(&svd_t.v, 1e-12);
        assert!(frobenius_diff(&tall, &svd_t.reconstruct()) <= 1e-12);
        assert_eq!(svd_t.default_rank(), 3);
        assert_eq!(svd_t.right_nullspace(1e-8).len(), 0);
        let lnull = svd_t.left_nullspace(1e-8);
        assert_eq!(lnull.len(), 1);
        assert!(norm(&tall.transpose_mul_vector(&lnull[0])) <= 1e-12);

        let wide = tall.transpose();
        let svd_w = thin_svd(&wide);
        assert_orthonormal_cols(&svd_w.u, 1e-12);
        assert_orthonormal_cols(&svd_w.v, 1e-12);
        assert!(frobenius_diff(&wide, &svd_w.reconstruct()) <= 1e-12);
        assert_eq!(svd_w.default_rank(), 3);
        let rnull = svd_w.right_nullspace(1e-8);
        assert_eq!(rnull.len(), 1);
        assert!(norm(&wide.mul_vector(&rnull[0])) <= 1e-12);

        // Rank-2 4x4 matrix (rows 2 & 3 are linear combinations of rows 0 & 1).
        let def = DenseMatrix::from_rows(&[
            vec![1.0, 2.0, 3.0, 4.0],
            vec![0.0, 1.0, -1.0, 2.0],
            vec![2.0, 5.0, 5.0, 10.0],
            vec![-1.0, 0.0, -5.0, 0.0],
        ]);
        let svd_d = thin_svd(&def);
        assert_orthonormal_cols(&svd_d.u, 1e-12);
        assert_orthonormal_cols(&svd_d.v, 1e-12);
        assert!(frobenius_diff(&def, &svd_d.reconstruct()) <= 1e-12);
        assert_eq!(svd_d.default_rank(), 2);
        let rn = svd_d.right_nullspace(1e-8);
        let ln = svd_d.left_nullspace(1e-8);
        assert_eq!(rn.len(), 2);
        assert_eq!(ln.len(), 2);
        for v in &rn {
            assert!(norm(&def.mul_vector(v)) <= 1e-12);
        }
        for u in &ln {
            assert!(norm(&def.transpose_mul_vector(u)) <= 1e-12);
        }
    }

    #[test]
    fn svd_is_bit_identical_on_repeat_calls() {
        let mat = DenseMatrix::from_rows(&[
            vec![1.5, -2.25, 0.75, 4.0, -0.5],
            vec![0.25, 3.5, -1.0, 2.0, 1.25],
            vec![1.75, 1.25, -0.25, 6.0, 0.75],
        ]);
        let a = thin_svd(&mat);
        let b = thin_svd(&mat);
        assert_eq!(a, b);
    }
}
