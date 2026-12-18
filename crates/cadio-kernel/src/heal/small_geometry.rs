//! Small-geometry absorption: micro-edge and sliver-face collapse passes.

use std::collections::BTreeSet;

use cadio_model::{Body, EdgeId, EntityId, Face, FaceId, Point3, Sense, Vector3};

use super::{
    Repair, SAMPLES, arc_length, drop_coedges, higher_degree, inflated, max_curve_surface_distance,
};

impl Repair {
    pub(super) fn run_small_geometry_absorb(&mut self, body: &mut Body) {
        let edge_checked = body.edges.len();
        let face_checked = if self.options.collapse_sliver_faces {
            body.face_count()
        } else {
            0
        };
        let before_micro = self.collapsed_micro_edges;
        let before_sliver = self.sliver_faces_removed;
        self.collapse_micro_edges(body);
        if self.options.collapse_sliver_faces {
            self.collapse_sliver_faces(body);
        }
        let fixed = (self.collapsed_micro_edges - before_micro)
            + (self.sliver_faces_removed - before_sliver);
        let remaining = body
            .edges
            .iter()
            .filter(|e| {
                body.curve(e.curve)
                    .is_some_and(|c| arc_length(c) < self.options.min_edge_length)
            })
            .count();
        self.record_rule_stats(
            "small_geometry_absorb",
            edge_checked + face_checked,
            fixed,
            remaining,
        );
    }

