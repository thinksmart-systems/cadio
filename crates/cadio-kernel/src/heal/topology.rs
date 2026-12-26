//! Topology sewing, face orientation repair, and non-manifold shell splitting.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{Body, BodyKind, Edge, EdgeId, EntityId, Face, Point3, Sense, Shell};

use crate::spatial::{Aabb3, Bvh};
use crate::tessellate::{mesh_volume, tessellate};

use super::{
    Repair, edge_uses, inflated, max_curve_surface_distance, max_entity_id, sample_points,
    topologically_closed,
};

impl Repair {
    pub(super) fn run_sew_edges(&mut self, body: &mut Body) {
        let uses = edge_uses(body);
        let checked = body
            .edges
            .iter()
            .filter(|e| {
                let (f, r) = uses.get(&e.edge_id()).copied().unwrap_or((0, 0));
                f + r == 1
            })
            .count();
        let before = self.sewn_edges;
        self.sew_edges(body);
        let fixed = self.sewn_edges - before;
        let uses_after = edge_uses(body);
        let remaining = if body.kind == BodyKind::Wire {
            0
        } else {
            body.edges
                .iter()
                .filter(|e| {
                    let (f, r) = uses_after.get(&e.edge_id()).copied().unwrap_or((0, 0));
                    f + r == 1
                })
                .count()
        };
        self.record_rule_stats("sew_edges", checked, fixed, remaining);
    }

    pub(super) fn run_fix_orientation(&mut self, body: &mut Body) {
        let checked = body.face_count();
        let before = self.flipped_faces;
        self.repair_orientation(body);
        let fixed = self.flipped_faces - before;
        let uses = edge_uses(body);
        let remaining = body
            .edges
            .iter()
            .filter(|e| {
                let (f, r) = uses.get(&e.edge_id()).copied().unwrap_or((0, 0));
                (f + r == 2) && !(f == 1 && r == 1)
            })
            .count();
        self.record_rule_stats("fix_orientation", checked, fixed, remaining);
    }

    /// Check -> Clean: detect non-manifold edges (`use_count > 2` or inconsistent same-sense
    /// sharing), split disconnected fins into consistent orientable shells (or clean sheet
    /// components), and record honest diagnostics in `HealReport.notes` & `rule_stats`.
    pub(super) fn run_manifoldise(&mut self, body: &mut Body) {
        if body.kind == BodyKind::Wire || body.shells.is_empty() {
            self.record_rule_stats("manifoldise", 0, 0, 0);
            return;
        }
        let checked = body.edges.len();
        type CoedgeLocation = (usize, usize, usize, usize, Sense);
        let mut edge_uses_map: BTreeMap<EdgeId, Vec<CoedgeLocation>> = BTreeMap::new();
        for (s_idx, shell) in body.shells.iter().enumerate() {
            for (f_idx, face) in shell.faces.iter().enumerate() {
                for (l_idx, loop_) in face.loops.iter().enumerate() {
                    for (c_idx, coedge) in loop_.coedges.iter().enumerate() {
                        edge_uses_map.entry(coedge.edge_id()).or_default().push((
                            s_idx,
                            f_idx,
                            l_idx,
                            c_idx,
                            coedge.sense,
                        ));
                    }
                }
            }
        }

        let mut next_id = max_entity_id(body) + 1;
        let mut split_count = 0usize;
        let mut remaining = 0usize;

        for (eid, uses) in edge_uses_map {
            if uses.len() <= 2 {
                if uses.len() == 2 && uses[0].4 == uses[1].4 {
                    if uses[0].0 == uses[1].0 && uses[0].1 == uses[1].1 {
                        // Same-face same-sense self-slit cannot be split into two shells.
                        remaining += 1;
                        continue;
                    }
                    let Some(orig_edge) = body.edge_by_id(eid).cloned() else {
                        continue;
                    };
                    let new_id = EntityId::new(next_id);
                    next_id += 1;
                    body.edges.push(Edge {
                        id: new_id,
                        curve: orig_edge.curve,
                        vertices: orig_edge.vertices,
                        tolerance: orig_edge.tolerance,
                    });
                    let (s_idx, f_idx, l_idx, c_idx, _) = uses[1];
                    body.shells[s_idx].faces[f_idx].loops[l_idx].coedges[c_idx].edge = new_id;
                    self.journal.split(orig_edge.id, vec![orig_edge.id, new_id]);
                    self.modified = true;
                    split_count += 1;
                }
                continue;
            }

            let Some(orig_edge) = body.edge_by_id(eid).cloned() else {
                continue;
            };
            let fwd_idx = uses.iter().position(|u| u.4 == Sense::Forward);
            let rev_idx = uses.iter().position(|u| u.4 == Sense::Reversed);
            let mut keep_set = BTreeSet::new();
            if let (Some(fi), Some(ri)) = (fwd_idx, rev_idx) {
                keep_set.insert(fi);
                keep_set.insert(ri);
            } else {
                keep_set.insert(0);
            }

            let mut split_ids = vec![orig_edge.id];
            for (u_idx, &(s_idx, f_idx, l_idx, c_idx, _)) in uses.iter().enumerate() {
                if keep_set.contains(&u_idx) {
                    continue;
                }
                let new_id = EntityId::new(next_id);
                next_id += 1;
                body.edges.push(Edge {
                    id: new_id,
                    curve: orig_edge.curve,
                    vertices: orig_edge.vertices,
                    tolerance: orig_edge.tolerance,
                });
                body.shells[s_idx].faces[f_idx].loops[l_idx].coedges[c_idx].edge = new_id;
                split_ids.push(new_id);
            }
            if split_ids.len() > 1 {
                self.journal.split(orig_edge.id, split_ids);
                self.modified = true;
                split_count += 1;
            }
        }

        if split_count > 0 {
            // Partition faces into connected manifold shells.
            let all_faces: Vec<Face> = body
                .shells
                .iter()
                .flat_map(|s| s.faces.iter().cloned())
                .collect();
            let mut edge_to_faces: BTreeMap<EdgeId, Vec<usize>> = BTreeMap::new();
            for (f_idx, face) in all_faces.iter().enumerate() {
                for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
                    edge_to_faces
                        .entry(coedge.edge_id())
                        .or_default()
                        .push(f_idx);
                }
            }
            let mut visited = vec![false; all_faces.len()];
            let mut new_shells = Vec::new();
            for start in 0..all_faces.len() {
                if visited[start] {
                    continue;
                }
                visited[start] = true;
                let mut comp = Vec::new();
                let mut queue = std::collections::VecDeque::from([start]);
                while let Some(curr) = queue.pop_front() {
                    comp.push(all_faces[curr].clone());
                    for coedge in all_faces[curr].loops.iter().flat_map(|l| &l.coedges) {
                        if let Some(neighbors) = edge_to_faces.get(&coedge.edge_id()) {
                            for &nb in neighbors {
                                if !visited[nb] {
                                    visited[nb] = true;
                                    queue.push_back(nb);
                                }
                            }
                        }
                    }
                }
                new_shells.push(Shell::new(comp));
            }
            body.shells = new_shells;
            if !topologically_closed(body) {
                body.kind = BodyKind::Sheet;
            }
            self.notes.push(format!(
                "manifoldise: split {split_count} non-manifold edge(s) into {} orientable shell(s)",
                body.shells.len()
            ));
        }

