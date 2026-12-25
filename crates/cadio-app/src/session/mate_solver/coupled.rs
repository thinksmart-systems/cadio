//! Coupled multi-loop, gear/cam/contact mate solver bridge and SVD over-constraint snapshot
//! diagnostics for `cadio-app`.

use std::collections::BTreeMap;

use cadio_kernel::constraint::{ConstraintStatus, SolveOptions};
use cadio_kernel::kinematics::{
    CoupledSolveOptions, OverConstraintReport, analyze_coupled_snapshot, solve_coupled_assembly,
    solve_coupled_assembly_with_seed,
};
use cadio_model::OccurrencePlacement;
use cadio_model::mate::{AssemblyMate, MateError, SolvedMateTree};

use super::{
    AssemblySolveOutcome, MateSolverError, OccurrenceDofSummary, inspect_mate_graph_with_grounded,
};

/// Returns `true` when any active mate requires the coupled multi-loop / active-set solver.
pub fn has_coupled_mates(mates: &[AssemblyMate]) -> bool {
    mates.iter().any(|m| m.kind.is_coupled())
}

/// Snapshot returned by [`analyze_assembly_constraints`] without mutating session state.
#[derive(Clone, Debug, PartialEq)]
pub struct AssemblyConstraintsSnapshot {
    pub report: OverConstraintReport,
    pub has_cycles: bool,
    pub mate_count: usize,
    pub flexible_occurrences: Vec<String>,
}

fn coupled_options_from(options: &SolveOptions) -> CoupledSolveOptions {
    CoupledSolveOptions {
        tolerance: options.tolerance.clamp(1e-12, 1e-10),
        max_lm_iterations: options.max_iterations.max(120),
        max_active_set_iterations: 32,
    }
}

fn inconsistent_error_from_report(report: &OverConstraintReport, residual: f64) -> MateSolverError {
    let conflicting_mates = report.conflicting_mate_ids();
    let conflicting_indices: Vec<usize> = report
        .conflicting_mates
        .iter()
        .map(|m| m.mate_index)
        .collect();
    MateSolverError::Inconsistent {
        residual,
        conflicting_mates,
        conflicting_indices,
    }
}

fn outcome_from_coupled(
    solved: cadio_kernel::kinematics::CoupledSolveOutcome,
    has_cycles: bool,
    mate_count: usize,
) -> Result<AssemblySolveOutcome, MateSolverError> {
    if matches!(solved.report.status, ConstraintStatus::Inconsistent { .. }) {
        return Err(inconsistent_error_from_report(
            &solved.report,
            solved.residual,
        ));
    }
    let part_dofs = solved
        .report
        .part_dofs
        .iter()
        .map(|p| OccurrenceDofSummary {
            occurrence: p.occurrence.clone(),
            translational_dof: p.translational_dof,
            rotational_dof: p.rotational_dof,
            total_dof: p.total_dof,
        })
        .collect();
    let redundant_constraints = solved
        .report
        .redundant_mates
        .iter()
        .map(|m| m.mate_index)
        .collect();
    let conflicting_constraints = solved
        .report
        .conflicting_mates
        .iter()
        .map(|m| m.mate_index)
        .collect();
    Ok(AssemblySolveOutcome {
        placements: solved.placements,
        mates: solved.mates,
        roots: solved.roots,
        residual: solved.residual,
        rank: solved.report.jacobian_rank,
        dof: solved.report.total_dof,
        status: solved.report.status,
        has_cycles,
        mate_count,
        part_dofs,
        redundant_constraints,
        conflicting_constraints,
    })
}

/// Placement-only coupled solve honoring explicit grounded occurrences.
pub fn solve_coupled_placements(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    explicit_grounded: &[String],
) -> Result<SolvedMateTree, MateSolverError> {
    let solved = solve_coupled_assembly(
        base_placements,
        mates,
        explicit_grounded,
        CoupledSolveOptions::default(),
    )?;
    if matches!(solved.report.status, ConstraintStatus::Inconsistent { .. }) {
        return Err(inconsistent_error_from_report(
            &solved.report,
            solved.residual,
        ));
    }
    Ok(solved.to_solved_mate_tree())
}

/// Full coupled solve returning placements, DOF/rank summary, and SVD diagnostics.
pub fn solve_coupled_outcome(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    seed_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    explicit_grounded: &[String],
    options: &SolveOptions,
) -> Result<AssemblySolveOutcome, MateSolverError> {
    let graph = inspect_mate_graph_with_grounded(base_placements, mates, explicit_grounded)?;
    let coupled_opts = coupled_options_from(options);
    let solved = solve_coupled_assembly_with_seed(
        base_placements,
        seed_placements,
        mates,
        explicit_grounded,
        &BTreeMap::new(),
        coupled_opts,
    )?;
    outcome_from_coupled(solved, graph.has_cycles, mates.len())
}

