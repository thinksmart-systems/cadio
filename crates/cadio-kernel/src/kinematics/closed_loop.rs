//! Deterministic closed-loop kinematic assembly solver.
//!
//! Extends [`cadio_model::mate::solve_mate_tree`] with closed-loop kinematic resolution for planar
//! and 3D rigid-body mechanisms including:
//! - Slider-crank (R-R-P) loops
//! - Articulated radial engine master-rod + link-rod loops
//! - Four-bar (R-R-R) linkages
//! - Rigid / fastened chains and driven revolute/slider joints attached to any solved body
//!
//! Branch selection is anchored deterministically to `base_placements`, so sweeping a driven
//! joint across `0..360` degrees never flips assembly configuration. Every mate constraint is
//! verified after solving so over-constrained or geometrically impossible configurations return
//! a clean [`MateError`].

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::OccurrencePlacement;
use cadio_model::Vector3;
use cadio_model::mate::{
    AssemblyMate, MateDofKind, MateError, MateKind, SolvedMateInfo, SolvedMateTree, TopologyAnchor,
    anchor_world_frame, solve_mate_tree,
};

const POS_TOL: f64 = 1e-4;
const AXIS_DOT_TOL: f64 = 1e-4;
const ANGLE_TOL_DEG: f64 = 1e-3;
const ZERO_LEN: f64 = 1e-9;

