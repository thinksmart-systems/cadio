//! Closed-loop SO(3) assembly mate solver bridging `cadio_model::mate` and
//! `cadio_kernel::constraint::AssemblySystem3`.
//!
//! Acyclic mate forests continue to resolve in closed form via
//! [`cadio_model::mate::solve_mate_tree`] while evaluating Jacobian rank and DOF diagnostics
//! through [`AssemblySystem3`]. Closed kinematic loops and multi-parent convergence graphs
//! (for example four-bar linkages and triangular trusses) are lowered into exact spatial
//! constraints on `SO(3)` rigid-body frames and solved simultaneously with damped least
//! squares.

pub mod coupled;
mod kinematics;
mod numerical;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::f64::consts::PI;
use std::fmt;

use cadio_kernel::constraint::{
    AssemblySystem3, ConstraintError, ConstraintStatus, Point3, RigidBody3, SolveOptions, Vector3,
    rotation_increment,
};
use cadio_kernel::kinematics::solve_kinematic_assembly;
use cadio_model::OccurrencePlacement;
use cadio_model::mate::{AssemblyMate, MateError, SolvedMateInfo, SolvedMateTree, solve_mate_tree};

pub use kinematics::{
    KinematicClashPair, KinematicSweepOutcome, KinematicWaypointOutcome,
    ObserveKinematicSweepParams, drag_assembly_dof, drag_assembly_dof_with_grounded,
    sweep_assembly_kinematics,
};
use numerical::{
    build_assembly_system, solve_loop_from_seed, spanning_forest_seed, validate_inputs,
};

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
    let (spin, tilt, roll) = OccurrencePlacement::angles_from_rotation_matrix(r);
    (clean_zero(spin), clean_zero(tilt), clean_zero(roll))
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
    inspect_mate_graph_with_grounded(base_placements, mates, &[])
}

/// Validate all placements, anchors, mate IDs, and inspect the mate graph topology,
/// honoring any explicitly grounded occurrence IDs per connected component.
pub fn inspect_mate_graph_with_grounded(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    explicit_grounded: &[String],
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
    let explicit_set: BTreeSet<&str> = explicit_grounded.iter().map(String::as_str).collect();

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

        let mut comp_explicit: Vec<&str> = comp_nodes
            .iter()
            .copied()
            .filter(|n| explicit_set.contains(n))
            .collect();
        comp_explicit.sort_unstable();
        if !comp_explicit.is_empty() {
            for g in comp_explicit {
                grounded.push(g.to_owned());
            }
        } else {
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
                    .find_map(|m| comp_set.get(m.parent.entity.as_str()).copied())
                    .or_else(|| comp_nodes.iter().copied().min());
                grounded.extend(chosen.map(str::to_owned));
            } else {
                for r in comp_roots {
                    grounded.push(r.to_owned());
                }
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

/// Fast placement-only solve for assembly mates without computing dense Jacobian DOF diagnostics.
///
/// Uses closed-form [`solve_mate_tree`] for acyclic forests and analytical
/// [`solve_kinematic_assembly`] for closed kinematic loops, falling back to `AssemblySystem3`
/// for general non-dyad geometric or mixed loops.
pub fn solve_assembly_mates_placements(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
) -> Result<SolvedMateTree, MateSolverError> {
    solve_assembly_mates_placements_with_grounded(base_placements, mates, &[])
}

/// Fast placement-only solve for assembly mates honoring explicit grounded occurrence IDs.
pub fn solve_assembly_mates_placements_with_grounded(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    explicit_grounded: &[String],
) -> Result<SolvedMateTree, MateSolverError> {
    let graph = inspect_mate_graph_with_grounded(base_placements, mates, explicit_grounded)?;
    if coupled::has_coupled_mates(mates) {
        return coupled::solve_coupled_placements(base_placements, mates, explicit_grounded);
    }
    if !graph.has_cycles && explicit_grounded.is_empty() {
        return Ok(solve_mate_tree(base_placements, mates)?);
    }
    if let Ok(solved) = solve_kinematic_assembly(base_placements, mates, &graph.grounded) {
        return Ok(solved);
    }
    let options = SolveOptions::default();
    let first_attempt =
        solve_loop_from_seed(base_placements, base_placements, &graph, mates, &options)?;
    match first_attempt {
        Ok(outcome) => Ok(outcome.to_solved_mate_tree()),
        Err(first_err) => {
            let spanning_seed = spanning_forest_seed(base_placements, &graph.grounded, mates);
            if let Some(seed) = spanning_seed
                && let Ok(Ok(outcome)) =
                    solve_loop_from_seed(base_placements, &seed, &graph, mates, &options)
            {
                return Ok(outcome.to_solved_mate_tree());
            }
            Err(first_err)
        }
    }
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
    solve_assembly_mates_with_options_and_grounded(
        base_placements,
        mates,
        &SolveOptions::default(),
        &[],
    )
}

/// Solve an assembly mate graph using default tolerances and explicit grounded occurrences.
pub fn solve_assembly_mates_with_grounded(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    explicit_grounded: &[String],
) -> Result<AssemblySolveOutcome, MateSolverError> {
    solve_assembly_mates_with_options_and_grounded(
        base_placements,
        mates,
        &SolveOptions::default(),
        explicit_grounded,
    )
}

/// Solve an assembly mate graph with explicit [`SolveOptions`].
pub fn solve_assembly_mates_with_options(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    options: &SolveOptions,
) -> Result<AssemblySolveOutcome, MateSolverError> {
    solve_assembly_mates_with_options_and_grounded(base_placements, mates, options, &[])
}

/// Solve an assembly mate graph with explicit [`SolveOptions`] and grounded occurrences.
pub fn solve_assembly_mates_with_options_and_grounded(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    options: &SolveOptions,
    explicit_grounded: &[String],
) -> Result<AssemblySolveOutcome, MateSolverError> {
    let graph = inspect_mate_graph_with_grounded(base_placements, mates, explicit_grounded)?;
    if coupled::has_coupled_mates(mates) {
        return coupled::solve_coupled_outcome(
            base_placements,
            base_placements,
            mates,
            explicit_grounded,
            options,
        );
    }

    if !graph.has_cycles && explicit_grounded.is_empty() {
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

    // Closed-loop / multi-parent solve: try exact analytical kinematic decomposition first
    // (deterministic branch selection anchored to `base_placements`, zero drift).
    if let Ok(solved) = solve_kinematic_assembly(base_placements, mates, &graph.grounded) {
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
            has_cycles: true,
            mate_count: mates.len(),
            part_dofs,
            redundant_constraints,
            conflicting_constraints,
        });
    }

    // Fallback numerical SO(3) closed-loop solve for general non-dyad geometric constraints:
    // try base_placements first to preserve branch choice, and if trapped in an antipodal saddle,
    // retry once from a spanning-forest seed.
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
