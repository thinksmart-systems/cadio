//! Coupled multi-loop `SE(3)^M` damped Levenberg-Marquardt solver with deterministic
//! Bland-tie-broken primal-dual active-set handling for inequality contact limits.
//!
//! Solves open chains, multi-loop linkages, gear trains (`Gear`), linear actuators
//! (`RackAndPinion`), planar cams (`CamFollower`), and bounded contact stops (`LimitDistance`,
//! `LimitAngle`) simultaneously to `<= 1e-9` mm/rad and emits an SVD [`OverConstraintReport`].

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::mate::{
    AssemblyMate, MateDofKind, MateError, MateKind, SolvedMateInfo, SolvedMateTree,
    anchor_world_frame,
};
use cadio_model::{OccurrencePlacement, Vector3};

use crate::constraint::assembly3_advanced::{
    CoupledEvalContext, CoupledEvaluation, CoupledRowOwner, CoupledState, LimitBoundState,
    RigidPose, evaluate_coupled_system,
};
use crate::constraint::svd::{default_svd_rel_tol, thin_svd};
use crate::constraint::{ConstraintStatus, dot, norm};

use super::over_constraint::{OverConstraintReport, analyze_over_constraint};

/// Solver tolerances and iteration limits for [`solve_coupled_assembly`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoupledSolveOptions {
    /// Residual convergence threshold (mm / rad). Default `1e-10` (strictly `<= 1e-9`).
    pub tolerance: f64,
    /// Maximum damped Levenberg-Marquardt iterations per active-set subproblem.
    pub max_lm_iterations: usize,
    /// Maximum primal-dual active-set outer iterations.
    pub max_active_set_iterations: usize,
}

impl Default for CoupledSolveOptions {
    fn default() -> Self {
        Self {
            tolerance: 1e-10,
            max_lm_iterations: 120,
            max_active_set_iterations: 32,
        }
    }
}

/// Complete outcome of a coupled multi-loop active-set assembly solve.
#[derive(Clone, Debug, PartialEq)]
pub struct CoupledSolveOutcome {
    /// Final world placements for every occurrence in `base_placements`.
    pub placements: BTreeMap<String, OccurrencePlacement>,
    /// Solved per-mate metadata and world-space DOF descriptors.
    pub mates: Vec<SolvedMateInfo>,
    /// Grounded root occurrence IDs.
    pub roots: Vec<String>,
    /// Final Euclidean residual norm.
    pub residual: f64,
    /// Total inner LM iterations executed.
    pub lm_iterations: usize,
    /// Total active-set outer iterations executed.
    pub active_set_iterations: usize,
    /// Active inequality limit states at termination.
    pub active_limits: BTreeMap<String, LimitBoundState>,
    /// Full pure-Rust Jacobian SVD over-constraint and mobility report.
    pub report: OverConstraintReport,
}

impl CoupledSolveOutcome {
    /// Convert solved placements, mates, and roots into [`SolvedMateTree`].
    pub fn to_solved_mate_tree(&self) -> SolvedMateTree {
        SolvedMateTree {
            placements: self.placements.clone(),
            mates: self.mates.clone(),
            roots: self.roots.clone(),
        }
    }
}

/// Validate coupled assembly inputs upfront before building the Jacobian.
pub fn validate_coupled_inputs(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    grounded: &[String],
) -> Result<(), MateError> {
    for placement in base_placements.values() {
        if !placement.is_finite() {
            return Err(MateError::NonFinite);
        }
    }
    for g in grounded {
        if !base_placements.contains_key(g) {
            return Err(MateError::InvalidAnchor {
                reason: format!("unknown grounded occurrence `{g}`"),
            });
        }
    }
    let mut seen_ids = BTreeSet::new();
    for mate in mates {
        if !seen_ids.insert(mate.id.clone()) {
            return Err(MateError::DuplicateMateId {
                id: mate.id.clone(),
            });
        }
        mate.validate()?;
        if !base_placements.contains_key(&mate.parent.entity) {
            return Err(MateError::InvalidAnchor {
                reason: format!("unknown parent occurrence `{}`", mate.parent.entity),
            });
        }
        if !base_placements.contains_key(&mate.child.entity) {
            return Err(MateError::InvalidAnchor {
                reason: format!("unknown child occurrence `{}`", mate.child.entity),
            });
        }
    }
    Ok(())
}

