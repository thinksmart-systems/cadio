//! Match the boundary of each regenerated round by incidence. Distance and
//! creation order cannot distinguish two equal rounds on the same side.
use super::{Adjacency, Body, EntityId, KernelError, unsupported};
use std::collections::{BTreeMap, BTreeSet};

type Faces = BTreeSet<EntityId>;

fn ambiguous() -> KernelError {
    unsupported("a regenerated round must have one matching boundary on the same neighbours")
}

pub(super) fn faces(body: &Body) -> Faces {
    body.shells
        .iter()
        .flat_map(|s| &s.faces)
        .map(|f| f.id)
        .collect()
}

fn face_neighbours_signature(
    body: &Body,
    adj: &Adjacency,
    round: EntityId,
    rounds: &Faces,
    matched: &BTreeMap<EntityId, EntityId>,
) -> (Faces, Faces, Faces) {
    let mut edge_surviving = Faces::new();
    let mut matched_rounds = Faces::new();
    let mut round_verts: BTreeSet<EntityId> = BTreeSet::new();
    for (eid, users) in &adj.edge_faces {
        if !users.contains(&round) {
            continue;
        }
        if let Some(edge) = body.edge(*eid) {
            round_verts.insert(edge.vertices[0]);
            round_verts.insert(edge.vertices[1]);
        }
        for &id in users {
            if id == round {
                continue;
            }
            if !rounds.contains(&id) {
                edge_surviving.insert(id);
            } else if let Some(&mapped) = matched.get(&id) {
                matched_rounds.insert(mapped);
            }
        }
    }
    let mut vert_surviving = Faces::new();
    for vid in round_verts {
        if let Some(vfaces) = adj.vertex_faces.get(&vid) {
            for &fid in vfaces {
                if !rounds.contains(&fid) {
                    vert_surviving.insert(fid);
                }
            }
        }
    }
    (edge_surviving, matched_rounds, vert_surviving)
}

fn match_round_faces(
    before: &Body,
    old: &Adjacency,
    original: &Faces,
    after: &Body,
    new: &Adjacency,
    rebuilt: &Faces,
    names: &mut BTreeMap<EntityId, EntityId>,
) -> Result<(), KernelError> {
    if original.len() != rebuilt.len() {
        return Err(ambiguous());
    }
    let mut old_matched: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut new_matched: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut old_rem = original.clone();
    let mut new_rem = rebuilt.clone();

    while !old_rem.is_empty() {
        let mut old_sigs: BTreeMap<(Faces, Faces, Faces), Vec<EntityId>> = BTreeMap::new();
        for &f in &old_rem {
            let sig = face_neighbours_signature(before, old, f, original, &old_matched);
            old_sigs.entry(sig).or_default().push(f);
        }
        let mut new_sigs: BTreeMap<(Faces, Faces, Faces), Vec<EntityId>> = BTreeMap::new();
        for &f in &new_rem {
            let sig = face_neighbours_signature(after, new, f, rebuilt, &new_matched);
            new_sigs.entry(sig).or_default().push(f);
        }

        let mut progress = false;
        for (sig, new_ids) in new_sigs {
            if new_ids.len() != 1 {
                continue;
            }
            let Some(old_ids) = old_sigs.get(&sig) else {
                continue;
            };
            if old_ids.len() != 1 {
                continue;
            }
            let old_id = old_ids[0];
            let new_id = new_ids[0];
            names.insert(new_id, old_id);
            old_matched.insert(old_id, old_id);
            new_matched.insert(new_id, old_id);
            old_rem.remove(&old_id);
            new_rem.remove(&new_id);
            progress = true;
        }
        if !progress {
            return Err(ambiguous());
        }
    }
    Ok(())
}

