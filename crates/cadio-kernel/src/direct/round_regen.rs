//! Constant-radius fillet and constant-distance chamfer preservation across direct face edits.
//!
//! Strips adjacent constant-radius edge fillets (single edges, multi-edge chains, closed loops,
//! and 3-edge corners), closed toroidal rim fillets, conical rim chamfers, and planar edge/corner
//! chamfers back to exact analytical sharp intersections before a direct surface edit, then
//! analytically regenerates them and restores topological lineage.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, Builder, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Point3, Sense, SurfaceDef,
    Tolerance, TopologyJournal, Vector3, Vertex,
};

use crate::blend;
use crate::error::KernelError;
use crate::pcurve::fill_pcurves;
use crate::recognition;

use super::delete::{prune_unreferenced_entities, recompute_touched_edges_and_pcurves};
use super::edge_curves::update_face_domains;
use super::round_regen_rims::{detect_circular_rim_rounds, strip_circular_rim_round};
use super::rounds;
use super::surface::solve_vertex_intersection;
use super::validation::validate_body;
use super::{Adjacency, find_face, journal_id_diff, unsupported};

/// The geometric kind of a preserved round.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum RoundKind {
    Fillet,
    Chamfer,
}

/// One preserved round strip or circular rim recorded before stripping.
#[derive(Clone, Debug)]
pub(crate) enum PreservedRound {
    /// One or more straight/curved edge blends between pairs of support faces, grouped so
    /// connected chains, loops, and corners regenerate in a single `blend` call.
    EdgeGroup {
        kind: RoundKind,
        size: f64,
        support_pairs: Vec<[EntityId; 2]>,
    },
    /// A closed circular rim fillet (torus) or chamfer (cone) between one planar face and one or
    /// more coaxial cylindrical faces.
    CircularRim {
        kind: RoundKind,
        size: f64,
        plane_face: EntityId,
        cyl_faces: Vec<EntityId>,
    },
}

/// Policy controlling whether planar chamfers are stripped & regenerated or left for topology
/// collapse evolution.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ChamferPolicy {
    /// Preserve fillets only (used by `draft_faces` so inward draft still evolves collapsed
    /// planar chamfers).
    FilletsOnly,
    /// Preserve both fillets and chamfers; when `inward_offset` is `Some(d)` with `d < 0.0`,
    /// skip planar chamfers whose inward setback on an edited support is `<= -d` so inward
    /// `offset_faces` continues to collapse them into sharp edges.
    FilletsAndChamfers { inward_offset: Option<f64> },
}

/// Strip every constant-radius fillet / constant-distance chamfer touching `edited_faces` (without
/// stripping any round whose own faces are explicitly selected in `edited_faces`).
pub(crate) fn prepare_round_preserving_edit(
    body: &Body,
    edited_faces: &[EntityId],
    policy: ChamferPolicy,
    tol: Tolerance,
) -> Result<(Body, Vec<PreservedRound>), KernelError> {
    let edited_set: BTreeSet<EntityId> = edited_faces.iter().copied().collect();
    let mut cur = body.clone();
    let mut preserved: Vec<PreservedRound> = Vec::new();

    // 1. Strip closed toroidal rim fillets and conical rim chamfers touching `edited_set`.
    let include_chamfers = matches!(policy, ChamferPolicy::FilletsAndChamfers { .. });
    let rims = detect_circular_rim_rounds(&cur, &edited_set, include_chamfers, tol);
    for rim in rims {
        if let Ok(next) = strip_circular_rim_round(&cur, &rim, tol) {
            cur = next;
            preserved.push(PreservedRound::CircularRim {
                kind: rim.kind,
                size: rim.size,
                plane_face: rim.plane_face,
                cyl_faces: rim.cyl_faces,
            });
        }
    }

    // 2. Strip edge fillet & planar chamfer networks (single strips, multi-edge chains, closed
    // loops, and 3-edge corners) touching `edited_set`.
    let networks = detect_edge_round_networks(&cur, &edited_set, policy, tol);
    for network in networks {
        if let Ok(next) = strip_round_network(&cur, &network, tol) {
            cur = next;
            preserved.extend(group_strips_into_preserved(&network.strips, tol));
        }
    }

    Ok((cur, preserved))
}

