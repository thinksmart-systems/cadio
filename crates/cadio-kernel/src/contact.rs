//! Pairwise assembly contact graph classification over exact B-Rep bodies.
//!
//! Classifies every unique pair of placed bodies into:
//! - [`ContactState::Intersecting`]: shared volume exceeds `overlap_tol`, with volume and optional bounding depth.
//! - [`ContactState::Contact`]: non-overlapping with exact minimum gap `<= contact_tol`.
//! - [`ContactState::NearGap`]: `contact_tol < gap <= near_tol` (likely unintentional misalignment).
//! - [`ContactState::Disjoint`]: `gap > near_tol`.
//! - [`ContactState::Unverified`]: distance or interference could not be determined.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
#[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
use std::sync::atomic::{AtomicUsize, Ordering};

use cadio_model::{Body, Face, Tolerance};
use serde::{Deserialize, Serialize};

use crate::gap::{bodies_gap_indexed, bodies_within_distance_indexed};
use crate::interference::{ExactHit, IndexedBody, exact_interference_indexed};
use crate::spatial::{Aabb3, Bvh};

/// Classification of the geometric relationship between two placed bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ContactState {
    Intersecting,
    Contact,
    NearGap,
    Disjoint,
    Unverified,
}

/// Distance and overlap thresholds governing [`assembly_contact_graph`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContactTolerances {
    /// Maximum surface gap classified as `CONTACT` (default `1e-3`).
    pub contact_tol: f64,
    /// Maximum surface gap classified as `NEAR_GAP` (default `0.25`).
    pub near_tol: f64,
    /// Minimum shared volume classified as `INTERSECTING` (default `1e-6`).
    pub overlap_tol: f64,
}

impl Default for ContactTolerances {
    fn default() -> Self {
        Self {
            contact_tol: 1e-3,
            near_tol: 0.25,
            overlap_tol: 1e-6,
        }
    }
}

/// Pairwise contact classification edge between two placed bodies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContactEdge {
    pub a: String,
    pub b: String,
    pub state: ContactState,
    /// Exact minimum surface-to-surface gap (`0.0` when intersecting or touching),
    /// or a broad-phase AABB lower bound when `gap_is_lower_bound` is `true`.
    pub gap: f64,
    /// `true` when `DISJOINT` was proven by AABB broad-phase and `gap` is a lower bound
    /// rather than an exact surface-to-surface distance.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gap_is_lower_bound: bool,
    /// Shared volume when `state == ContactState::Intersecting`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlap_volume: Option<f64>,
    /// Smallest axis-aligned extent of the shared solid, when available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlap_depth: Option<f64>,
    /// `true` when overlap volume came from the ray-grid fallback rather than an exact boolean solid.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overlap_approximate: bool,
    /// Grid resolution used when `overlap_approximate` is `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlap_resolution: Option<f64>,
}

/// Complete pairwise contact graph for an assembly of placed bodies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContactGraph {
    pub body_count: usize,
    pub pairs: Vec<ContactEdge>,
}

/// Deterministic connected-components analysis over an assembly's physical contact graph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectivitySummary {
    /// Total number of unique bodies analyzed.
    pub body_count: usize,
    /// Number of connected components (`0` when empty, `1` when fully connected).
    pub component_count: usize,
    /// Number of bodies with at least one geometric contact/overlap edge within tolerance.
    pub touching_body_count: usize,
    /// Bodies in singleton components when `body_count > 1` (neither geometrically touching nor
    /// linked by a declared fit).
    pub floating_bodies: Vec<String>,
    /// Connected components sorted largest-first, breaking ties lexicographically by member ID.
    pub components: Vec<Vec<String>>,
    /// Kinematic mate pairs that have no physical contact within tolerance (and no declared fit),
    /// sorted lexicographically as `[a, b]` with `a <= b`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mated_with_air_gap: Vec<[String; 2]>,
    /// Kinematic mate pairs whose physical contact could not be verified (e.g., degenerate body
    /// or failed distance/interference evaluation), sorted lexicographically as `[a, b]` with `a <= b`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mated_unverified: Vec<[String; 2]>,
}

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