        self.record_rule_stats("manifoldise", checked, split_count, remaining);
    }

    /// Sew free rims whose sampled curves agree within `sew_tolerance`, in either direction.
    fn sew_edges(&mut self, body: &mut Body) {
        if body.kind == BodyKind::Wire {
            return;
        }
        let uses = edge_uses(body);
        let limit = self.options.sew_tolerance;
        let mut samples: BTreeMap<usize, Vec<Point3>> = BTreeMap::new();
        let mut boxes: Vec<(usize, Aabb3)> = Vec::new();
        for (position, edge) in body.edges.iter().enumerate() {
            let (forward, reversed) = uses.get(&edge.edge_id()).copied().unwrap_or((0, 0));
            // Only a free rim is a sewing candidate: one use. An edge two faces already share has
            // nothing to weld, and one used twice the same way is orientation's question, not
            // sewing's.
            if forward + reversed != 1 {
                continue;
            }
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let points = sample_points(curve);
            if let Some(bounds) = Aabb3::from_points(points.iter().copied()) {
                boxes.push((position, bounds.expanded(limit)));
                samples.insert(position, points);
            }
        }
        if boxes.len() < 2 {
            return;
        }
        let tree = Bvh::build(&boxes);
        let mut candidates: Vec<(f64, usize, usize, bool)> = Vec::new();
        for (first, second) in tree.self_overlap_pairs() {
            let (Some(left), Some(right)) = (samples.get(&first), samples.get(&second)) else {
                continue;
            };
            if let Some((gap, reversed)) = agreement(left, right, limit) {
                candidates.push((gap, first, second, reversed));
            }
        }
        candidates.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        let mut consumed: BTreeSet<usize> = BTreeSet::new();
        for (gap, first, second, reversed) in candidates {
            if consumed.contains(&first) || consumed.contains(&second) {
                continue;
            }
            let (first_forward, first_reversed) = uses
                .get(&body.edges[first].edge_id())
                .copied()
                .unwrap_or((0, 0));
            let (second_forward, second_reversed) = uses
                .get(&body.edges[second].edge_id())
                .copied()
                .unwrap_or((0, 0));
            // A weld reads the second rim the way the curves agreed, so that is the sense it brings
            // to the shared edge. With no orientation pass to follow, the weld must leave one use
            // each way on its own; with one, two uses on the same side are the defect it will turn.
            if !self.options.fix_orientation {
                let (second_forward, second_reversed) = if reversed {
                    (second_reversed, second_forward)
                } else {
                    (second_forward, second_reversed)
                };
                if first_forward + second_forward != 1 || first_reversed + second_reversed != 1 {
                    continue;
                }
            }
            self.merge_edges(body, first, second, reversed, gap);
            consumed.insert(first);
            consumed.insert(second);
        }
    }

    /// Point every use of the dropped edge at the kept one, turning the uses that ran the other way.
    fn merge_edges(&mut self, body: &mut Body, keep: usize, drop: usize, reversed: bool, gap: f64) {
        let keep_edge = body.edges[keep].clone();
        let drop_edge = body.edges[drop].clone();
        let (keep_vertices, drop_vertices) = if reversed {
            let [d0, d1] = drop_edge.vertex_ids();
            (keep_edge.vertex_ids(), [d1, d0])
        } else {
            (keep_edge.vertex_ids(), drop_edge.vertex_ids())
        };
        self.unify(keep_vertices[0], drop_vertices[0]);
        self.unify(keep_vertices[1], drop_vertices[1]);
        // The survivor states the mismatch it now stands for; grade ONLY the touched edge and its
        // two endpoint vertices locally without inflating unrelated faces/edges across the body.
        let stated = keep_edge.tolerance.union(drop_edge.tolerance).linear();
        let new_edge_tol = inflated(stated, gap);
        body.edges[keep].tolerance.set_linear(new_edge_tol);
        for vid in [
            self.resolve(keep_vertices[0]),
            self.resolve(keep_vertices[1]),
        ] {
            if let Some(vertex) = body.vertices.iter_mut().find(|v| v.vertex_id() == vid) {
                vertex.tolerance.widen_linear(new_edge_tol);
            }
        }
        let keep_curve = body.curve(keep_edge.curve).cloned();
        let surfaces = body.surfaces.clone();
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                let mut touched = false;
                for loop_ in &mut face.loops {
                    for coedge in &mut loop_.coedges {
                        if coedge.edge == keep_edge.id {
                            touched = true;
                        } else if coedge.edge == drop_edge.id {
                            coedge.edge = keep_edge.id;
                            if reversed {
                                coedge.sense = coedge.sense.flipped();
                            }
                            // The stored pcurve was stated for the dropped rim's own run; a reversed
                            // merge or a widened seam leaves it describing a curve this coedge no
                            // longer has, so it is unstated rather than left stale.
                            if reversed || gap > 0.0 {
                                coedge.pcurve = None;
                            }
                            touched = true;
                        }
                    }
                }
                if touched
                    && let (Some(surface), Some(curve)) =
                        (surfaces.get(face.surface.0), keep_curve.as_ref())
                {
                    let dev = max_curve_surface_distance(surface, curve);
                    if dev > face.tolerance.linear() {
                        face.tolerance.set_linear(dev * 1.01);
                    }
                }
            }
        }
        self.journal
            .merged(vec![keep_edge.id, drop_edge.id], keep_edge.id);
        self.sewn_edges += 1;
        self.modified = true;
    }

    /// Turn faces so neighbours walk a shared edge opposite ways, then turn a closed solid the right
    /// way out.
    fn repair_orientation(&mut self, body: &mut Body) {
        let mut places: Vec<(usize, usize)> = Vec::new();
        for (shell, structure) in body.shells.iter().enumerate() {
            for (face, _) in structure.faces.iter().enumerate() {
                places.push((shell, face));
            }
        }
        let count = places.len();
        if count == 0 {
            return;
        }
        let mut edge_uses: BTreeMap<EdgeId, Vec<(usize, Sense)>> = BTreeMap::new();
        let mut face_edges: Vec<Vec<(EdgeId, Sense)>> = vec![Vec::new(); count];
        for (index, (shell, face)) in places.iter().enumerate() {
            for loop_ in &body.shells[*shell].faces[*face].loops {
                for coedge in &loop_.coedges {
                    edge_uses
                        .entry(coedge.edge_id())
                        .or_default()
                        .push((index, coedge.sense));
                    face_edges[index].push((coedge.edge_id(), coedge.sense));
                }
            }
        }
        let mut flipped = vec![false; count];
        let mut seen = vec![false; count];
        for start in 0..count {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            let mut queue = std::collections::VecDeque::from([start]);
            while let Some(current) = queue.pop_front() {
                for (edge, sense) in &face_edges[current] {
                    let Some(uses) = edge_uses.get(edge) else {
                        continue;
                    };
                    if uses.len() != 2 {
                        continue;
                    }
                    let other = if uses[0].0 == current {
                        uses[1]
                    } else if uses[1].0 == current {
                        uses[0]
                    } else {
                        continue;
                    };
                    // A rim used twice by one face is that face's own seam, and turning the face turns
                    // both of its uses together; that pair constrains nothing here.
                    if other.0 == current {
                        continue;
                    }
                    let wanted = flipped[current] ^ (*sense == other.1);
                    if !seen[other.0] {
                        seen[other.0] = true;
                        flipped[other.0] = wanted;
                        queue.push_back(other.0);
                    }
                }
            }
        }
        for (index, (shell, face)) in places.iter().enumerate() {
            if flipped[index] {
                flip_face(&mut body.shells[*shell].faces[*face]);
            }
        }
        // A closed solid whose faces all agree can still be inside out. Closure is a fact the
        // topology states — every edge used once each way — because a weld this pass made may leave
        // the mesh ajar by less than the tolerance it just widened; the signed mesh volume then says
        // which way the material lies. Run this before sense-parity alignment so an inside-out
        // closed shell flips cleanly back to its original winding rather than masking `invert`.
        let mut invert = false;
        if matches!(body.kind, BodyKind::Solid | BodyKind::Sheet)
            && topologically_closed(body)
            && let Ok(triangles) = tessellate(body, body.tolerance)
        {
            let floor = body.extent().powi(3) * 1e-12;
            if mesh_volume(&triangles) < -floor {
                for shell in &mut body.shells {
                    for face in &mut shell.faces {
                        flip_face(face);
                    }
                }
                invert = true;
            }
        }
        // Align any analytic face whose `face.sense` disagrees with its shell's (now-harmonized
        // and outward-oriented) loop-winding orientation — e.g. STEP `ADVANCED_FACE(..., .F.)` or
        // flipped `FACE_OUTER_BOUND` where coedge sharing is consistent while `face.sense` points
        // inward.
        let mut sense_flipped = vec![false; count];
        let snapshot = body.clone();
        let shell_signs: Vec<Option<f64>> = snapshot
            .shells
            .iter()
            .map(|shell_snap| super::pcurve_repair::shell_loop_winding_sign(&snapshot, shell_snap))
            .collect();
        for (index, &(s_idx, f_idx)) in places.iter().enumerate() {
            let Some(s_loop) = shell_signs[s_idx] else {
                continue;
            };
            let face_ref = &snapshot.shells[s_idx].faces[f_idx];
            if let Some(parity) = super::pcurve_repair::face_sense_loop_parity(&snapshot, face_ref)
                && parity * s_loop < 0.0
            {
                let f = &mut body.shells[s_idx].faces[f_idx];
                f.sense = f.sense.flipped();
                sense_flipped[index] = true;
            }
        }
        // The report states the faces whose orientation changed, not the flips performed: a face the
        // neighbour pass turned and the volume pass turned back is where it started.
        let turned = (0..count)
            .filter(|&i| (flipped[i] != invert) || sense_flipped[i])
            .count();
        if turned > 0 {
            self.flipped_faces += turned;
            self.modified = true;
        }
    }
}