/// Solve a coupled multi-loop assembly using `base_placements` as both reference frames and seed.
pub fn solve_coupled_assembly(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    grounded: &[String],
    options: CoupledSolveOptions,
) -> Result<CoupledSolveOutcome, MateError> {
    solve_coupled_assembly_with_seed(
        base_placements,
        base_placements,
        mates,
        grounded,
        &BTreeMap::new(),
        options,
    )
}

/// Solve a coupled multi-loop assembly and return [`SolvedMateTree`], refusing inconsistent
/// loops with a structured [`MateError::OverConstrained`] naming the conflicting mates.
pub fn solve_coupled_assembly_tree(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    grounded: &[String],
    options: CoupledSolveOptions,
) -> Result<SolvedMateTree, MateError> {
    let outcome = solve_coupled_assembly(base_placements, mates, grounded, options)?;
    if matches!(outcome.report.status, ConstraintStatus::Inconsistent { .. }) {
        let ids = outcome.report.conflicting_mate_ids();
        return Err(MateError::OverConstrained {
            reason: format!(
                "inconsistent assembly mates [{}] (residual {:.3e})",
                ids.join(", "),
                outcome.residual
            ),
        });
    }
    Ok(outcome.to_solved_mate_tree())
}

/// Solve a coupled multi-loop assembly with explicit reference (`base_placements`), desired/initial
/// pose (`seed_placements`), and optional warm-started active inequality limits.
pub fn solve_coupled_assembly_with_seed(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    seed_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    grounded: &[String],
    initial_active_limits: &BTreeMap<String, LimitBoundState>,
    options: CoupledSolveOptions,
) -> Result<CoupledSolveOutcome, MateError> {
    validate_coupled_inputs(base_placements, mates, grounded)?;
    for placement in seed_placements.values() {
        if !placement.is_finite() {
            return Err(MateError::NonFinite);
        }
    }

    let roots = determine_grounded_roots(base_placements, mates, grounded);
    let ctx = CoupledEvalContext::build(base_placements, &roots, mates)?;

    let desired_poses: Vec<RigidPose> = ctx
        .body_to_occ
        .iter()
        .map(|occ| {
            let p = seed_placements
                .get(occ)
                .copied()
                .unwrap_or_else(|| base_placements[occ]);
            RigidPose::from_placement(p)
        })
        .collect();

    let tol = options.tolerance.clamp(1e-13, 1e-6);
    let mut active_limits: BTreeMap<String, LimitBoundState> = initial_active_limits
        .iter()
        .filter(|&(_, &v)| v != LimitBoundState::Inactive)
        .map(|(k, &v)| (k.clone(), v))
        .collect();
    let mut seen_sets: BTreeSet<BTreeMap<String, LimitBoundState>> = BTreeSet::new();

    let mut total_lm_iters = 0usize;
    let mut active_iters = 0usize;
    let mut best_state = make_initial_state(&desired_poses, mates, &ctx);
    let mut best_eval = evaluate_coupled_system(&best_state, mates, &ctx, &active_limits);
    let mut dual_multipliers: BTreeMap<String, f64> = BTreeMap::new();

    for outer in 0..options.max_active_set_iterations.max(1) {
        active_iters = outer + 1;
        seen_sets.insert(active_limits.clone());

        let (state, eval, iters) = solve_subproblem_with_continuation(
            &desired_poses,
            base_placements,
            mates,
            &ctx,
            &active_limits,
            tol,
            options.max_lm_iterations,
        );
        total_lm_iters += iters;
        best_state = state;
        best_eval = eval;

        let res_norm = norm(&best_eval.residuals);
        if res_norm > tol * 10.0 {
            // Current active set is inconsistent (e.g. colliding opposing limits or hard conflict).
            dual_multipliers = compute_dual_multipliers(&best_state, &desired_poses, &best_eval);
            break;
        }

        // 1. Check primal feasibility of all inequality limits (deterministic Bland tie-break by mate_id).
        let mut worst_violation: Option<(String, LimitBoundState, f64)> = None;
        for lim in &best_eval.limits {
            let current_bound = active_limits
                .get(&lim.mate_id)
                .copied()
                .unwrap_or(LimitBoundState::Inactive);
            if current_bound != LimitBoundState::Inactive {
                continue;
            }
            if lim.value < lim.min - tol {
                let viol = lim.min - lim.value;
                update_bland_candidate(
                    &mut worst_violation,
                    &lim.mate_id,
                    LimitBoundState::ActiveLower,
                    viol,
                );
            } else if lim.value > lim.max + tol {
                let viol = lim.value - lim.max;
                update_bland_candidate(
                    &mut worst_violation,
                    &lim.mate_id,
                    LimitBoundState::ActiveUpper,
                    viol,
                );
            }
        }

        if let Some((mate_id, bound, _)) = worst_violation {
            let mut next_set = active_limits.clone();
            next_set.insert(mate_id, bound);
            if seen_sets.contains(&next_set) {
                dual_multipliers =
                    compute_dual_multipliers(&best_state, &desired_poses, &best_eval);
                break;
            }
            active_limits = next_set;
            continue;
        }

        // 2. Primal feasible: evaluate KKT dual multipliers against `desired_poses` and release
        //    any active limit whose multiplier is strictly negative (Bland order by mate_id).
        dual_multipliers = compute_dual_multipliers(&best_state, &desired_poses, &best_eval);
        let release_id = active_limits.keys().find(|mate_id| {
            dual_multipliers
                .get(*mate_id)
                .is_some_and(|&lambda| lambda < -1e-9)
        });
        if let Some(id_to_drop) = release_id.cloned() {
            let mut next_set = active_limits.clone();
            next_set.remove(&id_to_drop);
            if seen_sets.contains(&next_set) {
                break;
            }
            active_limits = next_set;
            continue;
        }

        break;
    }

    let report = analyze_over_constraint(
        &best_eval,
        &ctx,
        &active_limits,
        &dual_multipliers,
        tol.max(1e-8),
    );
    let residual = report.residual;

    let mut placements = BTreeMap::new();
    for (bid, occ_id) in ctx.body_to_occ.iter().enumerate() {
        placements.insert(occ_id.clone(), best_state.poses[bid].to_placement());
    }

    let solved_mates = describe_solved_mates(&placements, mates)?;

    Ok(CoupledSolveOutcome {
        placements,
        mates: solved_mates,
        roots,
        residual,
        lm_iterations: total_lm_iters,
        active_set_iterations: active_iters,
        active_limits,
        report,
    })
}