/// Regenerate all preserved rounds analytically on `edited`, restore original topological
/// identities, validate the finished solid, and compute the net `TopologyJournal`.
pub(crate) fn reapply_preserved_rounds(
    original: &Body,
    mut cur: Body,
    preserved: &[PreservedRound],
    tol: Tolerance,
) -> Result<(Body, TopologyJournal), KernelError> {
    if preserved.is_empty() {
        let journal = journal_id_diff(original, &cur);
        return Ok((cur, journal));
    }
    let retained = rounds::faces(&cur);

    // Coalesce edge groups that share the same `(kind, size)` across separately-stripped
    // components (e.g., two fillets on opposite edges of a moved step wall) so they regenerate
    // together if they now meet or stay independent cleanly.
    let mut edge_groups: Vec<(RoundKind, f64, Vec<[EntityId; 2]>)> = Vec::new();
    let mut rim_groups: Vec<(RoundKind, f64, EntityId, Vec<EntityId>)> = Vec::new();
    let size_tol = tol.linear();
    for item in preserved {
        match item {
            PreservedRound::EdgeGroup {
                kind,
                size,
                support_pairs,
            } => {
                if let Some((_, _, pairs)) = edge_groups
                    .iter_mut()
                    .find(|(k, s, _)| *k == *kind && (*s - *size).abs() <= size_tol)
                {
                    for pair in support_pairs {
                        if !pairs.contains(pair) {
                            pairs.push(*pair);
                        }
                    }
                } else {
                    edge_groups.push((*kind, *size, support_pairs.clone()));
                }
            }
            PreservedRound::CircularRim {
                kind,
                size,
                plane_face,
                cyl_faces,
            } => {
                rim_groups.push((*kind, *size, *plane_face, cyl_faces.clone()));
            }
        }
    }

    // Apply larger sizes first when multiple radii coexist.
    edge_groups.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    for (kind, size, support_pairs) in &edge_groups {
        let adj = Adjacency::build(&cur);
        let mut edges: Vec<EntityId> = Vec::new();
        for pair in support_pairs {
            let found: Vec<EntityId> = adj
                .edge_faces
                .iter()
                .filter(|(_, users)| {
                    users.len() == 2
                        && ((users[0] == pair[0] && users[1] == pair[1])
                            || (users[0] == pair[1] && users[1] == pair[0]))
                })
                .map(|(eid, _)| *eid)
                .collect();
            if found.is_empty() {
                return Err(unsupported(
                    "the edited supports no longer share a round edge",
                ));
            }
            for eid in found {
                if !edges.contains(&eid) {
                    edges.push(eid);
                }
            }
        }
        cur = match kind {
            RoundKind::Fillet => blend::fillet_edges(&cur, &edges, *size, tol)?.body,
            RoundKind::Chamfer => blend::chamfer_edges(&cur, &edges, *size, tol)?.body,
        };
    }

    for (kind, size, plane_face, cyl_faces) in &rim_groups {
        let adj = Adjacency::build(&cur);
        let cyl_set: BTreeSet<EntityId> = cyl_faces.iter().copied().collect();
        let edges: Vec<EntityId> = adj
            .edge_faces
            .iter()
            .filter(|(_, users)| {
                users.len() == 2
                    && ((users[0] == *plane_face && cyl_set.contains(&users[1]))
                        || (users[1] == *plane_face && cyl_set.contains(&users[0])))
            })
            .map(|(eid, _)| *eid)
            .collect();
        if edges.is_empty() {
            return Err(unsupported(
                "the edited supports no longer share a circular rim edge",
            ));
        }
        cur = match kind {
            RoundKind::Fillet => blend::fillet_edges(&cur, &edges, *size, tol)?.body,
            RoundKind::Chamfer => blend::chamfer_edges(&cur, &edges, *size, tol)?.body,
        };
    }

    rounds::restore(original, &retained, &mut cur)?;
    validate_body(&cur)?;
    let journal = journal_id_diff(original, &cur);
    Ok((cur, journal))
}

// -------------------------------------------------------------------------------------------------
// Part 2: Edge & corner round networks (single strips, chains, loops, 3-edge corners)
// -------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct StripCandidate {
    face_id: EntityId,
    kind: RoundKind,
    size: f64,
    supports: [EntityId; 2],
}

struct RoundNetwork {
    strips: Vec<StripCandidate>,
    corners: BTreeSet<EntityId>,
}

