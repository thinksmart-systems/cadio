//! Pairwise contact graph construction and per-pair geometric classification.

use std::collections::BTreeSet;
#[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
use std::sync::atomic::{AtomicUsize, Ordering};

use cadio_model::{Body, Face, Tolerance};

use crate::gap::bodies_gap_indexed;
use crate::interference::{ExactHit, IndexedBody, exact_interference_indexed};
use crate::spatial::{Aabb3, Bvh};

use super::{
    ContactEdge, ContactGraph, ContactState, ContactTolerances, aabb_distance, clean_gap,
    warm_indexed_bounds,
};

/// Classify every unique pair of placed bodies in `bodies`.
pub fn assembly_contact_graph(
    bodies: &[(String, &Body)],
    tolerance: Tolerance,
    contact_tols: ContactTolerances,
) -> ContactGraph {
    assembly_contact_graph_filtered(bodies, &[], true, tolerance, contact_tols)
}

/// Classify pairs of placed bodies using a body-level [`Bvh`] broad-phase and parallel narrow-phase.
///
/// When `include_disjoint` is `false`, broad-phase `DISJOINT` pairs are omitted unless they appear
/// in `required_pairs`, avoiding O(N²) edge materialization on large assemblies.
pub fn assembly_contact_graph_filtered(
    bodies: &[(String, &Body)],
    required_pairs: &[(usize, usize)],
    include_disjoint: bool,
    tolerance: Tolerance,
    contact_tols: ContactTolerances,
) -> ContactGraph {
    let count = bodies.len();
    if count < 2 {
        return ContactGraph {
            body_count: count,
            pairs: Vec::new(),
        };
    }

    let indexed: Vec<IndexedBody<'_>> = bodies.iter().map(|(_, b)| IndexedBody::new(b)).collect();
    warm_indexed_bounds(&indexed, tolerance);

    let aabbs: Vec<Option<Aabb3>> = indexed
        .iter()
        .map(|b| b.bounds(tolerance).map(|(aabb, _)| *aabb))
        .collect();

    let broad_tol = contact_tols.near_tol.max(contact_tols.contact_tol);
    let half_broad = broad_tol * 0.5;
    let mut bvh_items = Vec::with_capacity(count);
    let mut degenerate = Vec::new();
    for (i, aabb) in aabbs.iter().enumerate() {
        if let Some(box_) = aabb {
            bvh_items.push((i, box_.expanded(half_broad)));
        } else {
            degenerate.push(i);
        }
    }
    let bvh = Bvh::build(&bvh_items);
    let mut candidate_pairs = bvh.self_overlap_pairs();
    if !degenerate.is_empty() {
        for &d in &degenerate {
            for other in 0..count {
                if other != d {
                    candidate_pairs.push((d.min(other), d.max(other)));
                }
            }
        }
        candidate_pairs.sort_unstable();
        candidate_pairs.dedup();
    }

    // Evaluate all candidate close pairs (in parallel when `parallel` is enabled on native hosts),
    // reusing IndexedBody bounds, hulls, and BodyFaces.
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    let candidate_edges: Vec<((usize, usize), ContactEdge)> = {
        let cand_workers = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(candidate_pairs.len());
        if cand_workers <= 1 {
            candidate_pairs
                .iter()
                .map(|&(i, j)| {
                    let edge = classify_ordered_pair(
                        bodies,
                        &indexed,
                        &aabbs,
                        i,
                        j,
                        tolerance,
                        contact_tols,
                        broad_tol,
                    );
                    ((i, j), edge)
                })
                .collect()
        } else {
            let cursor = AtomicUsize::new(0);
            let cursor_ref = &cursor;
            let pairs_ref = &candidate_pairs;
            let indexed_ref = &indexed;
            let aabbs_ref = &aabbs;
            let mut out = Vec::with_capacity(candidate_pairs.len());
            std::thread::scope(|s| {
                let mut handles = Vec::with_capacity(cand_workers);
                for _ in 0..cand_workers {
                    handles.push(s.spawn(move || {
                        let mut local = Vec::new();
                        loop {
                            let idx = cursor_ref.fetch_add(1, Ordering::Relaxed);
                            if idx >= pairs_ref.len() {
                                break;
                            }
                            let (i, j) = pairs_ref[idx];
                            let edge = classify_ordered_pair(
                                bodies,
                                indexed_ref,
                                aabbs_ref,
                                i,
                                j,
                                tolerance,
                                contact_tols,
                                broad_tol,
                            );
                            local.push(((i, j), edge));
                        }
                        local
                    }));
                }
                for handle in handles {
                    if let Ok(local) = handle.join() {
                        out.extend(local);
                    }
                }
            });
            out
        }
    };
    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    let candidate_edges: Vec<((usize, usize), ContactEdge)> = candidate_pairs
        .iter()
        .map(|&(i, j)| {
            let edge = classify_ordered_pair(
                bodies,
                &indexed,
                &aabbs,
                i,
                j,
                tolerance,
                contact_tols,
                broad_tol,
            );
            ((i, j), edge)
        })
        .collect();

    let required_set: BTreeSet<(usize, usize)> = required_pairs
        .iter()
        .filter(|&&(i, j)| i != j && i < count && j < count)
        .map(|&(i, j)| (i.min(j), i.max(j)))
        .collect();

    let mut pairs = if include_disjoint {
        let mut evaluated = std::collections::BTreeMap::new();
        for (key, edge) in candidate_edges {
            evaluated.insert(key, edge);
        }
        let mut all = Vec::with_capacity(count * (count - 1) / 2);
        for i in 0..count {
            for j in (i + 1)..count {
                if let Some(edge) = evaluated.remove(&(i, j)) {
                    all.push(edge);
                } else {
                    all.push(disjoint_broad_phase_edge(bodies, &aabbs, i, j));
                }
            }
        }
        all
    } else {
        let mut seen_required = BTreeSet::new();
        let mut kept = Vec::with_capacity(candidate_edges.len() + required_set.len());
        for (key, edge) in candidate_edges {
            let is_required = required_set.contains(&key);
            if is_required {
                seen_required.insert(key);
            }
            if edge.state != ContactState::Disjoint || is_required {
                kept.push(edge);
            }
        }
        for &(i, j) in &required_set {
            if !seen_required.contains(&(i, j)) {
                kept.push(disjoint_broad_phase_edge(bodies, &aabbs, i, j));
            }
        }
        kept
    };

    pairs.sort_by(|x, y| x.a.cmp(&y.a).then_with(|| x.b.cmp(&y.b)));
    ContactGraph {
        body_count: count,
        pairs,
    }
}

