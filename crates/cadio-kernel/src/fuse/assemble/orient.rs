//! Loop orientation parity resolution and non-manifold pinch-vertex validation.

use super::super::*;

/// Turn whole loops round until every shared rim is walked once each way.
///
/// A cell's side is a datum, but the direction its loop happens to be built in is not: two cells
/// that meet along one rim must walk it opposite ways. Turning a single coedge would open the
/// chain, so the unit of choice is the loop, and the constraints between loops are parity
/// equations. Geometry selects the material side of each two-coloured component.
pub(super) fn orient_loops(body: &mut Body, probes: &BTreeMap<EntityId, Point3>) {
    let mut keys: Vec<(usize, usize, usize)> = Vec::new();
    for (shell, shell_) in body.shells.iter().enumerate() {
        for (face, face_) in shell_.faces.iter().enumerate() {
            for loop_ in 0..face_.loops.len() {
                keys.push((shell, face, loop_));
            }
        }
    }
    if keys.is_empty() {
        return;
    }
    let mut parent: Vec<usize> = (0..keys.len()).collect();
    let mut parity: Vec<bool> = vec![false; keys.len()];
    // Use a simple recursive resolution instead of the helper above.
    fn find(parent: &mut [usize], parity: &mut [bool], index: usize) -> (usize, bool) {
        if parent[index] == index {
            return (index, false);
        }
        let next = parent[index];
        let (root, above) = find(parent, parity, next);
        parent[index] = root;
        parity[index] ^= above;
        (root, parity[index])
    }
    // The uses of each edge, as (loop index, forward).
    let mut uses: BTreeMap<EntityId, Vec<(usize, bool)>> = BTreeMap::new();
    for (loop_index, (shell, face, loop_)) in keys.iter().enumerate() {
        for coedge in &body.shells[*shell].faces[*face].loops[*loop_].coedges {
            uses.entry(coedge.edge)
                .or_default()
                .push((loop_index, coedge.sense == Sense::Forward));
        }
    }
    for entries in uses.values() {
        if entries.len() != 2 {
            continue;
        }
        let (one, one_forward) = entries[0];
        let (other, other_forward) = entries[1];
        if one == other {
            continue;
        }
        // After turning one of them, their directions must differ.
        let wanted = one_forward == other_forward;
        let (root_one, above_one) = find(&mut parent, &mut parity, one);
        let (root_other, above_other) = find(&mut parent, &mut parity, other);
        if root_one == root_other {
            continue;
        }
        parent[root_other] = root_one;
        parity[root_other] = above_one ^ above_other ^ wanted;
    }
    let mut turn: Vec<bool> = vec![false; keys.len()];
    for (index, slot) in turn.iter_mut().enumerate() {
        let (_, above) = find(&mut parent, &mut parity, index);
        *slot = above;
    }
    // Choose the material side for each connected component.
    let mut roots: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..keys.len() {
        let (root, _) = find(&mut parent, &mut parity, index);
        roots.entry(root).or_default().push(index);
    }
    for members in roots.values() {
        let mut oriented_area = 0.0;
        for &index in members {
            let (shell, face, loop_) = keys[index];
            let face_ = &body.shells[shell].faces[face];
            let loop_ref = &face_.loops[loop_];
            // Decide for the whole connected component. Reversing a cap alone
            // after assembly can leave both uses of its rim facing the same way.
            let outward = match body.surface(face_.surface) {
                Some(SurfaceDef::Plane { normal, .. }) => *normal * face_.sense.sign(),
                Some(SurfaceDef::Sphere { centre, .. }) if face_.loops.len() == 1 => {
                    let Some(axis) = probes
                        .get(&face_.id)
                        .and_then(|p| (*p - *centre).normalized())
                    else {
                        continue;
                    };
                    axis * face_.sense.sign()
                }
                _ => continue,
            };
            let signed = crate::mass::loop_vector_area(body, loop_ref).dot(outward);
            // Inner rims run clockwise in the outward frame. Their component
            // may contain only the two loops shared by a cap and a bore.
            oriented_area += if turn[index] ^ loop_ref.internal {
                -signed
            } else {
                signed
            };
        }
        let flip_all = if oriented_area.abs() > body.tolerance.linear().powi(2) {
            oriented_area < 0.
        } else if let Some(inverted) = members.iter().find_map(|&index| {
            // Without a cap, a closed chart wire can select the patch
            // instead of its complement, even when both walks sew.
            let (shell, face, ring) = keys[index];
            let face = &body.shells[shell].faces[face];
            let sense = crate::classify::band_senses(body, face)
                .map(|senses| senses[ring])
                .or_else(|| {
                    crate::classify::periodic_trim(body, face, ring).map(|trim| trim.sense)
                })?;
            Some((sense != face.sense) ^ face.loops[ring].internal ^ turn[index])
        }) {
            inverted
        } else {
            let flipped = members.iter().filter(|index| turn[**index]).count();
            flipped * 2 > members.len()
        };
        if flip_all {
            for index in members {
                turn[*index] = !turn[*index];
            }
        }
    }
    for (index, (shell, face, loop_)) in keys.iter().enumerate() {
        if !turn[index] {
            continue;
        }
        let coedges = &mut body.shells[*shell].faces[*face].loops[*loop_].coedges;
        coedges.reverse();
        for coedge in coedges.iter_mut() {
            coedge.sense = coedge.sense.flipped();
        }
    }
}