fn detect_edge_round_networks(
    body: &Body,
    edited_set: &BTreeSet<EntityId>,
    policy: ChamferPolicy,
    tol: Tolerance,
) -> Vec<RoundNetwork> {
    let Ok(report) = recognition::recognize_features(body, tol) else {
        return Vec::new();
    };
    let adj = Adjacency::build(body);
    let lin_tol = tol.linear().max(1e-5);

    // 1. Collect cylindrical fillet strip faces from recognition.
    let mut strip_map: BTreeMap<EntityId, StripCandidate> = BTreeMap::new();
    for fillet in &report.fillets {
        for &fid in &fillet.faces {
            if edited_set.contains(&fid) {
                continue;
            }
            let Ok(face) = find_face(body, fid) else {
                continue;
            };
            if !matches!(
                body.surface(face.surface),
                Some(SurfaceDef::Cylinder { .. })
            ) {
                continue;
            }
            let Some(supports) =
                extract_fillet_strip_supports(body, face, &adj, &fillet.support_faces, tol)
            else {
                continue;
            };
            strip_map.insert(
                fid,
                StripCandidate {
                    face_id: fid,
                    kind: RoundKind::Fillet,
                    size: fillet.radius,
                    supports,
                },
            );
        }
    }

    // 2. Collect equal-distance planar chamfer strip faces if policy permits. Using the exact
    //    support-normal bisector + equal-setback condition catches single strips, chains, AND
    //    3-edge corner chamfers while never misclassifying box support faces (`Top`/`Right`/`Front`)
    //    whose two adjacent chamfer faces have bevel angle 45°.
    if let ChamferPolicy::FilletsAndChamfers { inward_offset } = policy {
        let parallel_tol = tol.angular().max(1e-3);
        let bisector_ang_tol = tol.angular();
        let min_bevel = 5.0_f64.to_radians();
        let max_bevel = 85.0_f64.to_radians();
        for shell in &body.shells {
            for face in &shell.faces {
                if edited_set.contains(&face.id) || strip_map.contains_key(&face.id) {
                    continue;
                }
                let Some(SurfaceDef::Plane { normal: fn0, .. }) = body.surface(face.surface) else {
                    continue;
                };
                let Some(fn_u) = fn0.normalized() else {
                    continue;
                };
                let n_self = fn_u * face.sense.sign();
                let mut plane_neighbors: Vec<(EntityId, Vector3)> = Vec::new();
                for eid in face_edge_ids(face) {
                    let Some(users) = adj.edge_faces.get(&eid) else {
                        continue;
                    };
                    for &other in users {
                        if other == face.id || plane_neighbors.iter().any(|(id, _)| *id == other) {
                            continue;
                        }
                        let Ok(oface) = find_face(body, other) else {
                            continue;
                        };
                        let Some(SurfaceDef::Plane { normal: on0, .. }) =
                            body.surface(oface.surface)
                        else {
                            continue;
                        };
                        let Some(on_u) = on0.normalized() else {
                            continue;
                        };
                        let n_other = on_u * oface.sense.sign();
                        let angle = n_self.dot(n_other).clamp(-1.0, 1.0).acos();
                        let bevel = if angle > std::f64::consts::FRAC_PI_2 {
                            std::f64::consts::PI - angle
                        } else {
                            angle
                        };
                        if bevel > min_bevel && bevel < max_bevel {
                            plane_neighbors.push((other, n_other));
                        }
                    }
                }
                // Find a unique pair of non-parallel plane neighbors whose bisector equals `n_self`
                // and whose setbacks along the sharp edge are equal.
                let mut found: Option<([EntityId; 2], f64)> = None;
                let mut ambiguous = false;
                for i in 0..plane_neighbors.len() {
                    for j in (i + 1)..plane_neighbors.len() {
                        let (id_a, na) = plane_neighbors[i];
                        let (id_b, nb) = plane_neighbors[j];
                        if na.dot(nb).abs() > 1.0 - parallel_tol {
                            continue;
                        }
                        let Some(bisector) = (na + nb).normalized() else {
                            continue;
                        };
                        if bisector.dot(n_self).abs().clamp(0.0, 1.0).acos() > bisector_ang_tol {
                            continue;
                        }
                        let mut supports = [id_a, id_b];
                        if supports[0] > supports[1] {
                            supports.swap(0, 1);
                        }
                        if let Some(size) =
                            compute_planar_chamfer_size(body, face.id, supports, &adj, tol)
                        {
                            if found.is_some() {
                                ambiguous = true;
                            } else {
                                found = Some((supports, size));
                            }
                        }
                    }
                }
                if ambiguous {
                    continue;
                }
                if let Some((supports, size)) = found {
                    if let Some(dist) = inward_offset
                        && dist < 0.0
                        && inward_offset_swallows_chamfer(
                            body, face.id, supports, edited_set, -dist, &adj, lin_tol,
                        )
                    {
                        continue;
                    }
                    strip_map.insert(
                        face.id,
                        StripCandidate {
                            face_id: face.id,
                            kind: RoundKind::Chamfer,
                            size,
                            supports,
                        },
                    );
                }
            }
        }
    }

    // Drop any face falsely matched as a chamfer between two opposite chamfer strips (e.g. a wall
    // bordered by two parallel bevels whose own supports are both in `strip_map`).
    let initial_strips: BTreeSet<EntityId> = strip_map.keys().copied().collect();
    strip_map.retain(|_, s| {
        !(initial_strips.contains(&s.supports[0]) && initial_strips.contains(&s.supports[1]))
    });

    if strip_map.is_empty() {
        return Vec::new();
    }

    // 3. Identify corner patches (spherical / NURBS / triangular chamfer corners) AND planar
    //    `MidFaceCap` end-caps on concave/setback blends (3-edge planar triangles bounded by one
    //    strip end-arc + two `CapLeg` edges on that strip's two supports).
    let mut corner_map: BTreeMap<EntityId, RoundKind> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            if strip_map.contains_key(&face.id) {
                continue;
            }
            let edges = face_edge_ids(face);
            if edges.len() < 3 {
                continue;
            }
            let mut neighbor_strips: Vec<&StripCandidate> = Vec::new();
            let mut non_strip_neighbors: Vec<EntityId> = Vec::new();
            for eid in &edges {
                let Some(users) = adj.edge_faces.get(eid) else {
                    continue;
                };
                for &other in users {
                    if other == face.id {
                        continue;
                    }
                    if let Some(sc) = strip_map.get(&other) {
                        neighbor_strips.push(sc);
                    } else {
                        non_strip_neighbors.push(other);
                    }
                }
            }
            // Planar MidFaceCap / TangentCap: 3 edges touching 1 strip + either its 2 supports OR
            // 2 coplanar cap faces lying in the exact same plane as `face` (split boolean caps).
            if let Some(SurfaceDef::Plane {
                origin: cap_o,
                normal: cap_n,
            }) = body.surface(face.surface)
                && edges.len() == 3
                && neighbor_strips.len() == 1
                && non_strip_neighbors.len() == 2
            {
                let sc = neighbor_strips[0];
                let mut ns = [non_strip_neighbors[0], non_strip_neighbors[1]];
                if ns[0] > ns[1] {
                    ns.swap(0, 1);
                }
                let coplanar_with_cap = cap_n.normalized().is_some_and(|cn| {
                    ns.iter().all(|&nid| {
                        find_face(body, nid).ok().is_some_and(|nf| {
                            matches!(
                                body.surface(nf.surface),
                                Some(SurfaceDef::Plane { origin: no, normal: nn })
                                    if nn.normalized().is_some_and(|nnu| {
                                        nnu.dot(cn).abs() >= 1.0 - tol.angular().max(1e-3)
                                            && (*no - *cap_o).dot(cn).abs() <= lin_tol * 50.0
                                    })
                            )
                        })
                    })
                });
                if ns == sc.supports || coplanar_with_cap {
                    corner_map.insert(face.id, sc.kind);
                    continue;
                }
            }
            if neighbor_strips.len() < 3 {
                continue;
            }
            let all_fillets = neighbor_strips.iter().all(|s| s.kind == RoundKind::Fillet);
            let all_chamfers = neighbor_strips.iter().all(|s| s.kind == RoundKind::Chamfer);
            match body.surface(face.surface) {
                Some(SurfaceDef::Sphere { radius, .. })
                    if all_fillets && non_strip_neighbors.is_empty() =>
                {
                    if neighbor_strips
                        .iter()
                        .all(|s| (s.size - *radius).abs() <= lin_tol * 50.0 * (1.0 + *radius))
                    {
                        corner_map.insert(face.id, RoundKind::Fillet);
                    }
                }
                Some(SurfaceDef::Nurbs(_)) if all_fillets && non_strip_neighbors.len() <= 1 => {
                    corner_map.insert(face.id, RoundKind::Fillet);
                }
                Some(SurfaceDef::Plane { .. })
                    if all_chamfers && non_strip_neighbors.is_empty() =>
                {
                    corner_map.insert(face.id, RoundKind::Chamfer);
                }
                _ => {}
            }
        }
    }

    // 4. Filter out any strip whose recorded supports actually included a corner patch, and drop
    //    any strip that doesn't have 2 valid non-round support faces.
    let all_round_ids: BTreeSet<EntityId> =
        strip_map.keys().chain(corner_map.keys()).copied().collect();
    strip_map.retain(|_, s| {
        !all_round_ids.contains(&s.supports[0]) && !all_round_ids.contains(&s.supports[1])
    });

    // 5. Partition `all_round_ids` into connected components via shared edges between round faces.
    let valid_round_ids: BTreeSet<EntityId> =
        strip_map.keys().chain(corner_map.keys()).copied().collect();
    let mut visited: BTreeSet<EntityId> = BTreeSet::new();
    let mut networks: Vec<RoundNetwork> = Vec::new();

    for &start in &valid_round_ids {
        if !visited.insert(start) {
            continue;
        }
        let mut comp: Vec<EntityId> = vec![start];
        let mut queue: Vec<EntityId> = vec![start];
        while let Some(curr) = queue.pop() {
            let Ok(face) = find_face(body, curr) else {
                continue;
            };
            for eid in face_edge_ids(face) {
                let Some(users) = adj.edge_faces.get(&eid) else {
                    continue;
                };
                for &other in users {
                    if other != curr && valid_round_ids.contains(&other) && visited.insert(other) {
                        comp.push(other);
                        queue.push(other);
                    }
                }
            }
        }

        // Never strip a component if any of its own faces are explicitly edited.
        if comp.iter().any(|fid| edited_set.contains(fid)) {
            continue;
        }
        let mut strips: Vec<StripCandidate> = Vec::new();
        let mut corners: BTreeSet<EntityId> = BTreeSet::new();
        for fid in comp {
            if let Some(sc) = strip_map.get(&fid) {
                strips.push(sc.clone());
            } else if corner_map.contains_key(&fid) {
                corners.insert(fid);
            }
        }
        if strips.is_empty() {
            continue;
        }
        // Only strip components where at least one strip has a support face in `edited_set`.
        let touches_edited = strips
            .iter()
            .any(|s| edited_set.contains(&s.supports[0]) || edited_set.contains(&s.supports[1]));
        if !touches_edited {
            continue;
        }
        networks.push(RoundNetwork { strips, corners });
    }

    networks
}