/// Evaluate the SVD [`OverConstraintReport`] directly at an already-computed pose snapshot
/// without running nonlinear iterations (used for read-only observation of live sessions).
pub fn analyze_coupled_snapshot(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    current_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    grounded: &[String],
    tolerance: f64,
) -> Result<OverConstraintReport, MateError> {
    validate_coupled_inputs(base_placements, mates, grounded)?;
    let roots = determine_grounded_roots(base_placements, mates, grounded);
    let ctx = CoupledEvalContext::build(base_placements, &roots, mates)?;

    let poses: Vec<RigidPose> = ctx
        .body_to_occ
        .iter()
        .map(|occ| {
            let p = current_placements
                .get(occ)
                .copied()
                .unwrap_or_else(|| base_placements[occ]);
            RigidPose::from_placement(p)
        })
        .collect();

    let state = make_initial_state(&poses, mates, &ctx);
    let probe = evaluate_coupled_system(&state, mates, &ctx, &BTreeMap::new());
    let tol = tolerance.clamp(1e-13, 1e-6);

    let mut active_limits = BTreeMap::new();
    for lim in &probe.limits {
        if lim.value <= lim.min + 1e-6 {
            active_limits.insert(lim.mate_id.clone(), LimitBoundState::ActiveLower);
        } else if lim.value >= lim.max - 1e-6 {
            active_limits.insert(lim.mate_id.clone(), LimitBoundState::ActiveUpper);
        }
    }
    let eval = evaluate_coupled_system(&state, mates, &ctx, &active_limits);
    let duals = compute_dual_multipliers(&state, &poses, &eval);
    Ok(analyze_over_constraint(
        &eval,
        &ctx,
        &active_limits,
        &duals,
        tol.max(1e-8),
    ))
}

