//! Kinematic mobility, Jacobian nullspace DOF decomposition, redundant/conflicting
//! constraint identification, closed-loop analytical assembly solving, and multi-step
//! kinematic drag/sweep evaluation.

mod closed_loop;
pub mod coupled_solver;
pub mod flexible;
pub mod over_constraint;
pub use closed_loop::solve_kinematic_assembly;
pub use coupled_solver::{
    CoupledSolveOptions, CoupledSolveOutcome, analyze_coupled_snapshot, solve_coupled_assembly,
    solve_coupled_assembly_tree, solve_coupled_assembly_with_seed, validate_coupled_inputs,
};
pub use flexible::{
    PromotedAssembly, PromotedSubAssemblyInfo, SubAssemblyInstance, promote_sub_assemblies,
    solve_coupled_assembly_with_sub_assemblies,
};
pub use over_constraint::{
    ActiveLimitDiagnostic, MateDiagnostic, OccurrencePartDof, OverConstraintReport,
    SingularValuesSummary, analyze_over_constraint,
};

use std::collections::BTreeMap;

use cadio_model::{Point3, Vector3};

use crate::constraint::{
    AssemblyState, AssemblySystem3, BodyId3, ConstraintError, ConstraintStatus, DenseMatrix,
    RigidBody3, RowIndependence, SolveOptions, SolveReport, norm, rank_threshold,
};

/// Classification of one instantaneous rigid-body degree of freedom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionKind {
    Translation,
    Rotation,
    Helical,
}

/// Orthonormal basis direction of one allowable rigid-body motion (`[linear; angular]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionAxis {
    pub linear: Vector3,
    pub angular: Vector3,
    pub kind: MotionKind,
}

/// Instantaneous translational, rotational, and total mobility for one assembly body.
#[derive(Clone, Debug, PartialEq)]
pub struct PartDof {
    pub body_id: BodyId3,
    pub translational_dof: usize,
    pub rotational_dof: usize,
    pub total_dof: usize,
    pub motion_axes: Vec<MotionAxis>,
}

/// Redundant (dependent) consistent constraint identified by pivoted QR row rank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RedundantConstraint {
    pub constraint_index: usize,
    pub residual: f64,
}

/// Inconsistent conflicting constraint member identified by minimal conflict isolation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConflictingConstraint {
    pub constraint_index: usize,
    pub residual: f64,
}

/// Full kinematic mobility, rank, per-part DOF, and over-constraint diagnostics.
#[derive(Clone, Debug, PartialEq)]
pub struct DofAnalysis {
    pub total_dof: usize,
    pub jacobian_rank: usize,
    pub status: ConstraintStatus,
    pub part_dofs: Vec<PartDof>,
    pub redundant: Vec<RedundantConstraint>,
    pub conflicting: Vec<ConflictingConstraint>,
}

/// Outcome of dragging a single body toward a target origin along the constraint manifold.
#[derive(Clone, Debug, PartialEq)]
pub struct DragResult {
    pub body_id: BodyId3,
    pub final_origin: Point3,
    pub final_rotation: [f64; 3],
    pub report: SolveReport,
    pub analysis: DofAnalysis,
}

/// One converged sample along a multi-waypoint [`sweep_kinematic_motion`] trajectory.
#[derive(Clone, Debug, PartialEq)]
pub struct KinematicSweepPoint {
    pub target: Point3,
    pub achieved: Point3,
    pub body_positions: Vec<RigidBody3>,
    pub residual: f64,
    pub dof: usize,
}

/// Trajectory produced by [`sweep_kinematic_motion`].
#[derive(Clone, Debug, PartialEq)]
pub struct KinematicSweepResult {
    pub points: Vec<KinematicSweepPoint>,
    pub converged: bool,
    pub max_residual: f64,
}