/// Find the 2 distinct tangent support faces of a cylindrical fillet strip `face`.
fn extract_fillet_strip_supports(
    body: &Body,
    face: &Face,
    adj: &Adjacency,
    recognized_supports: &[EntityId],
    tol: Tolerance,
) -> Option<[EntityId; 2]> {
    let surf = body.surface(face.surface)?;
    let cos_thresh = tol.angular().max(1e-3).cos();
    let mut tangent_non_sphere: BTreeSet<EntityId> = BTreeSet::new();

    for eid in face_edge_ids(face) {
        let users = adj.edge_faces.get(&eid)?;
        let edge = body.edge(eid)?;
        let curve = body.curve(edge.curve)?;
        let mid = curve.point_at(0.5);
        let n_self = surface_outward_normal(surf, face.sense, mid)?;
        for &other in users {
            if other == face.id {
                continue;
            }
            let oface = find_face(body, other).ok()?;
            let osurf = body.surface(oface.surface)?;
            if matches!(osurf, SurfaceDef::Sphere { .. }) {
                continue;
            }
            let n_other = surface_outward_normal(osurf, oface.sense, mid)?;
            if n_self.dot(n_other) >= cos_thresh {
                tangent_non_sphere.insert(other);
            }
        }
    }

    // Prefer faces already confirmed by recognition if more than 2 tangent candidates appear.
    let candidates: Vec<EntityId> = if tangent_non_sphere.len() == 2 {
        tangent_non_sphere.into_iter().collect()
    } else {
        let filtered: Vec<EntityId> = tangent_non_sphere
            .into_iter()
            .filter(|id| recognized_supports.contains(id))
            .collect();
        if filtered.len() == 2 {
            filtered
        } else {
            return None;
        }
    };

    let mut pair = [candidates[0], candidates[1]];
    if pair[0] > pair[1] {
        pair.swap(0, 1);
    }
    Some(pair)
}

