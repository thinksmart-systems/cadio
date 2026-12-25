//! Deterministic Sparse CSR matrix and Symmetric-Gauss-Seidel Preconditioned Conjugate Gradient
//! (SSOR-PCG) solver for symmetric positive-definite linear-elastic FEA systems.
//!
//! Zero `unsafe`, zero threading, zero randomness, strict ascending column ordering -> bit-identical
//! K0 determinism across runs and platforms (including `wasm32-unknown-unknown`).

use std::collections::BTreeMap;

use super::types::{FeaConvergence, FeaError};

/// Compressed Sparse Row (CSR) matrix with strictly sorted column indices per row.
#[derive(Clone, Debug)]
pub(crate) struct CsrMatrix {
    pub n: usize,
    pub row_ptr: Vec<usize>,
    pub col_idx: Vec<usize>,
    pub values: Vec<f64>,
    pub diag: Vec<f64>,
}

impl CsrMatrix {
    pub(crate) fn from_row_maps(rows: Vec<BTreeMap<usize, f64>>) -> Result<Self, FeaError> {
        let n = rows.len();
        let mut row_ptr = Vec::with_capacity(n + 1);
        let mut col_idx = Vec::new();
        let mut values = Vec::new();
        let mut diag = vec![0.0_f64; n];
        row_ptr.push(0);

        for (r, map) in rows.into_iter().enumerate() {
            for (c, val) in map {
                if !val.is_finite() {
                    return Err(FeaError::DegenerateMesh {
                        reason: format!("non-finite stiffness entry at ({r}, {c})"),
                    });
                }
                if r == c {
                    diag[r] = val;
                }
                col_idx.push(c);
                values.push(val);
            }
            row_ptr.push(col_idx.len());
        }

        Ok(Self {
            n,
            row_ptr,
            col_idx,
            values,
            diag,
        })
    }

    /// Deterministic matrix-vector product `y = A * x`.
    pub(crate) fn mul_vec(&self, x: &[f64], y: &mut [f64]) {
        for r in 0..self.n {
            let start = self.row_ptr[r];
            let end = self.row_ptr[r + 1];
            let mut sum = 0.0_f64;
            for idx in start..end {
                sum += self.values[idx] * x[self.col_idx[idx]];
            }
            y[r] = sum;
        }
    }

    /// Apply Symmetric Gauss-Seidel (SSOR, `omega = 1.0`) preconditioner `z = M^{-1} * r`, where
    /// `M = (D + L) * D^{-1} * (D + U)` is guaranteed symmetric positive definite whenever `A` is SPD.
    fn apply_ssor(&self, r: &[f64], scratch: &mut [f64], z: &mut [f64]) {
        // 1. Forward solve: (D + L) * scratch = r
        for i in 0..self.n {
            let start = self.row_ptr[i];
            let end = self.row_ptr[i + 1];
            let mut sum = r[i];
            for idx in start..end {
                let c = self.col_idx[idx];
                if c >= i {
                    break;
                }
                sum -= self.values[idx] * scratch[c];
            }
            scratch[i] = sum / self.diag[i];
        }

        // 2. Diagonal scaling: scratch = D * scratch
        for i in 0..self.n {
            scratch[i] *= self.diag[i];
        }

        // 3. Backward solve: (D + U) * z = scratch
        for i in (0..self.n).rev() {
            let start = self.row_ptr[i];
            let end = self.row_ptr[i + 1];
            let mut sum = scratch[i];
            for idx in (start..end).rev() {
                let c = self.col_idx[idx];
                if c <= i {
                    break;
                }
                sum -= self.values[idx] * z[c];
            }
            z[i] = sum / self.diag[i];
        }
    }
}

/// Solve `a * x = b` via deterministic SSOR-Preconditioned Conjugate Gradient.
pub(crate) fn solve_pcg(
    a: &CsrMatrix,
    b: &[f64],
    tolerance: f64,
    max_iterations: usize,
) -> Result<(Vec<f64>, FeaConvergence), FeaError> {
    let n = a.n;
    if b.len() != n {
        return Err(FeaError::SolverDidNotConverge {
            iterations: 0,
            relative_residual: f64::NAN,
            reason: "load vector dimension does not match stiffness matrix".to_owned(),
        });
    }
    if !tolerance.is_finite() || tolerance <= 0.0 || max_iterations == 0 {
        return Err(FeaError::SolverDidNotConverge {
            iterations: 0,
            relative_residual: f64::NAN,
            reason: "PCG tolerance and max_iterations must be positive and finite".to_owned(),
        });
    }

    let b_norm = dot(b, b).sqrt();
    if !b_norm.is_finite() || b_norm <= 1e-24 {
        return Err(FeaError::InvalidLoad {
            reason: "load vector norm is zero or non-finite".to_owned(),
        });
    }

    let mut x = vec![0.0_f64; n];
    let mut r = b.to_vec();
    let mut z = vec![0.0_f64; n];
    let mut scratch = vec![0.0_f64; n];
    let mut ap = vec![0.0_f64; n];

    a.apply_ssor(&r, &mut scratch, &mut z);
    let mut p = z.clone();
    let mut rz = dot(&r, &z);

    if !rz.is_finite() || rz <= 0.0 {
        return Err(FeaError::UnderConstrained {
            reason:
                "stiffness matrix is not positive definite (possible unconstrained rigid-body mode)"
                    .to_owned(),
        });
    }

    let mut rel_res = 1.0_f64;
    for iter in 1..=max_iterations {
        a.mul_vec(&p, &mut ap);
        let p_ap = dot(&p, &ap);
        if !p_ap.is_finite() || p_ap <= 1e-30 * rz {
            return Err(FeaError::UnderConstrained {
                reason: format!(
                    "PCG encountered non-positive curvature ({p_ap:.3e}) at iteration {iter}; system may be singular or under-constrained"
                ),
            });
        }

        let alpha = rz / p_ap;
        for i in 0..n {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
        }

        let r_norm = dot(&r, &r).sqrt();
        if !r_norm.is_finite() {
            return Err(FeaError::SolverDidNotConverge {
                iterations: iter,
                relative_residual: f64::NAN,
                reason: "residual diverged to non-finite value".to_owned(),
            });
        }

        rel_res = r_norm / b_norm;
        if rel_res <= tolerance {
            return Ok((
                x,
                FeaConvergence {
                    converged: true,
                    iterations: iter,
                    max_iterations,
                    relative_residual: rel_res,
                    tolerance,
                },
            ));
        }

        a.apply_ssor(&r, &mut scratch, &mut z);
        let rz_new = dot(&r, &z);
        if !rz_new.is_finite() || rz_new <= 0.0 {
            return Err(FeaError::SolverDidNotConverge {
                iterations: iter,
                relative_residual: rel_res,
                reason: "preconditioned residual inner product became non-positive".to_owned(),
            });
        }
        let beta = rz_new / rz;
        for i in 0..n {
            p[i] = z[i] + beta * p[i];
        }
        rz = rz_new;
    }

    Err(FeaError::SolverDidNotConverge {
        iterations: max_iterations,
        relative_residual: rel_res,
        reason: format!(
            "exceeded max_iterations ({max_iterations}) before reaching tolerance {tolerance:.1e}"
        ),
    })
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut sum = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        sum += x * y;
    }
    sum
}
