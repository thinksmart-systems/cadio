//! Comparative Blend Lab strategies under identical budget (`EvalBudget`):
//! 1. `one_shot`: fixed single construction sequence.
//! 2. `bounded_search`: deterministic bounded search over equivalent construction orders and
//!    contract-permitted modes, followed by mandatory no-search replay verification.
//! 3. `joint_overlap`: trim-region overlap clustering (beyond shared vertices!) that solves
//!    interacting patch networks together and applies contract-permitted joint contact adjustments
//!    only when declared in the brief.

use std::collections::BTreeMap;

use cadio_model::{
    Body, CurveDef, EntityId, Point3, SurfaceDef, Tolerance, TopologyChange, TopologyJournal,
    Vector3,
};

use crate::blend::{BlendResult, OverflowMode, fillet_edges, fillet_edges_with_overflow};
use crate::blend_lab::housing::{
    ProtectedInterfaces, SelectionOutcome, SemanticEdgeSelector, resolve_selector,
};
use crate::blend_lab::measure::{
    canonical_body_digest, extract_topology_events, measure_blend_continuity, measure_blend_radii,
};
use crate::blend_lab::{
    AttemptExecOutcome, AttemptRecord, AttemptWorkerRequest, AttemptWorkerResponse, BlendContract,
    BlendStrategy, CandidateRecipe, ContinuityEvidence, ContinuityTarget, EvalBudget,
    EvalTolerances, PermittedAdjustment, RecipeOp, ReplayEvidence, TopologyEventEvidence,
};
use crate::error::KernelError;
use crate::mass;
use crate::tessellate::{is_closed, tessellate};
use crate::validate::validate;

/// Complete execution output for one `(case, strategy)` run.
#[derive(Clone, Debug)]
pub struct StrategyRun {
    pub strategy: BlendStrategy,
    pub built: bool,
    pub failure_kind: Option<String>,
    pub failure_reason: Option<String>,
    pub selector_status: String,
    pub body: Option<Body>,
    pub journal: TopologyJournal,
    pub winning_recipe_id: Option<String>,
    pub attempts: Vec<AttemptRecord>,
    pub budget_exhausted: bool,
    pub permitted_adjustment: Option<PermittedAdjustment>,
    pub replay: Option<ReplayEvidence>,
    pub continuity: Option<ContinuityEvidence>,
    pub topology_events: Option<TopologyEventEvidence>,
    pub trim_cluster_count: Option<usize>,
    pub trim_overlap_pairs: Option<usize>,
}

impl StrategyRun {
    #[allow(clippy::too_many_arguments)]
    fn failed(
        strategy: BlendStrategy,
        selector_status: &str,
        failure_kind: String,
        failure_reason: String,
        attempts: Vec<AttemptRecord>,
        budget_exhausted: bool,
        trim_cluster_count: Option<usize>,
        trim_overlap_pairs: Option<usize>,
    ) -> Self {
        Self {
            strategy,
            built: false,
            failure_kind: Some(failure_kind),
            failure_reason: Some(failure_reason),
            selector_status: selector_status.to_string(),
            body: None,
            journal: TopologyJournal::default(),
            winning_recipe_id: None,
            attempts,
            budget_exhausted,
            permitted_adjustment: None,
            replay: None,
            continuity: None,
            topology_events: None,
            trim_cluster_count,
            trim_overlap_pairs,
        }
    }
}

/// Optional narrow-face keep-edge selector for overflow cases.
#[derive(Clone, Debug)]
pub struct SolveInput<'a> {
    pub stock: &'a Body,
    pub selectors: &'a [SemanticEdgeSelector],
    pub keep_selectors: &'a [SemanticEdgeSelector],
    pub contract: &'a BlendContract,
    pub protected: Option<&'a ProtectedInterfaces>,
    pub budget: EvalBudget,
    pub tolerances: EvalTolerances,
    pub body_tol: Tolerance,
}

/// Execute a serialized single-attempt worker request cleanly (used by isolated worker processes).
pub fn execute_worker_request(req: &AttemptWorkerRequest) -> AttemptWorkerResponse {
    match execute_recipe_parts(
        &req.stock,
        &req.selectors,
        &req.keep_selectors,
        req.body_tol,
        &req.recipe,
    ) {
        Ok(res) => AttemptWorkerResponse::Ok {
            body: Box::new(res.body),
            journal: res.journal,
        },
        Err((kind, reason)) => AttemptWorkerResponse::Err {
            kind: kind.to_string(),
            reason,
        },
    }
}

/// Execute one candidate recipe directly in-process.
pub fn execute_recipe_in_process(
    input: &SolveInput<'_>,
    recipe: &CandidateRecipe,
) -> AttemptExecOutcome {
    match execute_recipe(input, recipe) {
        Ok(result) => AttemptExecOutcome::Built {
            result: Box::new(result),
            duration_us: 0,
        },
        Err((kind, reason)) => AttemptExecOutcome::Failed {
            kind: kind.to_string(),
            reason,
            duration_us: 0,
            exit_code: Some(0),
        },
    }
}

fn compose_journal(dst: &mut TopologyJournal, src: &TopologyJournal) {
    for ch in src.changes() {
        match ch {
            TopologyChange::Created { id } => dst.created(*id),
            TopologyChange::Split { from, into } => dst.split(*from, into.clone()),
            TopologyChange::Merged { from, into } => dst.merged(from.clone(), *into),
            TopologyChange::Deleted { id } => dst.deleted(*id),
        }
    }
}

fn classify_kernel_error(err: &KernelError) -> &'static str {
    match err {
        KernelError::Unsupported { .. } => "refused",
        KernelError::Degenerate { .. } => "degenerate",
        KernelError::Ambiguous { .. } => "ambiguous",
        KernelError::InvalidTopology { .. } => "invalid_topology",
    }
}

fn resolve_all_selectors(
    body: &Body,
    selectors: &[SemanticEdgeSelector],
) -> Result<Vec<EntityId>, (&'static str, String)> {
    let mut ids = Vec::with_capacity(selectors.len());
    for sel in selectors {
        match resolve_selector(body, sel) {
            SelectionOutcome::Unique(eid) => ids.push(eid),
            SelectionOutcome::Ring(ring_ids) => ids.extend(ring_ids),
            SelectionOutcome::Ambiguous(cands) => {
                return Err((
                    "selection_ambiguous",
                    format!(
                        "selector `{}` matched {} edges unambiguously required 1",
                        sel.label(),
                        cands.len()
                    ),
                ));
            }
            SelectionOutcome::Missing => {
                return Err((
                    "selection_missing",
                    format!("selector `{}` matched no edge on current body", sel.label()),
                ));
            }
        }
    }
    Ok(ids)
}