fn compute_planar_chamfer_size(
    body: &Body,
    chamfer_face_id: EntityId,
    supports: [EntityId; 2],
    adj: &Adjacency,
    tol: Tolerance,
) -> Option<f64> {
    let f0 = find_face(body, supports[0]).ok()?;
    let f1 = find_face(body, supports[1]).ok()?;
    let SurfaceDef::Plane {
        origin: o0,
        normal: n0,
    } = *body.surface(f0.surface)?
    else {
        return None;
    };
    let SurfaceDef::Plane {
        origin: o1,
        normal: n1,
    } = *body.surface(f1.surface)?
    else {
        return None;
    };
    let (line_pt, line_dir) =
        intersect_two_planes_line(o0, n0.normalized()?, o1, n1.normalized()?)?;
    let cface = find_face(body, chamfer_face_id).ok()?;

    let mut d0: Option<f64> = None;
    let mut d1: Option<f64> = None;
    for eid in face_edge_ids(cface) {
        let users = adj.edge_faces.get(&eid)?;
        let mid = body
            .edge(eid)
            .and_then(|e| body.curve(e.curve))
            .map(|c| c.point_at(0.5))?;
        let off = mid - line_pt;
        let dist = (off - line_dir * off.dot(line_dir)).length();
        if users.contains(&supports[0]) {
            d0 = Some(dist);
        } else if users.contains(&supports[1]) {
            d1 = Some(dist);
        }
    }
    let lin_tol = tol.linear();
    let (a, b) = (d0?, d1?);
    if a <= lin_tol || b <= lin_tol {
        return None;
    }
    // Equal-distance chamfer check within modeling tolerance (do not average genuinely
    // asymmetric chamfers with nearby setbacks such as 2.0 vs 2.01).
    if (a - b).abs() > lin_tol * 2.0 {
        return None;
    }
    Some(0.5 * (a + b))
}

fn inward_offset_swallows_chamfer(
    body: &Body,
    chamfer_face_id: EntityId,
    supports: [EntityId; 2],
    edited_set: &BTreeSet<EntityId>,
    inward_mag: f64,
    adj: &Adjacency,
    lin_tol: f64,
) -> bool {
    let Ok(cface) = find_face(body, chamfer_face_id) else {
        return false;
    };
    for (idx, &sup_id) in supports.iter().enumerate() {
        if !edited_set.contains(&sup_id) {
            continue;
        }
        let other_id = supports[1 - idx];
        let Ok(sup_face) = find_face(body, sup_id) else {
            continue;
        };
        let Some(SurfaceDef::Plane { origin, normal }) = body.surface(sup_face.surface) else {
            continue;
        };
        let Some(n) = normal.normalized() else {
            continue;
        };
        let outward = if sup_face.sense == Sense::Forward {
            n
        } else {
            n * -1.0
        };
        // Measure depth of the chamfer's far trim edge (on `other_id`) behind `sup_face`.
        for eid in face_edge_ids(cface) {
            let Some(users) = adj.edge_faces.get(&eid) else {
                continue;
            };
            if !users.contains(&other_id) {
                continue;
            }
            let Some(mid) = body
                .edge(eid)
                .and_then(|e| body.curve(e.curve))
                .map(|c| c.point_at(0.5))
            else {
                continue;
            };
            let depth = (*origin - mid).dot(outward);
            if depth > lin_tol && inward_mag >= depth - lin_tol * 10.0 {
                return true;
            }
        }
    }
    false
}

