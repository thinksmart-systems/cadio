//! Read-only `observe.assembly_constraints` command exposing pure-Rust SVD over-constraint,
//! redundancy, conflict, active inequality limit, and flexible sub-assembly diagnostics.

use super::*;

/// Singular value spectrum summary reported by `observe.assembly_constraints`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SingularValuesSummaryInfo {
    pub count: usize,
    pub max: f64,
    pub min_nonzero: f64,
    pub min: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition_number: Option<f64>,
    pub rank_threshold: f64,
    pub values: Vec<f64>,
}

/// Per-mate diagnostic naming a consistent redundant mate or a conflicting unsatisfiable mate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MateDiagnosticInfo {
    pub mate_id: String,
    pub mate_index: usize,
    pub residual: f64,
    pub dependent_rows: usize,
    pub total_rows: usize,
}

/// Active/inactive status and dual multiplier of one inequality limit mate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActiveLimitDiagnosticInfo {
    pub mate_id: String,
    pub mate_index: usize,
    pub kind: String,
    pub state: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub dual_multiplier: f64,
}

/// Result of `observe.assembly_constraints`: read-only Jacobian SVD `OverConstraintReport`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssemblyConstraintsInfo {
    pub status: String,
    pub total_dof: usize,
    pub jacobian_rank: usize,
    pub residual: f64,
    pub has_cycles: bool,
    pub mate_count: usize,
    pub singular_values_summary: SingularValuesSummaryInfo,
    #[serde(default)]
    pub redundant_mates: Vec<MateDiagnosticInfo>,
    #[serde(default)]
    pub conflicting_mates: Vec<MateDiagnosticInfo>,
    #[serde(default)]
    pub redundant_mate_ids: Vec<String>,
    #[serde(default)]
    pub conflicting_mate_ids: Vec<String>,
    #[serde(default)]
    pub active_limits: Vec<ActiveLimitDiagnosticInfo>,
    #[serde(default)]
    pub part_dofs: Vec<PartDofInfo>,
    #[serde(default)]
    pub flexible_occurrences: Vec<String>,
}

pub(super) fn register_assembly_constraints(commands: &mut Vec<Command>) {
    commands.push(
        command::<NoParams, AssemblyConstraintsInfo>(
            "observe.assembly_constraints",
            "Inspect assembly Jacobian SVD rank, remaining DOF, consistent redundant mates, conflicting mate sets, active inequality limits, and flexible occurrences without mutating state",
            "Assembly constraints",
            Group::Observe,
            None,
            |ctx, _| {
                let snapshot = ctx
                    .session
                    .observe_assembly_constraints()
                    .map_err(CommandError::Refused)?;
                let report = snapshot.report;
                let status = report.status_label().to_owned();
                let sv = report.singular_values_summary;
                let redundant_mate_ids = report
                    .redundant_mates
                    .iter()
                    .map(|m| m.mate_id.clone())
                    .collect();
                let conflicting_mate_ids = report
                    .conflicting_mates
                    .iter()
                    .map(|m| m.mate_id.clone())
                    .collect();
                Ok(AssemblyConstraintsInfo {
                    status,
                    total_dof: report.total_dof,
                    jacobian_rank: report.jacobian_rank,
                    residual: report.residual,
                    has_cycles: snapshot.has_cycles,
                    mate_count: snapshot.mate_count,
                    singular_values_summary: SingularValuesSummaryInfo {
                        count: sv.count,
                        max: sv.max,
                        min_nonzero: sv.min_nonzero,
                        min: sv.min,
                        condition_number: sv.condition_number,
                        rank_threshold: sv.rank_threshold,
                        values: sv.values,
                    },
                    redundant_mates: report
                        .redundant_mates
                        .into_iter()
                        .map(|m| MateDiagnosticInfo {
                            mate_id: m.mate_id,
                            mate_index: m.mate_index,
                            residual: m.residual,
                            dependent_rows: m.dependent_rows,
                            total_rows: m.total_rows,
                        })
                        .collect(),
                    conflicting_mates: report
                        .conflicting_mates
                        .into_iter()
                        .map(|m| MateDiagnosticInfo {
                            mate_id: m.mate_id,
                            mate_index: m.mate_index,
                            residual: m.residual,
                            dependent_rows: m.dependent_rows,
                            total_rows: m.total_rows,
                        })
                        .collect(),
                    redundant_mate_ids,
                    conflicting_mate_ids,
                    active_limits: report
                        .active_limits
                        .into_iter()
                        .map(|l| ActiveLimitDiagnosticInfo {
                            mate_id: l.mate_id,
                            mate_index: l.mate_index,
                            kind: l.kind,
                            state: l.state,
                            value: l.value,
                            min: l.min,
                            max: l.max,
                            dual_multiplier: l.dual_multiplier,
                        })
                        .collect(),
                    part_dofs: report
                        .part_dofs
                        .into_iter()
                        .map(|p| PartDofInfo {
                            occurrence: p.occurrence,
                            translational_dof: p.translational_dof,
                            rotational_dof: p.rotational_dof,
                            total_dof: p.total_dof,
                        })
                        .collect(),
                    flexible_occurrences: snapshot.flexible_occurrences,
                })
            },
        )
        .off_tile(),
    );
}
