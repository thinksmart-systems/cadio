//! Pairwise assembly contact graph classification over exact B-Rep bodies.
//!
//! Classifies every unique pair of placed bodies into:
//! - [`ContactState::Intersecting`]: shared volume exceeds `overlap_tol`, with volume and optional bounding depth.
//! - [`ContactState::Contact`]: non-overlapping with exact minimum gap `<= contact_tol`.
//! - [`ContactState::NearGap`]: `contact_tol < gap <= near_tol` (likely unintentional misalignment).
//! - [`ContactState::Disjoint`]: `gap > near_tol`.
//! - [`ContactState::Unverified`]: distance or interference could not be determined.

#[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
use std::sync::atomic::{AtomicUsize, Ordering};

use cadio_model::Tolerance;
use serde::{Deserialize, Serialize};

use crate::interference::IndexedBody;
use crate::spatial::Aabb3;

mod connectivity;
mod graph;

pub use connectivity::{
    assembly_connectivity, assembly_connectivity_fast, assembly_connectivity_fast_with_mates,
    assembly_connectivity_with_mates,
};
pub use graph::{assembly_contact_graph, assembly_contact_graph_filtered};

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

pub(super) fn warm_indexed_bounds(indexed: &[IndexedBody<'_>], tolerance: Tolerance) {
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

pub(super) fn aabb_distance(a: Aabb3, b: Aabb3) -> f64 {
    let dx = (a.min.x - b.max.x).max(b.min.x - a.max.x).max(0.0);
    let dy = (a.min.y - b.max.y).max(b.min.y - a.max.y).max(0.0);
    let dz = (a.min.z - b.max.z).max(b.min.z - a.max.z).max(0.0);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

pub(super) fn clean_gap(v: f64) -> f64 {
    if v.abs() < 1e-12 { 0.0 } else { v.max(0.0) }
}

#[cfg(test)]
mod tests;
