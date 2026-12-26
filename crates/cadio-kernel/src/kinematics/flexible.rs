//! Flexible sub-assembly mate promotion for coupled parent-assembly kinematics.
//!
//! Sub-assemblies default to rigid (`flexible: false`), freezing internal relative poses into
//! one rigid group inside the parent solver. When marked `flexible: true`, internal occurrences
//! and unconstrained internal mates are promoted directly into the parent coupled Jacobian so
//! parent mechanisms articulate sub-assembly internal DOFs simultaneously.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::OccurrencePlacement;
use cadio_model::mate::{AssemblyMate, MateError, MateKind, TopologyAnchor};

use super::coupled_solver::{CoupledSolveOptions, CoupledSolveOutcome, solve_coupled_assembly};

/// One mounted sub-assembly supplied to [`promote_sub_assemblies`].
#[derive(Clone, Debug, PartialEq)]
pub struct SubAssemblyInstance {
    /// Unique mount identifier (also used to namespace unqualified member IDs).
    pub mount_id: String,
    /// Parent-space placement of the sub-assembly frame.
    pub mount_placement: OccurrencePlacement,
    /// `false` (default): freeze internal members rigidly as one body group.
    /// `true`: promote internal members and internal mates into the parent coupled Jacobian.
    pub flexible: bool,
    /// Member occurrences in sub-assembly-local coordinates.
    pub local_placements: BTreeMap<String, OccurrencePlacement>,
    /// Internal mates declared inside this sub-assembly.
    pub internal_mates: Vec<AssemblyMate>,
    /// Internal grounded member IDs used when solving a rigid (`flexible: false`) sub-assembly.
    pub internal_grounded: Vec<String>,
}

/// Summary of how one sub-assembly was lowered into the parent coupled solver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromotedSubAssemblyInfo {
    pub mount_id: String,
    pub flexible: bool,
    pub member_ids: Vec<String>,
    pub promoted_mate_ids: Vec<String>,
}

/// Flattened coupled assembly ready for [`solve_coupled_assembly`].
#[derive(Clone, Debug, PartialEq)]
pub struct PromotedAssembly {
    pub base_placements: BTreeMap<String, OccurrencePlacement>,
    pub mates: Vec<AssemblyMate>,
    pub grounded: Vec<String>,
    pub sub_assemblies: Vec<PromotedSubAssemblyInfo>,
}

fn qualify_member(mount_id: &str, raw_id: &str) -> String {
    let prefix = format!("{mount_id}/");
    if raw_id.starts_with(&prefix) {
        raw_id.to_owned()
    } else {
        format!("{mount_id}/{raw_id}")
    }
}

