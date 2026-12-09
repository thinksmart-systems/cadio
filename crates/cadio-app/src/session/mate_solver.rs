//! Closed-loop SO(3) assembly mate solver bridging `cadio_model::mate` and
//! `cadio_kernel::constraint::AssemblySystem3`.
//!
//! Acyclic mate forests continue to resolve in closed form via
//! [`cadio_model::mate::solve_mate_tree`] while evaluating Jacobian rank and DOF diagnostics
//! through [`AssemblySystem3`]. Closed kinematic loops and multi-parent convergence graphs
//! (for example four-bar linkages and triangular trusses) are lowered into exact spatial
//! constraints on `SO(3)` rigid-body frames and solved simultaneously with damped least
//! squares.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::f64::consts::{PI, TAU};
use std::fmt;

use cadio_kernel::constraint::{
    AssemblyConstraint3, AssemblySystem3, ConstraintError, ConstraintState, ConstraintStatus,
    DenseMatrix, Point3, RigidBody3, SolveOptions, Vector3, qr_column_pivoted, rotation_increment,
};
use cadio_model::mate::{
    AssemblyMate, MateDofKind, MateError, MateKind, SolvedMateInfo, SolvedMateTree, TopologyAnchor,
    anchor_world_frame, solve_mate_tree,
};
use cadio_model::{Body, OccurrencePlacement, Tolerance};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::builtin::MatePlacementInfo;
use super::{Placement, Session};

const IDENTITY_ROT: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Errors returned while validating, inspecting, or solving an assembly mate graph.
#[derive(Clone, Debug, PartialEq)]
pub enum MateSolverError {
    /// Model-level mate or anchor validation error.
    Mate(MateError),
    /// Kernel-level rigid-body constraint error.
    Constraint(ConstraintError),
    /// Closed-loop constraints could not be satisfied simultaneously.
    Inconsistent {
        residual: f64,
        conflicting_mates: Vec<String>,
        conflicting_indices: Vec<usize>,
    },
    /// Invalid or missing target passed to [`drag_assembly_dof`].
    InvalidTarget { reason: String },
}

impl fmt::Display for MateSolverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mate(error) => error.fmt(f),
            Self::Constraint(error) => error.fmt(f),
            Self::Inconsistent {
                residual,
                conflicting_mates,
                ..
            } => {
                if conflicting_mates.is_empty() {
                    write!(
                        f,
                        "assembly mate loop is inconsistent (residual {residual:.3e})"
                    )
                } else {
                    write!(
                        f,
                        "assembly mate loop is inconsistent at mates [{}] (residual {residual:.3e})",
                        conflicting_mates.join(", ")
                    )
                }
            }
            Self::InvalidTarget { reason } => write!(f, "invalid assembly drag target: {reason}"),
        }
    }
}

impl std::error::Error for MateSolverError {}

impl From<MateError> for MateSolverError {
    fn from(value: MateError) -> Self {
        Self::Mate(value)
    }
}

impl From<ConstraintError> for MateSolverError {
    fn from(value: ConstraintError) -> Self {
        Self::Constraint(value)
    }
}

/// Structural summary of an assembly mate graph before or during solving.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MateGraphInfo {
    /// `true` when the mate graph is a directed forest with no cycles or multi-parent joins.
    pub is_forest: bool,
    /// `true` when any directed or undirected kinematic loop or multi-parent join exists.
    pub has_cycles: bool,
    /// `true` when at least one child occurrence is referenced as child by multiple mates.
    pub has_multi_parent: bool,
    /// Unmated root occurrences in deterministic ID order.
    pub roots: Vec<String>,
    /// Occurrences pinned as grounded frames during `AssemblySystem3` solving.
    pub grounded: Vec<String>,
}

/// Per-occurrence instantaneous translational/rotational DOF summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OccurrenceDofSummary {
    pub occurrence: String,
    pub translational_dof: usize,
    pub rotational_dof: usize,
    pub total_dof: usize,
}

/// Complete deterministic outcome of [`solve_assembly_mates`] or [`drag_assembly_dof`].
#[derive(Clone, Debug, PartialEq)]
pub struct AssemblySolveOutcome {
    /// Final world placements for every occurrence in `base_placements`.
    pub placements: BTreeMap<String, OccurrencePlacement>,
    /// Solved per-mate metadata and world-space DOF descriptors.
    pub mates: Vec<SolvedMateInfo>,
    /// Unmated / grounded root occurrence identities.
    pub roots: Vec<String>,
    /// Final Euclidean residual norm from [`AssemblySystem3`].
    pub residual: f64,
    /// Numerical Jacobian row rank at the solved state.
    pub rank: usize,
    /// Remaining degrees of freedom (`6 * bodies - rank`).
    pub dof: usize,
    /// Constraint status reported by [`AssemblySystem3`].
    pub status: ConstraintStatus,
    /// Whether the mate graph contained cyclic or multi-parent closed kinematic loops.
    pub has_cycles: bool,
    /// Number of active mates evaluated.
    pub mate_count: usize,
    /// Per-occurrence DOF decomposition ordered by occurrence ID.
    pub part_dofs: Vec<OccurrenceDofSummary>,
    /// Consistently redundant constraint indices.
    pub redundant_constraints: Vec<usize>,
    /// Conflicting constraint indices when inconsistent.
    pub conflicting_constraints: Vec<usize>,
}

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

fn summarize_kinematics(
    system: &AssemblySystem3,
    occ_to_body: &BTreeMap<String, usize>,
    options: &SolveOptions,
) -> (Vec<OccurrenceDofSummary>, Vec<usize>, Vec<usize>) {
    let Ok(analysis) = cadio_kernel::kinematics::analyze_dof(system, options) else {
        return (Vec::new(), Vec::new(), Vec::new());
    };
    let part_dofs = occ_to_body
        .iter()
        .filter_map(|(occ, &bid)| {
            analysis.part_dofs.get(bid).map(|pd| OccurrenceDofSummary {
                occurrence: occ.clone(),
                translational_dof: pd.translational_dof,
                rotational_dof: pd.rotational_dof,
                total_dof: pd.total_dof,
            })
        })
        .collect();
    let redundant_constraints = analysis
        .redundant
        .iter()
        .map(|r| r.constraint_index)
        .collect();
    let conflicting_constraints = analysis
        .conflicting
        .iter()
        .map(|c| c.constraint_index)
        .collect();
    (part_dofs, redundant_constraints, conflicting_constraints)
}

impl AssemblySolveOutcome {
    /// Convert solved placements, mates, and roots into [`SolvedMateTree`].
    pub fn to_solved_mate_tree(&self) -> SolvedMateTree {
        SolvedMateTree {
            placements: self.placements.clone(),
            mates: self.mates.clone(),
            roots: self.roots.clone(),
        }
    }

    /// Canonical snake_case label for `status`.
    pub fn status_label(&self) -> &'static str {
        constraint_status_label(&self.status)
    }
}

/// Canonical snake_case label for a [`ConstraintStatus`].
pub fn constraint_status_label(status: &ConstraintStatus) -> &'static str {
    match status {
        ConstraintStatus::WellConstrained => "well_constrained",
        ConstraintStatus::UnderConstrained { .. } => "under_constrained",
        ConstraintStatus::OverConstrained { .. } => "over_constrained",
        ConstraintStatus::Inconsistent { .. } => "inconsistent",
    }
}

/// Cadio canonical Euler rotation matrix `Ry(roll) * Rx(tilt) * Rz(spin)` from degrees.
pub fn euler_to_rotation_matrix(spin_deg: f64, tilt_deg: f64, roll_deg: f64) -> [[f64; 3]; 3] {
    let (sa, ca) = spin_deg.to_radians().sin_cos();
    let (sb, cb) = tilt_deg.to_radians().sin_cos();
    let (sg, cg) = roll_deg.to_radians().sin_cos();
    [
        [cg * ca + sg * sb * sa, -cg * sa + sg * sb * ca, sg * cb],
        [cb * sa, cb * ca, -sb],
        [-sg * ca + cg * sb * sa, sg * sa + cg * sb * ca, cg * cb],
    ]
}