fn update_bland_candidate(
    current: &mut Option<(String, LimitBoundState, f64)>,
    mate_id: &str,
    bound: LimitBoundState,
    violation: f64,
) {
    match current {
        None => *current = Some((mate_id.to_owned(), bound, violation)),
        Some((best_id, _, best_viol)) => {
            if violation > *best_viol + 1e-12
                || ((violation - *best_viol).abs() <= 1e-12 && mate_id < best_id.as_str())
            {
                *current = Some((mate_id.to_owned(), bound, violation));
            }
        }
    }
}

fn make_initial_state(
    poses: &[RigidPose],
    mates: &[AssemblyMate],
    ctx: &CoupledEvalContext,
) -> CoupledState {
    let mut state = CoupledState {
        poses: poses.to_vec(),
        unwrapped_angles: BTreeMap::new(),
    };
    state.refresh_unwrapped(mates, ctx);
    state
}

fn solve_subproblem_with_continuation(
    desired_poses: &[RigidPose],
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    ctx: &CoupledEvalContext,
    active_limits: &BTreeMap<String, LimitBoundState>,
    tol: f64,
    max_iters: usize,
) -> (CoupledState, CoupledEvaluation, usize) {
    let max_driven_deg = mates
        .iter()
        .filter_map(|m| match m.kind {
            MateKind::Revolute { angle } => Some(angle.abs()),
            _ => None,
        })
        .fold(0.0_f64, f64::max);

    // For large driven rotations (> 120 deg), step linearly from base pose so unwrapped angles
    // track multi-turn gear ratios and rack strokes without 180-degree wrap jumps.
    if max_driven_deg > 120.0 {
        let base_poses: Vec<RigidPose> = ctx
            .body_to_occ
            .iter()
            .map(|occ| RigidPose::from_placement(base_placements[occ]))
            .collect();
        let steps = ((max_driven_deg / 45.0).ceil() as usize).clamp(4, 32);
        let (state, eval, iters) = run_homotopy(
            &base_poses,
            mates,
            ctx,
            active_limits,
            tol,
            max_iters,
            steps,
        );
        if norm(&eval.residuals) <= tol * 10.0 {
            return (state, eval, iters);
        }
    }

    let mut direct_state = make_initial_state(desired_poses, mates, ctx);
    let (direct_eval, direct_iters) =
        run_svd_lm(&mut direct_state, mates, ctx, active_limits, tol, max_iters);
    if norm(&direct_eval.residuals) <= tol {
        return (direct_state, direct_eval, direct_iters);
    }

    // Retry via smooth 8-step continuation from base poses in case a large step hit a saddle.
    let base_poses: Vec<RigidPose> = ctx
        .body_to_occ
        .iter()
        .map(|occ| RigidPose::from_placement(base_placements[occ]))
        .collect();
    let (cont_state, cont_eval, cont_iters) =
        run_homotopy(&base_poses, mates, ctx, active_limits, tol, max_iters, 8);
    if norm(&cont_eval.residuals) < norm(&direct_eval.residuals) {
        (cont_state, cont_eval, direct_iters + cont_iters)
    } else {
        (direct_state, direct_eval, direct_iters + cont_iters)
    }
}

