//! Face lineage journaling and micro-edge cleanup after boolean assembly.

use super::super::*;

pub(super) fn record_face_lineage(
    journal: &mut TopologyJournal,
    pre_merge_origins: &BTreeMap<EntityId, BTreeSet<(Side, EntityId)>>,
    merge_journal: &TopologyJournal,
    left_faces: &[EntityId],
    right_faces: &[EntityId],
    final_body: &Body,
) {
    let mut merged_into: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for change in merge_journal.changes() {
        if let cadio_model::TopologyChange::Merged { from, into } = change {
            for &id in from {
                if id != *into {
                    merged_into.insert(id, *into);
                }
            }
        }
    }
    let resolve = |mut id: EntityId| -> EntityId {
        for _ in 0..=merged_into.len() {
            let Some(&next) = merged_into.get(&id) else {
                break;
            };
            id = next;
        }
        id
    };
    let final_faces: BTreeSet<EntityId> = final_body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .map(|face| face.id)
        .collect();
    let mut by_origin: BTreeMap<(Side, EntityId), BTreeSet<EntityId>> = BTreeMap::new();
    for (pre_id, origins) in pre_merge_origins {
        let final_id = resolve(*pre_id);
        if final_faces.contains(&final_id) {
            for &orig in origins {
                by_origin.entry(orig).or_default().insert(final_id);
            }
        }
    }
    let mut emitted_left: BTreeSet<EntityId> = BTreeSet::new();
    for &id in left_faces {
        if !emitted_left.insert(id) {
            continue;
        }
        match by_origin.get(&(Side::Left, id)) {
            Some(children) if !children.is_empty() => {
                journal.split(id, children.iter().copied().collect());
            }
            _ => journal.deleted(id),
        }
    }
    let mut emitted_right: BTreeSet<EntityId> = BTreeSet::new();
    for &id in right_faces {
        // Keep Left primary if independently built bodies happened to reuse numeric EntityIds.
        if emitted_left.contains(&id) || !emitted_right.insert(id) {
            continue;
        }
        match by_origin.get(&(Side::Right, id)) {
            Some(children) if !children.is_empty() => {
                journal.split(id, children.iter().copied().collect());
            }
            _ => journal.deleted(id),
        }
    }
}

/// Collapse edges shorter than `micro_tol` by merging endpoint vertices and re-pointing coedges,
/// preserving `tol(vertex) >= tol(edge) >= tol(face)`.
pub(super) fn collapse_micro_edges(body: &mut Body, micro_tol: f64) {
    let limit = body.edges.len();
    for _ in 0..limit {
        let mut candidate: Option<(EntityId, EntityId, EntityId, f64, f64)> = None;
        for edge in &body.edges {
            if edge.vertices[0] == edge.vertices[1] {
                continue;
            }
            let (Some(v0), Some(v1)) =
                (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
            else {
                continue;
            };
            let chord = v0.point.distance(v1.point);
            if chord >= micro_tol {
                continue;
            }
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let mid = curve.point_at(0.5);
            if v0.point.distance(mid) >= micro_tol || v1.point.distance(mid) >= micro_tol {
                continue;
            }
            let parallel_exists = body.edges.iter().any(|other| {
                other.id != edge.id
                    && ((other.vertices[0] == edge.vertices[0]
                        && other.vertices[1] == edge.vertices[1])
                        || (other.vertices[0] == edge.vertices[1]
                            && other.vertices[1] == edge.vertices[0]))
            });
            if parallel_exists {
                continue;
            }
            let safe = body
                .shells
                .iter()
                .flat_map(|shell| &shell.faces)
                .flat_map(|face| &face.loops)
                .filter(|loop_| loop_.coedges.iter().any(|c| c.edge == edge.id))
                .all(|loop_| loop_.coedges.len() >= 3);
            if safe {
                candidate = Some((
                    edge.id,
                    edge.vertices[0],
                    edge.vertices[1],
                    chord,
                    edge.tolerance.linear(),
                ));
                break;
            }
        }
        let Some((edge_id, v_keep, v_drop, chord, base_edge_tol)) = candidate else {
            break;
        };
        let drop_tol = body.vertex(v_drop).map_or(0.0, |v| v.tolerance.linear());
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                for loop_ in &mut face.loops {
                    loop_.coedges.retain(|c| c.edge != edge_id);
                }
            }
        }
        body.edges.retain(|e| e.id != edge_id);
        let mut max_incident_edge_tol = base_edge_tol + chord * 1.1;
        for edge in &mut body.edges {
            let mut touched = false;
            for vid in &mut edge.vertices {
                if *vid == v_drop {
                    *vid = v_keep;
                    touched = true;
                }
            }
            if touched {
                edge.tolerance
                    .set_linear((edge.tolerance.linear() + chord * 1.1).max(base_edge_tol));
                max_incident_edge_tol = max_incident_edge_tol.max(edge.tolerance.linear());
            }
        }
        if let Some(keep_v) = body.vertices.iter_mut().find(|v| v.id == v_keep) {
            keep_v.tolerance.set_linear(
                (keep_v.tolerance.linear().max(drop_tol) + chord * 1.1).max(max_incident_edge_tol),
            );
        }
        let still_used = body
            .edges
            .iter()
            .any(|e| e.vertices[0] == v_drop || e.vertices[1] == v_drop);
        if !still_used {
            body.vertices.retain(|v| v.id != v_drop);
        }
    }
}