/// Extract Cadio canonical Euler angles `(spin, tilt, roll)` in degrees from a rotation matrix.
pub fn rotation_matrix_to_euler(r: [[f64; 3]; 3]) -> (f64, f64, f64) {
    let sb = (-r[1][2]).clamp(-1.0, 1.0);
    let tilt = sb.asin();
    let (spin, roll) = if r[1][2] <= -(1.0 - 1e-9) {
        (r[2][0].atan2(r[0][0]), 0.0)
    } else if r[1][2] >= 1.0 - 1e-9 {
        ((-r[0][1]).atan2(r[0][0]), 0.0)
    } else {
        (r[1][0].atan2(r[1][1]), r[0][2].atan2(r[2][2]))
    };
    (
        clean_zero(spin.to_degrees()),
        clean_zero(tilt.to_degrees()),
        clean_zero(roll.to_degrees()),
    )
}

/// Convert an SO(3) axis-angle rotation vector (radians) to a row-major rotation matrix.
pub fn axis_angle_to_rotation_matrix(axis_angle: [f64; 3]) -> [[f64; 3]; 3] {
    rotation_increment(Vector3::new(axis_angle[0], axis_angle[1], axis_angle[2]))
}

/// Convert a row-major rotation matrix into its SO(3) logarithm axis-angle vector (radians).
pub fn rotation_matrix_to_axis_angle(matrix: [[f64; 3]; 3]) -> [f64; 3] {
    let trace = matrix[0][0] + matrix[1][1] + matrix[2][2];
    let cosine = ((trace - 1.0) * 0.5).clamp(-1.0, 1.0);
    let skew = Vector3::new(
        matrix[2][1] - matrix[1][2],
        matrix[0][2] - matrix[2][0],
        matrix[1][0] - matrix[0][1],
    );
    let sine = 0.5 * skew.length();
    let angle = sine.atan2(cosine);

    if angle < 1e-10 {
        return [0.5 * skew.x, 0.5 * skew.y, 0.5 * skew.z];
    }

    if PI - angle < 1e-6 {
        let xx = ((matrix[0][0] + 1.0) * 0.5).max(0.0);
        let yy = ((matrix[1][1] + 1.0) * 0.5).max(0.0);
        let zz = ((matrix[2][2] + 1.0) * 0.5).max(0.0);
        let mut axis = if xx >= yy && xx >= zz {
            let x = xx.sqrt();
            if x <= 1e-12 {
                Vector3::new(1.0, 0.0, 0.0)
            } else {
                Vector3::new(
                    x,
                    (matrix[0][1] + matrix[1][0]) / (4.0 * x),
                    (matrix[0][2] + matrix[2][0]) / (4.0 * x),
                )
            }
        } else if yy >= zz {
            let y = yy.sqrt();
            if y <= 1e-12 {
                Vector3::new(0.0, 1.0, 0.0)
            } else {
                Vector3::new(
                    (matrix[0][1] + matrix[1][0]) / (4.0 * y),
                    y,
                    (matrix[1][2] + matrix[2][1]) / (4.0 * y),
                )
            }
        } else {
            let z = zz.sqrt();
            if z <= 1e-12 {
                Vector3::new(0.0, 0.0, 1.0)
            } else {
                Vector3::new(
                    (matrix[0][2] + matrix[2][0]) / (4.0 * z),
                    (matrix[1][2] + matrix[2][1]) / (4.0 * z),
                    z,
                )
            }
        };
        if skew.dot(axis) < 0.0 {
            axis = axis * -1.0;
        }
        let axis = axis.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        return [axis.x * angle, axis.y * angle, axis.z * angle];
    }

    let scale = angle / (2.0 * sine);
    [skew.x * scale, skew.y * scale, skew.z * scale]
}

/// Convert a Cadio [`OccurrencePlacement`] into a kernel [`RigidBody3`].
pub fn placement_to_rigid_body(placement: OccurrencePlacement) -> RigidBody3 {
    let rot = euler_to_rotation_matrix(placement.spin, placement.tilt, placement.roll);
    RigidBody3::new(
        Point3::new(placement.x, placement.y, placement.z),
        rotation_matrix_to_axis_angle(rot),
    )
}

/// Convert a kernel [`RigidBody3`] back into a Cadio [`OccurrencePlacement`].
pub fn rigid_body_to_placement(body: RigidBody3) -> OccurrencePlacement {
    let rot = body.rotation_matrix();
    let (spin, tilt, roll) = rotation_matrix_to_euler(rot);
    OccurrencePlacement {
        x: clean_zero(body.origin.x),
        y: clean_zero(body.origin.y),
        z: clean_zero(body.origin.z),
        spin,
        tilt,
        roll,
    }
}

/// Validate all placements, anchors, mate IDs, and inspect the mate graph topology.
pub fn inspect_mate_graph(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
) -> Result<MateGraphInfo, MateSolverError> {
    validate_inputs(base_placements, mates)?;

    let mut in_degree: BTreeMap<&str, usize> =
        base_placements.keys().map(|k| (k.as_str(), 0)).collect();
    let mut undirected: BTreeMap<&str, Vec<&str>> = base_placements
        .keys()
        .map(|k| (k.as_str(), Vec::new()))
        .collect();

    for mate in mates {
        let p = mate.parent.entity.as_str();
        let c = mate.child.entity.as_str();
        *in_degree.entry(c).or_insert(0) += 1;
        undirected.entry(p).or_default().push(c);
        undirected.entry(c).or_default().push(p);
    }

    let has_multi_parent = in_degree.values().any(|&deg| deg > 1);
    let roots: Vec<String> = in_degree
        .iter()
        .filter(|(_, deg)| **deg == 0)
        .map(|(&id, _)| id.to_owned())
        .collect();

    // Detect any undirected cycle (covering both directed cycles and multi-parent loops)
    // as well as directed cycles when all edges point around a loop.
    let mut visited: BTreeSet<&str> = BTreeSet::new();
    let mut has_undirected_cycle = false;
    let mut grounded: Vec<String> = Vec::new();
    let root_set: BTreeSet<&str> = roots.iter().map(String::as_str).collect();

    for start in base_placements.keys().map(String::as_str) {
        if visited.contains(start) {
            continue;
        }
        let mut comp_nodes = Vec::new();
        let mut comp_edge_count = 0usize;
        let mut queue = VecDeque::new();
        visited.insert(start);
        queue.push_back(start);
        while let Some(node) = queue.pop_front() {
            comp_nodes.push(node);
            if let Some(neighbors) = undirected.get(node) {
                comp_edge_count += neighbors.len();
                for &next in neighbors {
                    if visited.insert(next) {
                        queue.push_back(next);
                    }
                }
            }
        }
        // Each undirected edge was counted twice.
        let edges = comp_edge_count / 2;
        if edges >= comp_nodes.len() {
            has_undirected_cycle = true;
        }

        let mut comp_roots: Vec<&str> = comp_nodes
            .iter()
            .copied()
            .filter(|n| root_set.contains(n))
            .collect();
        comp_roots.sort_unstable();
        if comp_roots.is_empty() {
            // Pure directed cycle component: deterministically ground the earliest mate
            // parent in this component (falling back to the lexicographically first node).
            let comp_set: BTreeSet<&str> = comp_nodes.iter().copied().collect();
            let chosen = mates
                .iter()
                .map(|m| m.parent.entity.as_str())
                .find(|p| comp_set.contains(p))
                .or_else(|| comp_nodes.iter().copied().min())
                .expect("component is non-empty");
            grounded.push(chosen.to_owned());
        } else {
            for r in comp_roots {
                grounded.push(r.to_owned());
            }
        }
    }
    grounded.sort();
    grounded.dedup();

    let has_cycles = has_undirected_cycle || has_multi_parent;
    let is_forest = !has_cycles;

    Ok(MateGraphInfo {
        is_forest,
        has_cycles,
        has_multi_parent,
        roots,
        grounded,
    })
}

