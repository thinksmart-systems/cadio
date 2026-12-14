//! Pairwise assembly contact graph classification over exact B-Rep bodies.
//!
//! Classifies every unique pair of placed bodies into:
//! - [`ContactState::Intersecting`]: shared volume exceeds `overlap_tol`, with overlap volume and depth.
//! - [`ContactState::Contact`]: non-overlapping with exact minimum gap `<= contact_tol`.
//! - [`ContactState::NearGap`]: `contact_tol < gap <= near_tol` (likely unintentional misalignment).
//! - [`ContactState::Disjoint`]: `gap > near_tol`.

use cadio_model::{Body, Face, Tolerance};
use serde::{Deserialize, Serialize};

use crate::facts::compute_body_aabb;
use crate::gap::bodies_gap;
use crate::interference::{ExactHit, exact_interference};
use crate::spatial::Aabb3;

/// Classification of the geometric relationship between two placed bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ContactState {
    Intersecting,
    Contact,
    NearGap,
    Disjoint,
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
    /// Minimum bounding penetration depth when `state == ContactState::Intersecting`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlap_depth: Option<f64>,
    /// `true` when overlap volume/depth came from the ray-grid fallback rather than an exact boolean solid.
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

/// Classify every unique pair of placed bodies in `bodies`.
pub fn assembly_contact_graph(
    bodies: &[(String, &Body)],
    tolerance: Tolerance,
    contact_tols: ContactTolerances,
) -> ContactGraph {
    let aabbs: Vec<Option<Aabb3>> = bodies
        .iter()
        .map(|(_, body)| {
            let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
            compute_body_aabb(body, &faces, tolerance)
        })
        .collect();

    let mut pairs = Vec::new();
    for i in 0..bodies.len() {
        for j in (i + 1)..bodies.len() {
            let (id_a, body_a) = &bodies[i];
            let (id_b, body_b) = &bodies[j];
            let (a_name, b_name, left_body, right_body, left_box, right_box) = if id_a <= id_b {
                (
                    id_a.clone(),
                    id_b.clone(),
                    *body_a,
                    *body_b,
                    aabbs[i],
                    aabbs[j],
                )
            } else {
                (
                    id_b.clone(),
                    id_a.clone(),
                    *body_b,
                    *body_a,
                    aabbs[j],
                    aabbs[i],
                )
            };

            let edge = classify_pair(
                a_name,
                b_name,
                left_body,
                right_body,
                left_box,
                right_box,
                tolerance,
                contact_tols,
            );
            pairs.push(edge);
        }
    }

    pairs.sort_by(|x, y| x.a.cmp(&y.a).then_with(|| x.b.cmp(&y.b)));
    ContactGraph {
        body_count: bodies.len(),
        pairs,
    }
}

#[allow(clippy::too_many_arguments)]
fn classify_pair(
    a: String,
    b: String,
    body_a: &Body,
    body_b: &Body,
    box_a: Option<Aabb3>,
    box_b: Option<Aabb3>,
    tolerance: Tolerance,
    contact_tols: ContactTolerances,
) -> ContactEdge {
    let aabb_gap = match (box_a, box_b) {
        (Some(ba), Some(bb)) => aabb_distance(ba, bb),
        _ => 0.0,
    };

    // Broad-phase fast path: AABBs separated beyond max(near_tol, contact_tol) cannot intersect or near-gap.
    // Report explicitly that `gap` is an AABB lower bound rather than an exact surface distance.
    let broad_tol = contact_tols.near_tol.max(contact_tols.contact_tol);
    if aabb_gap > broad_tol {
        return ContactEdge {
            a,
            b,
            state: ContactState::Disjoint,
            gap: clean_gap(aabb_gap),
            gap_is_lower_bound: true,
            overlap_volume: None,
            overlap_depth: None,
            overlap_approximate: false,
            overlap_resolution: None,
        };
    }

    let (exact_gap, gap_is_lower_bound) = match bodies_gap(body_a, body_b, tolerance) {
        Ok(g) => (g.distance, false),
        Err(_) => (aabb_gap, true),
    };

    if exact_gap <= contact_tols.contact_tol {
        if let Ok(Some(hit)) = exact_interference(body_a, body_b, tolerance)
            && hit.overlap_volume > contact_tols.overlap_tol
        {
            let depth = estimate_overlap_depth(&hit, box_a, box_b, tolerance);
            return ContactEdge {
                a,
                b,
                state: ContactState::Intersecting,
                gap: 0.0,
                gap_is_lower_bound: false,
                overlap_volume: Some(hit.overlap_volume),
                overlap_depth: depth,
                overlap_approximate: hit.fallback_used || hit.shared_body.is_none(),
                overlap_resolution: hit.resolution,
            };
        }
        return ContactEdge {
            a,
            b,
            state: ContactState::Contact,
            gap: clean_gap(exact_gap),
            gap_is_lower_bound,
            overlap_volume: None,
            overlap_depth: None,
            overlap_approximate: false,
            overlap_resolution: None,
        };
    }

    if exact_gap <= contact_tols.near_tol {
        return ContactEdge {
            a,
            b,
            state: ContactState::NearGap,
            gap: clean_gap(exact_gap),
            gap_is_lower_bound,
            overlap_volume: None,
            overlap_depth: None,
            overlap_approximate: false,
            overlap_resolution: None,
        };
    }

    ContactEdge {
        a,
        b,
        state: ContactState::Disjoint,
        gap: clean_gap(exact_gap),
        gap_is_lower_bound,
        overlap_volume: None,
        overlap_depth: None,
        overlap_approximate: false,
        overlap_resolution: None,
    }
}

fn estimate_overlap_depth(
    hit: &ExactHit,
    box_a: Option<Aabb3>,
    box_b: Option<Aabb3>,
    tolerance: Tolerance,
) -> Option<f64> {
    if let Some(shared) = hit.shared_body.as_ref() {
        let faces: Vec<&Face> = shared.shells.iter().flat_map(|s| &s.faces).collect();
        if let Some(sb) = compute_body_aabb(shared, &faces, tolerance) {
            let dx = (sb.max.x - sb.min.x).max(0.0);
            let dy = (sb.max.y - sb.min.y).max(0.0);
            let dz = (sb.max.z - sb.min.z).max(0.0);
            return Some(dx.min(dy).min(dz));
        }
    }
    let (Some(ba), Some(bb)) = (box_a, box_b) else {
        return None;
    };
    let dx = (ba.max.x.min(bb.max.x) - ba.min.x.max(bb.min.x)).max(0.0);
    let dy = (ba.max.y.min(bb.max.y) - ba.min.y.max(bb.min.y)).max(0.0);
    let dz = (ba.max.z.min(bb.max.z) - ba.min.z.max(bb.min.z)).max(0.0);
    Some(dx.min(dy).min(dz))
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
}