    /// Drop edges whose curve is shorter than `min_edge_length`, unifying their endpoints.
    ///
    /// A closed periodic edge — a circle whose two vertices are one — has zero endpoint separation
    /// by design and a real arc length, so it is never a micro edge unless its arc length itself is
    /// below `min_edge_length` (a zero-length / degenerate pole edge).
    fn collapse_micro_edges(&mut self, body: &mut Body) {
        let mut deleted: BTreeSet<EdgeId> = BTreeSet::new();
        for edge in body.edges.clone() {
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let arc = arc_length(curve);
            if edge.vertices[0] == edge.vertices[1] {
                if arc < self.options.min_edge_length {
                    deleted.insert(edge.edge_id());
                    self.journal.deleted(edge.id);
                    self.collapsed_micro_edges += 1;
                    self.modified = true;
                }
                continue;
            }
            let (Some(one), Some(two)) =
                (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
            else {
                continue;
            };
            let separation = one.point.distance(two.point);
            // Two distinct vertices at the same point on a non-micro closed curve are unified
            // into a periodic edge rather than left as a DegenerateEdge.
            if arc >= self.options.min_edge_length && separation <= edge.tolerance.linear() {
                let [v0_id, v1_id] = edge.vertex_ids();
                let (keep, drop) = higher_degree(body, v0_id, v1_id);
                self.unify(keep, drop);
                let keep = self.resolve(keep);
                let drop = self.resolve(drop);
                if keep != drop {
                    if let Some(vertex) = body
                        .vertices
                        .iter_mut()
                        .find(|vertex| vertex.vertex_id() == keep)
                    {
                        let t = inflated(vertex.tolerance.linear(), separation);
                        vertex.tolerance.set_linear(t);
                    }
                    self.journal
                        .merged(vec![keep.as_entity(), drop.as_entity()], keep.as_entity());
                    self.modified = true;
                }
                continue;
            }
            if arc >= self.options.min_edge_length || separation >= self.options.min_edge_length {
                continue;
            }
            let [v0_id, v1_id] = edge.vertex_ids();
            let (keep, drop) = higher_degree(body, v0_id, v1_id);
            self.unify(keep, drop);
            let keep = self.resolve(keep);
            let drop = self.resolve(drop);
            // The corner that survives stands for a run of `separation`, so it must say it may.
            if let Some(vertex) = body
                .vertices
                .iter_mut()
                .find(|vertex| vertex.vertex_id() == keep)
            {
                let t = inflated(vertex.tolerance.linear(), separation);
                vertex.tolerance.set_linear(t);
            }
            deleted.insert(edge.edge_id());
            self.journal
                .merged(vec![keep.as_entity(), drop.as_entity()], keep.as_entity());
            self.journal.deleted(edge.id);
            self.collapsed_micro_edges += 1;
            self.modified = true;
        }
        // Also drop degenerate pole loops whose remaining coedges have total perimeter < min_edge_length.
        for shell in &body.shells {
            for face in &shell.faces {
                for loop_ in &face.loops {
                    let mut total_arc = 0.0;
                    let mut active_count = 0usize;
                    for coedge in &loop_.coedges {
                        if deleted.contains(&coedge.edge_id()) {
                            continue;
                        }
                        if let Some(edge) = body.edge(coedge.edge)
                            && let Some(curve) = body.curve(edge.curve)
                        {
                            total_arc += arc_length(curve);
                            active_count += 1;
                        }
                    }
                    if active_count > 0 && total_arc < self.options.min_edge_length {
                        for coedge in &loop_.coedges {
                            if deleted.insert(coedge.edge_id()) {
                                self.journal.deleted(coedge.edge);
                                self.collapsed_micro_edges += 1;
                                self.modified = true;
                            }
                        }
                    }
                }
            }
        }
        if deleted.is_empty() {
            return;
        }
        body.edges.retain(|edge| !deleted.contains(&edge.edge_id()));
        let mut dropped_faces: Vec<EntityId> = Vec::new();
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                for loop_ in &mut face.loops {
                    drop_coedges(loop_, &deleted);
                }
                face.loops.retain(|loop_| !loop_.coedges.is_empty());
                if face.loops.is_empty() {
                    dropped_faces.push(face.id);
                }
            }
            shell.faces.retain(|face| !face.loops.is_empty());
        }
        body.shells.retain(|shell| !shell.faces.is_empty());
        for id in dropped_faces {
            self.journal.deleted(id);
        }
    }

    /// Detect and collapse 2-edge, 3-edge, and 4-edge sliver faces.
    fn collapse_sliver_faces(&mut self, body: &mut Body) {
        let body_extent = body.extent().max(1e-6);
        let mut deleted_faces: BTreeSet<FaceId> = BTreeSet::new();
        let mut deleted_edges: BTreeSet<EdgeId> = BTreeSet::new();
        let face_snapshot: Vec<Face> = body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter().cloned())
            .collect();

        for face in &face_snapshot {
            if deleted_faces.contains(&face.face_id()) {
                continue;
            }
            if face.loops.len() != 1 {
                continue;
            }
            let coedges = &face.loops[0].coedges;
            let n = coedges.len();
            if !(2..=4).contains(&n) {
                continue;
            }
            if coedges.iter().any(|c| deleted_edges.contains(&c.edge_id())) {
                continue;
            }
            let mut lengths = Vec::with_capacity(n);
            let mut boundary_pts = Vec::with_capacity(n * SAMPLES);
            let mut valid = true;
            for coedge in coedges {
                let Some(edge) = body.edge(coedge.edge) else {
                    valid = false;
                    break;
                };
                let Some(curve) = body.curve(edge.curve) else {
                    valid = false;
                    break;
                };
                lengths.push(arc_length(curve));
                for step in 0..SAMPLES {
                    let u = step as f64 / SAMPLES as f64;
                    let t = match coedge.sense {
                        Sense::Forward => u,
                        Sense::Reversed => 1.0 - u,
                    };
                    boundary_pts.push(curve.point_at(t));
                }
            }
            if !valid || boundary_pts.len() < 3 {
                continue;
            }
            let Some((length, max_width, area)) = sliver_metrics(&boundary_pts) else {
                continue;
            };
            let aspect_ratio = length / max_width.max(1e-15);
            let tiny_area = area < (body_extent * body_extent * 0.02).max(1e-6);
            let is_sliver = max_width < self.options.min_edge_length * 10.0
                || (aspect_ratio > self.options.sliver_aspect_ratio && tiny_area);
            if !is_sliver {
                continue;
            }

            // Pick opposite long edges (keep, drop) and any short edges to collapse.
            let (keep_idx, drop_idx, short_indices): (usize, usize, Vec<usize>) = match n {
                2 => {
                    if lengths[0] >= lengths[1] {
                        (0, 1, Vec::new())
                    } else {
                        (1, 0, Vec::new())
                    }
                }
                3 => {
                    let short = (0..3)
                        .min_by(|&a, &b| lengths[a].total_cmp(&lengths[b]))
                        .unwrap_or(0);
                    let a = (short + 1) % 3;
                    let b = (short + 2) % 3;
                    if lengths[a] >= lengths[b] {
                        (a, b, vec![short])
                    } else {
                        (b, a, vec![short])
                    }
                }
                4 => {
                    let (long_a, long_b, short_a, short_b) =
                        if lengths[0] + lengths[2] >= lengths[1] + lengths[3] {
                            (0, 2, 1, 3)
                        } else {
                            (1, 3, 0, 2)
                        };
                    if lengths[long_a] >= lengths[long_b] {
                        (long_a, long_b, vec![short_a, short_b])
                    } else {
                        (long_b, long_a, vec![short_a, short_b])
                    }
                }
                _ => continue,
            };

            let keep_coedge = &coedges[keep_idx];
            let drop_coedge = &coedges[drop_idx];
            if keep_coedge.edge == drop_coedge.edge {
                continue;
            }
            let (Some(keep_edge), Some(drop_edge)) = (
                body.edge(keep_coedge.edge).cloned(),
                body.edge(drop_coedge.edge).cloned(),
            ) else {
                continue;
            };

            // Collapse short edges by unifying their endpoints.
            for &s_idx in &short_indices {
                let s_id = coedges[s_idx].edge_id();
                if let Some(s_edge) = body.edge_by_id(s_id).cloned() {
                    let [sv0, sv1] = s_edge.vertex_ids();
                    let v0 = self.resolve(sv0);
                    let v1 = self.resolve(sv1);
                    if v0 != v1 {
                        let sep = body
                            .vertex_by_id(v0)
                            .zip(body.vertex_by_id(v1))
                            .map(|(a, b)| a.point.distance(b.point))
                            .unwrap_or(max_width);
                        let base_v_tol = body
                            .vertex_by_id(v0)
                            .map(|v| v.tolerance.linear())
                            .unwrap_or(0.0)
                            .max(
                                body.vertex_by_id(v1)
                                    .map(|v| v.tolerance.linear())
                                    .unwrap_or(0.0),
                            );
                        let (kv, dv) = higher_degree(body, v0, v1);
                        self.unify(kv, dv);
                        let kv = self.resolve(kv);
                        if let Some(v) = body.vertices.iter_mut().find(|v| v.vertex_id() == kv) {
                            let t = inflated(v.tolerance.linear().max(base_v_tol), sep * 0.5);
                            v.tolerance.set_linear(t);
                        }
                        self.journal
                            .merged(vec![kv.as_entity(), dv.as_entity()], kv.as_entity());
                    }
                    if deleted_edges.insert(s_id) {
                        self.journal.deleted(s_id.as_entity());
                    }
                }
            }

            // Merge drop_edge into keep_edge.
            let reverse = keep_coedge.sense == drop_coedge.sense;
            let [keep_v0, keep_v1] = keep_edge.vertex_ids();
            let [drop_v0, drop_v1] = drop_edge.vertex_ids();
            let (dv0, dv1) = if reverse {
                (drop_v1, drop_v0)
            } else {
                (drop_v0, drop_v1)
            };
            let kv0 = self.resolve(keep_v0);
            let dv0 = self.resolve(dv0);
            let mut merged_v0_tol = body
                .vertex_by_id(kv0)
                .map(|v| v.tolerance.linear())
                .unwrap_or(0.0)
                .max(body.vertex_by_id(dv0).map_or(0.0, |v| v.tolerance.linear()));
            if kv0 != dv0 {
                let (kv, dv) = higher_degree(body, kv0, dv0);
                self.unify(kv, dv);
                self.journal
                    .merged(vec![kv.as_entity(), dv.as_entity()], kv.as_entity());
            }
            let kv1 = self.resolve(keep_v1);
            let dv1 = self.resolve(dv1);
            let mut merged_v1_tol = body
                .vertex_by_id(kv1)
                .map(|v| v.tolerance.linear())
                .unwrap_or(0.0)
                .max(body.vertex_by_id(dv1).map_or(0.0, |v| v.tolerance.linear()));
            if kv1 != dv1 {
                let (kv, dv) = higher_degree(body, kv1, dv1);
                self.unify(kv, dv);
                self.journal
                    .merged(vec![kv.as_entity(), dv.as_entity()], kv.as_entity());
            }

            let margin = max_width * 0.5;
            let stated_edge_tol = keep_edge.tolerance.union(drop_edge.tolerance).linear();
            let new_edge_tol = inflated(stated_edge_tol, margin);
            if let Some(e) = body.edges.iter_mut().find(|e| e.id == keep_edge.id) {
                e.tolerance.widen_linear(new_edge_tol);
            }
            merged_v0_tol = inflated(merged_v0_tol, margin).max(new_edge_tol);
            merged_v1_tol = inflated(merged_v1_tol, margin).max(new_edge_tol);
            for (vid, req_tol) in [
                (self.resolve(kv0), merged_v0_tol),
                (self.resolve(kv1), merged_v1_tol),
            ] {
                if let Some(v) = body.vertices.iter_mut().find(|v| v.vertex_id() == vid) {
                    v.tolerance.widen_linear(req_tol);
                }
            }

            deleted_edges.insert(drop_edge.edge_id());
            self.journal
                .merged(vec![keep_edge.id, drop_edge.id], keep_edge.id);
            deleted_faces.insert(face.face_id());
            self.journal.deleted(face.id);
            self.sliver_faces_removed += 1;
            self.modified = true;

            // Re-point adjacent faces' coedges from drop_edge to keep_edge and drop short edges.
            let keep_curve = body.curve(keep_edge.curve).cloned();
            let surfaces = body.surfaces.clone();
            for shell in &mut body.shells {
                for other_face in &mut shell.faces {
                    if deleted_faces.contains(&other_face.face_id()) {
                        continue;
                    }
                    let mut touched = false;
                    for loop_ in &mut other_face.loops {
                        for coedge in &mut loop_.coedges {
                            if coedge.edge == drop_edge.id {
                                coedge.edge = keep_edge.id;
                                if reverse {
                                    coedge.sense = coedge.sense.flipped();
                                }
                                coedge.pcurve = None;
                                touched = true;
                            }
                        }
                        drop_coedges(loop_, &deleted_edges);
                    }
                    if touched
                        && let (Some(surface), Some(curve)) =
                            (surfaces.get(other_face.surface.0), keep_curve.as_ref())
                    {
                        let dev = max_curve_surface_distance(surface, curve);
                        if dev > other_face.tolerance.linear() {
                            other_face.tolerance.set_linear(dev * 1.01);
                        }
                    }
                }
            }
        }

        if deleted_faces.is_empty() {
            return;
        }
        body.edges
            .retain(|edge| !deleted_edges.contains(&edge.edge_id()));
        for shell in &mut body.shells {
            shell
                .faces
                .retain(|face| !deleted_faces.contains(&face.face_id()));
            for face in &mut shell.faces {
                face.loops.retain(|loop_| !loop_.coedges.is_empty());
            }
            shell.faces.retain(|face| !face.loops.is_empty());
        }
        body.shells.retain(|shell| !shell.faces.is_empty());
        self.notes.push(format!(
            "{} sliver face(s) collapsed",
            self.sliver_faces_removed
        ));
    }
}