fn strip_round_network(
    body: &Body,
    network: &RoundNetwork,
    tol: Tolerance,
) -> Result<Body, KernelError> {
    let adj = Adjacency::build(body);
    let mut r_set: BTreeSet<EntityId> = network.corners.clone();
    let mut strip_by_id: BTreeMap<EntityId, &StripCandidate> = BTreeMap::new();
    for s in &network.strips {
        r_set.insert(s.face_id);
        strip_by_id.insert(s.face_id, s);
    }

    // Partition every edge touching `r_set` into support trim edges vs cross-round edges.
    let mut r_edges: BTreeSet<EntityId> = BTreeSet::new();
    let mut trim_edges: BTreeMap<EntityId, ([EntityId; 2], EntityId)> = BTreeMap::new();
    let mut cross_edges: BTreeSet<EntityId> = BTreeSet::new();
    let mut v_del: BTreeSet<EntityId> = BTreeSet::new();

    for (eid, users) in &adj.edge_faces {
        if !users.iter().any(|f| r_set.contains(f)) {
            continue;
        }
        r_edges.insert(*eid);
        if let Some(edge) = body.edge(*eid) {
            v_del.insert(edge.vertices[0]);
            v_del.insert(edge.vertices[1]);
        }
        if users.len() == 2 {
            let (a, b) = (users[0], users[1]);
            let classified_trim = if let Some(sc) = strip_by_id.get(&a)
                && !r_set.contains(&b)
                && sc.supports.contains(&b)
            {
                Some((sc.supports, sc.face_id))
            } else if let Some(sc) = strip_by_id.get(&b)
                && !r_set.contains(&a)
                && sc.supports.contains(&a)
            {
                Some((sc.supports, sc.face_id))
            } else {
                None
            };
            if let Some(info) = classified_trim {
                trim_edges.insert(*eid, info);
            } else {
                cross_edges.insert(*eid);
            }
        } else {
            cross_edges.insert(*eid);
        }
    }

    // Union-Find over `v_del` using `cross_edges` to form sharp-corner vertex clusters.
    let mut parent: BTreeMap<EntityId, EntityId> = v_del.iter().map(|&v| (v, v)).collect();
    fn uf_find(parent: &mut BTreeMap<EntityId, EntityId>, x: EntityId) -> EntityId {
        let p = parent[&x];
        if p == x {
            return x;
        }
        let root = uf_find(parent, p);
        parent.insert(x, root);
        root
    }
    for eid in &cross_edges {
        if let Some(edge) = body.edge(*eid) {
            let ra = uf_find(&mut parent, edge.vertices[0]);
            let rb = uf_find(&mut parent, edge.vertices[1]);
            if ra != rb {
                let (keep, drop) = if ra < rb { (ra, rb) } else { (rb, ra) };
                parent.insert(drop, keep);
            }
        }
    }

    let mut clusters: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
    for &v in &v_del {
        let root = uf_find(&mut parent, v);
        clusters.entry(root).or_default().push(v);
    }

    let max_size = network.strips.iter().map(|s| s.size).fold(0.0f64, f64::max);
    let max_jump = (max_size * 25.0).max(body.extent() * 0.5).max(1.0);

    let mut out = body.clone();
    out.sweep = None;
    let mut builder = next_builder(&out);

    // Solve the exact sharp corner position for each cluster.
    let mut cluster_vertex: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut affected_faces: BTreeSet<EntityId> = BTreeSet::new();
    for (&root, members) in &clusters {
        let mut surv_faces: BTreeSet<EntityId> = BTreeSet::new();
        let mut sum = Vector3::ZERO;
        let mut count = 0usize;
        for &vid in members {
            if let Some(v) = body.vertex(vid) {
                sum = sum + Vector3::from(v.point);
                count += 1;
            }
            if let Some(vfaces) = adj.vertex_faces.get(&vid) {
                for &fid in vfaces {
                    if !r_set.contains(&fid) {
                        surv_faces.insert(fid);
                    }
                }
            }
        }
        if surv_faces.len() < 3 || count == 0 {
            return Err(unsupported(
                "round corner cluster does not have three surviving support surfaces",
            ));
        }
        let seed = Point3::new(
            sum.x / count as f64,
            sum.y / count as f64,
            sum.z / count as f64,
        );
        let mut surfs: Vec<SurfaceDef> = Vec::with_capacity(surv_faces.len());
        for &fid in &surv_faces {
            affected_faces.insert(fid);
            let f = find_face(body, fid)?;
            let s = body
                .surface(f.surface)
                .ok_or(KernelError::InvalidTopology {
                    check: "missing surviving surface",
                })?;
            surfs.push(s.clone());
        }
        let sharp_pt =
            solve_vertex_intersection(seed, &surfs, tol.linear().max(out.tolerance.linear()))?;
        if sharp_pt.distance(seed) > max_jump {
            return Err(unsupported(
                "solved sharp corner lies implausibly far from the stripped round",
            ));
        }
        let sharp_vid = builder.id();
        out.vertices.push(Vertex {
            id: sharp_vid,
            point: sharp_pt,
            tolerance: out.tolerance,
        });
        cluster_vertex.insert(root, sharp_vid);
    }

    let vertex_to_cluster: BTreeMap<EntityId, EntityId> = v_del
        .iter()
        .map(|&v| (v, uf_find(&mut parent, v)))
        .collect();

    // Map `(support_a, support_b, cluster_lo, cluster_hi)` -> newly minted sharp edge ID.
    let mut sharp_edges: BTreeMap<(EntityId, EntityId, EntityId, EntityId), EntityId> =
        BTreeMap::new();
    let mut touched_edges: BTreeSet<EntityId> = BTreeSet::new();

    // Rebuild loops on all surviving faces.
    for shell in &mut out.shells {
        shell.faces.retain(|f| !r_set.contains(&f.id));
        for face in &mut shell.faces {
            let mut face_modified = false;
            for loop_ in &mut face.loops {
                let mut new_coedges: Vec<Coedge> = Vec::with_capacity(loop_.coedges.len());
                for coedge in &loop_.coedges {
                    if cross_edges.contains(&coedge.edge) {
                        face_modified = true;
                        continue;
                    }
                    if let Some(&(supports, _strip_id)) = trim_edges.get(&coedge.edge) {
                        let old_edge =
                            body.edge(coedge.edge).ok_or(KernelError::InvalidTopology {
                                check: "missing trim edge",
                            })?;
                        let (v_from, v_to) = match coedge.sense {
                            Sense::Forward => (old_edge.vertices[0], old_edge.vertices[1]),
                            Sense::Reversed => (old_edge.vertices[1], old_edge.vertices[0]),
                        };
                        let c_from = vertex_to_cluster[&v_from];
                        let c_to = vertex_to_cluster[&v_to];
                        if c_from == c_to {
                            face_modified = true;
                            continue;
                        }
                        let (c_lo, c_hi, new_sense) = if c_from < c_to {
                            (c_from, c_to, Sense::Forward)
                        } else {
                            (c_to, c_from, Sense::Reversed)
                        };
                        let key = (supports[0], supports[1], c_lo, c_hi);
                        let sharp_eid = match sharp_edges.get(&key) {
                            Some(&eid) => eid,
                            None => {
                                let v_lo = cluster_vertex[&c_lo];
                                let v_hi = cluster_vertex[&c_hi];
                                let p_lo = out
                                    .vertices
                                    .iter()
                                    .find(|v| v.id == v_lo)
                                    .map(|v| v.point)
                                    .ok_or(KernelError::InvalidTopology {
                                        check: "missing stripped sharp edge start vertex",
                                    })?;
                                let p_hi = out
                                    .vertices
                                    .iter()
                                    .find(|v| v.id == v_hi)
                                    .map(|v| v.point)
                                    .ok_or(KernelError::InvalidTopology {
                                        check: "missing stripped sharp edge end vertex",
                                    })?;
                                if p_lo.distance(p_hi) <= out.tolerance.linear() {
                                    return Err(KernelError::Degenerate {
                                        what: "stripped sharp edge has zero length",
                                    });
                                }
                                let cref = CurveRef(out.curves.len());
                                out.curves.push(CurveDef::line(p_lo, p_hi));
                                let eid = builder.id();
                                out.edges.push(Edge {
                                    id: eid,
                                    curve: cref,
                                    vertices: [v_lo, v_hi],
                                    tolerance: out.tolerance,
                                });
                                sharp_edges.insert(key, eid);
                                touched_edges.insert(eid);
                                eid
                            }
                        };
                        if new_coedges.last().is_none_or(|prev| prev.edge != sharp_eid) {
                            new_coedges.push(Coedge {
                                edge: sharp_eid,
                                sense: new_sense,
                                pcurve: None,
                            });
                        }
                        face_modified = true;
                    } else {
                        let mut kept = coedge.clone();
                        if let Some(old_edge) = body.edge(coedge.edge)
                            && (v_del.contains(&old_edge.vertices[0])
                                || v_del.contains(&old_edge.vertices[1]))
                        {
                            kept.pcurve = None;
                            face_modified = true;
                        }
                        new_coedges.push(kept);
                    }
                }
                if new_coedges.is_empty() {
                    return Err(unsupported(
                        "stripping round network left an empty loop on a surviving face",
                    ));
                }
                loop_.coedges = new_coedges;
            }
            if face_modified {
                affected_faces.insert(face.id);
            }
        }
    }

    // Remap deleted boundary vertices on surviving edges to the solved sharp corner vertices.
    for edge in &mut out.edges {
        if r_edges.contains(&edge.id) || touched_edges.contains(&edge.id) {
            continue;
        }
        let mut changed = false;
        for v in &mut edge.vertices {
            if let Some(&root) = vertex_to_cluster.get(v) {
                *v = cluster_vertex[&root];
                changed = true;
            }
        }
        if changed {
            if edge.vertices[0] == edge.vertices[1] {
                return Err(unsupported(
                    "stripping round network collapsed a surviving edge",
                ));
            }
            touched_edges.insert(edge.id);
        }
    }

    out.shells.retain(|s| !s.faces.is_empty());
    prune_unreferenced_entities(&mut out);
    recompute_touched_edges_and_pcurves(&mut out, &touched_edges, &affected_faces)?;
    fill_pcurves(&mut out);
    update_face_domains(&mut out, &affected_faces);
    grade_tolerance_order(&mut out);
    validate_body(&out)?;
    Ok(out)
}