/// Solve an assembly mate graph using default solver tolerances.
///
/// - For acyclic forests, uses [`solve_mate_tree`] for closed-form exact placements and
///   evaluates [`AssemblySystem3`] to provide Jacobian rank, DOF, and residual diagnostics.
/// - For closed kinematic loops / multi-parent graphs, solves simultaneously in `SO(3)` via
///   [`AssemblySystem3`] and refuses [`ConstraintStatus::Inconsistent`] without mutating
///   inputs.
pub fn solve_assembly_mates(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
) -> Result<AssemblySolveOutcome, MateSolverError> {
    solve_assembly_mates_with_options(base_placements, mates, &SolveOptions::default())
}

/// Solve an assembly mate graph with explicit [`SolveOptions`].
pub fn solve_assembly_mates_with_options(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    options: &SolveOptions,
) -> Result<AssemblySolveOutcome, MateSolverError> {
    let graph = inspect_mate_graph(base_placements, mates)?;

    if !graph.has_cycles {
        let solved = solve_mate_tree(base_placements, mates)?;
        let built =
            build_assembly_system(base_placements, &solved.placements, &graph.grounded, mates)?;
        let mut system = built.system;
        let report = system.solve(options)?;
        let (part_dofs, redundant_constraints, conflicting_constraints) =
            summarize_kinematics(&system, &built.occ_to_body, options);
        return Ok(AssemblySolveOutcome {
            placements: solved.placements,
            mates: solved.mates,
            roots: solved.roots,
            residual: report.residual,
            rank: report.rank,
            dof: report.dof,
            status: report.status,
            has_cycles: false,
            mate_count: mates.len(),
            part_dofs,
            redundant_constraints,
            conflicting_constraints,
        });
    }

    // Closed-loop / multi-parent solve: try base_placements first to preserve branch choice,
    // and if trapped in an antipodal saddle, retry once from a spanning-forest seed.
    let first_attempt =
        solve_loop_from_seed(base_placements, base_placements, &graph, mates, options)?;
    match first_attempt {
        Ok(outcome) => Ok(outcome),
        Err(first_err) => {
            let spanning_seed = spanning_forest_seed(base_placements, &graph.grounded, mates);
            if let Some(seed) = spanning_seed
                && let Ok(Ok(outcome)) =
                    solve_loop_from_seed(base_placements, &seed, &graph, mates, options)
            {
                return Ok(outcome);
            }
            Err(first_err)
        }
    }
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

    let graph = inspect_mate_graph(base_placements, mates)?;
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
            return solve_assembly_mates(&seed, &updated_mates);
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
                return solve_assembly_mates(&seed, &updated_mates);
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
    active_bodies: &[(String, &Body, Placement)],
    placements: &BTreeMap<String, MatePlacementInfo>,
) -> (Option<f64>, Vec<KinematicClashPair>) {
    let tolerance = Tolerance::default();
    let transformed: Vec<(&str, std::borrow::Cow<'_, Body>)> = active_bodies
        .iter()
        .map(|(id, body, fallback)| {
            let placement = placements.get(id).map_or(*fallback, |p| {
                Placement::from_degrees(p.x, p.y, p.z, p.spin, p.tilt, p.roll)
            });
            (id.as_str(), placement.apply_body(body))
        })
        .collect();

    let mut min_clearance: Option<f64> = None;
    let mut colliding_pairs = Vec::new();
    for (i, (id_a, body_a)) in transformed.iter().enumerate() {
        for (id_b, body_b) in transformed.iter().skip(i + 1) {
            if let Ok(Some(hit)) = cadio_kernel::interference::exact_interference(
                body_a.as_ref(),
                body_b.as_ref(),
                tolerance,
            ) && hit.overlap_volume > 0.0
            {
                min_clearance = Some(min_clearance.map_or(0.0, |m| m.min(0.0)));
                colliding_pairs.push(KinematicClashPair {
                    a: (*id_a).to_owned(),
                    b: (*id_b).to_owned(),
                    overlap_volume: hit.overlap_volume,
                    fallback_used: hit.fallback_used,
                });
            } else if let Ok(gap) =
                cadio_kernel::gap::bodies_gap(body_a.as_ref(), body_b.as_ref(), tolerance)
            {
                min_clearance = Some(min_clearance.map_or(gap.distance, |m| m.min(gap.distance)));
            }
        }
    }

    (min_clearance, colliding_pairs)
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
    let mut active_bodies: Vec<(String, &Body, Placement)> = Vec::new();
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
        if let Some(body) = feature.body.as_ref() {
            active_bodies.push((feature.id.clone(), body, feature.placement));
        }
    }
    active_bodies.sort_by(|(a, _, _), (b, _, _)| a.cmp(b));

    let active_mates: Vec<AssemblyMate> = session
        .document
        .mates
        .iter()
        .filter(|mate| {
            base.contains_key(&mate.parent.entity) && base.contains_key(&mate.child.entity)
        })
        .cloned()
        .collect();

    let graph = inspect_mate_graph(&base, &active_mates).map_err(|e| e.to_string())?;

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
            evaluate_waypoint_interference(&active_bodies, &placements)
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

#[derive(Clone, Debug)]
struct RigidPoseState(Vec<RigidBody3>);

impl ConstraintState for RigidPoseState {
    fn apply_increment(&mut self, increment: &[f64]) {
        for (idx, body) in self.0.iter_mut().enumerate() {
            let base = 6 * idx;
            body.origin.x += increment[base];
            body.origin.y += increment[base + 1];
            body.origin.z += increment[base + 2];
            let delta = rotation_increment(Vector3::new(
                increment[base + 3],
                increment[base + 4],
                increment[base + 5],
            ));
            let updated = mat_mul(delta, body.rotation_matrix());
            body.rotation = rotation_matrix_to_axis_angle(updated);
        }
    }
}

fn soft_target_seed(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    current_placements: &BTreeMap<String, OccurrencePlacement>,
    grounded: &[String],
    mates: &[AssemblyMate],
    target_occ: &str,
    delta: [f64; 3],
) -> Result<BTreeMap<String, OccurrencePlacement>, MateSolverError> {
    let built = build_assembly_system(base_placements, current_placements, grounded, mates)?;
    let Some(&target_body) = built.occ_to_body.get(target_occ) else {
        return Err(MateSolverError::InvalidTarget {
            reason: format!("unknown occurrence `{target_occ}`"),
        });
    };

    let mut state = RigidPoseState(built.system.bodies().to_vec());
    let constraints = built.system.constraints();
    let cols = 6 * state.0.len();
    let desired_origin = Point3::new(
        state.0[target_body].origin.x + delta[0],
        state.0[target_body].origin.y + delta[1],
        state.0[target_body].origin.z + delta[2],
    );

    let eval_residuals = |s: &RigidPoseState| -> Vec<f64> {
        let mut res = Vec::with_capacity(constraints.len() * 6);
        for c in constraints {
            append_constraint_residuals(&s.0, c, &mut res);
        }
        res
    };

    let eps = 1e-6;
    let sub_steps = 8usize;
    let options = SolveOptions::default();

    for step_idx in 0..sub_steps {
        let base_r = eval_residuals(&state);
        let rows = base_r.len();
        let mut jac = DenseMatrix::zeros(rows, cols);
        for col in 0..cols {
            let mut plus = state.clone();
            let mut minus = state.clone();
            let mut inc = vec![0.0; cols];
            inc[col] = eps;
            plus.apply_increment(&inc);
            inc[col] = -eps;
            minus.apply_increment(&inc);
            let rp = eval_residuals(&plus);
            let rm = eval_residuals(&minus);
            for row in 0..rows {
                jac.set(row, col, (rp[row] - rm[row]) / (2.0 * eps));
            }
        }

        // Columns `rank..cols` of `qr.q` (from factoring J^T) form an orthonormal basis of
        // `null(J)`, the exact constraint-preserving tangent space.
        let qr = qr_column_pivoted(&jac.transpose(), 1e-9);
        if qr.rank >= cols {
            break;
        }
        let remaining = (sub_steps - step_idx) as f64;
        let cur = state.0[target_body].origin;
        let mut grad = vec![0.0; cols];
        let base_col = 6 * target_body;
        grad[base_col] = (desired_origin.x - cur.x) / remaining;
        grad[base_col + 1] = (desired_origin.y - cur.y) / remaining;
        grad[base_col + 2] = (desired_origin.z - cur.z) / remaining;

        let mut null_step = vec![0.0; cols];
        for null_col in qr.rank..cols {
            let coeff: f64 = (0..cols).map(|r| qr.q.get(r, null_col) * grad[r]).sum();
            for (r, out) in null_step.iter_mut().enumerate() {
                *out += coeff * qr.q.get(r, null_col);
            }
        }
        let step_norm: f64 = null_step.iter().map(|v| v * v).sum::<f64>().sqrt();
        if step_norm <= 1e-12 {
            break;
        }
        state.apply_increment(&null_step);

        // Project back onto the exact nonlinear constraint manifold after each tangent step.
        let mut proj_sys = AssemblySystem3::new();
        for body in &state.0 {
            proj_sys.add_body(body.origin, body.rotation)?;
        }
        for c in constraints {
            proj_sys.add_constraint(c.clone())?;
        }
        let report = proj_sys.solve(&options)?;
        if matches!(report.status, ConstraintStatus::Inconsistent { .. }) {
            break;
        }
        state.0 = proj_sys.bodies().to_vec();
    }

    let mut out = BTreeMap::new();
    for (occ_id, &body_id) in &built.occ_to_body {
        out.insert(occ_id.clone(), rigid_body_to_placement(state.0[body_id]));
    }
    Ok(out)
}

fn body_world_point(body: RigidBody3, local: Point3) -> Vector3 {
    let r = body.rotation_matrix();
    let v = Vector3::from(local);
    let rotated = Vector3::new(
        r[0][0] * v.x + r[0][1] * v.y + r[0][2] * v.z,
        r[1][0] * v.x + r[1][1] * v.y + r[1][2] * v.z,
        r[2][0] * v.x + r[2][1] * v.y + r[2][2] * v.z,
    );
    Vector3::from(body.origin) + rotated
}

fn body_world_dir(body: RigidBody3, local: Vector3) -> Vector3 {
    let r = body.rotation_matrix();
    Vector3::new(
        r[0][0] * local.x + r[0][1] * local.y + r[0][2] * local.z,
        r[1][0] * local.x + r[1][1] * local.y + r[1][2] * local.z,
        r[2][0] * local.x + r[2][1] * local.y + r[2][2] * local.z,
    )
    .normalized()
    .unwrap_or(Vector3::ZERO)
}

fn append_constraint_residuals(
    bodies: &[RigidBody3],
    constraint: &AssemblyConstraint3,
    out: &mut Vec<f64>,
) {
    match constraint {
        AssemblyConstraint3::FixedBody3 {
            body,
            target_origin,
            target_rotation,
        } => {
            let b = bodies[*body];
            out.push(b.origin.x - target_origin.x);
            out.push(b.origin.y - target_origin.y);
            out.push(b.origin.z - target_origin.z);
            let target_r = axis_angle_to_rotation_matrix(*target_rotation);
            let cur_r = b.rotation_matrix();
            let cur_rt = [
                [cur_r[0][0], cur_r[1][0], cur_r[2][0]],
                [cur_r[0][1], cur_r[1][1], cur_r[2][1]],
                [cur_r[0][2], cur_r[1][2], cur_r[2][2]],
            ];
            let err = rotation_matrix_to_axis_angle(mat_mul(target_r, cur_rt));
            out.extend_from_slice(&err);
        }
        AssemblyConstraint3::CoincidentPoint3 {
            a,
            local_a,
            b,
            local_b,
        } => {
            let diff =
                body_world_point(bodies[*a], *local_a) - body_world_point(bodies[*b], *local_b);
            out.extend_from_slice(&[diff.x, diff.y, diff.z]);
        }
        AssemblyConstraint3::Coaxial3 {
            a,
            point_a,
            axis_a,
            b,
            point_b,
            axis_b,
        } => {
            let da = body_world_dir(bodies[*a], *axis_a);
            let db = body_world_dir(bodies[*b], *axis_b);
            let c1 = da.cross(db);
            out.extend_from_slice(&[c1.x, c1.y, c1.z]);
            let offset =
                body_world_point(bodies[*a], *point_a) - body_world_point(bodies[*b], *point_b);
            let c2 = offset.cross(db);
            out.extend_from_slice(&[c2.x, c2.y, c2.z]);
        }
        AssemblyConstraint3::Coplanar3 {
            a,
            point_a,
            normal_a,
            b,
            point_b,
            normal_b,
            offset,
            aligned,
        } => {
            let na = body_world_dir(bodies[*a], *normal_a);
            let nb = body_world_dir(bodies[*b], *normal_b);
            match aligned {
                Some(same) => {
                    let sign = if *same { 1.0 } else { -1.0 };
                    let diff = na - nb * sign;
                    out.extend_from_slice(&[diff.x, diff.y, diff.z]);
                }
                None => {
                    let c = na.cross(nb);
                    out.extend_from_slice(&[c.x, c.y, c.z]);
                }
            }
            let diff =
                body_world_point(bodies[*a], *point_a) - body_world_point(bodies[*b], *point_b);
            out.push(diff.dot(nb) - offset);
        }
        AssemblyConstraint3::Distance3 {
            a,
            local_a,
            b,
            local_b,
            distance,
        } => {
            let diff =
                body_world_point(bodies[*a], *local_a) - body_world_point(bodies[*b], *local_b);
            out.push(diff.length() - distance);
        }
        AssemblyConstraint3::Angle3 {
            a,
            direction_a,
            b,
            direction_b,
            angle,
        } => {
            let da = body_world_dir(bodies[*a], *direction_a);
            let db = body_world_dir(bodies[*b], *direction_b);
            let val = da.cross(db).length().atan2(da.dot(db));
            out.push(val - angle);
        }
        AssemblyConstraint3::ParallelAxis3 {
            a,
            direction_a,
            b,
            direction_b,
        } => {
            let da = body_world_dir(bodies[*a], *direction_a);
            let db = body_world_dir(bodies[*b], *direction_b);
            let c = da.cross(db);
            out.extend_from_slice(&[c.x, c.y, c.z]);
        }
        AssemblyConstraint3::PerpendicularAxis3 {
            a,
            direction_a,
            b,
            direction_b,
        } => {
            let da = body_world_dir(bodies[*a], *direction_a);
            let db = body_world_dir(bodies[*b], *direction_b);
            out.push(da.dot(db));
        }
    }
}

fn validate_inputs(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
) -> Result<(), MateSolverError> {
    for placement in base_placements.values() {
        if !placement.is_finite() {
            return Err(MateSolverError::Mate(MateError::NonFinite));
        }
    }
    let mut seen_ids = BTreeSet::new();
    for mate in mates {
        if !seen_ids.insert(mate.id.clone()) {
            return Err(MateSolverError::Mate(MateError::DuplicateMateId {
                id: mate.id.clone(),
            }));
        }
        mate.validate()?;
        if !base_placements.contains_key(&mate.parent.entity) {
            return Err(MateSolverError::Mate(MateError::InvalidAnchor {
                reason: format!("unknown parent occurrence `{}`", mate.parent.entity),
            }));
        }
        if !base_placements.contains_key(&mate.child.entity) {
            return Err(MateSolverError::Mate(MateError::InvalidAnchor {
                reason: format!("unknown child occurrence `{}`", mate.child.entity),
            }));
        }
    }
    Ok(())
}

struct BuiltSystem {
    system: AssemblySystem3,
    occ_to_body: BTreeMap<String, usize>,
    constraint_mate_owner: Vec<Option<usize>>,
}

fn build_assembly_system(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    seed_placements: &BTreeMap<String, OccurrencePlacement>,
    grounded: &[String],
    mates: &[AssemblyMate],
) -> Result<BuiltSystem, MateSolverError> {
    let mut system = AssemblySystem3::new();
    let mut occ_to_body = BTreeMap::new();
    let mut constraint_mate_owner = Vec::new();

    for (id, base) in base_placements {
        let seed = seed_placements.get(id).copied().unwrap_or(*base);
        let rigid = placement_to_rigid_body(seed);
        let body_id = system.add_body(rigid.origin, rigid.rotation)?;
        occ_to_body.insert(id.clone(), body_id);
    }

    for g_id in grounded {
        if let (Some(&body_id), Some(&base)) = (occ_to_body.get(g_id), base_placements.get(g_id)) {
            let fixed = placement_to_rigid_body(base);
            system.fixed_body(body_id, fixed.origin, fixed.rotation)?;
            constraint_mate_owner.push(None);
        }
    }

    for (mate_idx, mate) in mates.iter().enumerate() {
        let parent_id = occ_to_body[&mate.parent.entity];
        let child_id = occ_to_body[&mate.child.entity];
        let p_frame = anchor_local_frame(&mate.parent)?;
        let c_frame = anchor_local_frame(&mate.child)?;
        let before = system.constraints().len();
        lower_mate_constraints(
            &mut system,
            parent_id,
            &p_frame,
            child_id,
            &c_frame,
            &mate.kind,
        )?;
        let added = system.constraints().len() - before;
        for _ in 0..added {
            constraint_mate_owner.push(Some(mate_idx));
        }
    }

    Ok(BuiltSystem {
        system,
        occ_to_body,
        constraint_mate_owner,
    })
}

#[derive(Clone, Copy)]
struct LocalFrame {
    origin: Point3,
    u: Vector3,
    v: Vector3,
    n: Vector3,
    rot: [[f64; 3]; 3],
}

fn anchor_local_frame(anchor: &TopologyAnchor) -> Result<LocalFrame, MateError> {
    anchor.validate()?;
    let n = Vector3::new(anchor.normal[0], anchor.normal[1], anchor.normal[2])
        .normalized()
        .ok_or_else(|| MateError::InvalidAnchor {
            reason: format!(
                "topology anchor on `{}` has a zero-length normal",
                anchor.entity
            ),
        })?;
    let raw_ref = Vector3::new(anchor.ref_axis[0], anchor.ref_axis[1], anchor.ref_axis[2]);
    let projected = raw_ref - n * raw_ref.dot(n);
    let u = projected.normalized().unwrap_or_else(|| {
        let helper = if n.x.abs() < 0.9 {
            Vector3::new(1.0, 0.0, 0.0)
        } else {
            Vector3::new(0.0, 1.0, 0.0)
        };
        n.cross(helper).normalized().unwrap_or(helper)
    });
    let v = n.cross(u);
    Ok(LocalFrame {
        origin: Point3::new(anchor.origin[0], anchor.origin[1], anchor.origin[2]),
        u,
        v,
        n,
        rot: [[u.x, v.x, n.x], [u.y, v.y, n.y], [u.z, v.z, n.z]],
    })
}

fn lower_mate_constraints(
    system: &mut AssemblySystem3,
    parent_id: usize,
    p: &LocalFrame,
    child_id: usize,
    c: &LocalFrame,
    kind: &MateKind,
) -> Result<(), ConstraintError> {
    match kind {
        MateKind::Fastened { offset, angles } => {
            let p_target = p.origin + p.u * offset[0] + p.v * offset[1] + p.n * offset[2];
            let rel = euler_to_rotation_matrix(angles[0], angles[1], angles[2]);
            let combined = mat_mul(p.rot, rel);
            let target_v = Vector3::new(combined[0][1], combined[1][1], combined[2][1]);
            let target_n = Vector3::new(combined[0][2], combined[1][2], combined[2][2]);

            system.coincident_point(parent_id, p_target, child_id, c.origin)?;
            system.parallel_axis(parent_id, target_n, child_id, c.n)?;
            system.perpendicular_axis(parent_id, target_v, child_id, c.u)?;
        }
        MateKind::Coincident => {
            system.coplanar(
                child_id,
                c.origin,
                c.n,
                parent_id,
                p.origin,
                p.n,
                0.0,
                Some(true),
            )?;
            system.coincident_point(parent_id, p.origin, child_id, c.origin)?;
        }
        MateKind::Concentric => {
            system.coaxial(parent_id, p.origin, p.n, child_id, c.origin, c.n)?;
        }
        MateKind::Parallel => {
            system.parallel_axis(parent_id, p.n, child_id, c.n)?;
        }
        MateKind::Perpendicular => {
            system.perpendicular_axis(parent_id, p.n, child_id, c.n)?;
        }
        MateKind::Angle { degrees } => {
            let theta = degrees.to_radians().rem_euclid(TAU);
            let unsigned = if theta > PI { TAU - theta } else { theta };
            if unsigned <= 1e-9 || (PI - unsigned).abs() <= 1e-9 {
                system.parallel_axis(parent_id, p.n, child_id, c.n)?;
            } else {
                system.angle(parent_id, p.n, child_id, c.n, unsigned)?;
            }
        }
        MateKind::Distance { value } => {
            system.coplanar(
                child_id,
                c.origin,
                c.n,
                parent_id,
                p.origin,
                p.n,
                *value,
                Some(true),
            )?;
        }
        MateKind::Revolute { angle } => {
            let rad = angle.to_radians();
            let (s, cs) = rad.sin_cos();
            let target_v = p.u * (-s) + p.v * cs;
            system.coincident_point(parent_id, p.origin, child_id, c.origin)?;
            system.parallel_axis(parent_id, p.n, child_id, c.n)?;
            system.perpendicular_axis(parent_id, target_v, child_id, c.u)?;
        }
        MateKind::Slider { offset } => {
            let p_target = p.origin + p.n * *offset;
            system.coincident_point(parent_id, p_target, child_id, c.origin)?;
            system.parallel_axis(parent_id, p.n, child_id, c.n)?;
            system.perpendicular_axis(parent_id, p.v, child_id, c.u)?;
        }
    }
    Ok(())
}

fn solve_loop_from_seed(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    seed_placements: &BTreeMap<String, OccurrencePlacement>,
    graph: &MateGraphInfo,
    mates: &[AssemblyMate],
    options: &SolveOptions,
) -> Result<Result<AssemblySolveOutcome, MateSolverError>, MateSolverError> {
    let built = build_assembly_system(base_placements, seed_placements, &graph.grounded, mates)?;
    let mut system = built.system;
    let report = system.solve(options)?;

    if let ConstraintStatus::Inconsistent {
        residual,
        conflicting_constraints,
    } = &report.status
    {
        let mut mate_indices: Vec<usize> = conflicting_constraints
            .iter()
            .filter_map(|&c_idx| built.constraint_mate_owner.get(c_idx).copied().flatten())
            .collect();
        mate_indices.sort_unstable();
        mate_indices.dedup();
        let conflicting_mates: Vec<String> = mate_indices
            .iter()
            .filter_map(|&m_idx| mates.get(m_idx).map(|m| m.id.clone()))
            .collect();
        return Ok(Err(MateSolverError::Inconsistent {
            residual: *residual,
            conflicting_mates,
            conflicting_indices: mate_indices,
        }));
    }

    let mut placements = BTreeMap::new();
    for (occ_id, &body_id) in &built.occ_to_body {
        let body = system.body(body_id)?;
        placements.insert(occ_id.clone(), rigid_body_to_placement(body));
    }

    let mut solved_mates = Vec::with_capacity(mates.len());
    for mate in mates {
        let p_placed = placements[&mate.parent.entity];
        let p_world = anchor_world_frame(&mate.parent, p_placed)?;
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
            MateKind::Coincident | MateKind::Distance { .. } => MateDofKind::Planar,
            MateKind::Concentric => MateDofKind::Cylindrical,
            MateKind::Parallel | MateKind::Perpendicular | MateKind::Angle { .. } => {
                MateDofKind::ParallelOrient
            }
        };
        solved_mates.push(SolvedMateInfo {
            id: mate.id.clone(),
            parent_entity: mate.parent.entity.clone(),
            child_entity: mate.child.entity.clone(),
            kind: mate.kind.clone(),
            dof,
        });
    }

    let (part_dofs, redundant_constraints, conflicting_constraints) =
        summarize_kinematics(&system, &built.occ_to_body, options);
    Ok(Ok(AssemblySolveOutcome {
        placements,
        mates: solved_mates,
        roots: graph.grounded.clone(),
        residual: report.residual,
        rank: report.rank,
        dof: report.dof,
        status: report.status,
        has_cycles: graph.has_cycles,
        mate_count: mates.len(),
        part_dofs,
        redundant_constraints,
        conflicting_constraints,
    }))
}