/// Measure `(length, max_width, area)` of a sampled closed boundary polygon.
fn sliver_metrics(points: &[Point3]) -> Option<(f64, f64, f64)> {
    if points.len() < 3 {
        return None;
    }
    let mut max_dist_sq = 0.0_f64;
    let mut p_min = points[0];
    let mut p_max = points[0];
    for (i, &a) in points.iter().enumerate() {
        for &b in &points[(i + 1)..] {
            let diff = b - a;
            let d2 = diff.dot(diff);
            if d2 > max_dist_sq {
                max_dist_sq = d2;
                p_min = a;
                p_max = b;
            }
        }
    }
    let length = max_dist_sq.sqrt();
    if length <= 0.0 {
        return Some((0.0, 0.0, 0.0));
    }
    let dir = (p_max - p_min) * (1.0 / length);
    let perp: Vec<Vector3> = points
        .iter()
        .map(|&p| {
            let rel = p - p_min;
            rel - dir * rel.dot(dir)
        })
        .collect();
    let mut max_width_sq = 0.0_f64;
    for (i, &a) in perp.iter().enumerate() {
        for &b in &perp[(i + 1)..] {
            let diff = b - a;
            max_width_sq = max_width_sq.max(diff.dot(diff));
        }
    }
    let max_width = max_width_sq.sqrt();

    let origin = points[0];
    let mut cross_sum = Vector3::ZERO;
    for i in 1..(points.len() - 1) {
        let a = points[i] - origin;
        let b = points[i + 1] - origin;
        cross_sum = cross_sum + a.cross(b);
    }
    let area = 0.5 * cross_sum.length();
    Some((length, max_width, area))
}