/// Locally enforce `tol(vertex) >= tol(edge) >= tol(face)` across `body` without widening
/// `body.tolerance`, so sharp edges/vertices minted against boolean-created faces with elevated
/// tolerances satisfy topology validation.
pub(super) fn grade_tolerance_order(body: &mut Body) {
    let mut face_tol_by_edge: BTreeMap<EntityId, Tolerance> = BTreeMap::new();
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let ftol = face.tolerance.union(body.tolerance);
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            face_tol_by_edge
                .entry(coedge.edge)
                .and_modify(|t| *t = t.union(ftol))
                .or_insert(ftol);
        }
    }
    let mut edge_tol_by_vertex: BTreeMap<EntityId, Tolerance> = BTreeMap::new();
    for edge in &mut body.edges {
        let mut etol = edge.tolerance.union(body.tolerance);
        if let Some(&ftol) = face_tol_by_edge.get(&edge.id) {
            etol = etol.union(ftol);
        }
        edge.tolerance = etol;
        for vid in edge.vertices {
            edge_tol_by_vertex
                .entry(vid)
                .and_modify(|t| *t = t.union(etol))
                .or_insert(etol);
        }
    }
    for vertex in &mut body.vertices {
        let mut vtol = vertex.tolerance.union(body.tolerance);
        if let Some(&etol) = edge_tol_by_vertex.get(&vertex.id) {
            vtol = vtol.union(etol);
        }
        vertex.tolerance = vtol;
    }
}