/// How far apart two sampled rims stand, and whether they agree when one is read backwards.
///
/// `None` when they stand further apart than `tolerance` either way: a rim that far away is a
/// different rim, and welding it would move material the options did not allow.
fn agreement(left: &[Point3], right: &[Point3], tolerance: f64) -> Option<(f64, bool)> {
    if left.len() != right.len() || left.len() < 2 {
        return None;
    }
    let steps = left.len() - 1;
    let mut forward: f64 = 0.0;
    let mut reversed: f64 = 0.0;
    for step in 0..=steps {
        forward = forward.max(left[step].distance(right[step]));
        reversed = reversed.max(left[step].distance(right[steps - step]));
    }
    let (gap, reversed) = if forward <= reversed {
        (forward, false)
    } else {
        (reversed, true)
    };
    if gap <= tolerance {
        Some((gap, reversed))
    } else {
        None
    }
}

/// Turn a face over: its material side, the order of every loop, and the sense of every coedge.
fn flip_face(face: &mut Face) {
    face.sense = face.sense.flipped();
    for loop_ in &mut face.loops {
        loop_.coedges.reverse();
        for coedge in &mut loop_.coedges {
            coedge.sense = coedge.sense.flipped();
        }
        let count = loop_.coedges.len();
        if let Some(split) = loop_.split
            && count > 0
        {
            loop_.split = Some((count - split) % count);
        }
    }
}
