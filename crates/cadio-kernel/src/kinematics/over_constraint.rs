//! Pure-Rust Jacobian SVD over-constraint, redundancy, conflict, and mobility diagnostics.
//!
//! Separates consistent redundant mates (`residual <= tol`, row linearly dependent on earlier
//! rows) from inconsistent conflicting mate sets (`residual > tol`, nonzero projection onto the
//! left nullspace `ker(J^T)` of the Jacobian) while reporting remaining mechanism DOF,
//! per-occurrence mobility, singular value spectrum, and active inequality limit states.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::constraint::assembly3_advanced::{
    CoupledEvalContext, CoupledEvaluation, CoupledRowOwner, LimitBoundState,
};
use crate::constraint::svd::{default_svd_rel_tol, thin_svd};
use crate::constraint::{ConstraintStatus, dot, norm};

use super::{PartDof, decompose_part_dof};

/// Summary of the Jacobian singular value spectrum from pure-Rust thin SVD.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SingularValuesSummary {
    pub count: usize,
    pub max: f64,
    pub min_nonzero: f64,
    pub min: f64,
    pub condition_number: Option<f64>,
    pub rank_threshold: f64,
    pub values: Vec<f64>,
}

/// Per-mate diagnostic naming either a consistent redundant mate or a conflicting mate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MateDiagnostic {
    pub mate_id: String,
    pub mate_index: usize,
    pub residual: f64,
    pub dependent_rows: usize,
    pub total_rows: usize,
}

/// Diagnostic state of one inequality limit mate (`LimitDistance` or `LimitAngle`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActiveLimitDiagnostic {
    pub mate_id: String,
    pub mate_index: usize,
    pub kind: String,
    pub state: String,
    /// Measured value in user units (mm for `limit_distance`, degrees for `limit_angle`).
    pub value: f64,
    /// Minimum bound in user units.
    pub min: f64,
    /// Maximum bound in user units.
    pub max: f64,
    /// Dual KKT multiplier (`> 0` when pushing into an active stop; `0` when inactive).
    pub dual_multiplier: f64,
}

/// Per-occurrence instantaneous mobility summary bound to an occurrence ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OccurrencePartDof {
    pub occurrence: String,
    pub translational_dof: usize,
    pub rotational_dof: usize,
    pub total_dof: usize,
}

/// Structured Jacobian SVD over-constraint and mobility report.
#[derive(Clone, Debug, PartialEq)]
pub struct OverConstraintReport {
    pub status: ConstraintStatus,
    pub total_dof: usize,
    pub jacobian_rank: usize,
    pub residual: f64,
    pub singular_values_summary: SingularValuesSummary,
    pub redundant_mates: Vec<MateDiagnostic>,
    pub conflicting_mates: Vec<MateDiagnostic>,
    pub active_limits: Vec<ActiveLimitDiagnostic>,
    pub part_dofs: Vec<OccurrencePartDof>,
    pub raw_part_dofs: Vec<PartDof>,
}

impl OverConstraintReport {
    /// Canonical snake_case status label.
    pub fn status_label(&self) -> &'static str {
        match self.status {
            ConstraintStatus::WellConstrained => "well_constrained",
            ConstraintStatus::UnderConstrained { .. } => "under_constrained",
            ConstraintStatus::OverConstrained { .. } => "over_constrained",
            ConstraintStatus::Inconsistent { .. } => "inconsistent",
        }
    }

    /// Exact IDs of all conflicting mates (sorted deterministically by mate index).
    pub fn conflicting_mate_ids(&self) -> Vec<String> {
        self.conflicting_mates
            .iter()
            .map(|m| m.mate_id.clone())
            .collect()
    }

    /// Exact IDs of all consistent redundant mates (sorted deterministically by mate index).
    pub fn redundant_mate_ids(&self) -> Vec<String> {
        self.redundant_mates
            .iter()
            .map(|m| m.mate_id.clone())
            .collect()
    }
}

