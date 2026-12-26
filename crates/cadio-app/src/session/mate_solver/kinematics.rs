//! Interactive DOF dragging and kinematic sweep with clearance/clash evaluation.

use std::collections::BTreeMap;

use cadio_kernel::constraint::{Point3, SolveOptions};
use cadio_model::mate::{AssemblyMate, MateError};
use cadio_model::{Body, OccurrencePlacement, Tolerance};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::super::builtin::MatePlacementInfo;
use super::super::{Placement, Session};
use super::numerical::{build_assembly_system, soft_target_seed, solve_loop_from_seed};
use super::{
    AssemblySolveOutcome, MateGraphInfo, MateSolverError, inspect_mate_graph_with_grounded,
    rigid_body_to_placement, solve_assembly_mates_with_grounded,
};

fn default_true() -> bool {
    true
}

/// Request parameters for [`sweep_assembly_kinematics`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveKinematicSweepParams {
    /// Target occurrence ID or mate ID to guide through `waypoints`.
    pub target: String,
    /// Ordered 3D world-space target positions for the guided occurrence.
    pub waypoints: Vec<[f64; 3]>,
    /// Whether to evaluate exact B-Rep interference and surface gap at every waypoint.
    #[serde(default = "default_true")]
    pub check_interference: bool,
    /// Optional positive finite solver tolerance overriding [`SolveOptions::default`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
}

impl ObserveKinematicSweepParams {
    /// Validate request parameters before building or solving the assembly system.
    pub fn validate(&self) -> Result<(), String> {
        if self.target.trim().is_empty() {
            return Err("kinematic sweep target cannot be empty".to_owned());
        }
        if self.waypoints.is_empty() {
            return Err("kinematic sweep requires at least one waypoint".to_owned());
        }
        for (idx, wp) in self.waypoints.iter().enumerate() {
            if !wp.iter().all(|v| v.is_finite()) {
                return Err(format!(
                    "kinematic sweep waypoint[{idx}] contains non-finite coordinate"
                ));
            }
        }
        if let Some(tol) = self.tolerance
            && (!tol.is_finite() || tol <= 0.0)
        {
            return Err("kinematic sweep tolerance must be positive and finite".to_owned());
        }
        Ok(())
    }
}

/// Single colliding body pair detected at a kinematic sweep waypoint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KinematicClashPair {
    pub a: String,
    pub b: String,
    pub overlap_volume: f64,
    pub fallback_used: bool,
}

/// Per-waypoint solved pose, kinematic residual, and optional interference/clearance summary.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KinematicWaypointOutcome {
    pub target: [f64; 3],
    pub achieved: [f64; 3],
    pub residual: f64,
    pub dof: usize,
    pub placements: BTreeMap<String, MatePlacementInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_clearance: Option<f64>,
    #[serde(default)]
    pub colliding_pairs: Vec<KinematicClashPair>,
}

/// Complete deterministic outcome of [`sweep_assembly_kinematics`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KinematicSweepOutcome {
    pub target: String,
    pub converged: bool,
    pub max_residual: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_clearance: Option<f64>,
    pub has_clash: bool,
    pub waypoints: Vec<KinematicWaypointOutcome>,
}

/// Articulate an assembly along a displacement `delta` or scalar mate `value` while keeping all
/// loop constraints active.
///
/// `target` may name either:
/// - An existing [`AssemblyMate::id`] (with `value: Some(v)` updating that mate's scalar
///   parameter, or `delta: Some(d)` biasing its child occurrence); or
/// - An existing occurrence ID in `base_placements` (with `delta: Some(d)` shifting its
///   initial pose before projecting onto the active constraint manifold).
///
/// Refuses cleanly with [`MateSolverError::Inconsistent`] if the requested displacement or
/// scalar parameter exceeds kinematic reachability.
pub fn drag_assembly_dof(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    current_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    target: &str,
    delta: Option<[f64; 3]>,
    value: Option<f64>,
) -> Result<AssemblySolveOutcome, MateSolverError> {
    drag_assembly_dof_with_grounded(
        base_placements,
        current_placements,
        mates,
        target,
        delta,
        value,
        &[],
    )
}