fn match_round_edges_and_vertices(
    before: &Body,
    old: &Adjacency,
    original: &Faces,
    after: &Body,
    new: &Adjacency,
    names: &mut BTreeMap<EntityId, EntityId>,
) -> Result<(), KernelError> {
    let remap_face = |id: &EntityId| names.get(id).copied().unwrap_or(*id);

    let before_edge_ids: BTreeSet<EntityId> = before.edges.iter().map(|e| e.id).collect();
    let after_edge_ids: BTreeSet<EntityId> = after.edges.iter().map(|e| e.id).collect();
    let before_vert_ids: BTreeSet<EntityId> = before.vertices.iter().map(|v| v.id).collect();
    let after_vert_ids: BTreeSet<EntityId> = after.vertices.iter().map(|v| v.id).collect();

    // Match all cells touching `original`, plus any surviving-face cells whose EntityId was
    // re-minted during blend reconstruction (e.g. cylinder seam edges rebuilt by `rim()`).
    let old_edges: BTreeMap<EntityId, Faces> = old
        .edge_faces
        .iter()
        .filter_map(|(&id, users)| {
            let set: Faces = users.iter().copied().collect();
            (!set.is_disjoint(original) || !after_edge_ids.contains(&id)).then_some((id, set))
        })
        .collect();
    let new_edges: BTreeMap<EntityId, Faces> = new
        .edge_faces
        .iter()
        .filter_map(|(&id, users)| {
            let set: Faces = users.iter().map(remap_face).collect();
            (!set.is_disjoint(original) || !before_edge_ids.contains(&id)).then_some((id, set))
        })
        .collect();
    let old_verts: BTreeMap<EntityId, Faces> = old
        .vertex_faces
        .iter()
        .filter_map(|(&id, users)| {
            let set: Faces = users.iter().copied().collect();
            (!set.is_disjoint(original) || !after_vert_ids.contains(&id)).then_some((id, set))
        })
        .collect();
    let new_verts: BTreeMap<EntityId, Faces> = new
        .vertex_faces
        .iter()
        .filter_map(|(&id, users)| {
            let set: Faces = users.iter().map(remap_face).collect();
            (!set.is_disjoint(original) || !before_vert_ids.contains(&id)).then_some((id, set))
        })
        .collect();

    if old_edges.len() != new_edges.len() || old_verts.len() != new_verts.len() {
        return Err(ambiguous());
    }

    let mut old_vert_edges: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
    for edge in &before.edges {
        for vid in edge.vertices {
            old_vert_edges.entry(vid).or_default().push(edge.id);
        }
    }
    let mut new_vert_edges: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
    for edge in &after.edges {
        for vid in edge.vertices {
            new_vert_edges.entry(vid).or_default().push(edge.id);
        }
    }
    let old_edge_verts: BTreeMap<EntityId, [EntityId; 2]> =
        before.edges.iter().map(|e| (e.id, e.vertices)).collect();
    let new_edge_verts: BTreeMap<EntityId, [EntityId; 2]> =
        after.edges.iter().map(|e| (e.id, e.vertices)).collect();

    let mut old_edge_rem: BTreeSet<EntityId> = old_edges.keys().copied().collect();
    let mut new_edge_rem: BTreeSet<EntityId> = new_edges.keys().copied().collect();
    let mut old_vert_rem: BTreeSet<EntityId> = old_verts.keys().copied().collect();
    let mut new_vert_rem: BTreeSet<EntityId> = new_verts.keys().copied().collect();

    let mut old_edge_matched: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut new_edge_matched: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut old_vert_matched: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut new_vert_matched: BTreeMap<EntityId, EntityId> = BTreeMap::new();

    // Seed ONLY truly unchanged surviving edges & vertices that kept the exact same EntityId
    // in both `before` and `after`.
    for &id in before_edge_ids.intersection(&after_edge_ids) {
        if !old_edges.contains_key(&id) && !new_edges.contains_key(&id) {
            old_edge_matched.insert(id, id);
            new_edge_matched.insert(id, id);
        }
    }
    for &id in before_vert_ids.intersection(&after_vert_ids) {
        if !old_verts.contains_key(&id) && !new_verts.contains_key(&id) {
            old_vert_matched.insert(id, id);
            new_vert_matched.insert(id, id);
        }
    }

    while !old_edge_rem.is_empty() || !old_vert_rem.is_empty() {
        let mut progress = false;

        // Pass A: Match edges uniquely identified by pure incident faces, then by (faces, matched vertices).
        if !old_edge_rem.is_empty() {
            for use_context in [false, true] {
                let mut old_sigs: BTreeMap<(Faces, Faces), Vec<EntityId>> = BTreeMap::new();
                for &eid in &old_edge_rem {
                    let known_vs: Faces = if use_context {
                        old_edge_verts
                            .get(&eid)
                            .into_iter()
                            .flatten()
                            .filter_map(|v| old_vert_matched.get(v).copied())
                            .collect()
                    } else {
                        Faces::new()
                    };
                    old_sigs
                        .entry((old_edges[&eid].clone(), known_vs))
                        .or_default()
                        .push(eid);
                }
                let mut new_sigs: BTreeMap<(Faces, Faces), Vec<EntityId>> = BTreeMap::new();
                for &eid in &new_edge_rem {
                    let known_vs: Faces = if use_context {
                        new_edge_verts
                            .get(&eid)
                            .into_iter()
                            .flatten()
                            .filter_map(|v| new_vert_matched.get(v).copied())
                            .collect()
                    } else {
                        Faces::new()
                    };
                    new_sigs
                        .entry((new_edges[&eid].clone(), known_vs))
                        .or_default()
                        .push(eid);
                }
                for (sig, nids) in new_sigs {
                    if nids.len() == 1
                        && let Some(oids) = old_sigs.get(&sig)
                        && oids.len() == 1
                    {
                        names.insert(nids[0], oids[0]);
                        old_edge_matched.insert(oids[0], oids[0]);
                        new_edge_matched.insert(nids[0], oids[0]);
                        old_edge_rem.remove(&oids[0]);
                        new_edge_rem.remove(&nids[0]);
                        progress = true;
                    }
                }
            }
        }

        // Pass B: Match vertices uniquely identified by pure incident faces, then by (faces, matched edges).
        if !old_vert_rem.is_empty() {
            for use_context in [false, true] {
                let mut old_sigs: BTreeMap<(Faces, Faces), Vec<EntityId>> = BTreeMap::new();
                for &vid in &old_vert_rem {
                    let known_es: Faces = if use_context {
                        old_vert_edges
                            .get(&vid)
                            .into_iter()
                            .flatten()
                            .filter_map(|e| old_edge_matched.get(e).copied())
                            .collect()
                    } else {
                        Faces::new()
                    };
                    old_sigs
                        .entry((old_verts[&vid].clone(), known_es))
                        .or_default()
                        .push(vid);
                }
                let mut new_sigs: BTreeMap<(Faces, Faces), Vec<EntityId>> = BTreeMap::new();
                for &vid in &new_vert_rem {
                    let known_es: Faces = if use_context {
                        new_vert_edges
                            .get(&vid)
                            .into_iter()
                            .flatten()
                            .filter_map(|e| new_edge_matched.get(e).copied())
                            .collect()
                    } else {
                        Faces::new()
                    };
                    new_sigs
                        .entry((new_verts[&vid].clone(), known_es))
                        .or_default()
                        .push(vid);
                }
                for (sig, nids) in new_sigs {
                    if nids.len() == 1
                        && let Some(oids) = old_sigs.get(&sig)
                        && oids.len() == 1
                    {
                        names.insert(nids[0], oids[0]);
                        old_vert_matched.insert(oids[0], oids[0]);
                        new_vert_matched.insert(nids[0], oids[0]);
                        old_vert_rem.remove(&oids[0]);
                        new_vert_rem.remove(&nids[0]);
                        progress = true;
                    }
                }
            }
        }

        if !progress {
            return Err(ambiguous());
        }
    }
    Ok(())
}