fn execute_recipe(
    input: &SolveInput<'_>,
    recipe: &CandidateRecipe,
) -> Result<BlendResult, (&'static str, String)> {
    execute_recipe_parts(
        input.stock,
        input.selectors,
        input.keep_selectors,
        input.body_tol,
        recipe,
    )
}

fn execute_recipe_parts(
    stock: &Body,
    selectors: &[SemanticEdgeSelector],
    keep_selectors: &[SemanticEdgeSelector],
    body_tol: Tolerance,
    recipe: &CandidateRecipe,
) -> Result<BlendResult, (&'static str, String)> {
    match &recipe.op {
        RecipeOp::Together { radius } => {
            let ids = resolve_all_selectors(stock, selectors)?;
            fillet_edges(stock, &ids, *radius, body_tol)
                .map_err(|e| (classify_kernel_error(&e), e.to_string()))
        }
        RecipeOp::Sequential { order, radius } => {
            let mut current = stock.clone();
            let mut total_journal = TopologyJournal::default();
            for &idx in order {
                let sel = &selectors[idx];
                let eids = match resolve_selector(&current, sel) {
                    SelectionOutcome::Unique(id) => vec![id],
                    SelectionOutcome::Ring(ids) => ids,
                    SelectionOutcome::Ambiguous(cands) => {
                        return Err((
                            "selection_ambiguous",
                            format!(
                                "intermediate selector `{}` matched {} edges",
                                sel.label(),
                                cands.len()
                            ),
                        ));
                    }
                    SelectionOutcome::Missing => {
                        return Err((
                            "selection_missing",
                            format!(
                                "intermediate selector `{}` missing after prior blend step",
                                sel.label()
                            ),
                        ));
                    }
                };
                let step = fillet_edges(&current, &eids, *radius, body_tol)
                    .map_err(|e| (classify_kernel_error(&e), e.to_string()))?;
                compose_journal(&mut total_journal, &step.journal);
                current = step.body;
            }
            Ok(BlendResult {
                body: current,
                journal: total_journal,
            })
        }
        RecipeOp::ByCurveKind {
            curved_first,
            radius,
        } => {
            let mut curved_indices = Vec::new();
            let mut straight_indices = Vec::new();
            for (idx, sel) in selectors.iter().enumerate() {
                if matches!(sel, SemanticEdgeSelector::CircleTrack { .. }) {
                    curved_indices.push(idx);
                } else {
                    straight_indices.push(idx);
                }
            }
            let groups: [Vec<usize>; 2] = if *curved_first {
                [curved_indices, straight_indices]
            } else {
                [straight_indices, curved_indices]
            };
            let mut current = stock.clone();
            let mut total_journal = TopologyJournal::default();
            for group in groups {
                if group.is_empty() {
                    continue;
                }
                let group_sels: Vec<SemanticEdgeSelector> =
                    group.iter().map(|&i| selectors[i].clone()).collect();
                let ids = resolve_all_selectors(&current, &group_sels)?;
                let step = fillet_edges(&current, &ids, *radius, body_tol)
                    .map_err(|e| (classify_kernel_error(&e), e.to_string()))?;
                compose_journal(&mut total_journal, &step.journal);
                current = step.body;
            }
            Ok(BlendResult {
                body: current,
                journal: total_journal,
            })
        }
        RecipeOp::OverflowRollover { radius } => {
            let ids = resolve_all_selectors(stock, selectors)?;
            let keep_ids = resolve_all_selectors(stock, keep_selectors)?;
            fillet_edges_with_overflow(
                stock,
                &ids,
                &keep_ids,
                *radius,
                OverflowMode::RollOverKeepEdge,
                body_tol,
            )
            .map_err(|e| (classify_kernel_error(&e), e.to_string()))
        }
        RecipeOp::JointClusters { clusters } => {
            let mut current = stock.clone();
            let mut total_journal = TopologyJournal::default();
            for (indices, radius) in clusters {
                if indices.is_empty() {
                    continue;
                }
                let mut seen = std::collections::BTreeSet::new();
                let group_sels: Vec<SemanticEdgeSelector> = indices
                    .iter()
                    .filter(|&&i| seen.insert(i))
                    .map(|&i| selectors[i].clone())
                    .collect();
                let ids = resolve_all_selectors(&current, &group_sels)?;
                let step = fillet_edges(&current, &ids, *radius, body_tol)
                    .map_err(|e| (classify_kernel_error(&e), e.to_string()))?;
                compose_journal(&mut total_journal, &step.journal);
                current = step.body;
            }
            Ok(BlendResult {
                body: current,
                journal: total_journal,
            })
        }
    }
}