fn run_homotopy(
    base_poses: &[RigidPose],
    mates: &[AssemblyMate],
    ctx: &CoupledEvalContext,
    active_limits: &BTreeMap<String, LimitBoundState>,
    tol: f64,
    max_iters: usize,
    steps: usize,
) -> (CoupledState, CoupledEvaluation, usize) {
    let mut state = make_initial_state(base_poses, mates, ctx);
    let mut total_iters = 0usize;
    let sub_iters = (max_iters / 2).clamp(20, 60);

    for step in 1..=steps {
        let alpha = (step as f64) / (steps as f64);
        let scaled_mates: Vec<AssemblyMate> = mates
            .iter()
            .map(|m| {
                let mut copy = m.clone();
                copy.kind = match m.kind {
                    MateKind::Revolute { angle } => MateKind::Revolute {
                        angle: angle * alpha,
                    },
                    MateKind::Slider { offset } => MateKind::Slider {
                        offset: offset * alpha,
                    },
                    ref other => other.clone(),
                };
                copy
            })
            .collect();
        let (_, iters) = run_svd_lm(
            &mut state,
            &scaled_mates,
            ctx,
            active_limits,
            if step == steps { tol } else { tol.max(1e-7) },
            if step == steps { max_iters } else { sub_iters },
        );
        total_iters += iters;
    }

    let final_eval = evaluate_coupled_system(&state, mates, ctx, active_limits);
    (state, final_eval, total_iters)
}

/// Damped Levenberg-Marquardt inner solver powered directly by pure-Rust thin SVD.
fn run_svd_lm(
    state: &mut CoupledState,
    mates: &[AssemblyMate],
    ctx: &CoupledEvalContext,
    active_limits: &BTreeMap<String, LimitBoundState>,
    tol: f64,
    max_iters: usize,
) -> (CoupledEvaluation, usize) {
    for &(bid, _, pose) in &ctx.grounded_bodies {
        state.poses[bid] = pose;
    }
    let mut eval = evaluate_coupled_system(state, mates, ctx, active_limits);
    let mut cost = 0.5 * dot(&eval.residuals, &eval.residuals);
    let mut damping = 1e-4_f64;
    let mut iterations = 0usize;

    while iterations < max_iters && norm(&eval.residuals) > tol {
        if eval.jacobian.rows() == 0 || eval.jacobian.cols() == 0 {
            break;
        }
        // Hold grounded rigid bodies identically fixed during LM updates so intermediate damped
        // iterations never transmit spurious drift through a wobbling ground frame into free DOFs.
        let mut lm_jac = eval.jacobian.clone();
        for &(bid, _, _) in &ctx.grounded_bodies {
            let base = 6 * bid;
            for r in 0..lm_jac.rows() {
                for c in 0..6 {
                    lm_jac.set(r, base + c, 0.0);
                }
            }
        }
        let grad = lm_jac.transpose_mul_vector(&eval.residuals);
        if norm(&grad) <= 1e-13 * (1.0 + norm(&eval.residuals)) {
            break;
        }

        let svd = thin_svd(&lm_jac);
        let neg_res: Vec<f64> = eval.residuals.iter().map(|&r| -r).collect();

        iterations += 1;
        let mut accepted = false;
        let mut trial_damping = damping;
        for _ in 0..16 {
            let mut step = svd.solve_damped(&neg_res, trial_damping);
            if step.iter().any(|v| !v.is_finite()) {
                trial_damping = (trial_damping * 10.0).min(1e10);
                continue;
            }
            // Clamp rotational increments per step to <= 0.5 rad to keep SO(3) linearizations local.
            let mut max_rot = 0.0_f64;
            for b in 0..state.poses.len() {
                let base = 6 * b + 3;
                let rn =
                    (step[base].powi(2) + step[base + 1].powi(2) + step[base + 2].powi(2)).sqrt();
                max_rot = max_rot.max(rn);
            }
            if max_rot > 0.5 {
                let s = 0.5 / max_rot;
                for v in &mut step {
                    *v *= s;
                }
            }

            if norm(&step) <= 1e-15 {
                break;
            }

            let mut trial = state.clone();
            trial.apply_increment(&step);
            trial.refresh_unwrapped(mates, ctx);
            let trial_eval = evaluate_coupled_system(&trial, mates, ctx, active_limits);
            let trial_cost = 0.5 * dot(&trial_eval.residuals, &trial_eval.residuals);
            if trial_cost.is_finite() && trial_cost < cost {
                *state = trial;
                eval = trial_eval;
                cost = trial_cost;
                damping = (trial_damping * 0.25).max(1e-14);
                accepted = true;
                break;
            }
            trial_damping = (trial_damping * 10.0).min(1e10);
        }
        if !accepted {
            break;
        }
    }

    (eval, iterations)
}