fn dot_slice(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm_slice(v: &[f64]) -> f64 {
    dot_slice(v, v).sqrt()
}

/// Two-pass Modified Gram-Schmidt orthonormalization over arbitrary fixed-dimension vectors.
fn orthonormalize(vectors: &[Vec<f64>], dim: usize, eps: f64) -> Vec<Vec<f64>> {
    let mut basis: Vec<Vec<f64>> = Vec::new();
    for raw in vectors {
        if raw.len() != dim {
            continue;
        }
        let mut w = raw.clone();
        for _ in 0..2 {
            for q in &basis {
                let proj = dot_slice(&w, q);
                for (wi, qi) in w.iter_mut().zip(q) {
                    *wi -= proj * *qi;
                }
            }
        }
        let n = norm_slice(&w);
        if n > eps {
            let inv = 1.0 / n;
            for wi in &mut w {
                *wi *= inv;
            }
            basis.push(w);
        }
    }
    basis
}

/// Compute an orthonormal basis for `ker(jacobian)` in `R^{cols}`.
fn jacobian_nullspace_basis(
    jacobian: &DenseMatrix,
    independent_rows: &[usize],
    tol: f64,
) -> Vec<Vec<f64>> {
    let cols = jacobian.cols();
    if cols == 0 {
        return Vec::new();
    }
    let ind_row_vecs: Vec<Vec<f64>> = independent_rows
        .iter()
        .map(|&r| jacobian.row(r).to_vec())
        .collect();
    let row_basis = orthonormalize(&ind_row_vecs, cols, tol.min(1e-10));
    let expected_null = cols.saturating_sub(row_basis.len());
    if expected_null == 0 {
        return Vec::new();
    }

    let mut null_basis: Vec<Vec<f64>> = Vec::with_capacity(expected_null);
    for col in 0..cols {
        if null_basis.len() >= expected_null {
            break;
        }
        let mut w = vec![0.0; cols];
        w[col] = 1.0;
        for _ in 0..2 {
            for q in &row_basis {
                let proj = dot_slice(&w, q);
                for (wi, qi) in w.iter_mut().zip(q) {
                    *wi -= proj * *qi;
                }
            }
            for nq in &null_basis {
                let proj = dot_slice(&w, nq);
                for (wi, qi) in w.iter_mut().zip(nq) {
                    *wi -= proj * *qi;
                }
            }
        }
        let n = norm_slice(&w);
        if n > 1e-8 {
            let inv = 1.0 / n;
            for wi in &mut w {
                *wi *= inv;
            }
            null_basis.push(w);
        }
    }
    null_basis
}

fn decompose_part_dof(body_id: BodyId3, null_basis: &[Vec<f64>]) -> PartDof {
    let base = 6 * body_id;
    let projected: Vec<Vec<f64>> = null_basis
        .iter()
        .filter_map(|v| {
            if base + 6 <= v.len() {
                let slice = v[base..base + 6].to_vec();
                if norm_slice(&slice) > 1e-6 {
                    Some(slice)
                } else {
                    None
                }
            } else {
                None
            }
        })
        .collect();

    let part_basis = orthonormalize(&projected, 6, 1e-6);
    if part_basis.is_empty() {
        return PartDof {
            body_id,
            translational_dof: 0,
            rotational_dof: 0,
            total_dof: 0,
            motion_axes: Vec::new(),
        };
    }

    // Pure translations are twists in `part_basis` whose angular sub-vector [wx, wy, wz] is zero.
    // Find them via the nullspace of the 3 x k angular projection matrix W * c = 0.
    let k = part_basis.len();
    let w_rows: Vec<Vec<f64>> = (0..3)
        .map(|axis| (0..k).map(|j| part_basis[j][3 + axis]).collect())
        .collect();
    let w_mat = DenseMatrix::from_rows(&w_rows);
    let w_ind = RowIndependence::of(&w_mat, 1e-6);
    let rotational_dof = w_ind.rank.min(k);
    let w_null = jacobian_nullspace_basis(&w_mat, &w_ind.independent, 1e-6);

    let mut motion_axes = Vec::with_capacity(k);
    let mut pure_trans_vecs: Vec<Vec<f64>> = Vec::with_capacity(w_null.len());
    for coeff in &w_null {
        let mut twist = vec![0.0; 6];
        for (j, &c) in coeff.iter().enumerate() {
            for (ti, bi) in twist.iter_mut().zip(&part_basis[j]) {
                *ti += c * *bi;
            }
        }
        let lin = Vector3::new(twist[0], twist[1], twist[2]);
        if let Some(unit) = lin.normalized() {
            motion_axes.push(MotionAxis {
                linear: unit,
                angular: Vector3::ZERO,
                kind: MotionKind::Translation,
            });
        }
        pure_trans_vecs.push(twist);
    }
    let pure_trans_basis = orthonormalize(&pure_trans_vecs, 6, 1e-6);
    let translational_dof = pure_trans_basis.len();

    // Rotational / helical twists lie in the orthogonal complement of `pure_trans_basis` inside `part_basis`.
    let mut rot_candidates = Vec::new();
    for bvec in &part_basis {
        let mut w = bvec.clone();
        for _ in 0..2 {
            for tq in &pure_trans_basis {
                let p = dot_slice(&w, tq);
                for (wi, qi) in w.iter_mut().zip(tq) {
                    *wi -= p * *qi;
                }
            }
        }
        if norm_slice(&w) > 1e-6 {
            rot_candidates.push(w);
        }
    }
    let rot_basis = orthonormalize(&rot_candidates, 6, 1e-6);
    for twist in &rot_basis {
        let lin = Vector3::new(twist[0], twist[1], twist[2]);
        let ang = Vector3::new(twist[3], twist[4], twist[5]);
        if let Some(unit_ang) = ang.normalized() {
            let scaled_lin = lin * (1.0 / ang.length());
            let pitch = scaled_lin.dot(unit_ang);
            let kind = if pitch.abs() > 1e-3 && (scaled_lin - unit_ang * pitch).length() <= 1e-3 {
                MotionKind::Helical
            } else {
                MotionKind::Rotation
            };
            motion_axes.push(MotionAxis {
                linear: scaled_lin,
                angular: unit_ang,
                kind,
            });
        }
    }

    PartDof {
        body_id,
        translational_dof,
        rotational_dof,
        total_dof: translational_dof + rotational_dof,
        motion_axes,
    }
}

/// Compute exact Jacobian rank, global & per-body DOF counts, motion axes, and any
/// redundant or conflicting constraint indices at the assembly's current configuration.
pub fn analyze_dof(
    system: &AssemblySystem3,
    options: &SolveOptions,
) -> Result<DofAnalysis, ConstraintError> {
    system.validate()?;
    let initial_values = system.state();
    let state = AssemblyState {
        values: initial_values.clone(),
    };
    let eval = system.evaluate_state(&state);
    let tol = rank_threshold(options.tolerance);
    let independence = RowIndependence::of(&eval.jacobian, tol);
    let residual = norm(&eval.residuals);
    let total_dof = eval.jacobian.cols().saturating_sub(independence.rank);

    let mut max_res_per_constraint: BTreeMap<usize, f64> = BTreeMap::new();
    for (row_idx, &res) in eval.residuals.iter().enumerate() {
        if let Some(&owner) = eval.owners.get(row_idx) {
            let entry = max_res_per_constraint.entry(owner).or_insert(0.0);
            *entry = entry.max(res.abs());
        }
    }

    let null_basis = jacobian_nullspace_basis(&eval.jacobian, &independence.independent, tol);
    let part_dofs: Vec<PartDof> = (0..system.bodies.len())
        .map(|bid| decompose_part_dof(bid, &null_basis))
        .collect();

    let (status, redundant, conflicting) = if residual > tol {
        let rows = if independence.dependent.is_empty() {
            eval.residuals
                .iter()
                .enumerate()
                .filter(|(_, v)| v.abs() > tol)
                .map(|(r, _)| r)
                .collect::<Vec<_>>()
        } else {
            independence.dependent.clone()
        };
        let conflict_indices =
            system.minimal_conflicting_subset(&initial_values, options, &rows, &eval.owners);
        let conflicting: Vec<ConflictingConstraint> = conflict_indices
            .iter()
            .map(|&idx| ConflictingConstraint {
                constraint_index: idx,
                residual: max_res_per_constraint
                    .get(&idx)
                    .copied()
                    .unwrap_or(residual),
            })
            .collect();
        (
            ConstraintStatus::Inconsistent {
                residual,
                conflicting_constraints: conflict_indices,
            },
            Vec::new(),
            conflicting,
        )
    } else if !independence.dependent.is_empty() {
        let red_indices = system.constraint_indices(&independence.dependent, &eval.owners);
        let redundant: Vec<RedundantConstraint> = red_indices
            .iter()
            .map(|&idx| RedundantConstraint {
                constraint_index: idx,
                residual: max_res_per_constraint.get(&idx).copied().unwrap_or(0.0),
            })
            .collect();
        let status = if total_dof > 0 {
            ConstraintStatus::UnderConstrained { dof: total_dof }
        } else {
            ConstraintStatus::OverConstrained {
                redundant_constraints: red_indices,
            }
        };
        (status, redundant, Vec::new())
    } else if total_dof > 0 {
        (
            ConstraintStatus::UnderConstrained { dof: total_dof },
            Vec::new(),
            Vec::new(),
        )
    } else {
        (ConstraintStatus::WellConstrained, Vec::new(), Vec::new())
    };

    Ok(DofAnalysis {
        total_dof,
        jacobian_rank: independence.rank,
        status,
        part_dofs,
        redundant,
        conflicting,
    })
}

/// Drag `body_id` toward `target_origin` using manifold-preserving continuation and return
/// the updated pose together with full [`DofAnalysis`].
pub fn drag_part(
    system: &mut AssemblySystem3,
    body_id: BodyId3,
    target_origin: Point3,
    options: &SolveOptions,
) -> Result<DragResult, ConstraintError> {
    let report = system.drag_solve(body_id, target_origin, options)?;
    let body = system.body(body_id)?;
    let analysis = analyze_dof(system, options)?;
    Ok(DragResult {
        body_id,
        final_origin: body.origin,
        final_rotation: body.rotation,
        report,
        analysis,
    })
}

/// Step a cloned copy of `system` smoothly through `targets` for `body_id` without mutating
/// the caller's assembly, reporting residuals and body poses at every waypoint.
pub fn sweep_kinematic_motion(
    system: &AssemblySystem3,
    body_id: BodyId3,
    targets: &[Point3],
    options: &SolveOptions,
) -> Result<KinematicSweepResult, ConstraintError> {
    system.validate()?;
    system.body(body_id)?;
    for &t in targets {
        ConstraintError::check_point3("sweep target", t)?;
    }
    let mut work = system.clone();
    let tol = rank_threshold(options.tolerance);
    let mut points = Vec::with_capacity(targets.len());
    let mut converged = true;
    let mut max_residual = 0.0_f64;

    for &target in targets {
        let drag = drag_part(&mut work, body_id, target, options)?;
        max_residual = max_residual.max(drag.report.residual);
        if drag.report.residual > tol {
            converged = false;
        }
        points.push(KinematicSweepPoint {
            target,
            achieved: drag.final_origin,
            body_positions: work.bodies().to_vec(),
            residual: drag.report.residual,
            dof: drag.analysis.total_dof,
        });
    }

    Ok(KinematicSweepResult {
        points,
        converged,
        max_residual,
    })
}

impl AssemblySystem3 {
    /// Analyze instantaneous DOF, Jacobian rank, redundant, and conflicting constraints.
    pub fn analyze_dof(&self, options: &SolveOptions) -> Result<DofAnalysis, ConstraintError> {
        analyze_dof(self, options)
    }

    /// Drag `body_id` along its constraint manifold and return full kinematic diagnostics.
    pub fn drag_part(
        &mut self,
        body_id: BodyId3,
        target_origin: Point3,
        options: &SolveOptions,
    ) -> Result<DragResult, ConstraintError> {
        drag_part(self, body_id, target_origin, options)
    }

    /// Evaluate kinematic motion across sequential waypoints for `body_id`.
    pub fn sweep_kinematic_motion(
        &self,
        body_id: BodyId3,
        targets: &[Point3],
        options: &SolveOptions,
    ) -> Result<KinematicSweepResult, ConstraintError> {
        sweep_kinematic_motion(self, body_id, targets, options)
    }
}