fn unique_mate_id(base: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

/// Promote `sub_assemblies` into a single coupled parent assembly representation.
///
/// - `flexible: false` (default): solves each sub-assembly internally to determine its frozen
///   relative poses, composes them with `mount_placement`, and binds all members rigidly to the
///   first member via `MateKind::Fastened`.
/// - `flexible: true`: composes initial member placements with `mount_placement` and promotes
///   every internal mate directly into the parent `mates` list without freezing internal DOFs.
pub fn promote_sub_assemblies(
    parent_base: &BTreeMap<String, OccurrencePlacement>,
    parent_mates: &[AssemblyMate],
    parent_grounded: &[String],
    sub_assemblies: &[SubAssemblyInstance],
    options: CoupledSolveOptions,
) -> Result<PromotedAssembly, MateError> {
    let mut base_placements = parent_base.clone();
    let mut mates = parent_mates.to_vec();
    let grounded = parent_grounded.to_vec();
    let mut used_mate_ids: BTreeSet<String> = mates.iter().map(|m| m.id.clone()).collect();
    let mut infos = Vec::with_capacity(sub_assemblies.len());

    for sub in sub_assemblies {
        if sub.mount_id.trim().is_empty() {
            return Err(MateError::InvalidAnchor {
                reason: "sub-assembly mount_id cannot be empty".to_owned(),
            });
        }
        if !sub.mount_placement.is_finite() {
            return Err(MateError::NonFinite);
        }

        let mut member_ids = Vec::with_capacity(sub.local_placements.len());
        let mut promoted_mate_ids = Vec::new();

        if sub.flexible {
            // Flexible sub-assembly: expose member bodies and all internal mates directly to parent.
            for (local_id, &local_pose) in &sub.local_placements {
                let qid = qualify_member(&sub.mount_id, local_id);
                let world_pose = sub.mount_placement.compose(local_pose);
                base_placements.entry(qid.clone()).or_insert(world_pose);
                member_ids.push(qid);
            }
            for mate in &sub.internal_mates {
                let mut promoted = mate.clone();
                promoted.id =
                    unique_mate_id(&format!("{}/{}", sub.mount_id, mate.id), &mut used_mate_ids);
                promoted.parent.entity = qualify_member(&sub.mount_id, &mate.parent.entity);
                promoted.child.entity = qualify_member(&sub.mount_id, &mate.child.entity);
                promoted_mate_ids.push(promoted.id.clone());
                mates.push(promoted);
            }
        } else {
            // Rigid default: solve sub-assembly internally (if it has internal mates), then tie
            // all members rigidly to the first member at their frozen relative transforms.
            let internal_solved = if sub.internal_mates.is_empty() {
                sub.local_placements.clone()
            } else {
                let outcome = solve_coupled_assembly(
                    &sub.local_placements,
                    &sub.internal_mates,
                    &sub.internal_grounded,
                    options,
                )?;
                outcome.placements
            };

            let mut ordered_members: Vec<(String, OccurrencePlacement)> = Vec::new();
            for (local_id, &local_pose) in &internal_solved {
                let qid = qualify_member(&sub.mount_id, local_id);
                let world_pose = sub.mount_placement.compose(local_pose);
                base_placements.entry(qid.clone()).or_insert(world_pose);
                member_ids.push(qid.clone());
                ordered_members.push((qid, local_pose));
            }

            if let Some((root_id, root_local)) = ordered_members.first().cloned() {
                for (idx, (member_id, member_local)) in ordered_members.iter().enumerate().skip(1) {
                    let rel = member_local.relative_to(root_local);
                    let tie_id = unique_mate_id(
                        &format!("{}__rigid_{idx}", sub.mount_id),
                        &mut used_mate_ids,
                    );
                    let tie = AssemblyMate {
                        id: tie_id.clone(),
                        parent: TopologyAnchor::new(
                            root_id.clone(),
                            [0.0, 0.0, 0.0],
                            [0.0, 0.0, 1.0],
                            [1.0, 0.0, 0.0],
                            "rigid_root",
                        ),
                        child: TopologyAnchor::new(
                            member_id.clone(),
                            [0.0, 0.0, 0.0],
                            [0.0, 0.0, 1.0],
                            [1.0, 0.0, 0.0],
                            "rigid_member",
                        ),
                        kind: MateKind::Fastened {
                            offset: [rel.x, rel.y, rel.z],
                            angles: [rel.spin, rel.tilt, rel.roll],
                        },
                    };
                    promoted_mate_ids.push(tie_id);
                    mates.push(tie);
                }
            }
        }

        infos.push(PromotedSubAssemblyInfo {
            mount_id: sub.mount_id.clone(),
            flexible: sub.flexible,
            member_ids,
            promoted_mate_ids,
        });
    }

    Ok(PromotedAssembly {
        base_placements,
        mates,
        grounded,
        sub_assemblies: infos,
    })
}

/// Promote all mounted sub-assemblies (respecting each sub-assembly's `flexible` flag) and solve
/// the entire parent + promoted mechanism in one coupled Jacobian.
pub fn solve_coupled_assembly_with_sub_assemblies(
    parent_base: &BTreeMap<String, OccurrencePlacement>,
    parent_mates: &[AssemblyMate],
    parent_grounded: &[String],
    sub_assemblies: &[SubAssemblyInstance],
    options: CoupledSolveOptions,
) -> Result<(CoupledSolveOutcome, Vec<PromotedSubAssemblyInfo>), MateError> {
    let promoted = promote_sub_assemblies(
        parent_base,
        parent_mates,
        parent_grounded,
        sub_assemblies,
        options,
    )?;
    let outcome = solve_coupled_assembly(
        &promoted.base_placements,
        &promoted.mates,
        &promoted.grounded,
        options,
    )?;
    Ok((outcome, promoted.sub_assemblies))
}