/// Solve a general assembly mate graph including both open chains and closed kinematic loops.
///
/// - For acyclic directed forests (no cycles, no multi-parent children, and no explicit
///   `grounded` overrides), delegates directly to [`solve_mate_tree`] so all existing
///   open-chain behavior is preserved identically.
/// - For graphs containing closed kinematic loops or multi-parent bodies, decomposes the
///   mechanism iteratively into exact analytical rigid propagations, R-R-P slider-crank /
///   articulated link-rod dyads, R-R-R four-bar dyads, and two-pin rod closures, using
///   `base_placements` for deterministic branch selection.
/// - Verifies every mate constraint after solving and refuses over-constrained, unsolvable,
///   or non-finite configurations with [`MateError`].
pub fn solve_kinematic_assembly(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    grounded: &[String],
) -> Result<SolvedMateTree, MateError> {
    validate_kinematic_inputs(base_placements, mates, grounded)?;

    if mates.iter().any(|m| m.kind.is_coupled()) {
        return super::coupled_solver::solve_coupled_assembly_tree(
            base_placements,
            mates,
            grounded,
            super::coupled_solver::CoupledSolveOptions::default(),
        );
    }

    if grounded.is_empty() && is_directed_forest(base_placements, mates) {
        return solve_mate_tree(base_placements, mates);
    }

    let base_tfs: BTreeMap<String, RigidTransform> = base_placements
        .iter()
        .map(|(id, p)| (id.clone(), RigidTransform::from_placement(*p)))
        .collect();

    let roots = determine_grounded_roots(base_placements, mates, grounded);
    let mut solved: BTreeMap<String, RigidTransform> = BTreeMap::new();
    for root in &roots {
        if let Some(&tf) = base_tfs.get(root) {
            solved.insert(root.clone(), tf);
        }
    }

    let mut adj: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, mate) in mates.iter().enumerate() {
        adj.entry(mate.parent.entity.clone()).or_default().push(idx);
        adj.entry(mate.child.entity.clone()).or_default().push(idx);
    }

    // Main iterative decomposition loop.
    loop {
        // 1. Propagate all fully-determining edges (Fastened, driven Revolute, driven Slider).
        let mut progressed = false;
        while propagate_rigid_and_driven(&mut solved, mates, &adj)? {
            progressed = true;
        }

        // 2. Solve any rod body connected by two FreeRevolute mates to already-solved bodies.
        if solve_two_pin_rod(&base_tfs, &mut solved, mates, &adj)? {
            continue;
        }

        // 3. Solve R-R-P dyads (slider-crank / articulated radial link-rod).
        if solve_rrp_dyad(&base_tfs, &mut solved, mates, &adj)? {
            continue;
        }

        // 4. Solve R-R-R dyads (four-bar / two-rod triangle).
        if solve_rrr_dyad(&base_tfs, &mut solved, mates, &adj)? {
            continue;
        }

        // 5. Handle remaining open-chain / underconstrained single-edge bodies (e.g. partial
        //    replay before a loop is closed, or non-rigid open-chain mates like Coincident).
        if propagate_open_single_edge(base_placements, &mut solved, mates, &adj)? {
            continue;
        }

        if !progressed {
            break;
        }
    }

    // Any completely isolated (unmated) occurrence keeps its base placement.
    for (id, &tf) in &base_tfs {
        solved.entry(id.clone()).or_insert(tf);
    }

    // Check if any mated body remained unsolved.
    for mate in mates {
        if !solved.contains_key(&mate.parent.entity) || !solved.contains_key(&mate.child.entity) {
            if let Ok(coupled) = super::coupled_solver::solve_coupled_assembly_tree(
                base_placements,
                mates,
                grounded,
                super::coupled_solver::CoupledSolveOptions::default(),
            ) {
                return Ok(coupled);
            }
            return Err(MateError::Unsolvable {
                reason: format!(
                    "could not resolve kinematic loop containing mate `{}` (`{}` <-> `{}`)",
                    mate.id, mate.parent.entity, mate.child.entity
                ),
            });
        }
    }

    // Verify EVERY mate constraint against the solved transforms and build SolvedMateInfo.
    let mut solved_mates = Vec::with_capacity(mates.len());
    for mate in mates {
        let p_tf = solved[&mate.parent.entity];
        let c_tf = solved[&mate.child.entity];
        let dof = match verify_and_describe_mate(mate, p_tf, c_tf) {
            Ok(dof) => dof,
            Err(err) => {
                if let Ok(coupled) = super::coupled_solver::solve_coupled_assembly_tree(
                    base_placements,
                    mates,
                    grounded,
                    super::coupled_solver::CoupledSolveOptions::default(),
                ) {
                    return Ok(coupled);
                }
                return Err(err);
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

    let placements: BTreeMap<String, OccurrencePlacement> = solved
        .into_iter()
        .map(|(id, tf)| (id, tf.to_placement()))
        .collect();

    Ok(SolvedMateTree {
        placements,
        mates: solved_mates,
        roots,
    })
}

fn validate_kinematic_inputs(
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

fn is_directed_forest(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
) -> bool {
    let mut parent_of: BTreeMap<&str, &str> = BTreeMap::new();
    for mate in mates {
        if parent_of
            .insert(mate.child.entity.as_str(), mate.parent.entity.as_str())
            .is_some()
        {
            return false;
        }
    }
    // Every node has in-degree <= 1; verify no directed cycle exists by walking parent pointers.
    for start in base_placements.keys().map(String::as_str) {
        let mut seen = BTreeSet::new();
        let mut cur = start;
        while let Some(&parent) = parent_of.get(cur) {
            if !seen.insert(cur) {
                return false;
            }
            cur = parent;
        }
    }
    true
}

fn determine_grounded_roots(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
    grounded: &[String],
) -> Vec<String> {
    if !grounded.is_empty() {
        let mut set: BTreeSet<String> = grounded.iter().cloned().collect();
        // Also keep any completely unmated occurrence as a root.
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

    // Ensure every connected component without a natural root (e.g. a pure directed cycle)
    // gets a deterministic grounded seed even when unrelated isolated occurrences exist.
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

fn is_fully_determining(kind: &MateKind) -> bool {
    matches!(
        kind,
        MateKind::Fastened { .. } | MateKind::Revolute { .. } | MateKind::Slider { .. }
    )
}

fn relative_transform_for_determined(kind: &MateKind) -> Option<RigidTransform> {
    match *kind {
        MateKind::Fastened { offset, angles } => Some(RigidTransform {
            rot: rotation_matrix(angles[0], angles[1], angles[2]),
            trans: offset,
        }),
        MateKind::Revolute { angle } => Some(RigidTransform {
            rot: rotation_matrix(angle, 0.0, 0.0),
            trans: [0.0, 0.0, 0.0],
        }),
        MateKind::Slider { offset } => Some(RigidTransform {
            rot: IDENTITY_ROT,
            trans: [0.0, 0.0, offset],
        }),
        _ => None,
    }
}

fn propagate_rigid_and_driven(
    solved: &mut BTreeMap<String, RigidTransform>,
    mates: &[AssemblyMate],
    adj: &BTreeMap<String, Vec<usize>>,
) -> Result<bool, MateError> {
    let mut changed = false;
    let solved_keys: Vec<String> = solved.keys().cloned().collect();
    for body_id in solved_keys {
        let Some(edges) = adj.get(&body_id) else {
            continue;
        };
        let body_tf = solved[&body_id];
        for &idx in edges {
            let mate = &mates[idx];
            if !is_fully_determining(&mate.kind) {
                continue;
            }
            let Some(rel) = relative_transform_for_determined(&mate.kind) else {
                continue;
            };
            let (other_id, other_tf) = if mate.parent.entity == body_id {
                if solved.contains_key(&mate.child.entity) {
                    continue;
                }
                let p_local = mate.parent.local_frame()?;
                let c_local = mate.child.local_frame()?;
                let tf = body_tf
                    .compose(p_local)
                    .compose(rel)
                    .compose(c_local.inverse());
                (mate.child.entity.clone(), tf)
            } else {
                if solved.contains_key(&mate.parent.entity) {
                    continue;
                }
                let p_local = mate.parent.local_frame()?;
                let c_local = mate.child.local_frame()?;
                let tf = body_tf
                    .compose(c_local)
                    .compose(rel.inverse())
                    .compose(p_local.inverse());
                (mate.parent.entity.clone(), tf)
            };
            solved.insert(other_id, other_tf);
            changed = true;
        }
    }
    Ok(changed)
}

/// Helper: given a mate incident to `entity`, return `(entity_anchor, other_anchor, other_entity)`.
fn incident_anchors<'a>(
    mate: &'a AssemblyMate,
    entity: &str,
) -> (&'a TopologyAnchor, &'a TopologyAnchor, &'a str) {
    if mate.parent.entity == entity {
        (&mate.parent, &mate.child, mate.child.entity.as_str())
    } else {
        (&mate.child, &mate.parent, mate.parent.entity.as_str())
    }
}

/// Solve an unsolved body connected via two (or more) `FreeRevolute` mates to already-solved
/// bodies (exact two-pin rigid closure, or coaxial two-bearing shaft retaining reference spin).
fn solve_two_pin_rod(
    base_tfs: &BTreeMap<String, RigidTransform>,
    solved: &mut BTreeMap<String, RigidTransform>,
    mates: &[AssemblyMate],
    adj: &BTreeMap<String, Vec<usize>>,
) -> Result<bool, MateError> {
    for (rod_id, edges) in adj {
        if solved.contains_key(rod_id) {
            continue;
        }
        let mut solved_pins = Vec::new();
        for &idx in edges {
            let mate = &mates[idx];
            if !matches!(mate.kind, MateKind::FreeRevolute) {
                continue;
            }
            let (rod_anchor, other_anchor, other_id) = incident_anchors(mate, rod_id);
            if let Some(&other_tf) = solved.get(other_id) {
                solved_pins.push((idx, rod_anchor, other_anchor, other_id, other_tf));
            }
        }
        if solved_pins.len() < 2 {
            continue;
        }
        let (_, rod_a1, other_a1, other_id1, other_tf1) = solved_pins[0];
        let (_, rod_a2, other_a2, _, other_tf2) = solved_pins[1];

        let frame_a = other_tf1.compose(other_a1.local_frame()?);
        let frame_b = other_tf2.compose(other_a2.local_frame()?);
        let pin_a = vec3(frame_a.trans);
        let pin_b = vec3(frame_b.trans);
        let axis_n = col(&frame_a.rot, 2);

        let r_a1 = rod_a1.local_frame()?;
        let r_a2 = rod_a2.local_frame()?;

        // `FreeRevolute` permits both parallel and antiparallel pin normals. Prefer the alignment
        // matching `base_tfs`, and try the opposite orientation if axial/radial closure requires it.
        let candidates = preferred_revolute_alignments(
            frame_a,
            base_tfs[other_id1],
            other_a1.local_frame()?,
            base_tfs[rod_id],
            r_a1,
        );

        let target = pin_b - pin_a;
        let target_par = target.dot(axis_n);
        let target_perp = target - axis_n * target_par;
        let target_len = target_perp.length();

        let mut last_err: Option<MateError> = None;
        for frame_a_cand in candidates {
            let axis_cand = col(&frame_a_cand.rot, 2);
            let rod_tf_0 = frame_a_cand.compose(r_a1.inverse());
            let p2_0 = vec3(rod_tf_0.compose(r_a2).trans);

            let d0 = p2_0 - pin_a;
            let d0_par = d0.dot(axis_n);
            let d0_perp = d0 - axis_n * d0_par;
            let rod_len = d0_perp.length();

            if (target_par - d0_par).abs() > POS_TOL {
                last_err = Some(MateError::Unsolvable {
                    reason: format!(
                        "rod `{rod_id}` pin axial offset mismatch ({:.6} vs {:.6})",
                        target_par, d0_par
                    ),
                });
                continue;
            }
            if (target_len - rod_len).abs() > POS_TOL {
                last_err = Some(MateError::Unsolvable {
                    reason: format!(
                        "rod `{rod_id}` pin distance mismatch: target {target_len:.6}, rod length {rod_len:.6}"
                    ),
                });
                continue;
            }

            let theta_deg = if rod_len <= ZERO_LEN {
                // Coaxial two-bearing configuration: both pins lie on `axis_n` with matching axial
                // separation, leaving one rotational DOF. Retain the reference spin from `base_tfs`.
                let base_r_a1 = base_tfs[rod_id].compose(r_a1);
                let base_u = col(&base_r_a1.rot, 0);
                let base_u_perp = base_u - axis_cand * base_u.dot(axis_cand);
                if base_u_perp.length() > ZERO_LEN {
                    let frame_u = col(&frame_a_cand.rot, 0);
                    let frame_v = col(&frame_a_cand.rot, 1);
                    base_u_perp
                        .dot(frame_v)
                        .atan2(base_u_perp.dot(frame_u))
                        .to_degrees()
                } else {
                    0.0
                }
            } else {
                let sin_term = axis_cand.dot(d0_perp.cross(target_perp));
                let cos_term = d0_perp.dot(target_perp);
                sin_term.atan2(cos_term).to_degrees()
            };
            let rod_tf = frame_a_cand
                .compose(RigidTransform {
                    rot: rotation_matrix(theta_deg, 0.0, 0.0),
                    trans: [0.0, 0.0, 0.0],
                })
                .compose(r_a1.inverse());
            solved.insert(rod_id.clone(), rod_tf);
            return Ok(true);
        }
        if let Some(err) = last_err {
            return Err(err);
        }
    }
    Ok(false)
}

/// Solve an R-R-P dyad:
/// - Unsolved rod `R` connected via `FreeRevolute` `e1` to solved `S1`
/// - Unsolved piston `P` connected via `FreeSlider` `e3` to solved `S2`
/// - `R` and `P` connected via `FreeRevolute` `e2`
fn solve_rrp_dyad(
    base_tfs: &BTreeMap<String, RigidTransform>,
    solved: &mut BTreeMap<String, RigidTransform>,
    mates: &[AssemblyMate],
    adj: &BTreeMap<String, Vec<usize>>,
) -> Result<bool, MateError> {
    for (rod_id, rod_edges) in adj {
        if solved.contains_key(rod_id) {
            continue;
        }
        // Find a FreeRevolute from `rod_id` to an already-solved body `S1`.
        let mut solved_rev = None;
        for &idx in rod_edges {
            let mate = &mates[idx];
            if !matches!(mate.kind, MateKind::FreeRevolute) {
                continue;
            }
            let (rod_a, other_a, other_id) = incident_anchors(mate, rod_id);
            if let Some(&s1_tf) = solved.get(other_id) {
                solved_rev = Some((idx, rod_a, other_a, other_id, s1_tf));
                break;
            }
        }
        let Some((e1_idx, rod_a1, s1_a1, s1_id, s1_tf)) = solved_rev else {
            continue;
        };

        // Find a second FreeRevolute from `rod_id` to an unsolved piston `P` that has a
        // FreeSlider to an already-solved body `S2`.
        for &e2_idx in rod_edges {
            if e2_idx == e1_idx {
                continue;
            }
            let e2 = &mates[e2_idx];
            if !matches!(e2.kind, MateKind::FreeRevolute) {
                continue;
            }
            let (rod_a2, pis_a2, piston_id) = incident_anchors(e2, rod_id);
            if solved.contains_key(piston_id) {
                continue;
            }
            let Some(piston_edges) = adj.get(piston_id) else {
                continue;
            };
            let mut slider_match = None;
            for &e3_idx in piston_edges {
                let e3 = &mates[e3_idx];
                if !matches!(e3.kind, MateKind::FreeSlider) {
                    continue;
                }
                let (pis_a3, s2_a3, s2_id) = incident_anchors(e3, piston_id);
                if let Some(&s2_tf) = solved.get(s2_id) {
                    slider_match = Some((pis_a3, s2_a3, s2_id, s2_tf));
                    break;
                }
            }
            let Some((pis_a3, s2_a3, s2_id, s2_tf)) = slider_match else {
                continue;
            };

            // Solved pin A frame in world space.
            let s1_local = s1_a1.local_frame()?;
            let frame_a = s1_tf.compose(s1_local);
            let pin_a = vec3(frame_a.trans);
            let axis_n = col(&frame_a.rot, 2);

            let r_a1 = rod_a1.local_frame()?;
            let r_a2 = rod_a2.local_frame()?;

            // Piston slider geometry in world space.
            let frame_s = s2_tf.compose(s2_a3.local_frame()?);
            let slider_axis = col(&frame_s.rot, 2);
            let p_a3 = pis_a3.local_frame()?;
            let p_a2 = pis_a2.local_frame()?;
            let piston_tf_0 = frame_s.compose(p_a3.inverse());
            let b0 = vec3(piston_tf_0.compose(p_a2).trans);

            let w0 = b0 - pin_a;
            let w0_par = w0.dot(axis_n);
            let a_par = slider_axis.dot(axis_n);
            let w0_perp = w0 - axis_n * w0_par;
            let a_perp = slider_axis - axis_n * a_par;

            // `FreeRevolute` permits both parallel and antiparallel pin normals. Prefer the
            // reference alignment from `base_tfs` and try the opposite orientation if needed.
            let candidates = preferred_revolute_alignments(
                frame_a,
                base_tfs[s1_id],
                s1_local,
                base_tfs[rod_id],
                r_a1,
            );
            let mut last_err: Option<MateError> = None;
            for frame_a_cand in candidates {
                let axis_cand = col(&frame_a_cand.rot, 2);
                let rod_tf_0 = frame_a_cand.compose(r_a1.inverse());
                let p2_0 = vec3(rod_tf_0.compose(r_a2).trans);
                let d0 = p2_0 - pin_a;
                let d0_par = d0.dot(axis_n);
                let d0_perp = d0 - axis_n * d0_par;
                let rod_len = d0_perp.length();
                if rod_len <= ZERO_LEN {
                    last_err = Some(MateError::Unsolvable {
                        reason: format!("rod `{rod_id}` has zero length perpendicular to pin axis"),
                    });
                    continue;
                }

                let s = if a_par.abs() <= 1e-6 {
                    if (w0_par - d0_par).abs() > POS_TOL {
                        last_err = Some(MateError::Unsolvable {
                            reason: format!(
                                "R-R-P loop (`{rod_id}` / `{piston_id}`) axial plane mismatch ({:.6} vs {:.6})",
                                w0_par, d0_par
                            ),
                        });
                        continue;
                    }
                    let qa = a_perp.dot(a_perp);
                    if qa <= ZERO_LEN {
                        return Err(MateError::Unsolvable {
                            reason: format!(
                                "R-R-P loop (`{rod_id}` / `{piston_id}`) slider axis is parallel to revolute axis"
                            ),
                        });
                    }
                    let qb = w0_perp.dot(a_perp);
                    let qc = w0_perp.dot(w0_perp) - rod_len * rod_len;
                    let disc = qb * qb - qa * qc;
                    if disc < -1e-6 * rod_len * rod_len {
                        last_err = Some(MateError::Unsolvable {
                            reason: format!(
                                "rod `{rod_id}` (length {rod_len:.4}) cannot reach slider axis of `{piston_id}`"
                            ),
                        });
                        continue;
                    }
                    let sqrt_disc = disc.max(0.0).sqrt();
                    let s_plus = (-qb + sqrt_disc) / qa;
                    let s_minus = (-qb - sqrt_disc) / qa;

                    // Deterministic, translation-invariant branch selection from `base_placements`:
                    // - Compute the reference pin vector `base_b - base_a` along the base slider
                    //   axis (`base_proj`).
                    // - Default to `s_plus` (outward) only when the reference pin geometry is
                    //   genuinely ambiguous (`base_proj == 0`) or when the piston has zero initial
                    //   offset from the slider anchor AND is not already in a closed reference pose.
                    // - Otherwise preserve continuity with the reference pose (`base_proj >= 0`).
                    let base_frame_s = base_tfs[s2_id].compose(s2_a3.local_frame()?);
                    let base_slider_axis = col(&base_frame_s.rot, 2);
                    let base_frame_a = base_tfs[s1_id].compose(s1_local);
                    let base_axis_n = col(&base_frame_a.rot, 2);
                    let base_a = vec3(base_frame_a.trans);
                    let base_b = vec3(base_tfs[piston_id].compose(p_a2).trans);
                    let base_ab = base_b - base_a;
                    let base_ab_perp = base_ab - base_axis_n * base_ab.dot(base_axis_n);
                    let base_a_perp =
                        base_slider_axis - base_axis_n * base_slider_axis.dot(base_axis_n);
                    let base_proj = base_ab.dot(base_a_perp);
                    let piston_slide_proj = (vec3(base_tfs[piston_id].trans)
                        - vec3(base_frame_s.trans))
                    .dot(base_slider_axis);
                    let base_matches_rod_len = (base_ab_perp.length() - rod_len).abs() <= POS_TOL;
                    if base_proj >= -ZERO_LEN
                        || (piston_slide_proj.abs() <= ZERO_LEN && !base_matches_rod_len)
                    {
                        s_plus
                    } else {
                        s_minus
                    }
                } else {
                    // Non-orthogonal 3D slider: axial offset determines `s` uniquely.
                    let s_val = (d0_par - w0_par) / a_par;
                    let perp_dist = (w0_perp + a_perp * s_val).length();
                    if (perp_dist - rod_len).abs() > POS_TOL {
                        last_err = Some(MateError::Unsolvable {
                            reason: format!(
                                "3D R-R-P loop (`{rod_id}` / `{piston_id}`) distance mismatch ({perp_dist:.6} vs {rod_len:.6})"
                            ),
                        });
                        continue;
                    }
                    s_val
                };

                // Final piston transform.
                let piston_tf = RigidTransform {
                    rot: piston_tf_0.rot,
                    trans: [
                        piston_tf_0.trans[0] + slider_axis.x * s,
                        piston_tf_0.trans[1] + slider_axis.y * s,
                        piston_tf_0.trans[2] + slider_axis.z * s,
                    ],
                };

                // Final rod transform: rotate around `axis_cand` to align `p2_0` with `b_solved`.
                let b_solved = b0 + slider_axis * s;
                let target = b_solved - pin_a;
                let target_perp = target - axis_n * target.dot(axis_n);
                let sin_term = axis_cand.dot(d0_perp.cross(target_perp));
                let cos_term = d0_perp.dot(target_perp);
                let theta_deg = sin_term.atan2(cos_term).to_degrees();
                let rod_tf = frame_a_cand
                    .compose(RigidTransform {
                        rot: rotation_matrix(theta_deg, 0.0, 0.0),
                        trans: [0.0, 0.0, 0.0],
                    })
                    .compose(r_a1.inverse());

                solved.insert(piston_id.to_owned(), piston_tf);
                solved.insert(rod_id.clone(), rod_tf);
                return Ok(true);
            }
            if let Some(err) = last_err {
                return Err(err);
            }
        }
    }
    Ok(false)
}

/// Solve an R-R-R dyad (four-bar linkage / two-rod triangle):
/// - Unsolved rod `R1` connected via `FreeRevolute` `e1` to solved `S1`
/// - Unsolved rod `R2` connected via `FreeRevolute` `e3` to solved `S2`
/// - `R1` and `R2` connected via `FreeRevolute` `e2`
fn solve_rrr_dyad(
    base_tfs: &BTreeMap<String, RigidTransform>,
    solved: &mut BTreeMap<String, RigidTransform>,
    mates: &[AssemblyMate],
    adj: &BTreeMap<String, Vec<usize>>,
) -> Result<bool, MateError> {
    for (r1_id, r1_edges) in adj {
        if solved.contains_key(r1_id) {
            continue;
        }
        let mut s1_pin = None;
        for &idx in r1_edges {
            let mate = &mates[idx];
            if !matches!(mate.kind, MateKind::FreeRevolute) {
                continue;
            }
            let (r1_a, s1_a, s1_id) = incident_anchors(mate, r1_id);
            if let Some(&s1_tf) = solved.get(s1_id) {
                s1_pin = Some((idx, r1_a, s1_a, s1_id, s1_tf));
                break;
            }
        }
        let Some((e1_idx, r1_a1, s1_a1, s1_id, s1_tf)) = s1_pin else {
            continue;
        };

        for &e2_idx in r1_edges {
            if e2_idx == e1_idx {
                continue;
            }
            let e2 = &mates[e2_idx];
            if !matches!(e2.kind, MateKind::FreeRevolute) {
                continue;
            }
            let (r1_a2, r2_a2, r2_id) = incident_anchors(e2, r1_id);
            if solved.contains_key(r2_id) {
                continue;
            }
            let Some(r2_edges) = adj.get(r2_id) else {
                continue;
            };
            let mut s2_pin = None;
            for &e3_idx in r2_edges {
                if e3_idx == e2_idx {
                    continue;
                }
                let e3 = &mates[e3_idx];
                if !matches!(e3.kind, MateKind::FreeRevolute) {
                    continue;
                }
                let (r2_a3, s2_a3, s2_id) = incident_anchors(e3, r2_id);
                if let Some(&s2_tf) = solved.get(s2_id) {
                    s2_pin = Some((r2_a3, s2_a3, s2_id, s2_tf));
                    break;
                }
            }
            let Some((r2_a3, s2_a3, s2_id, s2_tf)) = s2_pin else {
                continue;
            };

            let s1_local = s1_a1.local_frame()?;
            let s2_local = s2_a3.local_frame()?;
            let frame_a = s1_tf.compose(s1_local);
            let frame_c = s2_tf.compose(s2_local);
            let pin_a = vec3(frame_a.trans);
            let pin_c = vec3(frame_c.trans);
            let axis_n = col(&frame_a.rot, 2);

            let r1_f1 = r1_a1.local_frame()?;
            let r1_f2 = r1_a2.local_frame()?;
            let r2_f3 = r2_a3.local_frame()?;
            let r2_f2 = r2_a2.local_frame()?;

            let a_candidates = preferred_revolute_alignments(
                frame_a,
                base_tfs[s1_id],
                s1_local,
                base_tfs[r1_id],
                r1_f1,
            );
            let c_candidates = preferred_revolute_alignments(
                frame_c,
                base_tfs[s2_id],
                s2_local,
                base_tfs[r2_id],
                r2_f3,
            );

            // Pick the first alignment pair whose axial planes meet at pin B (preferring base pose).
            let mut chosen = (a_candidates[0], c_candidates[0]);
            'pair: for &fa in &a_candidates {
                let d1 = vec3(fa.compose(r1_f1.inverse()).compose(r1_f2).trans) - pin_a;
                let z1 = pin_a.dot(axis_n) + d1.dot(axis_n);
                for &fc in &c_candidates {
                    let d2 = vec3(fc.compose(r2_f3.inverse()).compose(r2_f2).trans) - pin_c;
                    let z2 = pin_c.dot(axis_n) + d2.dot(axis_n);
                    if (z1 - z2).abs() <= POS_TOL {
                        chosen = (fa, fc);
                        break 'pair;
                    }
                }
            }
            let (frame_a_use, frame_c_use) = chosen;
            let axis_a_use = col(&frame_a_use.rot, 2);
            let axis_c_use = col(&frame_c_use.rot, 2);

            let d1_0 = vec3(frame_a_use.compose(r1_f1.inverse()).compose(r1_f2).trans) - pin_a;
            let d1_par = d1_0.dot(axis_n);
            let d1_perp = d1_0 - axis_n * d1_par;
            let len1 = d1_perp.length();

            let d2_0 = vec3(frame_c_use.compose(r2_f3.inverse()).compose(r2_f2).trans) - pin_c;
            let d2_par = d2_0.dot(axis_n);
            let d2_perp = d2_0 - axis_n * d2_par;
            let len2 = d2_perp.length();

            if len1 <= ZERO_LEN || len2 <= ZERO_LEN {
                return Err(MateError::Unsolvable {
                    reason: format!("R-R-R dyad (`{r1_id}` / `{r2_id}`) has zero link length"),
                });
            }

            let ac = pin_c - pin_a;
            let ac_perp = ac - axis_n * ac.dot(axis_n);
            let dist = ac_perp.length();
            let base_frame_a = base_tfs[s1_id].compose(s1_local);
            let target1_perp = if dist <= ZERO_LEN {
                if (len1 - len2).abs() > POS_TOL {
                    return Err(MateError::Unsolvable {
                        reason: format!(
                            "R-R-R dyad (`{r1_id}` / `{r2_id}`) has coincident base pins with unequal link lengths ({len1:.4} vs {len2:.4})"
                        ),
                    });
                }
                // Coincident equal-radius circles: retain the reference orientation from
                // `base_tfs` mapped into `frame_a` so carrier rotations stay continuous.
                let base_b_local = vec3(
                    base_frame_a
                        .inverse()
                        .compose(base_tfs[r1_id])
                        .compose(r1_f2)
                        .trans,
                );
                let local_xy = Vector3::new(base_b_local.x, base_b_local.y, 0.0);
                let ref_dir = if local_xy.length() > ZERO_LEN {
                    let u = local_xy * (1.0 / local_xy.length());
                    col(&frame_a.rot, 0) * u.x + col(&frame_a.rot, 1) * u.y
                } else {
                    d1_perp * (1.0 / len1)
                };
                ref_dir * len1
            } else {
                if dist > len1 + len2 + POS_TOL || dist < (len1 - len2).abs() - POS_TOL {
                    return Err(MateError::Unsolvable {
                        reason: format!(
                            "R-R-R dyad (`{r1_id}` / `{r2_id}`) cannot close: base distance {dist:.4}, links {len1:.4} & {len2:.4}"
                        ),
                    });
                }

                let ex = ac_perp * (1.0 / dist);
                let ey = axis_n.cross(ex);
                let x = (len1 * len1 - len2 * len2 + dist * dist) / (2.0 * dist);
                let h_sq = (len1 * len1 - x * x).max(0.0);
                let h = h_sq.sqrt();

                // Deterministic branch selection from `base_placements` in the base reference frame.
                let base_axis_n = col(&base_frame_a.rot, 2);
                let base_a = vec3(base_frame_a.trans);
                let base_c = vec3(base_tfs[s2_id].compose(s2_local).trans);
                let base_b = vec3(base_tfs[r1_id].compose(r1_f2).trans);
                let base_sign = base_axis_n.dot((base_c - base_a).cross(base_b - base_a));
                let sign = if base_sign >= 0.0 { 1.0 } else { -1.0 };

                ex * x + ey * (sign * h)
            };
            let pin_b_plane = pin_a + axis_n * d1_par + target1_perp;
            let target2_perp = (pin_b_plane - pin_c) - axis_n * (pin_b_plane - pin_c).dot(axis_n);

            let theta1 = axis_a_use
                .dot(d1_perp.cross(target1_perp))
                .atan2(d1_perp.dot(target1_perp))
                .to_degrees();
            let theta2 = axis_c_use
                .dot(d2_perp.cross(target2_perp))
                .atan2(d2_perp.dot(target2_perp))
                .to_degrees();

            let r1_tf = frame_a_use
                .compose(RigidTransform {
                    rot: rotation_matrix(theta1, 0.0, 0.0),
                    trans: [0.0, 0.0, 0.0],
                })
                .compose(r1_f1.inverse());
            let r2_tf = frame_c_use
                .compose(RigidTransform {
                    rot: rotation_matrix(theta2, 0.0, 0.0),
                    trans: [0.0, 0.0, 0.0],
                })
                .compose(r2_f3.inverse());

            solved.insert(r1_id.clone(), r1_tf);
            solved.insert(r2_id.to_owned(), r2_tf);
            return Ok(true);
        }
    }
    Ok(false)
}

/// Propagate any remaining unsolved body that has only one incident mate (an open branch
/// attached to the solved mechanism, or a partially constructed loop during incremental replay).
fn propagate_open_single_edge(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    solved: &mut BTreeMap<String, RigidTransform>,
    mates: &[AssemblyMate],
    adj: &BTreeMap<String, Vec<usize>>,
) -> Result<bool, MateError> {
    for (body_id, edges) in adj {
        if solved.contains_key(body_id) {
            continue;
        }
        for &idx in edges {
            let mate = &mates[idx];
            if mate.child.entity == *body_id
                && let Some(&parent_tf) = solved.get(&mate.parent.entity)
            {
                let parent_placement = parent_tf.to_placement();
                let child_base = base_placements[body_id];
                let mut pair = BTreeMap::new();
                pair.insert(mate.parent.entity.clone(), parent_placement);
                pair.insert(body_id.clone(), child_base);
                let tree = solve_mate_tree(&pair, std::slice::from_ref(mate))?;
                let child_placement = tree.placements[body_id];
                solved.insert(
                    body_id.clone(),
                    RigidTransform::from_placement(child_placement),
                );
                return Ok(true);
            }
            if mate.parent.entity == *body_id
                && let Some(&child_tf) = solved.get(&mate.child.entity)
            {
                let child_placement = child_tf.to_placement();
                let parent_base = base_placements[body_id];
                let reversed_kind = match mate.kind.clone() {
                    MateKind::Distance { value } => MateKind::Distance { value: -value },
                    other => other,
                };
                let reversed = AssemblyMate {
                    id: mate.id.clone(),
                    parent: mate.child.clone(),
                    child: mate.parent.clone(),
                    kind: reversed_kind,
                };
                let mut pair = BTreeMap::new();
                pair.insert(mate.child.entity.clone(), child_placement);
                pair.insert(body_id.clone(), parent_base);
                let tree = solve_mate_tree(&pair, &[reversed])?;
                let parent_placement = tree.placements[body_id];
                solved.insert(
                    body_id.clone(),
                    RigidTransform::from_placement(parent_placement),
                );
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn verify_and_describe_mate(
    mate: &AssemblyMate,
    parent_tf: RigidTransform,
    child_tf: RigidTransform,
) -> Result<MateDofKind, MateError> {
    let p_world = parent_tf.compose(mate.parent.local_frame()?);
    let c_world = child_tf.compose(mate.child.local_frame()?);

    let p_orig = vec3(p_world.trans);
    let c_orig = vec3(c_world.trans);
    let p_u = col(&p_world.rot, 0);
    let p_v = col(&p_world.rot, 1);
    let p_n = col(&p_world.rot, 2);
    let c_u = col(&c_world.rot, 0);
    let c_n = col(&c_world.rot, 2);

    match mate.kind {
        MateKind::Fastened { offset, angles } => {
            let rel = RigidTransform {
                rot: rotation_matrix(angles[0], angles[1], angles[2]),
                trans: offset,
            };
            let expected = p_world.compose(rel);
            let pos_err = (vec3(expected.trans) - c_orig).length();
            let n_err = 1.0 - col(&expected.rot, 2).dot(c_n);
            let u_err = 1.0 - col(&expected.rot, 0).dot(c_u);
            if pos_err > POS_TOL || n_err > AXIS_DOT_TOL || u_err > AXIS_DOT_TOL {
                return Err(MateError::OverConstrained {
                    reason: format!(
                        "fastened mate `{}` violated (pos_err={pos_err:.5}, axis_err={:.5})",
                        mate.id,
                        n_err.max(u_err)
                    ),
                });
            }
            Ok(MateDofKind::Fixed)
        }
        MateKind::Revolute { angle } => {
            let pos_err = (c_orig - p_orig).length();
            let n_err = 1.0 - p_n.dot(c_n);
            let solved_angle = clean_zero(c_u.dot(p_v).atan2(c_u.dot(p_u)).to_degrees());
            let ang_err = angle_diff_deg(solved_angle, angle).abs();
            if pos_err > POS_TOL || n_err > AXIS_DOT_TOL || ang_err > ANGLE_TOL_DEG {
                return Err(MateError::OverConstrained {
                    reason: format!(
                        "revolute mate `{}` violated (pos_err={pos_err:.5}, n_err={n_err:.5}, ang_err={ang_err:.4}°)",
                        mate.id
                    ),
                });
            }
            Ok(MateDofKind::Revolute {
                axis_origin: p_world.trans,
                axis_dir: [p_n.x, p_n.y, p_n.z],
                angle,
            })
        }
        MateKind::FreeRevolute => {
            let pos_err = (c_orig - p_orig).length();
            let n_err = 1.0 - p_n.dot(c_n).abs();
            if pos_err > POS_TOL || n_err > AXIS_DOT_TOL {
                return Err(MateError::OverConstrained {
                    reason: format!(
                        "free_revolute mate `{}` violated (pos_err={pos_err:.5}, n_err={n_err:.5})",
                        mate.id
                    ),
                });
            }
            let solved_angle = clean_zero(c_u.dot(p_v).atan2(c_u.dot(p_u)).to_degrees());
            Ok(MateDofKind::Revolute {
                axis_origin: p_world.trans,
                axis_dir: [p_n.x, p_n.y, p_n.z],
                angle: solved_angle,
            })
        }
        MateKind::Slider { offset } => {
            let expected = p_orig + p_n * offset;
            let pos_err = (c_orig - expected).length();
            let n_err = 1.0 - p_n.dot(c_n);
            let u_err = 1.0 - p_u.dot(c_u);
            if pos_err > POS_TOL || n_err > AXIS_DOT_TOL || u_err > AXIS_DOT_TOL {
                return Err(MateError::OverConstrained {
                    reason: format!(
                        "slider mate `{}` violated (pos_err={pos_err:.5}, n_err={n_err:.5}, u_err={u_err:.5})",
                        mate.id
                    ),
                });
            }
            Ok(MateDofKind::Slider {
                axis_origin: p_world.trans,
                axis_dir: [p_n.x, p_n.y, p_n.z],
                offset,
            })
        }
        MateKind::FreeSlider => {
            let diff = c_orig - p_orig;
            let offset = clean_zero(diff.dot(p_n));
            let radial_err = (diff - p_n * offset).length();
            let n_err = 1.0 - p_n.dot(c_n);
            let u_err = 1.0 - p_u.dot(c_u);
            if radial_err > POS_TOL || n_err > AXIS_DOT_TOL || u_err > AXIS_DOT_TOL {
                return Err(MateError::OverConstrained {
                    reason: format!(
                        "free_slider mate `{}` violated (radial_err={radial_err:.5}, n_err={n_err:.5}, u_err={u_err:.5})",
                        mate.id
                    ),
                });
            }
            Ok(MateDofKind::Slider {
                axis_origin: p_world.trans,
                axis_dir: [p_n.x, p_n.y, p_n.z],
                offset,
            })
        }
        MateKind::Coincident => {
            let pos_err = (c_orig - p_orig).length();
            let n_err = 1.0 - p_n.dot(c_n);
            if pos_err > POS_TOL || n_err > AXIS_DOT_TOL {
                return Err(MateError::OverConstrained {
                    reason: format!(
                        "coincident mate `{}` violated (pos_err={pos_err:.5}, n_err={n_err:.5})",
                        mate.id
                    ),
                });
            }
            Ok(MateDofKind::Planar)
        }
        MateKind::Distance { value } => {
            let axial_err = ((c_orig - p_orig).dot(p_n) - value).abs();
            let n_err = 1.0 - p_n.dot(c_n);
            if axial_err > POS_TOL || n_err > AXIS_DOT_TOL {
                return Err(MateError::OverConstrained {
                    reason: format!(
                        "distance mate `{}` violated (axial_err={axial_err:.5}, n_err={n_err:.5})",
                        mate.id
                    ),
                });
            }
            Ok(MateDofKind::Planar)
        }
        MateKind::Concentric => {
            let diff = c_orig - p_orig;
            let radial_err = (diff - p_n * diff.dot(p_n)).length();
            let n_err = 1.0 - p_n.dot(c_n).abs();
            if radial_err > POS_TOL || n_err > AXIS_DOT_TOL {
                return Err(MateError::OverConstrained {
                    reason: format!(
                        "concentric mate `{}` violated (radial_err={radial_err:.5}, n_err={n_err:.5})",
                        mate.id
                    ),
                });
            }
            Ok(MateDofKind::Cylindrical)
        }
        MateKind::Parallel => {
            let n_err = 1.0 - p_n.dot(c_n).abs();
            if n_err > AXIS_DOT_TOL {
                return Err(MateError::OverConstrained {
                    reason: format!("parallel mate `{}` violated (n_err={n_err:.5})", mate.id),
                });
            }
            Ok(MateDofKind::ParallelOrient)
        }
        MateKind::Perpendicular => {
            let dot_err = p_n.dot(c_n).abs();
            if dot_err > AXIS_DOT_TOL {
                return Err(MateError::OverConstrained {
                    reason: format!(
                        "perpendicular mate `{}` violated (dot_err={dot_err:.5})",
                        mate.id
                    ),
                });
            }
            Ok(MateDofKind::ParallelOrient)
        }
        MateKind::Angle { degrees } => {
            let cos_target = degrees.to_radians().cos();
            let cos_err = (p_n.dot(c_n) - cos_target).abs();
            if cos_err > AXIS_DOT_TOL {
                return Err(MateError::OverConstrained {
                    reason: format!("angle mate `{}` violated (cos_err={cos_err:.5})", mate.id),
                });
            }
            Ok(MateDofKind::ParallelOrient)
        }
        MateKind::Gear { .. }
        | MateKind::RackAndPinion { .. }
        | MateKind::CamFollower { .. }
        | MateKind::LimitDistance { .. }
        | MateKind::LimitAngle { .. } => Ok(MateDofKind::Planar),
    }
}

fn vec3(a: [f64; 3]) -> Vector3 {
    Vector3::new(a[0], a[1], a[2])
}

fn angle_diff_deg(a: f64, b: f64) -> f64 {
    let mut d = (a - b) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d
}

const IDENTITY_ROT: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
const FLIP_X_180: RigidTransform = RigidTransform {
    rot: [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]],
    trans: [0.0, 0.0, 0.0],
};

/// Return the two permitted `FreeRevolute` alignments (parallel and antiparallel pin normals),
/// ordered to prefer the orientation matching `base_tfs`.
fn preferred_revolute_alignments(
    frame: RigidTransform,
    base_parent_tf: RigidTransform,
    parent_local: RigidTransform,
    base_child_tf: RigidTransform,
    child_local: RigidTransform,
) -> [RigidTransform; 2] {
    let base_parent_n = col(&base_parent_tf.compose(parent_local).rot, 2);
    let base_child_n = col(&base_child_tf.compose(child_local).rot, 2);
    if base_parent_n.dot(base_child_n) < 0.0 {
        [frame.compose(FLIP_X_180), frame]
    } else {
        [frame, frame.compose(FLIP_X_180)]
    }
}

#[derive(Clone, Copy, Debug)]
struct RigidTransform {
    rot: [[f64; 3]; 3],
    trans: [f64; 3],
}

impl RigidTransform {
    fn from_placement(placement: OccurrencePlacement) -> Self {
        Self {
            rot: rotation_matrix(placement.spin, placement.tilt, placement.roll),
            trans: [placement.x, placement.y, placement.z],
        }
    }

    fn compose(self, inner: Self) -> Self {
        let rot = mat_mul(self.rot, inner.rot);
        let moved = mat_vec(self.rot, inner.trans);
        Self {
            rot,
            trans: [
                self.trans[0] + moved[0],
                self.trans[1] + moved[1],
                self.trans[2] + moved[2],
            ],
        }
    }

    fn inverse(self) -> Self {
        let rt = transpose(self.rot);
        let rotated_t = mat_vec(rt, self.trans);
        Self {
            rot: rt,
            trans: [-rotated_t[0], -rotated_t[1], -rotated_t[2]],
        }
    }

    fn to_placement(self) -> OccurrencePlacement {
        let (spin, tilt, roll) = OccurrencePlacement::angles_from_rotation_matrix(self.rot);
        OccurrencePlacement {
            x: clean_zero(self.trans[0]),
            y: clean_zero(self.trans[1]),
            z: clean_zero(self.trans[2]),
            spin: clean_zero(spin),
            tilt: clean_zero(tilt),
            roll: clean_zero(roll),
        }
    }
}

trait AnchorFrameExt {
    fn local_frame(&self) -> Result<RigidTransform, MateError>;
}

impl AnchorFrameExt for TopologyAnchor {
    fn local_frame(&self) -> Result<RigidTransform, MateError> {
        let wf = anchor_world_frame(self, OccurrencePlacement::default())?;
        Ok(RigidTransform {
            rot: [
                [wf.ref_axis[0], wf.binormal[0], wf.normal[0]],
                [wf.ref_axis[1], wf.binormal[1], wf.normal[1]],
                [wf.ref_axis[2], wf.binormal[2], wf.normal[2]],
            ],
            trans: wf.origin,
        })
    }
}

fn clean_zero(value: f64) -> f64 {
    if value.abs() < 1e-12 { 0.0 } else { value }
}

fn col(rot: &[[f64; 3]; 3], idx: usize) -> Vector3 {
    Vector3::new(rot[0][idx], rot[1][idx], rot[2][idx])
}

/// Cadio canonical Euler rotation matrix: `Ry(roll) * Rx(tilt) * Rz(spin)`.
fn rotation_matrix(spin_deg: f64, tilt_deg: f64, roll_deg: f64) -> [[f64; 3]; 3] {
    let (sa, ca) = spin_deg.to_radians().sin_cos();
    let (sb, cb) = tilt_deg.to_radians().sin_cos();
    let (sg, cg) = roll_deg.to_radians().sin_cos();
    [
        [cg * ca + sg * sb * sa, -cg * sa + sg * sb * ca, sg * cb],
        [cb * sa, cb * ca, -sb],
        [-sg * ca + cg * sb * sa, sg * sa + cg * sb * ca, cg * cb],
    ]
}

fn mat_mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    out
}

fn mat_vec(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn transpose(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ]
}