/// Evaluate whether a candidate result satisfies every hard check of `input.contract`, returning
/// `(all_hard_met, radius_deviation, g1_angle_deg, continuity, topology_events)`.
fn evaluate_candidate_hard_checks(
    input: &SolveInput<'_>,
    res: &BlendResult,
) -> (
    bool,
    f64,
    f64,
    Option<ContinuityEvidence>,
    TopologyEventEvidence,
) {
    let topo = extract_topology_events(
        input.stock,
        &res.body,
        &res.journal,
        input.protected,
        input.body_tol,
    );
    let continuity = measure_blend_continuity(input.stock, &res.body, &res.journal, 9);

    let valid_ok = validate(&res.body).is_ok();
    let mesh_ok = tessellate(&res.body, res.body.tolerance)
        .ok()
        .is_some_and(|tris| is_closed(&tris));
    let radii = measure_blend_radii(input.stock, &res.body, &res.journal);

    let prot_tol = input.contract.protected_tol_mm();
    let mounting_ok = match (
        input.protected,
        topo.protected_mounting_dev_mm,
        topo.protected_mounting_area_err_mm2,
    ) {
        (None, _, _) => true,
        (Some(_), Some(dev), Some(area_err)) => {
            dev <= prot_tol && area_err <= (prot_tol * 1e4).max(1e-2)
        }
        (Some(_), _, _) => false,
    };
    let bore_ok = match (
        input.protected.and_then(|p| p.bore),
        topo.protected_bore_dev_mm,
        topo.protected_bore_span_ok,
    ) {
        (None, _, _) => true,
        (Some(_), Some(dev), Some(span)) => dev <= prot_tol && span,
        (Some(_), _, _) => false,
    };
    let wall_ok = match (input.contract.min_wall_mm(), topo.min_wall_mm) {
        (None, _) => true,
        (Some(req), Some(actual)) => actual >= req - input.tolerances.design_linear_mm,
        (Some(_), None) => false,
    };

    let (radius_ok, rad_dev) = match (input.contract, &radii) {
        (
            BlendContract::StrictFillet {
                requested_mm,
                linear_tol_mm,
                ..
            },
            Some(rm),
        ) => {
            let dev = (rm.min_mm - requested_mm)
                .abs()
                .max((rm.max_mm - requested_mm).abs());
            (!rm.sampled && dev <= *linear_tol_mm, dev)
        }
        (
            BlendContract::DesignBlend {
                target_mm,
                allowed_radius_mm,
                permit_face_consumption,
                ..
            },
            Some(rm),
        ) => {
            let in_bounds = rm.min_mm >= allowed_radius_mm[0] - input.tolerances.design_linear_mm
                && rm.max_mm <= allowed_radius_mm[1] + input.tolerances.design_linear_mm;
            let flat_ok = *permit_face_consumption || !topo.flat_consumed;
            let dev = (rm.min_mm - target_mm)
                .abs()
                .max((rm.max_mm - target_mm).abs());
            (in_bounds && flat_ok, dev)
        }
        (_, None) => (false, f64::INFINITY),
    };

    let cont_ok = match (input.contract, &continuity) {
        (BlendContract::StrictFillet { .. }, Some(c)) => {
            c.g0_max_gap_mm <= input.tolerances.g0_gap_mm
                && c.g1_max_angle_deg <= input.tolerances.g1_angle_deg
        }
        (
            BlendContract::DesignBlend {
                continuity_target, ..
            },
            Some(c),
        ) => match continuity_target {
            ContinuityTarget::G0 => c.g0_max_gap_mm <= input.tolerances.g0_gap_mm,
            ContinuityTarget::G1 => {
                c.g0_max_gap_mm <= input.tolerances.g0_gap_mm
                    && c.g1_max_angle_deg <= input.tolerances.g1_angle_deg
            }
            ContinuityTarget::G2 => {
                c.g0_max_gap_mm <= input.tolerances.g0_gap_mm
                    && c.g1_max_angle_deg <= input.tolerances.g1_angle_deg
                    && c.g2_max_rel_curvature_jump
                        .is_some_and(|j| j <= input.tolerances.g2_rel_curvature)
            }
        },
        (_, None) => false,
    };

    let g1_deg = continuity
        .as_ref()
        .map_or(f64::INFINITY, |c| c.g1_max_angle_deg);
    let all_met = valid_ok && mesh_ok && mounting_ok && bore_ok && wall_ok && radius_ok && cont_ok;
    (all_met, rad_dev, g1_deg, continuity, topo)
}