fn spanning_forest_seed(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    grounded: &[String],
    mates: &[AssemblyMate],
) -> Option<BTreeMap<String, OccurrencePlacement>> {
    let mut visited: BTreeSet<String> = grounded.iter().cloned().collect();
    let mut tree_mates: Vec<AssemblyMate> = Vec::new();
    let mut progressed = true;
    while progressed {
        progressed = false;
        for mate in mates {
            let p_in = visited.contains(&mate.parent.entity);
            let c_in = visited.contains(&mate.child.entity);
            if p_in && !c_in {
                visited.insert(mate.child.entity.clone());
                tree_mates.push(mate.clone());
                progressed = true;
            } else if !p_in && c_in {
                // Reverse directed edge so spanning forest expands outward from grounded roots.
                visited.insert(mate.parent.entity.clone());
                let reversed = reverse_mate_for_seed(mate);
                tree_mates.push(reversed);
                progressed = true;
            }
        }
    }
    solve_mate_tree(base_placements, &tree_mates)
        .ok()
        .map(|t| t.placements)
}

fn reverse_mate_for_seed(mate: &AssemblyMate) -> AssemblyMate {
    let kind = match mate.kind {
        MateKind::Fastened { offset, angles } => MateKind::Fastened {
            offset: [-offset[0], -offset[1], -offset[2]],
            angles: [-angles[0], -angles[1], -angles[2]],
        },
        MateKind::Revolute { angle } => MateKind::Revolute { angle: -angle },
        MateKind::Slider { offset } => MateKind::Slider { offset: -offset },
        MateKind::Distance { value } => MateKind::Distance { value: -value },
        ref other => other.clone(),
    };
    AssemblyMate {
        id: mate.id.clone(),
        parent: mate.child.clone(),
        child: mate.parent.clone(),
        kind,
    }
}