/// Compute exact KKT dual multipliers for active inequality limits relative to `desired_poses`.
///
/// Solves `J^T nu = delta_desired` via thin SVD; positive multiplier means `desired_poses`
/// pushes against the active stop, while negative multiplier triggers smooth release.
fn compute_dual_multipliers(
    state: &CoupledState,
    desired_poses: &[RigidPose],
    eval: &CoupledEvaluation,
) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    let has_active = eval
        .owners
        .iter()
        .any(|o| matches!(o, CoupledRowOwner::ActiveLimit { .. }));
    if !has_active || eval.jacobian.rows() == 0 || eval.jacobian.cols() == 0 {
        return out;
    }

    let mut delta_desired = Vec::with_capacity(state.dim());
    for (cur, &des) in state.poses.iter().zip(desired_poses) {
        delta_desired.extend_from_slice(&cur.tangent_to(des));
    }

    let svd = thin_svd(&eval.jacobian);
    let rel_tol = default_svd_rel_tol(eval.jacobian.rows(), eval.jacobian.cols());
    let nu = svd.solve_transpose_least_squares(&delta_desired, rel_tol);

    for (row_idx, owner) in eval.owners.iter().enumerate() {
        if let CoupledRowOwner::ActiveLimit { mate_id, bound, .. } = owner {
            let lambda = match bound {
                LimitBoundState::ActiveUpper => nu[row_idx],
                LimitBoundState::ActiveLower => -nu[row_idx],
                LimitBoundState::Inactive => 0.0,
            };
            out.insert(mate_id.clone(), lambda);
        }
    }
    out
}