/// Replay `recipe` deterministically without search and verify bit-for-bit geometry + identity equality.
fn verify_replay<F>(
    input: &SolveInput<'_>,
    recipe: &CandidateRecipe,
    original: &Body,
    exec: &mut F,
) -> ReplayEvidence
where
    F: FnMut(&SolveInput<'_>, &CandidateRecipe) -> AttemptExecOutcome,
{
    let canonical_digest = canonical_body_digest(original, true);
    let geom_digest = canonical_body_digest(original, false);
    let orig_vol = mass::try_volume(original).unwrap_or(f64::NAN);

    match exec(input, recipe) {
        AttemptExecOutcome::Built {
            result: replayed, ..
        } => {
            let replay_digest = canonical_body_digest(&replayed.body, true);
            let replay_geom = canonical_body_digest(&replayed.body, false);
            let replay_vol = mass::try_volume(&replayed.body).unwrap_or(f64::NAN);
            let vol_delta = if orig_vol.is_finite() && replay_vol.is_finite() {
                (orig_vol - replay_vol).abs()
            } else {
                f64::INFINITY
            };
            ReplayEvidence {
                replayed_without_search: true,
                recipe_id: recipe.id.clone(),
                geometry_equal: geom_digest == replay_geom,
                identities_equal: canonical_digest == replay_digest,
                canonical_digest,
                replay_digest,
                volume_delta_mm3: vol_delta,
            }
        }
        AttemptExecOutcome::Failed { .. }
        | AttemptExecOutcome::TimedOut { .. }
        | AttemptExecOutcome::Crashed { .. } => ReplayEvidence {
            replayed_without_search: true,
            recipe_id: recipe.id.clone(),
            geometry_equal: false,
            identities_equal: false,
            canonical_digest,
            replay_digest: String::new(),
            volume_delta_mm3: f64::INFINITY,
        },
    }
}

/// Geometric trim-region summary for one selected edge used by [`cluster_overlapping_trim_regions`].
#[derive(Clone, Debug)]
struct EdgeTrimInfo {
    index: usize,
    is_circular: bool,
    vertices: [EntityId; 2],
    faces: Vec<EntityId>,
    p0: Point3,
    direction: Option<Vector3>,
    aabb_min: [f64; 3],
    aabb_max: [f64; 3],
}

/// Output of overlapping trim-region analysis across selected edges.
#[derive(Clone, Debug)]
pub struct TrimRegionAnalysis {
    /// Connected clusters of indices into `selectors` that share a vertex, share a support face,
    /// or have overlapping swept trim bounding boxes.
    pub clusters: Vec<Vec<usize>>,
    /// Number of interacting edge pairs discovered across disjoint vertices (shared face or trim AABB).
    pub overlap_pair_count: usize,
    /// Minimum measured gap between parallel opposing straight edges sharing a planar face (`mm`).
    pub min_opposing_gap_by_cluster: BTreeMap<usize, f64>,
    /// Narrowest support-face width orthogonal to a single straight edge (for narrow-face overflow).
    pub min_single_face_span_by_cluster: BTreeMap<usize, f64>,
}

/// Partition selected edges by **overlapping trim regions** (shared vertex OR shared support face
/// OR swept trim AABB proximity within `radius`), rather than only by shared vertices.
pub fn cluster_overlapping_trim_regions(
    body: &Body,
    edge_ids: &[EntityId],
    radius: f64,
    tol: Tolerance,
) -> TrimRegionAnalysis {
    let index = body.index();
    let pad = radius + tol.linear() * 16.0;
    let mut infos = Vec::with_capacity(edge_ids.len());

    for (i, &eid) in edge_ids.iter().enumerate() {
        let Some(edge) = body.edge(eid) else {
            continue;
        };
        let Some(curve) = body.curve(edge.curve) else {
            continue;
        };
        let is_circular = matches!(curve, CurveDef::Circle { .. } | CurveDef::Ellipse { .. });
        let p0 = body
            .vertex(edge.vertices[0])
            .map_or_else(|| curve.point_at(0.0), |v| v.point);
        let p1 = body
            .vertex(edge.vertices[1])
            .map_or_else(|| curve.point_at(1.0), |v| v.point);
        let direction = if !is_circular {
            (p1 - p0).normalized()
        } else {
            None
        };
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for k in 0..=8 {
            let pt = curve.point_at(k as f64 / 8.0);
            lo[0] = lo[0].min(pt.x - pad);
            lo[1] = lo[1].min(pt.y - pad);
            lo[2] = lo[2].min(pt.z - pad);
            hi[0] = hi[0].max(pt.x + pad);
            hi[1] = hi[1].max(pt.y + pad);
            hi[2] = hi[2].max(pt.z + pad);
        }
        infos.push(EdgeTrimInfo {
            index: i,
            is_circular,
            vertices: edge.vertices,
            faces: index.faces_of_edge(eid).to_vec(),
            p0,
            direction,
            aabb_min: lo,
            aabb_max: hi,
        });
    }

    let n = infos.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut overlap_pair_count = 0usize;

    let boxes_overlap = |a: &EdgeTrimInfo, b: &EdgeTrimInfo| -> bool {
        (0..3).all(|axis| {
            a.aabb_min[axis] <= b.aabb_max[axis] && b.aabb_min[axis] <= a.aabb_max[axis]
        })
    };

    for a in 0..n {
        for b in (a + 1)..n {
            // Keep circular rims in separate surgeries from straight planar edges when they do not
            // share a vertex, because Cadio's analytic rim surgery and planar surgery are distinct.
            let share_vertex = infos[a]
                .vertices
                .iter()
                .any(|v| infos[b].vertices.contains(v));
            let same_kind = infos[a].is_circular == infos[b].is_circular;
            let share_face = same_kind && infos[a].faces.iter().any(|f| infos[b].faces.contains(f));
            let trim_overlap = same_kind && boxes_overlap(&infos[a], &infos[b]);

            if share_vertex || share_face || trim_overlap {
                adj[a].push(b);
                adj[b].push(a);
                if !share_vertex {
                    overlap_pair_count += 1;
                }
            }
        }
    }

    // Extract deterministic connected components.
    let mut visited = vec![false; n];
    let mut clusters = Vec::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut queue = vec![start];
        let mut head = 0usize;
        let mut members = Vec::new();
        while head < queue.len() {
            let cur = queue[head];
            head += 1;
            members.push(cur);
            for &nxt in &adj[cur] {
                if !visited[nxt] {
                    visited[nxt] = true;
                    queue.push(nxt);
                }
            }
        }
        members.sort_unstable();
        clusters.push(members);
    }

    // Order clusters deterministically: circular rims first, then larger interacting clusters,
    // then canonical first-member index.
    clusters.sort_by(|a, b| {
        let ca = a.iter().any(|&i| infos[i].is_circular);
        let cb = b.iter().any(|&i| infos[i].is_circular);
        cb.cmp(&ca)
            .then_with(|| b.len().cmp(&a.len()))
            .then_with(|| a.first().cmp(&b.first()))
    });

    // Measure opposing parallel gap on any shared support face inside each cluster, and single-edge
    // narrow support-face width for narrow-face rollover detection.
    let mut min_opposing_gap_by_cluster = BTreeMap::new();
    let mut min_single_face_span_by_cluster = BTreeMap::new();

    for (ci, members) in clusters.iter().enumerate() {
        let mut min_gap = f64::INFINITY;
        for ia in 0..members.len() {
            for ib in (ia + 1)..members.len() {
                let ea = &infos[members[ia]];
                let eb = &infos[members[ib]];
                let share_face = ea.faces.iter().any(|f| eb.faces.contains(f));
                if !share_face {
                    continue;
                }
                if let (Some(da), Some(db)) = (ea.direction, eb.direction)
                    && da.dot(db).abs() >= 1.0 - 1e-4
                {
                    let diff = eb.p0 - ea.p0;
                    let perp = diff - da * diff.dot(da);
                    let dist = perp.length();
                    if dist > tol.linear() * 16.0 {
                        min_gap = min_gap.min(dist);
                    }
                }
            }
        }
        if min_gap.is_finite() {
            min_opposing_gap_by_cluster.insert(ci, min_gap);
        }

        if members.len() == 1 {
            let info = &infos[members[0]];
            if let Some(dir) = info.direction {
                let mut min_span = f64::INFINITY;
                for &fid in &info.faces {
                    if let Some(face) = body
                        .shells
                        .iter()
                        .flat_map(|s| &s.faces)
                        .find(|f| f.id == fid)
                        && matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. }))
                    {
                        let mut face_max = 0.0_f64;
                        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
                            if let Some(e) = body.edge(coedge.edge) {
                                for vid in e.vertices {
                                    if let Some(v) = body.vertex(vid) {
                                        let diff = v.point - info.p0;
                                        let perp = (diff - dir * diff.dot(dir)).length();
                                        face_max = face_max.max(perp);
                                    }
                                }
                            }
                        }
                        if face_max > tol.linear() * 16.0 {
                            min_span = min_span.min(face_max);
                        }
                    }
                }
                if min_span.is_finite() {
                    min_single_face_span_by_cluster.insert(ci, min_span);
                }
            }
        }
    }

    let mapped_clusters = clusters
        .into_iter()
        .map(|m| m.into_iter().map(|i| infos[i].index).collect())
        .collect();

    TrimRegionAnalysis {
        clusters: mapped_clusters,
        overlap_pair_count,
        min_opposing_gap_by_cluster,
        min_single_face_span_by_cluster,
    }
}