fn warm_indexed_bounds(indexed: &[IndexedBody<'_>], tolerance: Tolerance) {
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        let count = indexed.len();
        let worker_count = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(count);
        if worker_count > 1 {
            let cursor = AtomicUsize::new(0);
            let cursor_ref = &cursor;
            std::thread::scope(|s| {
                for _ in 0..worker_count {
                    s.spawn(move || {
                        loop {
                            let k = cursor_ref.fetch_add(1, Ordering::Relaxed);
                            if k >= count {
                                break;
                            }
                            let _ = indexed[k].bounds(tolerance);
                        }
                    });
                }
            });
            return;
        }
    }
    for body in indexed {
        let _ = body.bounds(tolerance);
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

fn aabb_distance(a: Aabb3, b: Aabb3) -> f64 {
    let dx = (a.min.x - b.max.x).max(b.min.x - a.max.x).max(0.0);
    let dy = (a.min.y - b.max.y).max(b.min.y - a.max.y).max(0.0);
    let dz = (a.min.z - b.max.z).max(b.min.z - a.max.z).max(0.0);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn clean_gap(v: f64) -> f64 {
    if v.abs() < 1e-12 { 0.0 } else { v.max(0.0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::Limit;
    use crate::extrude::extrude;
    use cadio_model::Profile;

    fn box_at(w: f64, d: f64, h: f64, tx: f64, ty: f64, tz: f64) -> Body {
        let tol = Tolerance::default();
        let body = extrude(
            &Profile::rectangle(w, d),
            Limit::offset(h * 0.5),
            Limit::offset(h * 0.5),
            tol,
        )
        .expect("extrude box");
        body.translated([tx, ty, tz])
    }

    #[test]
    fn a_missing_boundary_does_not_establish_contact() {
        let base = box_at(10., 10., 10., 0., 0., 0.);
        let mut empty = base.clone();
        empty.shells.clear();
        let graph = assembly_contact_graph(
            &[("a".to_owned(), &base), ("b".to_owned(), &empty)],
            Tolerance::default(),
            ContactTolerances::default(),
        );
        assert_eq!(graph.pairs[0].state, ContactState::Unverified);
        assert!(graph.pairs[0].gap_is_lower_bound);
    }

    #[test]
    fn contact_graph_classifies_contact_near_gap_intersecting_and_disjoint() {
        let tol = Tolerance::default();
        let base = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 0.0);
        let touching = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 0.0);
        let near_gap = box_at(10.0, 10.0, 10.0, 0.0, 10.05, 0.0);
        let overlapping = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 9.0);
        let disjoint = box_at(10.0, 10.0, 10.0, 50.0, 0.0, 0.0);

        let graph = assembly_contact_graph(
            &[
                ("a_base".to_owned(), &base),
                ("b_touching".to_owned(), &touching),
                ("c_near".to_owned(), &near_gap),
                ("d_overlap".to_owned(), &overlapping),
                ("e_far".to_owned(), &disjoint),
            ],
            tol,
            ContactTolerances::default(),
        );

        let find = |x: &str, y: &str| {
            graph
                .pairs
                .iter()
                .find(|e| e.a == x && e.b == y)
                .expect("pair present")
        };

        let touch_edge = find("a_base", "b_touching");
        assert_eq!(touch_edge.state, ContactState::Contact);
        assert!(touch_edge.gap <= 1e-9);

        let near_edge = find("a_base", "c_near");
        assert_eq!(near_edge.state, ContactState::NearGap);
        assert!((near_edge.gap - 0.05).abs() < 1e-6);

        let overlap_edge = find("a_base", "d_overlap");
        assert_eq!(overlap_edge.state, ContactState::Intersecting);
        assert_eq!(overlap_edge.gap, 0.0);
        assert!((overlap_edge.overlap_volume.expect("vol") - 100.0).abs() < 1e-4);
        assert!((overlap_edge.overlap_depth.expect("depth") - 1.0).abs() < 1e-6);

        let far_edge = find("a_base", "e_far");
        assert_eq!(far_edge.state, ContactState::Disjoint);
        assert!((far_edge.gap - 40.0).abs() < 1e-6);
        assert!(far_edge.gap_is_lower_bound);
        assert!(!touch_edge.gap_is_lower_bound);
        assert!(!near_edge.gap_is_lower_bound);
        assert!(!overlap_edge.gap_is_lower_bound);
    }

    #[test]
    fn bvh_parallel_contact_graph_matches_brute_force_and_filtered_preserves_required() {
        let tol = Tolerance::default();
        let contact_tols = ContactTolerances::default();
        let b0 = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 0.0);
        let b1 = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 0.0); // contact with b0
        let b2 = box_at(10.0, 10.0, 10.0, 0.0, 10.05, 0.0); // near_gap with b0
        let b3 = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 8.0); // intersecting b0
        let mut far = Vec::new();
        for k in 0..12 {
            far.push(box_at(6.0, 6.0, 6.0, 60.0 + k as f64 * 20.0, 0.0, 0.0));
        }

        let mut bodies: Vec<(String, &Body)> = vec![
            ("p00_base".to_owned(), &b0),
            ("p01_touch".to_owned(), &b1),
            ("p02_near".to_owned(), &b2),
            ("p03_overlap".to_owned(), &b3),
        ];
        for (k, b) in far.iter().enumerate() {
            bodies.push((format!("p{:02}_far", k + 4), b));
        }

        let full = assembly_contact_graph(&bodies, tol, contact_tols);
        assert_eq!(full.pairs.len(), bodies.len() * (bodies.len() - 1) / 2);

        // Verify every edge against independent brute-force bodies_gap + exact_interference.
        for edge in &full.pairs {
            let body_a = bodies.iter().find(|(n, _)| n == &edge.a).unwrap().1;
            let body_b = bodies.iter().find(|(n, _)| n == &edge.b).unwrap().1;
            let gap = crate::gap::bodies_gap(body_a, body_b, tol).expect("gap");
            let expected_state = if gap.distance <= contact_tols.contact_tol {
                match crate::interference::exact_interference(body_a, body_b, tol).expect("int") {
                    Some(hit) if hit.overlap_volume > contact_tols.overlap_tol => {
                        ContactState::Intersecting
                    }
                    _ => ContactState::Contact,
                }
            } else if gap.distance <= contact_tols.near_tol {
                ContactState::NearGap
            } else {
                ContactState::Disjoint
            };
            assert_eq!(
                edge.state, expected_state,
                "pair ({}, {}) mismatch: got {:?}, expected {:?} (gap={})",
                edge.a, edge.b, edge.state, expected_state, gap.distance
            );
        }

        // Filtered graph omits unrequested disjoint pairs while keeping all non-disjoint edges
        // and any explicitly required disjoint pair (e.g., a declared `doc.fit`).
        let required = vec![(0usize, 10usize)];
        let filtered =
            assembly_contact_graph_filtered(&bodies, &required, false, tol, contact_tols);
        let non_disjoint_count = full
            .pairs
            .iter()
            .filter(|e| e.state != ContactState::Disjoint)
            .count();
        assert_eq!(filtered.pairs.len(), non_disjoint_count + 1);
        assert!(
            filtered.pairs.iter().any(|e| e.a == "p00_base"
                && e.b == "p10_far"
                && e.state == ContactState::Disjoint)
        );
    }

    #[test]
    fn connectivity_groups_touching_overlapping_mated_and_floating_bodies() {
        let tol = Tolerance::default();
        let base = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 0.0);
        let touching = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 0.0);
        let overlapping = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 9.0);
        let mated_clearance = box_at(10.0, 10.0, 10.0, 0.0, 10.1, 0.0);
        let floating = box_at(10.0, 10.0, 10.0, 80.0, 0.0, 0.0);

        let bodies: Vec<(String, &Body)> = vec![
            ("a_base".to_owned(), &base),
            ("b_touching".to_owned(), &touching),
            ("c_overlap".to_owned(), &overlapping),
            ("d_mated".to_owned(), &mated_clearance),
            ("e_floating".to_owned(), &floating),
        ];
        let body_ids: Vec<String> = bodies.iter().map(|(id, _)| id.clone()).collect();
        let graph = assembly_contact_graph(&bodies, tol, ContactTolerances::default());

        // Without extra edges: {a, b, c} touch/overlap; d_mated and e_floating are separate.
        let bare = assembly_connectivity(&body_ids, &graph, &[], None);
        assert_eq!(bare.body_count, 5);
        assert_eq!(bare.component_count, 3);
        assert_eq!(bare.touching_body_count, 3);
        assert_eq!(
            bare.floating_bodies,
            vec!["d_mated".to_owned(), "e_floating".to_owned()]
        );
        assert_eq!(
            bare.components,
            vec![
                vec![
                    "a_base".to_owned(),
                    "b_touching".to_owned(),
                    "c_overlap".to_owned()
                ],
                vec!["d_mated".to_owned()],
                vec!["e_floating".to_owned()],
            ]
        );

        // With a declared fit/mate edge linking a_base <-> d_mated, only e_floating remains detached.
        let extra = vec![("a_base".to_owned(), "d_mated".to_owned())];
        let with_mate = assembly_connectivity(&body_ids, &graph, &extra, None);
        assert_eq!(with_mate.component_count, 2);
        assert_eq!(with_mate.touching_body_count, 3);
        assert_eq!(with_mate.floating_bodies, vec!["e_floating".to_owned()]);

        // Fast BVH connectivity matches graph-based connectivity exactly.
        let fast = assembly_connectivity_fast(&bodies, &extra, tol, 1e-3);
        assert_eq!(fast, with_mate);

        // With connectivity_tol = 0.2, d_mated (0.1 gap) counts as geometrically touching.
        let loose = assembly_connectivity(&body_ids, &graph, &[], Some(0.2));
        assert_eq!(loose.component_count, 2);
        assert_eq!(loose.touching_body_count, 4);
        assert_eq!(loose.floating_bodies, vec!["e_floating".to_owned()]);
    }

    #[test]
    fn mated_pair_with_air_gap_is_not_bridged_and_is_reported() {
        let tol = Tolerance::default();
        // base <-> collar physically touch; gapped_rod has a 0.4 mm air gap from base
        // (like link_rod_shank -> knuckle_bushing) despite being kinematically mated.
        // bridge_a <-> bridge_b touch each other, and bridge_c touches bridge_b while
        // having a 0.4 mm air gap to bridge_a with a kinematic mate (indirectly connected).
        let base = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 0.0);
        let collar = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 0.0);
        let gapped_rod = box_at(10.0, 10.0, 10.0, 0.0, 10.4, 0.0);
        let fit_cap = box_at(10.0, 10.0, 10.0, 0.0, -10.1, 0.0);
        let bridge_top = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 10.0);
        let bridge_gapped = box_at(10.0, 10.0, 10.0, 10.0, 0.0, 20.0);

        let bodies: Vec<(String, &Body)> = vec![
            ("a_base".to_owned(), &base),
            ("b_collar".to_owned(), &collar),
            ("c_gapped_rod".to_owned(), &gapped_rod),
            ("d_fit_cap".to_owned(), &fit_cap),
            ("e_bridge_top".to_owned(), &bridge_top),
            ("f_bridge_gapped".to_owned(), &bridge_gapped),
        ];
        let body_ids: Vec<String> = bodies.iter().map(|(id, _)| id.clone()).collect();
        let fit_edges = vec![("a_base".to_owned(), "d_fit_cap".to_owned())];
        let mate_edges = vec![
            // Physically touching mate -> valid, not flagged.
            ("a_base".to_owned(), "b_collar".to_owned()),
            // Fit-backed mate -> valid, not flagged.
            ("a_base".to_owned(), "d_fit_cap".to_owned()),
            // Gapped mate (0.4 mm air gap, otherwise disconnected) -> NOT bridged AND flagged.
            ("a_base".to_owned(), "c_gapped_rod".to_owned()),
            // Gapped mate (indirectly connected via b_collar -> e_bridge_top) -> STILL flagged.
            ("b_collar".to_owned(), "f_bridge_gapped".to_owned()),
        ];

        let graph = assembly_contact_graph(&bodies, tol, ContactTolerances::default());
        let from_graph =
            assembly_connectivity_with_mates(&body_ids, &graph, &fit_edges, &mate_edges, None);
        let fast =
            assembly_connectivity_fast_with_mates(&bodies, &fit_edges, &mate_edges, tol, 1e-3);

        assert_eq!(fast, from_graph);
        // c_gapped_rod cannot hide behind its kinematic mate: it remains floating (2 components).
        assert_eq!(fast.component_count, 2);
        assert_eq!(fast.floating_bodies, vec!["c_gapped_rod".to_owned()]);
        assert_eq!(
            fast.mated_with_air_gap,
            vec![
                ["a_base".to_owned(), "c_gapped_rod".to_owned()],
                ["b_collar".to_owned(), "f_bridge_gapped".to_owned()],
            ]
        );
    }

    #[test]
    fn large_multibody_connectivity_fast_is_rapid_and_deterministic() {
        let tol = Tolerance::default();
        // 100 touching blocks in a 10x10 grid + 1 floating block + 1 gapped mated block.
        let mut owned: Vec<(String, Body)> = Vec::with_capacity(102);
        for row in 0..10 {
            for col in 0..10 {
                let id = format!("grid_{row:02}_{col:02}");
                owned.push((
                    id,
                    box_at(10.0, 10.0, 5.0, col as f64 * 10.0, row as f64 * 10.0, 0.0),
                ));
            }
        }
        owned.push((
            "floating_arc_proxy".to_owned(),
            box_at(6.0, 6.0, 5.0, 250.0, 0.0, 0.0),
        ));
        owned.push((
            "mated_gapped_part".to_owned(),
            box_at(10.0, 10.0, 5.0, 0.0, -10.4, 0.0),
        ));

        let refs: Vec<(String, &Body)> = owned.iter().map(|(id, b)| (id.clone(), b)).collect();
        let mates = vec![
            ("grid_00_00".to_owned(), "grid_00_01".to_owned()),
            ("grid_00_00".to_owned(), "mated_gapped_part".to_owned()),
        ];

        #[cfg(not(target_arch = "wasm32"))]
        let t0 = std::time::Instant::now();
        let first = assembly_connectivity_fast_with_mates(&refs, &[], &mates, tol, 1e-3);
        #[cfg(not(target_arch = "wasm32"))]
        let elapsed = t0.elapsed();
        let second = assembly_connectivity_fast_with_mates(&refs, &[], &mates, tol, 1e-3);

        assert_eq!(first, second, "connectivity summary must be deterministic");
        assert_eq!(first.body_count, 102);
        assert_eq!(first.component_count, 3);
        assert_eq!(first.touching_body_count, 100);
        assert_eq!(
            first.floating_bodies,
            vec![
                "floating_arc_proxy".to_owned(),
                "mated_gapped_part".to_owned(),
            ]
        );
        assert_eq!(
            first.mated_with_air_gap,
            vec![["grid_00_00".to_owned(), "mated_gapped_part".to_owned()]]
        );
        #[cfg(not(target_arch = "wasm32"))]
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "102-body connectivity took too long: {elapsed:?}"
        );
    }

    #[test]
    fn unverified_mated_pair_is_reported_as_unverified_not_air_gap() {
        let tol = Tolerance::default();
        let solid = box_at(10.0, 10.0, 10.0, 0.0, 0.0, 0.0);
        let mut empty = solid.clone();
        empty.shells.clear();
        let bodies: Vec<(String, &Body)> = vec![
            ("a_solid".to_owned(), &solid),
            ("b_empty".to_owned(), &empty),
        ];
        let body_ids: Vec<String> = bodies.iter().map(|(id, _)| id.clone()).collect();
        let mates = vec![("a_solid".to_owned(), "b_empty".to_owned())];

        // Graph path: an Unverified ContactEdge (even with gap == 0.0) must not emit an air gap.
        let unverified_graph = ContactGraph {
            body_count: 2,
            pairs: vec![ContactEdge {
                a: "a_solid".to_owned(),
                b: "b_empty".to_owned(),
                state: ContactState::Unverified,
                gap: 0.0,
                gap_is_lower_bound: false,
                overlap_volume: None,
                overlap_depth: None,
                overlap_approximate: false,
                overlap_resolution: None,
            }],
        };
        let from_graph =
            assembly_connectivity_with_mates(&body_ids, &unverified_graph, &[], &mates, None);
        assert!(from_graph.mated_with_air_gap.is_empty());
        assert_eq!(
            from_graph.mated_unverified,
            vec![["a_solid".to_owned(), "b_empty".to_owned()]]
        );

        // Fast path: missing bounds / degenerate body must report mated_unverified, not air gap.
        let fast = assembly_connectivity_fast_with_mates(&bodies, &[], &mates, tol, 1e-3);
        assert!(fast.mated_with_air_gap.is_empty());
        assert_eq!(
            fast.mated_unverified,
            vec![["a_solid".to_owned(), "b_empty".to_owned()]]
        );
    }

    #[test]
    fn multishell_contained_component_is_detected_by_fast_connectivity() {
        let tol = Tolerance::default();
        // Multi-shell body: one shell at [0, 10]^3 and a second shell far away at [100, 110]^3.
        let first_shell = box_at(10.0, 10.0, 10.0, 5.0, 5.0, 5.0);
        let far_shell = box_at(10.0, 10.0, 10.0, 105.0, 105.0, 105.0);
        let multi_body = crate::fuse::general_fuse(
            &first_shell,
            &far_shell,
            crate::BooleanOperation::Union,
            tol,
        )
        .expect("disjoint union")
        .body;
        // Enclosing box spans [-5, 15]^3: encloses the first shell completely with no overlapping
        // face AABBs, while neither overall AABB contains the other.
        let enclosing = box_at(20.0, 20.0, 20.0, 5.0, 5.0, 5.0);
        let bodies: Vec<(String, &Body)> = vec![
            ("a_multi".to_owned(), &multi_body),
            ("b_enclosing".to_owned(), &enclosing),
        ];
        let mates = vec![("a_multi".to_owned(), "b_enclosing".to_owned())];
        let fast = assembly_connectivity_fast_with_mates(&bodies, &[], &mates, tol, 1e-3);
        assert_eq!(fast.component_count, 1);
        assert_eq!(fast.touching_body_count, 2);
        assert!(fast.mated_with_air_gap.is_empty());
        assert!(fast.mated_unverified.is_empty());
    }
}