fn group_strips_into_preserved(strips: &[StripCandidate], tol: Tolerance) -> Vec<PreservedRound> {
    let size_tol = tol.linear();
    let mut groups: Vec<(RoundKind, f64, Vec<[EntityId; 2]>)> = Vec::new();
    for strip in strips {
        if let Some((_, _, pairs)) = groups
            .iter_mut()
            .find(|(k, s, _)| *k == strip.kind && (*s - strip.size).abs() <= size_tol)
        {
            if !pairs.contains(&strip.supports) {
                pairs.push(strip.supports);
            }
        } else {
            groups.push((strip.kind, strip.size, vec![strip.supports]));
        }
    }
    groups
        .into_iter()
        .map(|(kind, size, support_pairs)| PreservedRound::EdgeGroup {
            kind,
            size,
            support_pairs,
        })
        .collect()
}

// -------------------------------------------------------------------------------------------------
// Local geometry & topology helpers
// -------------------------------------------------------------------------------------------------

pub(super) fn face_edge_ids(face: &Face) -> Vec<EntityId> {
    let mut out = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            if !out.contains(&coedge.edge) {
                out.push(coedge.edge);
            }
        }
    }
    out
}

fn surface_outward_normal(surface: &SurfaceDef, sense: Sense, point: Point3) -> Option<Vector3> {
    let n = match surface {
        SurfaceDef::Plane { normal, .. } => normal.normalized()?,
        SurfaceDef::Cylinder { origin, axis, .. } => {
            let ax = axis.normalized()?;
            let off = point - *origin;
            (off - ax * off.dot(ax)).normalized()?
        }
        SurfaceDef::Sphere { centre, .. } => (point - *centre).normalized()?,
        SurfaceDef::Cone { apex, axis, slope } => {
            let ax = axis.normalized()?;
            let off = point - *apex;
            let along = off.dot(ax);
            let rad = (off - ax * along).normalized()?;
            (rad - ax * *slope).normalized()?
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            ..
        } => {
            let ax = axis.normalized()?;
            let off = point - *centre;
            let along = off.dot(ax);
            let rad_vec = off - ax * along;
            let r = rad_vec.length();
            let rad = rad_vec.normalized()?;
            (rad * (r - *major_radius) + ax * along).normalized()?
        }
        _ => return None,
    };
    Some(match sense {
        Sense::Forward => n,
        Sense::Reversed => n * -1.0,
    })
}

fn intersect_two_planes_line(
    o1: Point3,
    n1: Vector3,
    o2: Point3,
    n2: Vector3,
) -> Option<(Point3, Vector3)> {
    let dir = n1.cross(n2).normalized()?;
    let d1 = n1.dot(Vector3::from(o1));
    let d2 = n2.dot(Vector3::from(o2));
    let a = [
        [n1.x, n1.y, n1.z],
        [n2.x, n2.y, n2.z],
        [dir.x, dir.y, dir.z],
    ];
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if det.abs() <= 1e-24 || !det.is_finite() {
        return None;
    }
    let inv = 1.0 / det;
    let b = [d1, d2, 0.0];
    let x0 = (b[0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (b[1] * a[2][2] - a[1][2] * b[2])
        + a[0][2] * (b[1] * a[2][1] - a[1][1] * b[2]))
        * inv;
    let x1 = (a[0][0] * (b[1] * a[2][2] - a[1][2] * b[2])
        - b[0] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * b[2] - b[1] * a[2][0]))
        * inv;
    let x2 = (a[0][0] * (a[1][1] * b[2] - b[1] * a[2][1])
        - a[0][1] * (a[1][0] * b[2] - b[1] * a[2][0])
        + b[0] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]))
        * inv;
    Some((Point3::new(x0, x1, x2), dir))
}

pub(super) fn next_builder(body: &Body) -> Builder {
    let mut max_id = body.id.value();
    for v in &body.vertices {
        max_id = max_id.max(v.id.value());
    }
    for e in &body.edges {
        max_id = max_id.max(e.id.value());
    }
    for s in &body.shells {
        for f in &s.faces {
            max_id = max_id.max(f.id.value());
        }
    }
    Builder::starting_at(max_id + 1)
}