/// Run one strategy (`OneShot`, `BoundedSearch`, or `JointOverlap`) under identical [`EvalBudget`].
pub fn run_strategy(input: &SolveInput<'_>, strategy: BlendStrategy) -> StrategyRun {
    run_strategy_with_executor(input, strategy, execute_recipe_in_process)
}

/// Run one strategy using a caller-supplied attempt executor (e.g., an isolated subprocess runner
/// enforcing `input.budget.timeout_ms_per_attempt` and crash capture per attempt).
pub fn run_strategy_with_executor<F>(
    input: &SolveInput<'_>,
    strategy: BlendStrategy,
    mut exec: F,
) -> StrategyRun
where
    F: FnMut(&SolveInput<'_>, &CandidateRecipe) -> AttemptExecOutcome,
{
    // First validate semantic edge selection on the stock, mapping each resolved edge back
    // to its originating selector index (so a multi-arc CircleRing maps cleanly back to its selector).
    let mut stock_ids = Vec::new();
    let mut edge_to_selector_idx = Vec::new();
    for (s_idx, sel) in input.selectors.iter().enumerate() {
        match resolve_selector(input.stock, sel) {
            SelectionOutcome::Unique(eid) => {
                stock_ids.push(eid);
                edge_to_selector_idx.push(s_idx);
            }
            SelectionOutcome::Ring(ring_ids) => {
                for eid in ring_ids {
                    stock_ids.push(eid);
                    edge_to_selector_idx.push(s_idx);
                }
            }
            SelectionOutcome::Ambiguous(cands) => {
                return StrategyRun::failed(
                    strategy,
                    "ambiguous",
                    "selection_ambiguous".to_string(),
                    format!(
                        "selector `{}` matched {} edges unambiguously required 1",
                        sel.label(),
                        cands.len()
                    ),
                    Vec::new(),
                    false,
                    None,
                    None,
                );
            }
            SelectionOutcome::Missing => {
                return StrategyRun::failed(
                    strategy,
                    "missing",
                    "selection_missing".to_string(),
                    format!("selector `{}` matched no edge on current body", sel.label()),
                    Vec::new(),
                    false,
                    None,
                    None,
                );
            }
        }
    }

    match strategy {
        BlendStrategy::OneShot => run_one_shot(input, &mut exec),
        BlendStrategy::BoundedSearch => run_bounded_search(input, &mut exec),
        BlendStrategy::JointOverlap => {
            run_joint_overlap(input, &stock_ids, &edge_to_selector_idx, &mut exec)
        }
    }
}

fn run_one_shot<F>(input: &SolveInput<'_>, exec: &mut F) -> StrategyRun
where
    F: FnMut(&SolveInput<'_>, &CandidateRecipe) -> AttemptExecOutcome,
{
    let r = input.contract.requested_mm();
    let recipe = if !input.keep_selectors.is_empty() {
        CandidateRecipe {
            id: "one_shot:overflow_rollover".to_string(),
            op: RecipeOp::OverflowRollover { radius: r },
            adjustment: None,
        }
    } else {
        CandidateRecipe {
            id: "one_shot:together".to_string(),
            op: RecipeOp::Together { radius: r },
            adjustment: None,
        }
    };
    run_single_recipe(input, BlendStrategy::OneShot, recipe, None, None, exec)
}

fn run_bounded_search<F>(input: &SolveInput<'_>, exec: &mut F) -> StrategyRun
where
    F: FnMut(&SolveInput<'_>, &CandidateRecipe) -> AttemptExecOutcome,
{
    let r = input.contract.requested_mm();
    let n = input.selectors.len();
    let mut recipes: Vec<CandidateRecipe> = Vec::new();

    if !input.keep_selectors.is_empty() {
        recipes.push(CandidateRecipe {
            id: "search:strict_together".to_string(),
            op: RecipeOp::Together { radius: r },
            adjustment: None,
        });
        if let BlendContract::DesignBlend {
            target_mm,
            permit_face_consumption: true,
            ..
        } = input.contract
        {
            recipes.push(CandidateRecipe {
                id: "search:overflow_rollover".to_string(),
                op: RecipeOp::OverflowRollover { radius: *target_mm },
                adjustment: Some(PermittedAdjustment {
                    applied: true,
                    requested_mm: *target_mm,
                    applied_mm: *target_mm,
                    radius_delta_mm: 0.0,
                    contact_displacement_mm: 0.0,
                    face_consumed: true,
                    reason: "bounded search selected rollover mode permitted by design brief"
                        .to_string(),
                }),
            });
        }
    } else {
        recipes.push(CandidateRecipe {
            id: "search:together".to_string(),
            op: RecipeOp::Together { radius: r },
            adjustment: None,
        });
        if n >= 2 {
            recipes.push(CandidateRecipe {
                id: "search:seq_forward".to_string(),
                op: RecipeOp::Sequential {
                    order: (0..n).collect(),
                    radius: r,
                },
                adjustment: None,
            });
            recipes.push(CandidateRecipe {
                id: "search:seq_reverse".to_string(),
                op: RecipeOp::Sequential {
                    order: (0..n).rev().collect(),
                    radius: r,
                },
                adjustment: None,
            });
            let has_circle = input
                .selectors
                .iter()
                .any(|s| matches!(s, SemanticEdgeSelector::CircleTrack { .. }));
            let has_line = input
                .selectors
                .iter()
                .any(|s| !matches!(s, SemanticEdgeSelector::CircleTrack { .. }));
            if has_circle && has_line {
                recipes.push(CandidateRecipe {
                    id: "search:curved_then_planar".to_string(),
                    op: RecipeOp::ByCurveKind {
                        curved_first: true,
                        radius: r,
                    },
                    adjustment: None,
                });
                recipes.push(CandidateRecipe {
                    id: "search:planar_then_curved".to_string(),
                    op: RecipeOp::ByCurveKind {
                        curved_first: false,
                        radius: r,
                    },
                    adjustment: None,
                });
            }
        }
        if let BlendContract::DesignBlend {
            target_mm,
            allowed_radius_mm,
            ..
        } = input.contract
        {
            let mid_r = 0.5 * (allowed_radius_mm[0] + target_mm.min(allowed_radius_mm[1]));
            let lo_r = allowed_radius_mm[0];
            for (tag, cand_r) in [("design_mid_r", mid_r), ("design_min_r", lo_r)] {
                if (cand_r - *target_mm).abs() > 1e-6 && cand_r > 0.0 {
                    recipes.push(CandidateRecipe {
                        id: format!("search:{tag}:{cand_r:.3}"),
                        op: RecipeOp::Together { radius: cand_r },
                        adjustment: Some(PermittedAdjustment {
                            applied: true,
                            requested_mm: *target_mm,
                            applied_mm: cand_r,
                            radius_delta_mm: cand_r - *target_mm,
                            contact_displacement_mm: (*target_mm - cand_r).abs(),
                            face_consumed: false,
                            reason: format!(
                                "bounded search adjusted radius within declared interval [{:.3}, {:.3}]",
                                allowed_radius_mm[0], allowed_radius_mm[1]
                            ),
                        }),
                    });
                }
            }
        }
    }

    let cap = input.budget.max_attempts.max(1);
    let truncated = recipes.len() > cap;
    recipes.truncate(cap);

    let mut attempts = Vec::with_capacity(recipes.len());
    // Best candidate ranked deterministically by:
    // (hard_met desc, unadjusted desc, radius_dev asc, g1_deg asc, recipe_id asc)
    struct Best {
        rank: (bool, bool, i64, i64, String),
        recipe: CandidateRecipe,
        result: BlendResult,
        continuity: Option<ContinuityEvidence>,
        topo: TopologyEventEvidence,
    }
    let mut best: Option<Best> = None;
    let mut last_err: Option<(String, String)> = None;
    let mut stopped_early = false;
    let mut wall_budget_exceeded = false;
    let mut any_timeout = false;
    let mut elapsed_us_total: u64 = 0;
    let max_wall_us = input.budget.max_total_ms().saturating_mul(1_000);

    for (idx, recipe) in recipes.into_iter().enumerate() {
        if idx > 0 && max_wall_us > 0 && elapsed_us_total >= max_wall_us {
            wall_budget_exceeded = true;
            break;
        }
        match exec(input, &recipe) {
            AttemptExecOutcome::Built {
                result: res,
                duration_us,
            } => {
                elapsed_us_total = elapsed_us_total.saturating_add(duration_us);
                let (all_met, rad_dev, g1_deg, continuity, topo) =
                    evaluate_candidate_hard_checks(input, &res);
                attempts.push(AttemptRecord {
                    attempt_index: idx + 1,
                    recipe_id: recipe.id.clone(),
                    status: if all_met {
                        "met".to_string()
                    } else {
                        "mismatch".to_string()
                    },
                    duration_us,
                    exit_code: Some(0),
                    reason: if all_met {
                        None
                    } else {
                        Some("built solid failed one or more hard contract checks".to_string())
                    },
                });
                let unadjusted = recipe.adjustment.is_none();
                let rad_key = if rad_dev.is_finite() {
                    (rad_dev * 1e6).round() as i64
                } else {
                    i64::MAX
                };
                let g1_key = if g1_deg.is_finite() {
                    (g1_deg * 1e4).round() as i64
                } else {
                    i64::MAX
                };
                let rank = (!all_met, !unadjusted, rad_key, g1_key, recipe.id.clone());
                let better = best.as_ref().is_none_or(|b| rank < b.rank);
                if better {
                    best = Some(Best {
                        rank,
                        recipe,
                        result: *res,
                        continuity,
                        topo,
                    });
                }
                // Stop immediately on an unadjusted all-hard-met exact hit to avoid wasting budget.
                if all_met && unadjusted {
                    stopped_early = true;
                    break;
                }
            }
            AttemptExecOutcome::Failed {
                kind,
                reason,
                duration_us,
                exit_code,
            } => {
                elapsed_us_total = elapsed_us_total.saturating_add(duration_us);
                attempts.push(AttemptRecord {
                    attempt_index: idx + 1,
                    recipe_id: recipe.id.clone(),
                    status: kind.clone(),
                    duration_us,
                    exit_code,
                    reason: Some(reason.clone()),
                });
                last_err = Some((kind, reason));
            }
            AttemptExecOutcome::TimedOut {
                duration_us,
                reason,
            } => {
                elapsed_us_total = elapsed_us_total.saturating_add(duration_us);
                any_timeout = true;
                attempts.push(AttemptRecord {
                    attempt_index: idx + 1,
                    recipe_id: recipe.id.clone(),
                    status: "timeout".to_string(),
                    duration_us,
                    exit_code: None,
                    reason: Some(reason.clone()),
                });
                last_err = Some(("timeout".to_string(), reason));
            }
            AttemptExecOutcome::Crashed {
                duration_us,
                exit_code,
                reason,
            } => {
                elapsed_us_total = elapsed_us_total.saturating_add(duration_us);
                attempts.push(AttemptRecord {
                    attempt_index: idx + 1,
                    recipe_id: recipe.id.clone(),
                    status: "crash".to_string(),
                    duration_us,
                    exit_code,
                    reason: Some(reason.clone()),
                });
                last_err = Some(("crash".to_string(), reason));
            }
        }
    }

    // Track whether the configured attempt cap or wall-clock budget actually prevented
    // further search, independently of whether the best candidate met hard checks.
    let cap_prevented_more = !stopped_early && truncated;

    if let Some(win) = best {
        let replay = verify_replay(input, &win.recipe, &win.result.body, exec);
        let mut adjustment = win.recipe.adjustment.clone();
        if let (Some(adj), Some(rm)) = (
            adjustment.as_mut(),
            measure_blend_radii(input.stock, &win.result.body, &win.result.journal),
        ) {
            adj.applied_mm = 0.5 * (rm.min_mm + rm.max_mm);
            adj.radius_delta_mm = adj.applied_mm - adj.requested_mm;
            adj.contact_displacement_mm = adj.radius_delta_mm.abs();
            adj.face_consumed = win.topo.flat_consumed;
        }
        StrategyRun {
            strategy: BlendStrategy::BoundedSearch,
            built: true,
            failure_kind: None,
            failure_reason: None,
            selector_status: "resolved".to_string(),
            body: Some(win.result.body),
            journal: win.result.journal,
            winning_recipe_id: Some(win.recipe.id),
            attempts,
            budget_exhausted: wall_budget_exceeded || cap_prevented_more,
            permitted_adjustment: adjustment,
            replay: Some(replay),
            continuity: win.continuity,
            topology_events: Some(win.topo),
            trim_cluster_count: None,
            trim_overlap_pairs: None,
        }
    } else {
        let (fk, fr) = if wall_budget_exceeded {
            (
                "timeout".to_string(),
                format!(
                    "bounded search exceeded {} ms cumulative attempt budget",
                    input.budget.max_total_ms()
                ),
            )
        } else {
            last_err.unwrap_or_else(|| {
                (
                    "refused".to_string(),
                    "all search attempts refused".to_string(),
                )
            })
        };
        StrategyRun::failed(
            BlendStrategy::BoundedSearch,
            "resolved",
            fk,
            fr,
            attempts,
            wall_budget_exceeded || cap_prevented_more || any_timeout,
            None,
            None,
        )
    }
}

fn run_joint_overlap<F>(
    input: &SolveInput<'_>,
    stock_ids: &[EntityId],
    edge_to_selector_idx: &[usize],
    exec: &mut F,
) -> StrategyRun
where
    F: FnMut(&SolveInput<'_>, &CandidateRecipe) -> AttemptExecOutcome,
{
    let r = input.contract.requested_mm();
    let analysis = cluster_overlapping_trim_regions(input.stock, stock_ids, r, input.body_tol);
    let cluster_count = analysis.clusters.len();
    let overlap_pairs = analysis.overlap_pair_count;

    // Narrow-face single-edge overflow with keep-edge:
    if !input.keep_selectors.is_empty() {
        let narrow_span = analysis.min_single_face_span_by_cluster.get(&0).copied();
        let overflows = narrow_span.is_some_and(|w| r >= w - input.body_tol.linear() * 16.0);
        if overflows {
            match input.contract {
                BlendContract::StrictFillet { .. } => {
                    return StrategyRun::failed(
                        BlendStrategy::JointOverlap,
                        "resolved",
                        "refused".to_string(),
                        format!(
                            "strict fillet radius {r:.3} mm overflows narrow support span {:.3} mm",
                            narrow_span.unwrap_or(0.0)
                        ),
                        vec![AttemptRecord {
                            attempt_index: 1,
                            recipe_id: "joint:strict_overflow_guard".to_string(),
                            status: "refused".to_string(),
                            duration_us: 0,
                            exit_code: Some(0),
                            reason: Some(
                                "strict contract forbids rollover radius change".to_string(),
                            ),
                        }],
                        false,
                        Some(cluster_count),
                        Some(overlap_pairs),
                    );
                }
                BlendContract::DesignBlend {
                    target_mm,
                    allowed_radius_mm,
                    permit_face_consumption,
                    ..
                } => {
                    let full_round_r = narrow_span.unwrap_or(2.0) * 0.5;
                    if *permit_face_consumption
                        && full_round_r >= allowed_radius_mm[0] - input.tolerances.design_linear_mm
                        && full_round_r <= allowed_radius_mm[1] + input.tolerances.design_linear_mm
                    {
                        let recipe = CandidateRecipe {
                            id: format!("joint:rollover_full_round:{full_round_r:.3}"),
                            op: RecipeOp::OverflowRollover { radius: *target_mm },
                            adjustment: Some(PermittedAdjustment {
                                applied: true,
                                requested_mm: *target_mm,
                                applied_mm: full_round_r,
                                radius_delta_mm: full_round_r - *target_mm,
                                contact_displacement_mm: (*target_mm - full_round_r).abs(),
                                face_consumed: true,
                                reason: format!(
                                    "joint solver resolved narrow-face overflow to tangent full round R={full_round_r:.3} mm"
                                ),
                            }),
                        };
                        return run_single_recipe(
                            input,
                            BlendStrategy::JointOverlap,
                            recipe,
                            Some(cluster_count),
                            Some(overlap_pairs),
                            exec,
                        );
                    }
                }
            }
        }
        let recipe = CandidateRecipe {
            id: "joint:narrow_exact".to_string(),
            op: RecipeOp::OverflowRollover { radius: r },
            adjustment: None,
        };
        return run_single_recipe(
            input,
            BlendStrategy::JointOverlap,
            recipe,
            Some(cluster_count),
            Some(overlap_pairs),
            exec,
        );
    }

    // Build per-cluster joint radii by checking exact opposing contact separation on shared faces.
    let mut solved_clusters: Vec<(Vec<usize>, f64)> = Vec::with_capacity(analysis.clusters.len());
    let mut joint_adjustment: Option<PermittedAdjustment> = None;

    for (ci, members) in analysis.clusters.iter().enumerate() {
        let mut cluster_r = r;
        if let Some(&gap) = analysis.min_opposing_gap_by_cluster.get(&ci) {
            let signed_land = gap - 2.0 * r;
            if signed_land < -input.body_tol.linear() * 16.0 {
                match input.contract {
                    BlendContract::StrictFillet { .. } => {
                        return StrategyRun::failed(
                            BlendStrategy::JointOverlap,
                            "resolved",
                            "refused".to_string(),
                            format!(
                                "joint trim-region analysis refused opposing contact crossing: gap={gap:.4} mm < 2*r={:.4} mm (signed_land={signed_land:.4} mm)",
                                2.0 * r
                            ),
                            vec![AttemptRecord {
                                attempt_index: 1,
                                recipe_id: "joint:strict_contact_guard".to_string(),
                                status: "refused".to_string(),
                                duration_us: 0,
                                exit_code: Some(0),
                                reason: Some(
                                    "opposing trim regions cross under strict contract".to_string(),
                                ),
                            }],
                            false,
                            Some(cluster_count),
                            Some(overlap_pairs),
                        );
                    }
                    BlendContract::DesignBlend {
                        target_mm,
                        allowed_radius_mm,
                        permit_face_consumption,
                        ..
                    } => {
                        // Analytical joint tangent-meeting radius `r_joint = gap / 2` (or slightly
                        // inside gap/2 if face consumption is forbidden by the design brief).
                        let r_tangent = gap * 0.5;
                        let r_joint = if *permit_face_consumption {
                            r_tangent
                        } else {
                            (r_tangent - 0.05).max(allowed_radius_mm[0])
                        };
                        if r_joint < allowed_radius_mm[0] - input.tolerances.design_linear_mm
                            || r_joint > allowed_radius_mm[1] + input.tolerances.design_linear_mm
                        {
                            return StrategyRun::failed(
                                BlendStrategy::JointOverlap,
                                "resolved",
                                "refused".to_string(),
                                format!(
                                    "joint tangent radius {r_joint:.4} mm lies outside allowed interval [{:.4}, {:.4}] mm",
                                    allowed_radius_mm[0], allowed_radius_mm[1]
                                ),
                                vec![AttemptRecord {
                                    attempt_index: 1,
                                    recipe_id: "joint:design_interval_guard".to_string(),
                                    status: "refused".to_string(),
                                    duration_us: 0,
                                    exit_code: Some(0),
                                    reason: Some(
                                        "joint contact radius outside declared brief interval"
                                            .to_string(),
                                    ),
                                }],
                                false,
                                Some(cluster_count),
                                Some(overlap_pairs),
                            );
                        }
                        cluster_r = r_joint;
                        joint_adjustment = Some(PermittedAdjustment {
                            applied: true,
                            requested_mm: *target_mm,
                            applied_mm: r_joint,
                            radius_delta_mm: r_joint - *target_mm,
                            contact_displacement_mm: (*target_mm - r_joint).abs(),
                            face_consumed: *permit_face_consumption,
                            reason: format!(
                                "joint trim-region solver clamped colliding opposing ribs (gap={gap:.3} mm) to exact tangent seam R={r_joint:.3} mm"
                            ),
                        });
                    }
                }
            } else if signed_land.abs() <= input.body_tol.linear() * 16.0
                && let BlendContract::DesignBlend {
                    permit_face_consumption: false,
                    target_mm,
                    allowed_radius_mm,
                    ..
                } = input.contract
            {
                let r_keep = (gap * 0.5 - 0.05).max(allowed_radius_mm[0]);
                if r_keep >= allowed_radius_mm[0] - input.tolerances.design_linear_mm {
                    cluster_r = r_keep;
                    joint_adjustment = Some(PermittedAdjustment {
                        applied: true,
                        requested_mm: *target_mm,
                        applied_mm: r_keep,
                        radius_delta_mm: r_keep - *target_mm,
                        contact_displacement_mm: (*target_mm - r_keep).abs(),
                        face_consumed: false,
                        reason: "preserved non-zero flat land as required by brief".to_string(),
                    });
                }
            }
        }
        let mut sel_members: Vec<usize> =
            members.iter().map(|&ei| edge_to_selector_idx[ei]).collect();
        sel_members.sort_unstable();
        sel_members.dedup();
        solved_clusters.push((sel_members, cluster_r));
    }

    let recipe = CandidateRecipe {
        id: format!("joint:clusters({})", solved_clusters.len()),
        op: RecipeOp::JointClusters {
            clusters: solved_clusters,
        },
        adjustment: joint_adjustment,
    };

    run_single_recipe(
        input,
        BlendStrategy::JointOverlap,
        recipe,
        Some(cluster_count),
        Some(overlap_pairs),
        exec,
    )
}

fn run_single_recipe<F>(
    input: &SolveInput<'_>,
    strategy: BlendStrategy,
    recipe: CandidateRecipe,
    trim_cluster_count: Option<usize>,
    trim_overlap_pairs: Option<usize>,
    exec: &mut F,
) -> StrategyRun
where
    F: FnMut(&SolveInput<'_>, &CandidateRecipe) -> AttemptExecOutcome,
{
    match exec(input, &recipe) {
        AttemptExecOutcome::Built {
            result: res,
            duration_us,
        } => {
            let (all_met, _rad_dev, _g1_deg, continuity, topo) =
                evaluate_candidate_hard_checks(input, &res);
            let replay = verify_replay(input, &recipe, &res.body, exec);
            let mut adjustment = recipe.adjustment.clone();
            if let (Some(adj), Some(rm)) = (
                adjustment.as_mut(),
                measure_blend_radii(input.stock, &res.body, &res.journal),
            ) {
                adj.applied_mm = 0.5 * (rm.min_mm + rm.max_mm);
                adj.radius_delta_mm = adj.applied_mm - adj.requested_mm;
                adj.contact_displacement_mm = adj.radius_delta_mm.abs();
                adj.face_consumed = topo.flat_consumed;
            }
            StrategyRun {
                strategy,
                built: true,
                failure_kind: None,
                failure_reason: None,
                selector_status: "resolved".to_string(),
                body: Some(res.body),
                journal: res.journal,
                winning_recipe_id: Some(recipe.id.clone()),
                attempts: vec![AttemptRecord {
                    attempt_index: 1,
                    recipe_id: recipe.id,
                    status: if all_met {
                        "met".to_string()
                    } else {
                        "mismatch".to_string()
                    },
                    duration_us,
                    exit_code: Some(0),
                    reason: if all_met {
                        None
                    } else {
                        Some("candidate failed one or more hard checks".to_string())
                    },
                }],
                budget_exhausted: false,
                permitted_adjustment: adjustment,
                replay: Some(replay),
                continuity,
                topology_events: Some(topo),
                trim_cluster_count,
                trim_overlap_pairs,
            }
        }
        AttemptExecOutcome::Failed {
            kind,
            reason,
            duration_us,
            exit_code,
        } => StrategyRun::failed(
            strategy,
            "resolved",
            kind.clone(),
            reason.clone(),
            vec![AttemptRecord {
                attempt_index: 1,
                recipe_id: recipe.id,
                status: kind,
                duration_us,
                exit_code,
                reason: Some(reason),
            }],
            false,
            trim_cluster_count,
            trim_overlap_pairs,
        ),
        AttemptExecOutcome::TimedOut {
            duration_us,
            reason,
        } => StrategyRun::failed(
            strategy,
            "resolved",
            "timeout".to_string(),
            reason.clone(),
            vec![AttemptRecord {
                attempt_index: 1,
                recipe_id: recipe.id,
                status: "timeout".to_string(),
                duration_us,
                exit_code: None,
                reason: Some(reason),
            }],
            true,
            trim_cluster_count,
            trim_overlap_pairs,
        ),
        AttemptExecOutcome::Crashed {
            duration_us,
            exit_code,
            reason,
        } => StrategyRun::failed(
            strategy,
            "resolved",
            "crash".to_string(),
            reason.clone(),
            vec![AttemptRecord {
                attempt_index: 1,
                recipe_id: recipe.id,
                status: "crash".to_string(),
                duration_us,
                exit_code,
                reason: Some(reason),
            }],
            false,
            trim_cluster_count,
            trim_overlap_pairs,
        ),
    }
}
