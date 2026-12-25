//! Deterministic connected-components analysis over assembly physical contact and mate graphs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
#[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
use std::sync::atomic::{AtomicUsize, Ordering};

use cadio_model::{Body, Tolerance};

use crate::gap::bodies_within_distance_indexed;
use crate::interference::IndexedBody;
use crate::spatial::{Aabb3, Bvh};

use super::{ConnectivitySummary, ContactGraph, ContactState, aabb_distance, warm_indexed_bounds};

/// Compute deterministic connected components from a [`ContactGraph`] and optional declared fit
/// edges (`doc.fit`).
///
/// Geometric [`ContactState::Contact`] and [`ContactState::Intersecting`] edges always connect
/// their endpoints. When `max_gap` is `Some(tol)`, any verified edge with exact surface distance
/// `<= tol` is also treated as a geometric contact edge.
pub fn assembly_connectivity(
    body_ids: &[String],
    graph: &ContactGraph,
    extra_edges: &[(String, String)],
    max_gap: Option<f64>,
) -> ConnectivitySummary {
    assembly_connectivity_with_mates(body_ids, graph, extra_edges, &[], max_gap)
}

/// Like [`assembly_connectivity`], while keeping kinematic `mate_edges` separate from the
/// physical contact graph: mated pairs do **not** bridge components unless they touch physically
/// (or are backed by a declared fit in `fit_edges`), and any gapped mated pair is reported in
/// [`ConnectivitySummary::mated_with_air_gap`].
pub fn assembly_connectivity_with_mates(
    body_ids: &[String],
    graph: &ContactGraph,
    fit_edges: &[(String, String)],
    mate_edges: &[(String, String)],
    max_gap: Option<f64>,
) -> ConnectivitySummary {
    let contact_pairs: Vec<(String, String)> = graph
        .pairs
        .iter()
        .filter(|edge| {
            matches!(
                edge.state,
                ContactState::Contact | ContactState::Intersecting
            ) || max_gap.is_some_and(|tol| {
                edge.state != ContactState::Unverified
                    && !edge.gap_is_lower_bound
                    && edge.gap <= tol
            })
        })
        .map(|edge| (edge.a.clone(), edge.b.clone()))
        .collect();
    let (mated_with_air_gap, mated_unverified) =
        classify_mated_pairs(body_ids, graph, &contact_pairs, fit_edges, mate_edges);
    build_connectivity_summary(
        body_ids,
        &contact_pairs,
        fit_edges,
        mated_with_air_gap,
        mated_unverified,
    )
}

/// Fast BVH-accelerated assembly connectivity analysis that checks geometric surface contact
/// within `contact_tol` without computing exact boolean interference volumes.
///
/// Ideal for strict connectivity gates on large assemblies where interference is checked
/// separately.
pub fn assembly_connectivity_fast(
    bodies: &[(String, &Body)],
    extra_edges: &[(String, String)],
    tolerance: Tolerance,
    contact_tol: f64,
) -> ConnectivitySummary {
    assembly_connectivity_fast_with_mates(bodies, extra_edges, &[], tolerance, contact_tol)
}