fn determine_grounded_roots(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    grounded: &[String],
) -> Vec<String> {
    if !grounded.is_empty() {
        let mut set: BTreeSet<String> = grounded.iter().cloned().collect();
        let mut touched = BTreeSet::new();
        for mate in mates {
            touched.insert(mate.parent.entity.as_str());
            touched.insert(mate.child.entity.as_str());
        }
        for occ in base_placements.keys() {
            if !touched.contains(occ.as_str()) {
                set.insert(occ.clone());
            }
        }
        return set.into_iter().collect();
    }

    let mut undirected: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut has_incoming = BTreeSet::new();
    for mate in mates {
        has_incoming.insert(mate.child.entity.as_str());
        undirected
            .entry(mate.parent.entity.as_str())
            .or_default()
            .push(mate.child.entity.as_str());
        undirected
            .entry(mate.child.entity.as_str())
            .or_default()
            .push(mate.parent.entity.as_str());
    }

    let mut roots: BTreeSet<String> = base_placements
        .keys()
        .filter(|occ| !has_incoming.contains(occ.as_str()))
        .cloned()
        .collect();

    let mut visited = BTreeSet::new();
    for start in base_placements.keys().map(String::as_str) {
        if !visited.insert(start) {
            continue;
        }
        let mut comp = Vec::new();
        let mut stack = vec![start];
        while let Some(node) = stack.pop() {
            comp.push(node);
            if let Some(neighbors) = undirected.get(node) {
                for &next in neighbors {
                    if visited.insert(next) {
                        stack.push(next);
                    }
                }
            }
        }
        if !comp.iter().any(|n| roots.contains(*n)) {
            let comp_set: BTreeSet<&str> = comp.iter().copied().collect();
            let chosen = mates
                .iter()
                .find_map(|m| comp_set.get(m.parent.entity.as_str()).copied())
                .or_else(|| comp.iter().copied().min());
            if let Some(seed) = chosen {
                roots.insert(seed.to_owned());
            }
        }
    }
    roots.into_iter().collect()
}

fn describe_solved_mates(
    placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
) -> Result<Vec<SolvedMateInfo>, MateError> {
    let mut out = Vec::with_capacity(mates.len());
    for mate in mates {
        let p_world = anchor_world_frame(&mate.parent, placements[&mate.parent.entity])?;
        let c_world = anchor_world_frame(&mate.child, placements[&mate.child.entity])?;
        let dof = match mate.kind {
            MateKind::Fastened { .. } => MateDofKind::Fixed,
            MateKind::Revolute { angle } => MateDofKind::Revolute {
                axis_origin: p_world.origin,
                axis_dir: p_world.normal,
                angle,
            },
            MateKind::Slider { offset } => MateDofKind::Slider {
                axis_origin: p_world.origin,
                axis_dir: p_world.normal,
                offset,
            },
            MateKind::FreeRevolute | MateKind::Gear { .. } | MateKind::LimitAngle { .. } => {
                let cu = Vector3::new(
                    c_world.ref_axis[0],
                    c_world.ref_axis[1],
                    c_world.ref_axis[2],
                );
                let pu = Vector3::new(
                    p_world.ref_axis[0],
                    p_world.ref_axis[1],
                    p_world.ref_axis[2],
                );
                let pv = Vector3::new(
                    p_world.binormal[0],
                    p_world.binormal[1],
                    p_world.binormal[2],
                );
                MateDofKind::Revolute {
                    axis_origin: p_world.origin,
                    axis_dir: p_world.normal,
                    angle: cu.dot(pv).atan2(cu.dot(pu)).to_degrees(),
                }
            }
            MateKind::FreeSlider
            | MateKind::RackAndPinion { .. }
            | MateKind::LimitDistance { .. } => {
                let diff = Vector3::new(
                    c_world.origin[0] - p_world.origin[0],
                    c_world.origin[1] - p_world.origin[1],
                    c_world.origin[2] - p_world.origin[2],
                );
                let pn = Vector3::new(p_world.normal[0], p_world.normal[1], p_world.normal[2]);
                MateDofKind::Slider {
                    axis_origin: p_world.origin,
                    axis_dir: p_world.normal,
                    offset: diff.dot(pn),
                }
            }
            MateKind::Coincident | MateKind::Distance { .. } | MateKind::CamFollower { .. } => {
                MateDofKind::Planar
            }
            MateKind::Concentric => MateDofKind::Cylindrical,
            MateKind::Parallel | MateKind::Perpendicular | MateKind::Angle { .. } => {
                MateDofKind::ParallelOrient
            }
        };
        out.push(SolvedMateInfo {
            id: mate.id.clone(),
            parent_entity: mate.parent.entity.clone(),
            child_entity: mate.child.entity.clone(),
            kind: mate.kind.clone(),
            dof,
        });
    }
    Ok(out)
}