/// Interactive DOF drag honoring explicitly grounded occurrence IDs.
pub fn drag_assembly_dof_with_grounded(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    current_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    target: &str,
    delta: Option<[f64; 3]>,
    value: Option<f64>,
    explicit_grounded: &[String],
) -> Result<AssemblySolveOutcome, MateSolverError> {
    if target.trim().is_empty() {
        return Err(MateSolverError::InvalidTarget {
            reason: "drag target cannot be empty".to_owned(),
        });
    }
    if let Some(d) = delta
        && !d.iter().all(|v| v.is_finite())
    {
        return Err(MateSolverError::Mate(MateError::NonFinite));
    }
    if let Some(v) = value
        && !v.is_finite()
    {
        return Err(MateSolverError::Mate(MateError::NonFinite));
    }

    if super::coupled::has_coupled_mates(mates) {
        return super::coupled::drag_coupled_assembly_dof(
            base_placements,
            current_placements,
            mates,
            target,
            delta,
            value,
            explicit_grounded,
        );
    }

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

    // 1. Check if `target` names a mate ID.
    if let Some(mate_idx) = mates.iter().position(|m| m.id == target) {
        let mut updated_mates = mates.to_vec();
        if let Some(scalar) = value {
            updated_mates[mate_idx].kind =
                updated_mates[mate_idx].kind.with_scalar_value(scalar)?;
            return solve_assembly_mates_with_grounded(&seed, &updated_mates, explicit_grounded);
        }
        let child_id = updated_mates[mate_idx].child.entity.clone();
        if let Some([dx, dy, dz]) = delta {
            let seeded = soft_target_seed(
                base_placements,
                &seed,
                &graph.grounded,
                &updated_mates,
                &child_id,
                [dx, dy, dz],
            )?;
            return solve_drag_seeded(base_placements, &seeded, &graph, &updated_mates, &child_id);
        }
        return solve_drag_seeded(base_placements, &seed, &graph, &updated_mates, &child_id);
    }

    // 2. Otherwise `target` must name an occurrence in `base_placements`.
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
        // Apply scalar update to the unique scalar mate targeting this occurrence, if any.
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
                return solve_assembly_mates_with_grounded(
                    &seed,
                    &updated_mates,
                    explicit_grounded,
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

    if let Some([dx, dy, dz]) = delta {
        seed = soft_target_seed(
            base_placements,
            &seed,
            &graph.grounded,
            mates,
            target,
            [dx, dy, dz],
        )?;
    }

    solve_drag_seeded(base_placements, &seed, &graph, mates, target)
}

fn solve_drag_seeded(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    seed: &BTreeMap<String, OccurrencePlacement>,
    graph: &MateGraphInfo,
    mates: &[AssemblyMate],
    _target_occ: &str,
) -> Result<AssemblySolveOutcome, MateSolverError> {
    let options = SolveOptions::default();
    if !graph.has_cycles {
        // For an acyclic tree with partial-DOF mates (e.g. Concentric, Coincident, Parallel),
        // solving via AssemblySystem3 from the dragged seed preserves free DOF articulation
        // along `delta` instead of resetting to base_placements.
        let res = solve_loop_from_seed(base_placements, seed, graph, mates, &options)?;
        return match res {
            Ok(mut outcome) => {
                outcome.has_cycles = false;
                Ok(outcome)
            }
            Err(err) => Err(err),
        };
    }

    solve_loop_from_seed(base_placements, seed, graph, mates, &options)?
}

fn placement_to_info(p: OccurrencePlacement) -> MatePlacementInfo {
    MatePlacementInfo {
        x: p.x,
        y: p.y,
        z: p.z,
        spin: p.spin,
        tilt: p.tilt,
        roll: p.roll,
    }
}

fn evaluate_waypoint_interference(
    session: &Session,
    placements: &BTreeMap<String, MatePlacementInfo>,
) -> Result<(Option<f64>, Vec<KinematicClashPair>), String> {
    let tolerance = Tolerance::default();
    let mut active = session.visible_placements_at(|feature| {
        placements.get(&feature.id).map_or(feature.placement, |p| {
            Placement::from_degrees(p.x, p.y, p.z, p.spin, p.tilt, p.roll)
        })
    })?;
    active.sort_by_key(|p| &p.feature.id);
    let transformed: Vec<(&str, std::borrow::Cow<'_, Body>)> = active
        .iter()
        .map(|p| (p.feature.id.as_str(), p.placement.apply_body(p.body)))
        .collect();

    let mut min_clearance: Option<f64> = None;
    let mut colliding_pairs = Vec::new();
    for (i, (id_a, body_a)) in transformed.iter().enumerate() {
        for (id_b, body_b) in transformed.iter().skip(i + 1) {
            if let Some(hit) = cadio_kernel::interference::exact_interference(
                body_a.as_ref(),
                body_b.as_ref(),
                tolerance,
            )
            .map_err(|error| {
                format!("cannot verify interference between `{id_a}` and `{id_b}`: {error}")
            })? && hit.overlap_volume > 0.0
            {
                min_clearance = Some(min_clearance.map_or(0.0, |m| m.min(0.0)));
                colliding_pairs.push(KinematicClashPair {
                    a: (*id_a).to_owned(),
                    b: (*id_b).to_owned(),
                    overlap_volume: hit.overlap_volume,
                    fallback_used: hit.fallback_used,
                });
            } else {
                let gap =
                    cadio_kernel::gap::bodies_gap(body_a.as_ref(), body_b.as_ref(), tolerance)
                        .map_err(|error| {
                            format!(
                                "cannot verify clearance between `{id_a}` and `{id_b}`: {error}"
                            )
                        })?;
                min_clearance = Some(min_clearance.map_or(gap.distance, |m| m.min(gap.distance)));
            }
        }
    }

    Ok((min_clearance, colliding_pairs))
}

/// Sweep an assembly occurrence or mate target along `waypoints` while preserving all active
/// kinematic constraints and optionally evaluating per-waypoint interference and surface gap.
///
/// This operation is strictly read-only and never mutates `Session`.
pub fn sweep_assembly_kinematics(
    session: &Session,
    params: &ObserveKinematicSweepParams,
) -> Result<KinematicSweepOutcome, String> {
    params.validate()?;

    let base = session.build_base_placements();
    let mut current = BTreeMap::new();
    for feature in session.computed_features() {
        if feature.suppressed {
            continue;
        }
        if base.contains_key(&feature.id) {
            current.insert(
                feature.id.clone(),
                feature.placement.to_occurrence_placement(),
            );
        }
    }

    let active_mates: Vec<AssemblyMate> = session
        .document
        .mates
        .iter()
        .filter(|mate| {
            base.contains_key(&mate.parent.entity) && base.contains_key(&mate.child.entity)
        })
        .cloned()
        .collect();

    let grounded = session.grounded_occurrences();
    let graph = inspect_mate_graph_with_grounded(&base, &active_mates, &grounded)
        .map_err(|e| e.to_string())?;

    let target_occ_id = if let Some(mate) = active_mates.iter().find(|m| m.id == params.target) {
        mate.child.entity.clone()
    } else if base.contains_key(&params.target) {
        params.target.clone()
    } else {
        return Err(MateSolverError::InvalidTarget {
            reason: format!("unknown kinematic sweep target `{}`", params.target),
        }
        .to_string());
    };

    if graph.grounded.iter().any(|g| g == &target_occ_id) {
        return Err(MateSolverError::InvalidTarget {
            reason: format!("cannot sweep grounded occurrence `{target_occ_id}`"),
        }
        .to_string());
    }

    let built = build_assembly_system(&base, &current, &graph.grounded, &active_mates)
        .map_err(|e| e.to_string())?;
    let target_body_id = *built.occ_to_body.get(&target_occ_id).ok_or_else(|| {
        MateSolverError::InvalidTarget {
            reason: format!("target `{target_occ_id}` missing from assembly system"),
        }
        .to_string()
    })?;

    let mut options = SolveOptions::default();
    if let Some(tol) = params.tolerance {
        options.tolerance = tol;
    }

    let targets: Vec<Point3> = params
        .waypoints
        .iter()
        .map(|[x, y, z]| Point3::new(*x, *y, *z))
        .collect();

    let sweep = cadio_kernel::kinematics::sweep_kinematic_motion(
        &built.system,
        target_body_id,
        &targets,
        &options,
    )
    .map_err(|e| e.to_string())?;

    let mut waypoints = Vec::with_capacity(sweep.points.len());
    let mut overall_min_clearance: Option<f64> = None;
    let mut has_clash = false;

    for point in sweep.points {
        let mut placements = BTreeMap::new();
        for (occ_id, &body_id) in &built.occ_to_body {
            let rigid = point.body_positions[body_id];
            placements.insert(
                occ_id.clone(),
                placement_to_info(rigid_body_to_placement(rigid)),
            );
        }

        let (wp_min_clearance, colliding_pairs) = if params.check_interference {
            // Satisfying the mate equations need not reach a requested pose.
            let miss = point.target.distance(point.achieved);
            if !miss.is_finite()
                || miss > options.tolerance
                || !point.residual.is_finite()
                || point.residual > options.tolerance
            {
                return Err(format!(
                    "waypoint {}: cannot verify interference for `{target_occ_id}`: target miss {miss}, constraint residual {}, tolerance {}",
                    waypoints.len() + 1,
                    point.residual,
                    options.tolerance
                ));
            }
            evaluate_waypoint_interference(session, &placements)
                .map_err(|error| format!("waypoint {}: {error}", waypoints.len() + 1))?
        } else {
            (None, Vec::new())
        };

        if !colliding_pairs.is_empty() {
            has_clash = true;
        }
        if let Some(c) = wp_min_clearance {
            overall_min_clearance = Some(overall_min_clearance.map_or(c, |m| m.min(c)));
        }

        waypoints.push(KinematicWaypointOutcome {
            target: [point.target.x, point.target.y, point.target.z],
            achieved: [point.achieved.x, point.achieved.y, point.achieved.z],
            residual: point.residual,
            dof: point.dof,
            placements,
            min_clearance: wp_min_clearance,
            colliding_pairs,
        });
    }

    Ok(KinematicSweepOutcome {
        target: params.target.clone(),
        converged: sweep.converged,
        max_residual: sweep.max_residual,
        min_clearance: overall_min_clearance,
        has_clash,
        waypoints,
    })
}