/// Fast BVH-accelerated physical connectivity analysis that keeps kinematic `mate_edges` separate
/// from the physical contact graph.
///
/// - Only geometric physical contact (`gap <= contact_tol`) and declared `fit_edges` bridge
///   connected components.
/// - Every pair in `mate_edges` (not already backed by a declared fit) is explicitly checked for
///   physical contact within `contact_tol`; gapped mates are reported in
///   [`ConnectivitySummary::mated_with_air_gap`].
/// - Non-mate BVH candidate pairs whose endpoints are already in the same physical-contact
///   component are skipped without loss of exactness (both endpoints already have
///   `touching = true` and merging them is a no-op).
pub fn assembly_connectivity_fast_with_mates(
    bodies: &[(String, &Body)],
    fit_edges: &[(String, String)],
    mate_edges: &[(String, String)],
    tolerance: Tolerance,
    contact_tol: f64,
) -> ConnectivitySummary {
    let body_ids: Vec<String> = bodies.iter().map(|(id, _)| id.clone()).collect();
    let count = bodies.len();
    if count <= 1 {
        return build_connectivity_summary(&body_ids, &[], fit_edges, Vec::new(), Vec::new());
    }

    let tol = contact_tol.max(0.0);
    let indexed: Vec<IndexedBody<'_>> = bodies.iter().map(|(_, b)| IndexedBody::new(b)).collect();
    warm_indexed_bounds(&indexed, tolerance);

    let aabbs: Vec<Option<Aabb3>> = indexed
        .iter()
        .map(|b| b.bounds(tolerance).map(|(aabb, _)| *aabb))
        .collect();
    let face_counts: Vec<usize> = bodies.iter().map(|(_, b)| b.face_count()).collect();
    let has_nurbs: Vec<u8> = bodies
        .iter()
        .map(|(_, b)| {
            u8::from(
                b.surfaces
                    .iter()
                    .any(|s| matches!(s, cadio_model::SurfaceDef::Nurbs(_))),
            )
        })
        .collect();

    let id_to_idx: BTreeMap<&str, usize> = bodies
        .iter()
        .enumerate()
        .map(|(idx, (id, _))| (id.as_str(), idx))
        .collect();
    let fit_idx_pairs: BTreeSet<(usize, usize)> = fit_edges
        .iter()
        .filter_map(|(a, b)| {
            let (&ia, &ib) = (id_to_idx.get(a.as_str())?, id_to_idx.get(b.as_str())?);
            (ia != ib).then_some((ia.min(ib), ia.max(ib)))
        })
        .collect();
    let mate_idx_pairs: Vec<(usize, usize)> = mate_edges
        .iter()
        .filter_map(|(a, b)| {
            let (&ia, &ib) = (id_to_idx.get(a.as_str())?, id_to_idx.get(b.as_str())?);
            let pair = (ia.min(ib), ia.max(ib));
            (ia != ib && !fit_idx_pairs.contains(&pair)).then_some(pair)
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mate_idx_set: BTreeSet<(usize, usize)> = mate_idx_pairs.iter().copied().collect();

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum MateContactCheck {
        Touching,
        Separated,
        Unverified,
    }

    let check_physical_contact = |i: usize, j: usize| -> MateContactCheck {
        let (Some(ba), Some(bb)) = (aabbs[i], aabbs[j]) else {
            return MateContactCheck::Unverified;
        };
        if aabb_distance(ba, bb) > tol {
            return MateContactCheck::Separated;
        }
        if !indexed[i].face_bvh_may_be_within(&indexed[j], tolerance, tol) {
            return MateContactCheck::Separated;
        }
        if indexed[i].separated_beyond(&indexed[j], tol) {
            return MateContactCheck::Separated;
        }
        match bodies_within_distance_indexed(
            indexed[i].gap_faces(tolerance),
            indexed[j].gap_faces(tolerance),
            tolerance,
            tol,
        ) {
            Ok(true) => MateContactCheck::Touching,
            Ok(false) => MateContactCheck::Separated,
            Err(_) => MateContactCheck::Unverified,
        }
    };

    let uf = Mutex::new(DisjointSet::new(count));
    let mut contact_pairs: Vec<(String, String)> = Vec::new();
    let mut mated_with_air_gap: Vec<[String; 2]> = Vec::new();
    let mut mated_unverified: Vec<[String; 2]> = Vec::new();

    // 1. Explicitly verify all kinematic mate pairs (not backed by a declared fit).
    if !mate_idx_pairs.is_empty() {
        #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
        let mate_results: Vec<(usize, usize, MateContactCheck)> = {
            let mate_workers = std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .min(mate_idx_pairs.len());
            if mate_workers <= 1 {
                mate_idx_pairs
                    .iter()
                    .map(|&(i, j)| (i, j, check_physical_contact(i, j)))
                    .collect()
            } else {
                let cursor = AtomicUsize::new(0);
                let cursor_ref = &cursor;
                let pairs_ref = &mate_idx_pairs;
                let check_ref = &check_physical_contact;
                let mut out = Vec::with_capacity(mate_idx_pairs.len());
                std::thread::scope(|s| {
                    let mut handles = Vec::with_capacity(mate_workers);
                    for _ in 0..mate_workers {
                        handles.push(s.spawn(move || {
                            let mut local = Vec::new();
                            loop {
                                let idx = cursor_ref.fetch_add(1, Ordering::Relaxed);
                                if idx >= pairs_ref.len() {
                                    break;
                                }
                                let (i, j) = pairs_ref[idx];
                                local.push((i, j, check_ref(i, j)));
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
        let mate_results: Vec<(usize, usize, MateContactCheck)> = mate_idx_pairs
            .iter()
            .map(|&(i, j)| (i, j, check_physical_contact(i, j)))
            .collect();
        if let Ok(mut guard) = uf.lock() {
            for (i, j, outcome) in mate_results {
                match outcome {
                    MateContactCheck::Touching => {
                        guard.union(i, j);
                        contact_pairs.push((bodies[i].0.clone(), bodies[j].0.clone()));
                    }
                    MateContactCheck::Separated => {
                        mated_with_air_gap.push(sorted_pair(&bodies[i].0, &bodies[j].0));
                    }
                    MateContactCheck::Unverified => {
                        mated_unverified.push(sorted_pair(&bodies[i].0, &bodies[j].0));
                    }
                }
            }
        }
    }

    // 2. Build body BVH and prune to face-BVH-overlapping non-mate candidate pairs,
    // ordered simplest-first so cheap bodies merge into components before complex NURBS pairs.
    let half_tol = tol * 0.5;
    let mut bvh_items = Vec::with_capacity(count);
    for (i, aabb) in aabbs.iter().enumerate() {
        if let Some(box_) = aabb {
            bvh_items.push((i, box_.expanded(half_tol)));
        }
    }
    let bvh = Bvh::build(&bvh_items);
    let mut candidate_pairs: Vec<(usize, usize)> = bvh
        .self_overlap_pairs()
        .into_iter()
        .filter(|&(i, j)| {
            !mate_idx_set.contains(&(i, j))
                && aabbs[i]
                    .zip(aabbs[j])
                    .is_some_and(|(ba, bb)| aabb_distance(ba, bb) <= tol)
                && indexed[i].face_bvh_may_be_within(&indexed[j], tolerance, tol)
        })
        .collect();
    candidate_pairs.sort_by_key(|&(i, j)| {
        (
            has_nurbs[i] + has_nurbs[j],
            face_counts[i].saturating_add(face_counts[j]),
            i,
            j,
        )
    });

    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    let run_parallel_candidates = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(candidate_pairs.len())
        > 1;
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    if run_parallel_candidates {
        let cand_workers = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(candidate_pairs.len());
        let cursor = AtomicUsize::new(0);
        let cursor_ref = &cursor;
        let pairs_ref = &candidate_pairs;
        let check_ref = &check_physical_contact;
        let uf_ref = &uf;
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
                        if uf_ref.lock().is_ok_and(|mut g| g.same(i, j)) {
                            continue;
                        }
                        if check_ref(i, j) == MateContactCheck::Touching {
                            if let Ok(mut g) = uf_ref.lock() {
                                g.union(i, j);
                            }
                            local.push((bodies[i].0.clone(), bodies[j].0.clone()));
                        }
                    }
                    local
                }));
            }
            for handle in handles {
                if let Ok(local) = handle.join() {
                    contact_pairs.extend(local);
                }
            }
        });
    } else {
        for &(i, j) in &candidate_pairs {
            if uf.lock().is_ok_and(|mut g| g.same(i, j)) {
                continue;
            }
            if check_physical_contact(i, j) == MateContactCheck::Touching {
                if let Ok(mut g) = uf.lock() {
                    g.union(i, j);
                }
                contact_pairs.push((bodies[i].0.clone(), bodies[j].0.clone()));
            }
        }
    }
    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    for &(i, j) in &candidate_pairs {
        if uf.lock().is_ok_and(|mut g| g.same(i, j)) {
            continue;
        }
        if check_physical_contact(i, j) == MateContactCheck::Touching {
            if let Ok(mut g) = uf.lock() {
                g.union(i, j);
            }
            contact_pairs.push((bodies[i].0.clone(), bodies[j].0.clone()));
        }
    }

    mated_with_air_gap.sort();
    mated_with_air_gap.dedup();
    mated_unverified.sort();
    mated_unverified.dedup();
    build_connectivity_summary(
        &body_ids,
        &contact_pairs,
        fit_edges,
        mated_with_air_gap,
        mated_unverified,
    )
}

struct DisjointSet {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl DisjointSet {
    fn new(count: usize) -> Self {
        Self {
            parent: (0..count).collect(),
            rank: vec![0; count],
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn same(&mut self, a: usize, b: usize) -> bool {
        self.find(a) == self.find(b)
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return;
        }
        if self.rank[ra] < self.rank[rb] {
            self.parent[ra] = rb;
        } else if self.rank[ra] > self.rank[rb] {
            self.parent[rb] = ra;
        } else {
            self.parent[rb] = ra;
            self.rank[ra] = self.rank[ra].saturating_add(1);
        }
    }
}

fn sorted_pair(a: &str, b: &str) -> [String; 2] {
    if a <= b {
        [a.to_owned(), b.to_owned()]
    } else {
        [b.to_owned(), a.to_owned()]
    }
}

fn classify_mated_pairs(
    body_ids: &[String],
    graph: &ContactGraph,
    contact_pairs: &[(String, String)],
    fit_edges: &[(String, String)],
    mate_edges: &[(String, String)],
) -> (Vec<[String; 2]>, Vec<[String; 2]>) {
    if mate_edges.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let known: BTreeSet<&str> = body_ids.iter().map(String::as_str).collect();
    let backed: BTreeSet<[String; 2]> = contact_pairs
        .iter()
        .chain(fit_edges.iter())
        .filter(|(a, b)| a != b)
        .map(|(a, b)| sorted_pair(a, b))
        .collect();
    let unverified_edges: BTreeSet<[String; 2]> = graph
        .pairs
        .iter()
        .filter(|edge| edge.state == ContactState::Unverified)
        .map(|edge| sorted_pair(&edge.a, &edge.b))
        .collect();
    let mut gapped = Vec::new();
    let mut unverified = Vec::new();
    for (a, b) in mate_edges {
        if a == b || !known.contains(a.as_str()) || !known.contains(b.as_str()) {
            continue;
        }
        let pair = sorted_pair(a, b);
        if backed.contains(&pair) {
            continue;
        }
        if unverified_edges.contains(&pair) {
            unverified.push(pair);
        } else {
            gapped.push(pair);
        }
    }
    gapped.sort();
    gapped.dedup();
    unverified.sort();
    unverified.dedup();
    (gapped, unverified)
}

fn build_connectivity_summary(
    body_ids: &[String],
    contact_pairs: &[(String, String)],
    extra_edges: &[(String, String)],
    mated_with_air_gap: Vec<[String; 2]>,
    mated_unverified: Vec<[String; 2]>,
) -> ConnectivitySummary {
    let unique_ids: Vec<String> = body_ids
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let count = unique_ids.len();
    if count == 0 {
        return ConnectivitySummary {
            body_count: 0,
            component_count: 0,
            touching_body_count: 0,
            floating_bodies: Vec::new(),
            components: Vec::new(),
            mated_with_air_gap,
            mated_unverified,
        };
    }

    let id_to_idx: BTreeMap<&str, usize> = unique_ids
        .iter()
        .enumerate()
        .map(|(idx, id)| (id.as_str(), idx))
        .collect();

    let mut dsu = DisjointSet::new(count);

    let mut touching = vec![false; count];
    for (a, b) in contact_pairs {
        if let (Some(&ia), Some(&ib)) = (id_to_idx.get(a.as_str()), id_to_idx.get(b.as_str()))
            && ia != ib
        {
            touching[ia] = true;
            touching[ib] = true;
            dsu.union(ia, ib);
        }
    }
    for (a, b) in extra_edges {
        if let (Some(&ia), Some(&ib)) = (id_to_idx.get(a.as_str()), id_to_idx.get(b.as_str()))
            && ia != ib
        {
            dsu.union(ia, ib);
        }
    }

    let mut groups: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for (idx, id) in unique_ids.iter().enumerate() {
        let root = dsu.find(idx);
        groups.entry(root).or_default().push(id.clone());
    }

    let mut components: Vec<Vec<String>> = groups.into_values().collect();
    components.sort_by(|a, b| {
        b.len()
            .cmp(&a.len())
            .then_with(|| a.first().cmp(&b.first()))
    });

    let floating_bodies = if count <= 1 {
        Vec::new()
    } else {
        let mut floating: Vec<String> = components
            .iter()
            .filter(|comp| comp.len() == 1)
            .filter_map(|comp| comp.first().cloned())
            .collect();
        floating.sort();
        floating
    };

    ConnectivitySummary {
        body_count: count,
        component_count: components.len(),
        touching_body_count: touching.into_iter().filter(|&t| t).count(),
        floating_bodies,
        components,
        mated_with_air_gap,
        mated_unverified,
    }
}
