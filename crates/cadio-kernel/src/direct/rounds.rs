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

fn neighbours(adj: &Adjacency, rounds: &Faces) -> Result<BTreeMap<Faces, EntityId>, KernelError> {
    let mut keys = BTreeMap::new();
    for &round in rounds {
        let adjacent = adj
            .edge_faces
            .values()
            .filter(|users| users.contains(&round))
            .flatten()
            .filter(|id| !rounds.contains(id))
            .copied()
            .collect();
        if keys.insert(adjacent, round).is_some() {
            return Err(ambiguous());
        }
    }
    Ok(keys)
}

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

fn pair(
    names: &mut BTreeMap<EntityId, EntityId>,
    mut old: BTreeMap<Faces, EntityId>,
    new: BTreeMap<Faces, EntityId>,
) -> Result<(), KernelError> {
    if old.len() != new.len() {
        return Err(ambiguous());
    }
    for (users, id) in new {
        names.insert(id, old.remove(&users).ok_or_else(ambiguous)?);
    }
    Ok(())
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
    pair(
        &mut names,
        neighbours(&old, &original)?,
        neighbours(&new, &rebuilt)?,
    )?;
    // The pair of incident faces identifies a tangent or end arc. A vertex
    // also knows the end face, distinguishing opposite ends of a tangent.
    let cells = |adj: &Adjacency, remap: &BTreeMap<EntityId, EntityId>| {
        let name = |id: &EntityId| remap.get(id).copied().unwrap_or(*id);
        let edges = boundary(
            adj.edge_faces
                .iter()
                .map(|(id, users)| (id, users.iter().map(name).collect())),
            &original,
        )?;
        let vertices = boundary(
            adj.vertex_faces
                .iter()
                .map(|(id, users)| (id, users.iter().map(name).collect())),
            &original,
        )?;
        Ok::<_, KernelError>((edges, vertices))
    };
    let (old_edges, old_vertices) = cells(&old, &BTreeMap::new())?;
    let (new_edges, new_vertices) = cells(&new, &names)?;
    pair(&mut names, old_edges, new_edges)?;
    pair(&mut names, old_vertices, new_vertices)?;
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