#[cfg(test)]
fn boundary<'a>(
    cells: impl Iterator<Item = (&'a EntityId, Faces)>,
    rounds: &Faces,
) -> Result<BTreeMap<Faces, EntityId>, KernelError> {
    let mut keys = BTreeMap::new();
    for (&id, users) in cells {
        if !users.is_disjoint(rounds) && keys.insert(users, id).is_some() {
            return Err(ambiguous());
        }
    }
    Ok(keys)
}

pub(super) fn restore(
    before: &Body,
    retained: &Faces,
    after: &mut Body,
) -> Result<(), KernelError> {
    let old = Adjacency::build(before);
    let new = Adjacency::build(after);
    let original = &faces(before) - retained;
    let result = faces(after);
    if !retained.is_subset(&result) {
        return Err(ambiguous());
    }
    let rebuilt = &result - retained;
    let mut names = BTreeMap::new();
    match_round_faces(before, &old, &original, after, &new, &rebuilt, &mut names)?;
    match_round_edges_and_vertices(before, &old, &original, after, &new, &mut names)?;
    let rename = |id: &mut EntityId| {
        if let Some(old) = names.get(id) {
            *id = *old;
        }
    };
    for face in after.shells.iter_mut().flat_map(|s| &mut s.faces) {
        rename(&mut face.id);
        for coedge in face.loops.iter_mut().flat_map(|l| &mut l.coedges) {
            rename(&mut coedge.edge);
        }
    }
    for edge in &mut after.edges {
        rename(&mut edge.id);
        edge.vertices.iter_mut().for_each(rename);
    }
    for vertex in &mut after.vertices {
        rename(&mut vertex.id);
    }
    // Restored entities also retain their traversal positions. Otherwise a
    // following positional selection can hit the round appended by the blend.
    let order: BTreeMap<_, _> = before
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .enumerate()
        .map(|(i, f)| (f.id, i))
        .collect();
    for shell in &mut after.shells {
        shell
            .faces
            .sort_by_key(|f| order.get(&f.id).copied().unwrap_or(usize::MAX));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_rims_with_the_same_incident_faces_have_no_unique_identity() {
        let [round, end, first, second] = [1, 2, 3, 4].map(EntityId::new);
        let same_end = Faces::from([round, end]);
        let arcs = [(&first, same_end.clone()), (&second, same_end)];
        assert!(boundary(arcs.into_iter(), &Faces::from([round])).is_err());
    }
}