/// Refuse an assembled shell that self-pinches at a single non-manifold vertex.
///
/// When a cutting boundary meets a face rim tangentially at a single point (for example, an
/// eccentric cylinder cutting a tapered cone while kissing its base rim at one point), a face loop
/// visits that vertex twice and the vertex link either splits into multiple disjoint surface fans
/// (`umbrellas > 1`, dropping `V - E + F - L` by one per extra fan) or braids two distinct faces
/// in an alternating `A, B, A, B` cycle around the vertex (violating disk embeddability and
/// preventing closed tessellation). Only edge-manifold shells are checked here so edge-use
/// diagnostics are never masked, and valid tangent-disk neighborhoods where a single face wraps a
/// coplanar island without alternating (`A, B, A, C, D`) are preserved.
pub(super) fn check_non_manifold_pinch_vertex(body: &Body) -> Result<(), KernelError> {
    for shell in &body.shells {
        let mut uses: BTreeMap<u64, (usize, usize)> = BTreeMap::new();
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let entry = uses.entry(coedge.edge.value()).or_default();
                    match coedge.sense {
                        Sense::Forward => entry.0 += 1,
                        Sense::Reversed => entry.1 += 1,
                    }
                }
            }
        }
        if uses.values().any(|&(fwd, rev)| fwd != 1 || rev != 1) {
            continue;
        }
        type EndKey = (u64, bool);
        let mut corners_by_vertex: BTreeMap<u64, Vec<(EndKey, EndKey, u64)>> = BTreeMap::new();
        let mut repeated_in_loop: BTreeSet<u64> = BTreeSet::new();
        for face in &shell.faces {
            let face_id = face.id.value();
            for loop_ in &face.loops {
                let count = loop_.coedges.len();
                if count == 0 {
                    continue;
                }
                let mut seen: BTreeSet<u64> = BTreeSet::new();
                for index in 0..count {
                    let prev = &loop_.coedges[index];
                    let next = &loop_.coedges[(index + 1) % count];
                    let (Some(prev_edge), Some(next_edge)) =
                        (body.edge(prev.edge), body.edge(next.edge))
                    else {
                        continue;
                    };
                    let (arrive_v, arrive_end) = match prev.sense {
                        Sense::Forward => {
                            (prev_edge.vertices[1].value(), (prev.edge.value(), true))
                        }
                        Sense::Reversed => {
                            (prev_edge.vertices[0].value(), (prev.edge.value(), false))
                        }
                    };
                    let (depart_v, depart_end) = match next.sense {
                        Sense::Forward => {
                            (next_edge.vertices[0].value(), (next.edge.value(), false))
                        }
                        Sense::Reversed => {
                            (next_edge.vertices[1].value(), (next.edge.value(), true))
                        }
                    };
                    if arrive_v != depart_v {
                        continue;
                    }
                    if !seen.insert(arrive_v) {
                        repeated_in_loop.insert(arrive_v);
                    }
                    corners_by_vertex
                        .entry(arrive_v)
                        .or_default()
                        .push((arrive_end, depart_end, face_id));
                }
            }
        }
        for vertex_id in repeated_in_loop {
            let Some(corners) = corners_by_vertex.get(&vertex_id) else {
                continue;
            };
            let mut incident: BTreeMap<EndKey, Vec<usize>> = BTreeMap::new();
            for (ci, &(a, b, _)) in corners.iter().enumerate() {
                incident.entry(a).or_default().push(ci);
                if b != a {
                    incident.entry(b).or_default().push(ci);
                }
            }
            let mut used = vec![false; corners.len()];
            let mut umbrellas = 0usize;
            let mut braided = false;
            for start_corner in 0..corners.len() {
                if used[start_corner] {
                    continue;
                }
                umbrellas += 1;
                let mut face_cycle = Vec::new();
                let mut current_corner = start_corner;
                let mut current_end = corners[start_corner].1;
                loop {
                    used[current_corner] = true;
                    face_cycle.push(corners[current_corner].2);
                    let next_corner = incident
                        .get(&current_end)
                        .and_then(|list| list.iter().copied().find(|&ci| !used[ci]));
                    let Some(next_ci) = next_corner else {
                        break;
                    };
                    let (a, b, _) = corners[next_ci];
                    current_end = if a == current_end { b } else { a };
                    current_corner = next_ci;
                }
                if has_alternating_faces(&face_cycle) {
                    braided = true;
                }
            }
            if umbrellas > 1 || braided {
                let location = body
                    .vertex(EntityId::new(vertex_id))
                    .map(|v| format!("({:.4}, {:.4}, {:.4})", v.point.x, v.point.y, v.point.z))
                    .unwrap_or_else(|| format!("vertex {vertex_id}"));
                return Err(KernelError::unsupported(
                    Capability::Boolean(BooleanOperation::Removal),
                    format!(
                        "tangent contact leaves a non-manifold pinch vertex at {location} \
                         ({umbrellas} surface fan(s) pinched at a single point)"
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Whether two distinct faces alternate `A, B, A, B` in the cyclic wheel around a vertex,
/// proving the vertex star cannot embed in a manifold disk without self-intersection.
fn has_alternating_faces(cycle: &[u64]) -> bool {
    let n = cycle.len();
    for i in 0..n {
        for j in i + 1..n {
            if cycle[j] == cycle[i] {
                continue;
            }
            for k in j + 1..n {
                if cycle[k] != cycle[i] {
                    continue;
                }
                if cycle[k + 1..n].contains(&cycle[j]) {
                    return true;
                }
            }
        }
    }
    false
}