/// Drag a coupled / bounded-limit assembly along `delta` or update a scalar mate `value` while
/// preserving `base_placements` as reference frames for incremental gear/rack couplings.
pub fn drag_coupled_assembly_dof(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    current_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    target: &str,
    delta: Option<[f64; 3]>,
    value: Option<f64>,
    explicit_grounded: &[String],
) -> Result<AssemblySolveOutcome, MateSolverError> {
    let graph = inspect_mate_graph_with_grounded(base_placements, mates, explicit_grounded)?;
    let mut seed = base_placements.clone();
    for (id, placement) in current_placements {
        if seed.contains_key(id) {
            if !placement.is_finite() {
                return Err(MateSolverError::Mate(MateError::NonFinite));
            }
            seed.insert(id.clone(), *placement);
        }
    }

    let options = SolveOptions::default();

    // 1. Target names a mate ID.
    if let Some(mate_idx) = mates.iter().position(|m| m.id == target) {
        let mut updated_mates = mates.to_vec();
        if let Some(scalar) = value {
            updated_mates[mate_idx].kind =
                updated_mates[mate_idx].kind.with_scalar_value(scalar)?;
            return solve_coupled_outcome(
                base_placements,
                &seed,
                &updated_mates,
                explicit_grounded,
                &options,
            );
        }
        let child_id = updated_mates[mate_idx].child.entity.clone();
        if let Some([dx, dy, dz]) = delta
            && let Some(p) = seed.get_mut(&child_id)
        {
            p.x += dx;
            p.y += dy;
            p.z += dz;
        }
        return solve_coupled_outcome(
            base_placements,
            &seed,
            &updated_mates,
            explicit_grounded,
            &options,
        );
    }

    // 2. Target names an occurrence ID.
    if !base_placements.contains_key(target) {
        return Err(MateSolverError::InvalidTarget {
            reason: format!("unknown occurrence or mate `{target}`"),
        });
    }
    if graph.grounded.iter().any(|g| g == target) && (delta.is_some() || value.is_some()) {
        return Err(MateSolverError::InvalidTarget {
            reason: format!("grounded occurrence `{target}` cannot be dragged"),
        });
    }

    if let Some(scalar) = value {
        let matching: Vec<usize> = mates
            .iter()
            .enumerate()
            .filter(|(_, m)| m.child.entity == target && m.kind.scalar_value().is_some())
            .map(|(idx, _)| idx)
            .collect();
        match matching.as_slice() {
            [idx] => {
                let mut updated_mates = mates.to_vec();
                updated_mates[*idx].kind = updated_mates[*idx].kind.with_scalar_value(scalar)?;
                return solve_coupled_outcome(
                    base_placements,
                    &seed,
                    &updated_mates,
                    explicit_grounded,
                    &options,
                );
            }
            [] => {
                return Err(MateSolverError::InvalidTarget {
                    reason: format!("occurrence `{target}` has no scalar-driven mate"),
                });
            }
            _ => {
                return Err(MateSolverError::InvalidTarget {
                    reason: format!(
                        "occurrence `{target}` has multiple scalar mates; address a mate ID directly"
                    ),
                });
            }
        }
    }

    if let Some([dx, dy, dz]) = delta
        && let Some(p) = seed.get_mut(target)
    {
        p.x += dx;
        p.y += dy;
        p.z += dz;
    }

    solve_coupled_outcome(base_placements, &seed, mates, explicit_grounded, &options)
}

/// Evaluate the read-only pure-Rust SVD [`OverConstraintReport`] at the session's live poses
/// without modifying placements, revision, or undo history.
pub fn analyze_assembly_constraints(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    current_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    explicit_grounded: &[String],
    flexible_occurrences: Vec<String>,
) -> Result<AssemblyConstraintsSnapshot, MateSolverError> {
    let graph = inspect_mate_graph_with_grounded(base_placements, mates, explicit_grounded)?;
    let report = analyze_coupled_snapshot(
        base_placements,
        current_placements,
        mates,
        explicit_grounded,
        CoupledSolveOptions::default().tolerance,
    )?;
    Ok(AssemblyConstraintsSnapshot {
        report,
        has_cycles: graph.has_cycles,
        mate_count: mates.len(),
        flexible_occurrences,
    })
}