fn disjoint_broad_phase_edge(
    bodies: &[(String, &Body)],
    aabbs: &[Option<Aabb3>],
    i: usize,
    j: usize,
) -> ContactEdge {
    let (id_a, id_b, box_a, box_b) = if bodies[i].0 <= bodies[j].0 {
        (&bodies[i].0, &bodies[j].0, aabbs[i], aabbs[j])
    } else {
        (&bodies[j].0, &bodies[i].0, aabbs[j], aabbs[i])
    };
    let aabb_gap = match (box_a, box_b) {
        (Some(ba), Some(bb)) => aabb_distance(ba, bb),
        _ => 0.0,
    };
    ContactEdge {
        a: id_a.clone(),
        b: id_b.clone(),
        state: ContactState::Disjoint,
        gap: clean_gap(aabb_gap),
        gap_is_lower_bound: true,
        overlap_volume: None,
        overlap_depth: None,
        overlap_approximate: false,
        overlap_resolution: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn classify_ordered_pair(
    bodies: &[(String, &Body)],
    indexed: &[IndexedBody<'_>],
    aabbs: &[Option<Aabb3>],
    i: usize,
    j: usize,
    tolerance: Tolerance,
    contact_tols: ContactTolerances,
    broad_tol: f64,
) -> ContactEdge {
    let (a_name, b_name, left_idx, right_idx) = if bodies[i].0 <= bodies[j].0 {
        (bodies[i].0.clone(), bodies[j].0.clone(), i, j)
    } else {
        (bodies[j].0.clone(), bodies[i].0.clone(), j, i)
    };
    classify_pair(
        a_name,
        b_name,
        &indexed[left_idx],
        &indexed[right_idx],
        aabbs[left_idx],
        aabbs[right_idx],
        tolerance,
        contact_tols,
        broad_tol,
    )
}

#[allow(clippy::too_many_arguments)]
fn classify_pair(
    a: String,
    b: String,
    body_a: &IndexedBody<'_>,
    body_b: &IndexedBody<'_>,
    box_a: Option<Aabb3>,
    box_b: Option<Aabb3>,
    tolerance: Tolerance,
    contact_tols: ContactTolerances,
    broad_tol: f64,
) -> ContactEdge {
    let aabb_gap = match (box_a, box_b) {
        (Some(ba), Some(bb)) => aabb_distance(ba, bb),
        _ => 0.0,
    };

    let mut edge = ContactEdge {
        a,
        b,
        state: ContactState::Unverified,
        gap: clean_gap(aabb_gap),
        gap_is_lower_bound: true,
        overlap_volume: None,
        overlap_depth: None,
        overlap_approximate: false,
        overlap_resolution: None,
    };
    // A box gap proves separation in the broad phase. It cannot prove contact.
    if aabb_gap > broad_tol {
        edge.state = ContactState::Disjoint;
        return edge;
    }
    // Conservative SAT + triangle-BVH check proves separation beyond `broad_tol` in microseconds.
    if box_a.is_some() && box_b.is_some() && body_a.separated_beyond(body_b, broad_tol) {
        edge.state = ContactState::Disjoint;
        return edge;
    }
    let Ok(gap_opt) = bodies_gap_indexed(
        body_a.gap_faces(tolerance),
        body_b.gap_faces(tolerance),
        tolerance,
        Some(broad_tol),
    ) else {
        return edge;
    };
    let Some(gap) = gap_opt else {
        edge.state = ContactState::Disjoint;
        return edge;
    };
    edge.gap = clean_gap(gap.distance);
    edge.gap_is_lower_bound = false;
    edge.state = if gap.distance <= contact_tols.contact_tol {
        match exact_interference_indexed(body_a, body_b, tolerance) {
            Err(_) => ContactState::Unverified,
            Ok(Some(hit)) if hit.overlap_volume > contact_tols.overlap_tol => {
                edge.gap = 0.;
                edge.overlap_volume = Some(hit.overlap_volume);
                edge.overlap_depth = estimate_overlap_depth(&hit, tolerance);
                edge.overlap_approximate = hit.fallback_used || hit.shared_body.is_none();
                edge.overlap_resolution = hit.resolution;
                ContactState::Intersecting
            }
            Ok(_) => ContactState::Contact,
        }
    } else if gap.distance <= contact_tols.near_tol {
        ContactState::NearGap
    } else {
        ContactState::Disjoint
    };
    edge
}

fn estimate_overlap_depth(hit: &ExactHit, tolerance: Tolerance) -> Option<f64> {
    // The boxes of two input bodies can overlap far beyond their common material.
    let shared = hit.shared_body.as_ref()?;
    let faces: Vec<&Face> = shared.shells.iter().flat_map(|s| &s.faces).collect();
    let bounds = crate::facts::compute_tight_body_bounds(shared, &faces, tolerance)?;
    let extent = bounds.max - bounds.min;
    Some(extent.x.min(extent.y).min(extent.z).max(0.0))
}