/// Analyze Jacobian rank, nullspace mobility, consistent redundancy, and minimal unsatisfiable
/// conflict sets via deterministic pure-Rust thin SVD.
pub fn analyze_over_constraint(
    eval: &CoupledEvaluation,
    ctx: &CoupledEvalContext,
    active_limits: &BTreeMap<String, LimitBoundState>,
    dual_multipliers: &BTreeMap<String, f64>,
    residual_tol: f64,
) -> OverConstraintReport {
    let rows = eval.jacobian.rows();
    let cols = eval.jacobian.cols();
    let svd = thin_svd(&eval.jacobian);
    let rel_tol = default_svd_rel_tol(rows, cols);
    let rank = svd.rank(rel_tol);
    let cutoff = svd.cutoff(rel_tol);
    let total_dof = cols.saturating_sub(rank);
    let residual = norm(&eval.residuals);

    let smax = svd.singular_values.first().copied().unwrap_or(0.0);
    let smin = svd.singular_values.last().copied().unwrap_or(0.0);
    let min_nonzero = if rank > 0 {
        svd.singular_values[rank - 1]
    } else {
        0.0
    };
    let singular_values_summary = SingularValuesSummary {
        count: svd.singular_values.len(),
        max: smax,
        min_nonzero,
        min: smin,
        condition_number: svd.condition_number(rel_tol),
        rank_threshold: cutoff,
        values: svd.singular_values.clone(),
    };

    let null_basis = svd.right_nullspace(rel_tol);
    let raw_part_dofs: Vec<PartDof> = (0..ctx.body_to_occ.len())
        .map(|bid| decompose_part_dof(bid, &null_basis))
        .collect();
    let part_dofs: Vec<OccurrencePartDof> = ctx
        .occ_to_body
        .iter()
        .map(|(occ, &bid)| {
            let pd = &raw_part_dofs[bid];
            OccurrencePartDof {
                occurrence: occ.clone(),
                translational_dof: pd.translational_dof,
                rotational_dof: pd.rotational_dof,
                total_dof: pd.total_dof,
            }
        })
        .collect();

    // Map each mate index -> (mate_id, row indices, max abs residual).
    let mut mate_rows: BTreeMap<usize, (String, Vec<usize>, f64)> = BTreeMap::new();
    for (row_idx, owner) in eval.owners.iter().enumerate() {
        let (mate_index, mate_id) = match owner {
            CoupledRowOwner::Mate {
                mate_id,
                mate_index,
            }
            | CoupledRowOwner::ActiveLimit {
                mate_id,
                mate_index,
                ..
            } => (*mate_index, mate_id),
            CoupledRowOwner::Grounded { .. } => continue,
        };
        let entry = mate_rows
            .entry(mate_index)
            .or_insert_with(|| (mate_id.clone(), Vec::new(), 0.0));
        entry.1.push(row_idx);
        entry.2 = entry.2.max(eval.residuals[row_idx].abs());
    }

    // Build limit diagnostics for every LimitDistance / LimitAngle mate.
    let active_limit_diags: Vec<ActiveLimitDiagnostic> = eval
        .limits
        .iter()
        .map(|lim| {
            let state = active_limits
                .get(&lim.mate_id)
                .copied()
                .unwrap_or(LimitBoundState::Inactive);
            ActiveLimitDiagnostic {
                mate_id: lim.mate_id.clone(),
                mate_index: lim.mate_index,
                kind: lim.kind_name.to_owned(),
                state: state.as_str().to_owned(),
                value: lim.value * lim.display_scale,
                min: lim.min * lim.display_scale,
                max: lim.max * lim.display_scale,
                dual_multiplier: dual_multipliers.get(&lim.mate_id).copied().unwrap_or(0.0),
            }
        })
        .collect();

    let mut redundant_mates = Vec::new();
    let mut conflicting_mates = Vec::new();

    // Also detect any primal limit violation that remained unresolved.
    let mut violated_limit_indices = Vec::new();
    for lim in &eval.limits {
        if lim.value < lim.min - residual_tol || lim.value > lim.max + residual_tol {
            let violation = (lim.min - lim.value).max(lim.value - lim.max).max(0.0);
            violated_limit_indices.push((lim.mate_index, lim.mate_id.clone(), violation));
        }
    }

    let is_inconsistent = residual > residual_tol || !violated_limit_indices.is_empty();
    let status = if is_inconsistent {
        // Basis-invariant projection of the residual onto the left nullspace ker(J^T):
        // w = U_null * (U_null^T * r). At a minimum-norm stationary point J^T r = 0, w == r
        // and its support isolates the exact minimal unsatisfiable conflict set, excluding
        // unrelated constraints and zero-residual consistent redundancies.
        let left_null = svd.left_nullspace(rel_tol);
        let mut w = vec![0.0; rows];
        for u in &left_null {
            let proj = dot(u, &eval.residuals);
            if proj.abs() > residual_tol * 0.1 {
                for (wi, &ui) in w.iter_mut().zip(u) {
                    *wi += proj * ui;
                }
            }
        }
        let w_max = w.iter().fold(0.0_f64, |acc, &v| acc.max(v.abs()));
        let mut conflicting_by_idx: BTreeMap<usize, MateDiagnostic> = BTreeMap::new();

        for (&mate_index, (mate_id, row_list, max_res)) in &mate_rows {
            let participating_rows = if w_max > residual_tol * 0.1 {
                row_list
                    .iter()
                    .filter(|&&r| w[r].abs() > 1e-6 * w_max)
                    .count()
            } else {
                row_list
                    .iter()
                    .filter(|&&r| eval.residuals[r].abs() > residual_tol)
                    .count()
            };
            if participating_rows > 0 {
                conflicting_by_idx.insert(
                    mate_index,
                    MateDiagnostic {
                        mate_id: mate_id.clone(),
                        mate_index,
                        residual: *max_res,
                        dependent_rows: participating_rows,
                        total_rows: row_list.len(),
                    },
                );
            }
        }
        for (mate_index, mate_id, violation) in violated_limit_indices {
            conflicting_by_idx
                .entry(mate_index)
                .and_modify(|diag| diag.residual = diag.residual.max(violation))
                .or_insert(MateDiagnostic {
                    mate_id,
                    mate_index,
                    residual: violation,
                    dependent_rows: 1,
                    total_rows: 1,
                });
        }
        // Fallback when all participating rows are grounded or w was below threshold: flag
        // every mate whose own residual exceeds tolerance.
        if conflicting_by_idx.is_empty() {
            for (&mate_index, (mate_id, row_list, max_res)) in &mate_rows {
                if *max_res > residual_tol {
                    conflicting_by_idx.insert(
                        mate_index,
                        MateDiagnostic {
                            mate_id: mate_id.clone(),
                            mate_index,
                            residual: *max_res,
                            dependent_rows: row_list.len(),
                            total_rows: row_list.len(),
                        },
                    );
                }
            }
        }
        conflicting_mates = conflicting_by_idx.into_values().collect();
        let conflicting_indices = conflicting_mates.iter().map(|m| m.mate_index).collect();
        let effective_res = residual.max(
            conflicting_mates
                .iter()
                .fold(0.0_f64, |acc, m| acc.max(m.residual)),
        );
        ConstraintStatus::Inconsistent {
            residual: effective_res,
            conflicting_constraints: conflicting_indices,
        }
    } else {
        // Consistent system: detect redundant rows sequentially in deterministic order
        // (grounded rows first, then mates in declaration order) against the SVD rank cutoff.
        if rank < rows {
            let mut basis: Vec<Vec<f64>> = Vec::with_capacity(rank);
            let row_cutoff = cutoff.max(1e-12);
            // Grounded rows first so grounding establishes the fixed world reference.
            for (row_idx, owner) in eval.owners.iter().enumerate() {
                if matches!(owner, CoupledRowOwner::Grounded { .. }) {
                    let row = eval.jacobian.row(row_idx);
                    try_add_independent_row(row, &mut basis, row_cutoff);
                }
            }
            for (&mate_index, (mate_id, row_list, max_res)) in &mate_rows {
                let mut dep_count = 0usize;
                for &row_idx in row_list {
                    let row = eval.jacobian.row(row_idx);
                    if !try_add_independent_row(row, &mut basis, row_cutoff) {
                        dep_count += 1;
                    }
                }
                if dep_count > 0 {
                    redundant_mates.push(MateDiagnostic {
                        mate_id: mate_id.clone(),
                        mate_index,
                        residual: *max_res,
                        dependent_rows: dep_count,
                        total_rows: row_list.len(),
                    });
                }
            }
        }

        if !redundant_mates.is_empty() {
            ConstraintStatus::OverConstrained {
                redundant_constraints: redundant_mates.iter().map(|m| m.mate_index).collect(),
            }
        } else if total_dof > 0 {
            ConstraintStatus::UnderConstrained { dof: total_dof }
        } else {
            ConstraintStatus::WellConstrained
        }
    };

    OverConstraintReport {
        status,
        total_dof,
        jacobian_rank: rank,
        residual,
        singular_values_summary,
        redundant_mates,
        conflicting_mates,
        active_limits: active_limit_diags,
        part_dofs,
        raw_part_dofs,
    }
}

fn try_add_independent_row(row: &[f64], basis: &mut Vec<Vec<f64>>, cutoff: f64) -> bool {
    let orig_norm = norm(row);
    if orig_norm <= cutoff {
        return false;
    }
    let mut w = row.to_vec();
    for _ in 0..2 {
        for q in basis.iter() {
            let proj = dot(&w, q);
            for (wi, &qi) in w.iter_mut().zip(q) {
                *wi -= proj * qi;
            }
        }
    }
    let rem = norm(&w);
    if rem <= cutoff.max(1e-7 * orig_norm) {
        return false;
    }
    for wi in &mut w {
        *wi /= rem;
    }
    basis.push(w);
    true
}