fn mat_mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = IDENTITY_ROT;
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    out
}

fn clean_zero(value: f64) -> f64 {
    if value.abs() < 1e-12 { 0.0 } else { value }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(
        entity: &str,
        origin: [f64; 3],
        normal: [f64; 3],
        ref_axis: [f64; 3],
    ) -> TopologyAnchor {
        TopologyAnchor::new(entity, origin, normal, ref_axis, "anchor")
    }

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn euler_and_so3_axis_angle_round_trip_accurately() {
        let cases = [
            (0.0, 0.0, 0.0),
            (35.0, -20.0, 45.0),
            (-120.0, 90.0, 0.0),
            (180.0, 0.0, 0.0),
            (25.0, -89.5, 110.0),
        ];
        for (spin, tilt, roll) in cases {
            let placement = OccurrencePlacement {
                x: 12.5,
                y: -3.25,
                z: 7.0,
                spin,
                tilt,
                roll,
            };
            let body = placement_to_rigid_body(placement);
            let recovered = rigid_body_to_placement(body);
            let r_orig = euler_to_rotation_matrix(spin, tilt, roll);
            let r_rec = euler_to_rotation_matrix(recovered.spin, recovered.tilt, recovered.roll);
            for r in 0..3 {
                for c in 0..3 {
                    assert!(
                        close(r_orig[r][c], r_rec[r][c], 1e-9),
                        "matrix mismatch for ({spin}, {tilt}, {roll}) at [{r}][{c}]: {} vs {}",
                        r_orig[r][c],
                        r_rec[r][c]
                    );
                }
            }
            assert!(close(recovered.x, placement.x, 1e-12));
            assert!(close(recovered.y, placement.y, 1e-12));
            assert!(close(recovered.z, placement.z, 1e-12));
        }
    }

    #[test]
    fn acyclic_mate_tree_preserves_closed_form_and_reports_dof() {
        let mut base = BTreeMap::new();
        base.insert("base".to_owned(), OccurrencePlacement::at_origin());
        base.insert("arm".to_owned(), OccurrencePlacement::at_origin());

        let mates = vec![AssemblyMate {
            id: "m_rev".to_owned(),
            parent: anchor("base", [10.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor("arm", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            kind: MateKind::Revolute { angle: 45.0 },
        }];

        let outcome = solve_assembly_mates(&base, &mates).unwrap();
        assert!(!outcome.has_cycles);
        assert_eq!(outcome.mate_count, 1);
        assert_eq!(outcome.dof, 0);
        assert_eq!(outcome.rank, 12);
        assert_eq!(outcome.status, ConstraintStatus::WellConstrained);
        assert!(outcome.residual <= 1e-11);

        let arm = outcome.placements["arm"];
        assert!(close(arm.x, 10.0, 1e-11));
        assert!(close(arm.spin, 45.0, 1e-11));
    }

    #[test]
    fn closed_triangular_truss_loop_solves_law_of_cosines() {
        // 3-4-5 right triangle of pinned links:
        // ground (fixed, length 4 along +X) -> link_a (length 3) -> link_b (length 5) -> ground
        let mut base = BTreeMap::new();
        base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
        base.insert(
            "link_a".to_owned(),
            OccurrencePlacement {
                x: 0.2,
                y: 0.3,
                z: 0.0,
                spin: 80.0,
                tilt: 0.0,
                roll: 0.0,
            },
        );
        base.insert(
            "link_b".to_owned(),
            OccurrencePlacement {
                x: 0.5,
                y: 3.1,
                z: 0.0,
                spin: -35.0,
                tilt: 0.0,
                roll: 0.0,
            },
        );

        let mates = vec![
            AssemblyMate {
                id: "m1".to_owned(),
                parent: anchor("ground", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("link_a", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Coincident,
            },
            AssemblyMate {
                id: "m2".to_owned(),
                parent: anchor("link_a", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("link_b", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Coincident,
            },
            AssemblyMate {
                id: "m3".to_owned(),
                parent: anchor("ground", [4.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("link_b", [5.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Coincident,
            },
        ];

        let outcome = solve_assembly_mates(&base, &mates).unwrap();
        assert!(outcome.has_cycles);
        assert!(
            outcome.residual <= 1e-10,
            "residual was {}",
            outcome.residual
        );

        let joint_a = anchor_world_frame(
            &anchor("link_a", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            outcome.placements["link_a"],
        )
        .unwrap();
        let joint_b = anchor_world_frame(
            &anchor("link_a", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            outcome.placements["link_a"],
        )
        .unwrap();
        let joint_c = anchor_world_frame(
            &anchor("link_b", [5.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            outcome.placements["link_b"],
        )
        .unwrap();

        assert!(close(joint_a.origin[0], 0.0, 1e-9));
        assert!(close(joint_a.origin[1], 0.0, 1e-9));
        assert!(close(joint_b.origin[0], 0.0, 1e-9));
        assert!(close(joint_b.origin[1].abs(), 3.0, 1e-9));
        assert!(close(joint_c.origin[0], 4.0, 1e-9));
        assert!(close(joint_c.origin[1], 0.0, 1e-9));
    }

    #[test]
    fn closed_four_bar_linkage_solves_and_articulates_with_crank_angle() {
        // Four-bar linkage: ground (0..4 along X), crank (length 2), coupler (length 3), rocker (length 3).
        let mut base = BTreeMap::new();
        base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
        base.insert(
            "crank".to_owned(),
            OccurrencePlacement {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                spin: 45.0,
                tilt: 0.0,
                roll: 0.0,
            },
        );
        base.insert(
            "coupler".to_owned(),
            OccurrencePlacement {
                x: 1.4,
                y: 1.4,
                z: 0.0,
                spin: 15.0,
                tilt: 0.0,
                roll: 0.0,
            },
        );
        base.insert(
            "rocker".to_owned(),
            OccurrencePlacement {
                x: 4.0,
                y: 0.0,
                z: 0.0,
                spin: 85.0,
                tilt: 0.0,
                roll: 0.0,
            },
        );

        let mates = vec![
            AssemblyMate {
                id: "crank_drive".to_owned(),
                parent: anchor("ground", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("crank", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Revolute { angle: 60.0 },
            },
            AssemblyMate {
                id: "pin_b".to_owned(),
                parent: anchor("crank", [2.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("coupler", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Coincident,
            },
            AssemblyMate {
                id: "pin_c".to_owned(),
                parent: anchor("coupler", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("rocker", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Coincident,
            },
            AssemblyMate {
                id: "pin_d".to_owned(),
                parent: anchor("ground", [4.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("rocker", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Coincident,
            },
        ];

        let solved = solve_assembly_mates(&base, &mates).unwrap();
        assert!(solved.has_cycles);
        assert!(solved.residual <= 1e-10);
        assert!(close(solved.placements["crank"].spin, 60.0, 1e-8));

        // Verify coupler-rocker pin coincidence in world space.
        let coupler_tip = anchor_world_frame(
            &anchor("coupler", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            solved.placements["coupler"],
        )
        .unwrap();
        let rocker_tip = anchor_world_frame(
            &anchor("rocker", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            solved.placements["rocker"],
        )
        .unwrap();
        for i in 0..3 {
            assert!(close(coupler_tip.origin[i], rocker_tip.origin[i], 1e-8));
        }

        // Articulate crank to 30 degrees via drag_assembly_dof keeping loop closed.
        let articulated = drag_assembly_dof(
            &base,
            &solved.placements,
            &mates,
            "crank_drive",
            None,
            Some(30.0),
        )
        .unwrap();
        assert!(articulated.residual <= 1e-10);
        assert!(close(articulated.placements["crank"].spin, 30.0, 1e-8));
    }

    #[test]
    fn inconsistent_closed_loop_is_refused_without_mutating_inputs() {
        let mut base = BTreeMap::new();
        base.insert("ground".to_owned(), OccurrencePlacement::at_origin());
        base.insert(
            "link_a".to_owned(),
            OccurrencePlacement {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                spin: 0.0,
                tilt: 0.0,
                roll: 0.0,
            },
        );
        base.insert(
            "link_b".to_owned(),
            OccurrencePlacement {
                x: 2.0,
                y: 0.0,
                z: 0.0,
                spin: 0.0,
                tilt: 0.0,
                roll: 0.0,
            },
        );

        // Impossible triangle: base span = 10.0, link_a = 2.0, link_b = 3.0 (2 + 3 < 10).
        let mates = vec![
            AssemblyMate {
                id: "m1".to_owned(),
                parent: anchor("ground", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("link_a", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Coincident,
            },
            AssemblyMate {
                id: "m2".to_owned(),
                parent: anchor("link_a", [2.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("link_b", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Coincident,
            },
            AssemblyMate {
                id: "m3".to_owned(),
                parent: anchor("ground", [10.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("link_b", [3.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Coincident,
            },
        ];

        let base_snapshot = base.clone();
        let err = solve_assembly_mates(&base, &mates).unwrap_err();
        assert!(matches!(err, MateSolverError::Inconsistent { .. }));
        assert_eq!(base, base_snapshot);
    }

    #[test]
    fn drag_assembly_dof_articulates_free_dof_and_refuses_unreachable_scalar() {
        let mut base = BTreeMap::new();
        base.insert("rail".to_owned(), OccurrencePlacement::at_origin());
        base.insert("carriage".to_owned(), OccurrencePlacement::at_origin());

        let mates = vec![AssemblyMate {
            id: "slide".to_owned(),
            parent: anchor("rail", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            child: anchor(
                "carriage",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
            ),
            kind: MateKind::Concentric,
        }];

        let initial = solve_assembly_mates(&base, &mates).unwrap();
        assert_eq!(initial.dof, 2);

        // Dragging carriage by [5.0, 3.0, 12.0] should slide along Z=12.0 while staying coaxial (X=0, Y=0).
        let dragged = drag_assembly_dof(
            &base,
            &initial.placements,
            &mates,
            "carriage",
            Some([5.0, 3.0, 12.0]),
            None,
        )
        .unwrap();
        let c = dragged.placements["carriage"];
        assert!(close(c.x, 0.0, 1e-9));
        assert!(close(c.y, 0.0, 1e-9));
        assert!(close(c.z, 12.0, 1e-9));

        // Grounded occurrence cannot be dragged.
        let grounded_err = drag_assembly_dof(
            &base,
            &initial.placements,
            &mates,
            "rail",
            Some([1.0, 0.0, 0.0]),
            None,
        )
        .unwrap_err();
        assert!(matches!(
            grounded_err,
            MateSolverError::InvalidTarget { .. }
        ));
    }

    #[test]
    fn fastened_slider_distance_and_angle_mates_lower_and_solve_cleanly() {
        let mut base = BTreeMap::new();
        base.insert("base".to_owned(), OccurrencePlacement::at_origin());
        base.insert("slide".to_owned(), OccurrencePlacement::at_origin());
        base.insert("plate".to_owned(), OccurrencePlacement::at_origin());
        base.insert("bracket".to_owned(), OccurrencePlacement::at_origin());

        let mates = vec![
            AssemblyMate {
                id: "m_slide".to_owned(),
                parent: anchor("base", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("slide", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Slider { offset: 15.0 },
            },
            AssemblyMate {
                id: "m_fastened".to_owned(),
                parent: anchor("slide", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("plate", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Fastened {
                    offset: [2.0, 3.0, 0.0],
                    angles: [90.0, 0.0, 0.0],
                },
            },
            AssemblyMate {
                id: "m_dist".to_owned(),
                parent: anchor("base", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor("bracket", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Distance { value: 7.5 },
            },
        ];

        let outcome = solve_assembly_mates(&base, &mates).unwrap();
        assert!(!outcome.has_cycles);
        assert!(outcome.residual <= 1e-11);
        assert_eq!(outcome.dof, 3);
        assert!(close(outcome.placements["slide"].z, 15.0, 1e-10));
        assert!(close(outcome.placements["plate"].x, 2.0, 1e-10));
        assert!(close(outcome.placements["plate"].y, 3.0, 1e-10));
        assert!(close(outcome.placements["plate"].z, 15.0, 1e-10));
        assert!(close(outcome.placements["plate"].spin, 90.0, 1e-10));
        assert!(close(outcome.placements["bracket"].z, 7.5, 1e-10));
    }

    fn two_box_slider_session() -> (Session, String, String) {
        let mut session = Session::new();
        let rail = session
            .create_body(10.0, 10.0, 2.0, 2.0, None, Some("rail".to_owned()))
            .expect("rail")
            .id
            .clone();
        let carriage = session
            .create_body(10.0, 10.0, 2.0, 2.0, None, Some("carriage".to_owned()))
            .expect("carriage")
            .id
            .clone();
        session
            .add_mate(AssemblyMate {
                id: "slide".to_owned(),
                parent: anchor(&rail, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor(&carriage, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                kind: MateKind::Concentric,
            })
            .expect("concentric mate");
        (session, rail, carriage)
    }

    #[test]
    fn kinematic_sweep_measures_positive_clearance_and_preserves_session() {
        let (session, rail, carriage) = two_box_slider_session();
        let rev_before = session.revision();
        let features_before: Vec<_> = session
            .features()
            .iter()
            .map(|f| (f.id.clone(), f.placement))
            .collect();

        let outcome = sweep_assembly_kinematics(
            &session,
            &ObserveKinematicSweepParams {
                target: carriage.clone(),
                waypoints: vec![[0.0, 0.0, 6.0], [0.0, 0.0, 10.0]],
                check_interference: true,
                tolerance: None,
            },
        )
        .expect("collision-free sweep");

        assert!(outcome.converged);
        assert!(outcome.max_residual <= 1e-9);
        assert!(!outcome.has_clash);
        let min_clearance = outcome.min_clearance.expect("clearance measured");
        assert!(
            close(min_clearance, 2.0, 1e-4),
            "expected min_clearance ~2.0, got {min_clearance} (wp0={:?}, wp1={:?})",
            outcome.waypoints[0].min_clearance,
            outcome.waypoints[1].min_clearance
        );
        assert_eq!(outcome.waypoints.len(), 2);

        // Concentric mate constrains X=0, Y=0 while allowing Z translation.
        assert!(close(outcome.waypoints[0].achieved[0], 0.0, 1e-9));
        assert!(close(outcome.waypoints[0].achieved[1], 0.0, 1e-9));
        assert!(close(outcome.waypoints[0].achieved[2], 6.0, 1e-9));
        assert!(close(
            outcome.waypoints[0].min_clearance.unwrap(),
            2.0,
            1e-4
        ));
        assert!(outcome.waypoints[0].colliding_pairs.is_empty());
        assert!(close(outcome.waypoints[1].achieved[2], 10.0, 1e-9));
        assert!(close(
            outcome.waypoints[1].min_clearance.unwrap(),
            6.0,
            1e-4
        ));
        assert!(outcome.waypoints[0].placements.contains_key(&rail));
        assert!(outcome.waypoints[0].placements.contains_key(&carriage));

        // Read-only invariant: Session revision and placements are untouched.
        assert_eq!(session.revision(), rev_before);
        let features_after: Vec<_> = session
            .features()
            .iter()
            .map(|f| (f.id.clone(), f.placement))
            .collect();
        assert_eq!(features_before, features_after);
    }

    #[test]
    fn kinematic_sweep_detects_colliding_waypoint_and_skips_when_disabled() {
        let (session, rail, carriage) = two_box_slider_session();

        let clash_outcome = sweep_assembly_kinematics(
            &session,
            &ObserveKinematicSweepParams {
                target: "slide".to_owned(),
                waypoints: vec![[0.0, 0.0, 6.0], [0.0, 0.0, 1.0]],
                check_interference: true,
                tolerance: Some(1e-9),
            },
        )
        .expect("sweep with clash");

        assert!(clash_outcome.converged);
        assert!(clash_outcome.has_clash);
        assert_eq!(clash_outcome.min_clearance, Some(0.0));
        assert!(clash_outcome.waypoints[0].colliding_pairs.is_empty());
        assert_eq!(clash_outcome.waypoints[1].colliding_pairs.len(), 1);
        let pair = &clash_outcome.waypoints[1].colliding_pairs[0];
        let mut expected_pair = [rail.as_str(), carriage.as_str()];
        expected_pair.sort();
        assert_eq!(pair.a, expected_pair[0]);
        assert_eq!(pair.b, expected_pair[1]);
        assert!(pair.overlap_volume > 200.0);

        let no_check = sweep_assembly_kinematics(
            &session,
            &ObserveKinematicSweepParams {
                target: carriage,
                waypoints: vec![[0.0, 0.0, 2.0]],
                check_interference: false,
                tolerance: None,
            },
        )
        .expect("sweep without interference check");
        assert!(!no_check.has_clash);
        assert_eq!(no_check.min_clearance, None);
        assert!(no_check.waypoints[0].colliding_pairs.is_empty());
    }

    #[test]
    fn kinematic_sweep_closed_loop_maintains_constraints() {
        let mut session = Session::new();
        let base_id = session
            .create_body(4.0, 4.0, 2.0, 2.0, None, Some("base".to_owned()))
            .expect("base")
            .id
            .clone();
        let crank_id = session
            .create_body(4.0, 4.0, 2.0, 2.0, None, Some("crank".to_owned()))
            .expect("crank")
            .id
            .clone();
        let coupler_id = session
            .create_body(4.0, 4.0, 2.0, 2.0, None, Some("coupler".to_owned()))
            .expect("coupler")
            .id
            .clone();

        session
            .add_mate(AssemblyMate {
                id: "m_base_crank".to_owned(),
                parent: anchor(&base_id, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor(
                    &crank_id,
                    [-5.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                ),
                kind: MateKind::Coincident,
            })
            .expect("base-crank");
        session
            .add_mate(AssemblyMate {
                id: "m_crank_coupler".to_owned(),
                parent: anchor(&crank_id, [5.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor(
                    &coupler_id,
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                ),
                kind: MateKind::Coincident,
            })
            .expect("crank-coupler");
        session
            .add_mate(AssemblyMate {
                id: "m_base_coupler".to_owned(),
                parent: anchor(&base_id, [10.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                child: anchor(
                    &coupler_id,
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                ),
                kind: MateKind::Parallel,
            })
            .expect("base-coupler");

        let outcome = sweep_assembly_kinematics(
            &session,
            &ObserveKinematicSweepParams {
                target: coupler_id,
                waypoints: vec![[8.0, 6.0, 0.0], [6.0, 8.0, 0.0]],
                check_interference: false,
                tolerance: None,
            },
        )
        .expect("closed-loop sweep");

        assert!(outcome.converged);
        assert!(outcome.max_residual <= 1e-8);
        assert_eq!(outcome.waypoints.len(), 2);
    }

    #[test]
    fn kinematic_sweep_refuses_invalid_inputs_and_grounded_target() {
        let (session, rail, carriage) = two_box_slider_session();

        let empty_target = sweep_assembly_kinematics(
            &session,
            &ObserveKinematicSweepParams {
                target: "   ".to_owned(),
                waypoints: vec![[0.0, 0.0, 10.0]],
                check_interference: false,
                tolerance: None,
            },
        )
        .unwrap_err();
        assert!(empty_target.contains("empty"));

        let unknown_target = sweep_assembly_kinematics(
            &session,
            &ObserveKinematicSweepParams {
                target: "missing_occ".to_owned(),
                waypoints: vec![[0.0, 0.0, 10.0]],
                check_interference: false,
                tolerance: None,
            },
        )
        .unwrap_err();
        assert!(unknown_target.contains("unknown"));

        let grounded_target = sweep_assembly_kinematics(
            &session,
            &ObserveKinematicSweepParams {
                target: rail,
                waypoints: vec![[0.0, 0.0, 10.0]],
                check_interference: false,
                tolerance: None,
            },
        )
        .unwrap_err();
        assert!(grounded_target.contains("grounded"));

        let empty_waypoints = sweep_assembly_kinematics(
            &session,
            &ObserveKinematicSweepParams {
                target: carriage.clone(),
                waypoints: Vec::new(),
                check_interference: false,
                tolerance: None,
            },
        )
        .unwrap_err();
        assert!(empty_waypoints.contains("waypoint"));

        let nan_waypoint = sweep_assembly_kinematics(
            &session,
            &ObserveKinematicSweepParams {
                target: carriage.clone(),
                waypoints: vec![[f64::NAN, 0.0, 0.0]],
                check_interference: false,
                tolerance: None,
            },
        )
        .unwrap_err();
        assert!(nan_waypoint.contains("non-finite"));

        let bad_tol = sweep_assembly_kinematics(
            &session,
            &ObserveKinematicSweepParams {
                target: carriage,
                waypoints: vec![[0.0, 0.0, 10.0]],
                check_interference: false,
                tolerance: Some(0.0),
            },
        )
        .unwrap_err();
        assert!(bad_tol.contains("tolerance"));
    }
}
