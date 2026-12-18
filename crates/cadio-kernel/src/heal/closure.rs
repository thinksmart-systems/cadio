//! Edge curve orientation alignment, periodic surface closure alignment, and seam simplification.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Point3, Sense, SurfaceDef, Vertex,
};

use crate::nurbs_ops::split_curve;

use super::{Repair, arc_length, drop_coedges, edge_uses, higher_degree, inflated, max_entity_id};

impl Repair {
    /// Check -> Clean: normalize any open-endpoint edge whose curve parameterization runs opposite
    /// to `edge.vertices[0] -> edge.vertices[1]`.
    pub(super) fn run_align_edge_curves(&mut self, body: &mut Body) {
        let mut checked = 0usize;
        let mut fixed = 0usize;
        let mut reversed_edge_ids: BTreeSet<u64> = BTreeSet::new();

        for idx in 0..body.edges.len() {
            let edge = body.edges[idx].clone();
            if edge.vertices[0] == edge.vertices[1] {
                continue;
            }
            let (Some(v0), Some(v1), Some(curve)) = (
                body.vertex(edge.vertices[0]),
                body.vertex(edge.vertices[1]),
                body.curve(edge.curve),
            ) else {
                continue;
            };
            checked += 1;
            let c0 = curve.point_at(0.0);
            let c1 = curve.point_at(1.0);
            let d_fwd = v0.point.distance(c0) + v1.point.distance(c1);
            let d_rev = v0.point.distance(c1) + v1.point.distance(c0);
            if d_rev + 1e-12 < d_fwd
                && (d_rev < d_fwd * 0.5
                    || d_rev <= edge.tolerance.linear().max(self.options.sew_tolerance))
                && let Some(reversed) = reverse_curve_def(curve)
            {
                let cref = CurveRef(body.curves.len());
                body.curves.push(reversed);
                body.edges[idx].curve = cref;
                reversed_edge_ids.insert(edge.id.value());
                fixed += 1;
                self.modified = true;
            }
        }

        if !reversed_edge_ids.is_empty() {
            for shell in &mut body.shells {
                for face in &mut shell.faces {
                    for loop_ in &mut face.loops {
                        for coedge in &mut loop_.coedges {
                            if reversed_edge_ids.contains(&coedge.edge.value()) {
                                coedge.pcurve = None;
                            }
                        }
                    }
                }
            }
            self.notes.push(format!(
                "align_edge_curves: normalized {fixed} reversed edge curve(s)"
            ));
        }
        self.record_rule_stats("align_edge_curves", checked, fixed, 0);
    }

    /// Check -> Clean: align periodic seam splits, repair collapsed pole/apex rim loops,
    /// and simplify redundant collinear/tangent seam split vertices (`edge_sharpness_simplify`).
    pub(super) fn run_surface_closure_align(&mut self, body: &mut Body, split_seams: bool) {
        let mut checked = 0usize;
        let mut fixed = 0usize;

        if split_seams {
            let (c1, f1) = self.align_closed_periodic_vertices(body);
            checked += c1;
            fixed += f1;

            let (c2, f2) = self.repair_collapsed_pole_apex_loops(body);
            checked += c2;
            fixed += f2;

            let (c3, f3) = self.align_seam_split_mismatches(body);
            checked += c3;
            fixed += f3;
        }

        let (c4, f4) = self.edge_sharpness_simplify(body);
        checked += c4;
        fixed += f4;

        self.record_rule_stats("surface_closure_align", checked, fixed, 0);
    }

    /// Unify distinct endpoints on closed periodic edges whose curve endpoints meet within
    /// `sew_tolerance`.
    fn align_closed_periodic_vertices(&mut self, body: &mut Body) -> (usize, usize) {
        let tol = self.options.sew_tolerance;
        let mut checked = 0usize;
        let mut fixed = 0usize;
        for edge in body.edges.clone() {
            if edge.vertices[0] == edge.vertices[1] {
                continue;
            }
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            checked += 1;
            if arc_length(curve) < self.options.min_edge_length {
                continue;
            }
            let curve_gap = curve.point_at(0.0).distance(curve.point_at(1.0));
            if curve_gap > edge.tolerance.linear().max(tol) {
                continue;
            }
            let (Some(v0), Some(v1)) =
                (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
            else {
                continue;
            };
            let sep = v0.point.distance(v1.point);
            if sep <= edge.tolerance.linear().max(tol) {
                let (keep, drop) = higher_degree(body, edge.vertices[0], edge.vertices[1]);
                self.unify(keep, drop);
                let keep = self.resolve(keep);
                let drop = self.resolve(drop);
                if keep != drop {
                    if let Some(v) = body.vertices.iter_mut().find(|v| v.id == keep) {
                        v.tolerance.set_linear(inflated(v.tolerance.linear(), sep));
                    }
                    self.journal.merged(vec![keep, drop], keep);
                    self.modified = true;
                    fixed += 1;
                }
            }
        }
        (checked, fixed)
    }

    /// Drop redundant collapsed pole/apex `VERTEX_LOOP`s on multi-loop `Cone` / `Sphere` faces
    /// so `cone_apex_fan` / `sphere_cap` tessellates watertightly.
    fn repair_collapsed_pole_apex_loops(&mut self, body: &mut Body) -> (usize, usize) {
        let min_len = self.options.min_edge_length.max(1e-6);
        let tol = self.options.sew_tolerance.max(1e-4);
        let mut checked = 0usize;
        let mut fixed = 0usize;
        let mut deleted_edges: BTreeSet<u64> = BTreeSet::new();

        for shell in &body.shells {
            for face in &shell.faces {
                if face.loops.len() < 2 {
                    continue;
                }
                let Some(surface) = body.surface(face.surface) else {
                    continue;
                };
                if !matches!(
                    surface,
                    SurfaceDef::Cone { .. } | SurfaceDef::Sphere { .. } | SurfaceDef::Nurbs(_)
                ) {
                    continue;
                }
                checked += face.loops.len();
                for loop_ in &face.loops {
                    let mut total_arc = 0.0;
                    let mut all_near_singularity = true;
                    for coedge in &loop_.coedges {
                        let Some(edge) = body.edge(coedge.edge) else {
                            all_near_singularity = false;
                            break;
                        };
                        let Some(curve) = body.curve(edge.curve) else {
                            all_near_singularity = false;
                            break;
                        };
                        total_arc += arc_length(curve);
                        for vid in edge.vertices {
                            let Some(v) = body.vertex(vid) else {
                                all_near_singularity = false;
                                break;
                            };
                            let near = match surface {
                                SurfaceDef::Cone { apex, .. } => v.point.distance(*apex) <= tol,
                                SurfaceDef::Sphere { centre, radius } => {
                                    let north = Point3::new(centre.x, centre.y, centre.z + *radius);
                                    let south = Point3::new(centre.x, centre.y, centre.z - *radius);
                                    v.point.distance(north) <= tol || v.point.distance(south) <= tol
                                }
                                SurfaceDef::Nurbs(_) => total_arc <= min_len,
                                _ => false,
                            };
                            if !near {
                                all_near_singularity = false;
                            }
                        }
                    }
                    if all_near_singularity && total_arc <= min_len {
                        for coedge in &loop_.coedges {
                            if deleted_edges.insert(coedge.edge.value()) {
                                self.journal.deleted(coedge.edge);
                                fixed += 1;
                                self.modified = true;
                            }
                        }
                    }
                }
            }
        }

        if !deleted_edges.is_empty() {
            for shell in &mut body.shells {
                for face in &mut shell.faces {
                    for loop_ in &mut face.loops {
                        drop_coedges(loop_, &deleted_edges);
                    }
                    face.loops.retain(|l| !l.coedges.is_empty());
                }
            }
            body.edges
                .retain(|e| !deleted_edges.contains(&e.id.value()));
        }
        (checked, fixed)
    }

    /// Split free-rim edges at intermediate free-rim vertices that lie on their curve within
    /// `sew_tolerance` so `sew_edges` can weld seam-split mismatches.
    fn align_seam_split_mismatches(&mut self, body: &mut Body) -> (usize, usize) {
        if body.kind == BodyKind::Wire {
            return (0, 0);
        }
        let tol = self.options.sew_tolerance;
        let uses = edge_uses(body);
        let free_edges: Vec<Edge> = body
            .edges
            .iter()
            .filter(|e| {
                let (f, r) = uses.get(&e.id.value()).copied().unwrap_or((0, 0));
                f + r == 1
            })
            .cloned()
            .collect();
        if free_edges.len() < 2 {
            return (free_edges.len(), 0);
        }

        let mut free_vertex_ids: BTreeSet<u64> = BTreeSet::new();
        for e in &free_edges {
            free_vertex_ids.insert(e.vertices[0].value());
            free_vertex_ids.insert(e.vertices[1].value());
        }
        let free_vertices: Vec<Vertex> = body
            .vertices
            .iter()
            .filter(|v| free_vertex_ids.contains(&v.id.value()))
            .cloned()
            .collect();

        let checked = free_edges.len();
        let mut fixed = 0usize;
        let mut next_id = max_entity_id(body) + 1;

        for edge in free_edges {
            let Some(curve) = body.curve(edge.curve).cloned() else {
                continue;
            };
            if arc_length(&curve) < self.options.min_edge_length * 4.0 {
                continue;
            }
            let mut best: Option<(EntityId, f64, f64)> = None;
            for v in &free_vertices {
                if v.id == edge.vertices[0] || v.id == edge.vertices[1] {
                    continue;
                }
                if let Some((t, dist)) = closest_param_on_curve(&curve, v.point)
                    && dist <= tol
                    && (0.02..=0.98).contains(&t)
                    && best.is_none_or(|(_, _, bd)| dist < bd)
                {
                    best = Some((v.id, t, dist));
                }
            }
            let Some((split_v, t, _)) = best else {
                continue;
            };
            let Some((left_curve, right_curve)) = split_curve_def(&curve, t) else {
                continue;
            };
            let left_cref = CurveRef(body.curves.len());
            body.curves.push(left_curve);
            let right_cref = CurveRef(body.curves.len());
            body.curves.push(right_curve);

            let e_left_id = EntityId::new(next_id);
            next_id += 1;
            let e_right_id = EntityId::new(next_id);
            next_id += 1;

            body.edges.push(Edge {
                id: e_left_id,
                curve: left_cref,
                vertices: [edge.vertices[0], split_v],
                tolerance: edge.tolerance,
            });
            body.edges.push(Edge {
                id: e_right_id,
                curve: right_cref,
                vertices: [split_v, edge.vertices[1]],
                tolerance: edge.tolerance,
            });
            body.edges.retain(|e| e.id != edge.id);

            for shell in &mut body.shells {
                for face in &mut shell.faces {
                    for loop_ in &mut face.loops {
                        let mut new_coedges = Vec::with_capacity(loop_.coedges.len() + 1);
                        for c in &loop_.coedges {
                            if c.edge == edge.id {
                                match c.sense {
                                    Sense::Forward => {
                                        new_coedges.push(Coedge {
                                            edge: e_left_id,
                                            sense: Sense::Forward,
                                            pcurve: None,
                                        });
                                        new_coedges.push(Coedge {
                                            edge: e_right_id,
                                            sense: Sense::Forward,
                                            pcurve: None,
                                        });
                                    }
                                    Sense::Reversed => {
                                        new_coedges.push(Coedge {
                                            edge: e_right_id,
                                            sense: Sense::Reversed,
                                            pcurve: None,
                                        });
                                        new_coedges.push(Coedge {
                                            edge: e_left_id,
                                            sense: Sense::Reversed,
                                            pcurve: None,
                                        });
                                    }
                                }
                            } else {
                                new_coedges.push(c.clone());
                            }
                        }
                        loop_.coedges = new_coedges;
                        loop_.split = None;
                    }
                }
            }

            self.journal.split(edge.id, vec![e_left_id, e_right_id]);
            self.modified = true;
            fixed += 1;
        }
        (checked, fixed)
    }

    /// Remove redundant collinear/tangent degree-2 split vertices (`edge_sharpness_simplify`).
    fn edge_sharpness_simplify(&mut self, body: &mut Body) -> (usize, usize) {
        let tol = self.options.sew_tolerance.clamp(1e-6, 1e-3);
        let mut checked = 0usize;
        let mut fixed = 0usize;

        loop {
            let mut vertex_edges: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
            for (idx, edge) in body.edges.iter().enumerate() {
                if edge.vertices[0] == edge.vertices[1] {
                    continue;
                }
                vertex_edges
                    .entry(edge.vertices[0].value())
                    .or_default()
                    .push(idx);
                vertex_edges
                    .entry(edge.vertices[1].value())
                    .or_default()
                    .push(idx);
            }

            let mut merged_one = false;
            for (v_val, e_indices) in vertex_edges {
                if e_indices.len() != 2 || e_indices[0] == e_indices[1] {
                    continue;
                }
                checked += 1;
                let e1 = body.edges[e_indices[0]].clone();
                let e2 = body.edges[e_indices[1]].clone();
                let v_id = EntityId::new(v_val);

                // Orient both edges so e1 ends at v_id and e2 starts at v_id.
                let (e1_start, e1_rev) = if e1.vertices[1] == v_id {
                    (e1.vertices[0], false)
                } else {
                    (e1.vertices[1], true)
                };
                let (e2_end, e2_rev) = if e2.vertices[0] == v_id {
                    (e2.vertices[1], false)
                } else {
                    (e2.vertices[0], true)
                };
                if e1_start == e2_end {
                    // Merging would create a closed periodic edge; only do so if curves merge cleanly,
                    // otherwise keep distinct to avoid collapsing a 2-edge loop into 1 edge.
                    continue;
                }

                // Check that every loop using e1 or e2 uses them consecutively across v_id.
                if !edges_consecutive_in_all_loops(body, e1.id, e2.id) {
                    continue;
                }

                let (Some(c1), Some(c2)) = (body.curve(e1.curve), body.curve(e2.curve)) else {
                    continue;
                };
                let Some(merged_curve) = merge_tangent_curves(c1, e1_rev, c2, e2_rev, tol) else {
                    continue;
                };

                let new_cref = CurveRef(body.curves.len());
                body.curves.push(merged_curve);
                body.edges[e_indices[0]].curve = new_cref;
                body.edges[e_indices[0]].vertices = [e1_start, e2_end];
                let e_tol = e1.tolerance.linear().max(e2.tolerance.linear());
                body.edges[e_indices[0]].tolerance.set_linear(e_tol);

                for shell in &mut body.shells {
                    for face in &mut shell.faces {
                        for loop_ in &mut face.loops {
                            for coedge in &mut loop_.coedges {
                                if coedge.edge == e1.id {
                                    if e1_rev {
                                        coedge.sense = coedge.sense.flipped();
                                    }
                                    coedge.pcurve = None;
                                }
                            }
                            drop_coedges(loop_, &BTreeSet::from([e2.id.value()]));
                        }
                    }
                }
                body.edges.retain(|e| e.id != e2.id);
                self.journal.merged(vec![e1.id, e2.id], e1.id);
                self.journal.deleted(v_id);
                self.modified = true;
                fixed += 1;
                merged_one = true;
                break;
            }
            if !merged_one {
                break;
            }
        }
        (checked, fixed)
    }
}

pub(super) fn split_curve_def(curve: &CurveDef, u: f64) -> Option<(CurveDef, CurveDef)> {
    if !(0.0 < u && u < 1.0) {
        return None;
    }
    match curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let l1 = *length * u;
            let l2 = *length * (1.0 - u);
            let mid = *origin + *direction * l1;
            Some((
                CurveDef::Line {
                    origin: *origin,
                    direction: *direction,
                    length: l1,
                },
                CurveDef::Line {
                    origin: mid,
                    direction: *direction,
                    length: l2,
                },
            ))
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            let s1 = *span * u;
            let s2 = *span * (1.0 - u);
            Some((
                CurveDef::Circle {
                    centre: *centre,
                    normal: *normal,
                    radius: *radius,
                    start: *start,
                    span: s1,
                },
                CurveDef::Circle {
                    centre: *centre,
                    normal: *normal,
                    radius: *radius,
                    start: *start + s1,
                    span: s2,
                },
            ))
        }
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            let s1 = *span * u;
            let s2 = *span * (1.0 - u);
            Some((
                CurveDef::Ellipse {
                    centre: *centre,
                    normal: *normal,
                    x_axis: *x_axis,
                    major: *major,
                    minor: *minor,
                    start: *start,
                    span: s1,
                },
                CurveDef::Ellipse {
                    centre: *centre,
                    normal: *normal,
                    x_axis: *x_axis,
                    major: *major,
                    minor: *minor,
                    start: *start + s1,
                    span: s2,
                },
            ))
        }
        CurveDef::Nurbs(nurbs) => {
            let [k0, k1] = nurbs.domain();
            let k = k0 + (k1 - k0) * u;
            let (left, right) = split_curve(nurbs, k).ok()?;
            Some((CurveDef::Nurbs(left), CurveDef::Nurbs(right)))
        }
        CurveDef::CylinderSeam { .. } => None,
    }
}

fn closest_param_on_curve(curve: &CurveDef, point: Point3) -> Option<(f64, f64)> {
    const N: usize = 32;
    let mut best_t = 0.0_f64;
    let mut best_d = f64::INFINITY;
    for k in 0..=N {
        let t = k as f64 / N as f64;
        let d = curve.point_at(t).distance(point);
        if d < best_d {
            best_d = d;
            best_t = t;
        }
    }
    let mut lo = (best_t - 1.0 / N as f64).max(0.0);
    let mut hi = (best_t + 1.0 / N as f64).min(1.0);
    for _ in 0..16 {
        let m1 = lo + (hi - lo) / 3.0;
        let m2 = hi - (hi - lo) / 3.0;
        let d1 = curve.point_at(m1).distance(point);
        let d2 = curve.point_at(m2).distance(point);
        if d1 < d2 {
            hi = m2;
            if d1 < best_d {
                best_d = d1;
                best_t = m1;
            }
        } else {
            lo = m1;
            if d2 < best_d {
                best_d = d2;
                best_t = m2;
            }
        }
    }
    best_d.is_finite().then_some((best_t, best_d))
}

fn edges_consecutive_in_all_loops(body: &Body, e1: EntityId, e2: EntityId) -> bool {
    let mut saw_pair = false;
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                let n = loop_.coedges.len();
                let has1 = loop_.coedges.iter().any(|c| c.edge == e1);
                let has2 = loop_.coedges.iter().any(|c| c.edge == e2);
                if !has1 && !has2 {
                    continue;
                }
                if has1 != has2 || n < 3 {
                    return false;
                }
                let mut consecutive = false;
                for i in 0..n {
                    let a = loop_.coedges[i].edge;
                    let b = loop_.coedges[(i + 1) % n].edge;
                    if (a == e1 && b == e2) || (a == e2 && b == e1) {
                        consecutive = true;
                        break;
                    }
                }
                if !consecutive {
                    return false;
                }
                saw_pair = true;
            }
        }
    }
    saw_pair
}

fn merge_tangent_curves(
    c1: &CurveDef,
    e1_rev: bool,
    c2: &CurveDef,
    e2_rev: bool,
    tol: f64,
) -> Option<CurveDef> {
    match (c1, c2) {
        (
            CurveDef::Line {
                origin: o1,
                direction: d1,
                length: l1,
            },
            CurveDef::Line {
                direction: d2,
                length: l2,
                ..
            },
        ) => {
            let dir1 = if e1_rev {
                (*d1).normalized()? * -1.0
            } else {
                (*d1).normalized()?
            };
            let dir2 = if e2_rev {
                (*d2).normalized()? * -1.0
            } else {
                (*d2).normalized()?
            };
            if dir1.dot(dir2) < 1.0 - 1e-6 {
                return None;
            }
            let start = if e1_rev { *o1 + *d1 * *l1 } else { *o1 };
            Some(CurveDef::Line {
                origin: start,
                direction: dir1,
                length: *l1 + *l2,
            })
        }
        (
            CurveDef::Circle {
                centre: c1_pt,
                normal: n1,
                radius: r1,
                start: s1,
                span: sp1,
            },
            CurveDef::Circle {
                centre: c2_pt,
                normal: n2,
                radius: r2,
                span: sp2,
                ..
            },
        ) => {
            if c1_pt.distance(*c2_pt) > tol || (*r1 - *r2).abs() > tol {
                return None;
            }
            let u1 = (*n1).normalized()?;
            let u2 = (*n2).normalized()?;
            let eff_n1 = if e1_rev { u1 * -1.0 } else { u1 };
            let eff_n2 = if e2_rev { u2 * -1.0 } else { u2 };
            if eff_n1.dot(eff_n2) < 1.0 - 1e-6 {
                return None;
            }
            let total_span = if e1_rev { -*sp1 } else { *sp1 }
                + if e2_rev {
                    if u1.dot(u2) > 0.0 { -*sp2 } else { *sp2 }
                } else if u1.dot(u2) > 0.0 {
                    *sp2
                } else {
                    -*sp2
                };
            if total_span.abs() >= std::f64::consts::TAU - 1e-6 {
                return None;
            }
            let start = if e1_rev { *s1 + *sp1 } else { *s1 };
            Some(CurveDef::Circle {
                centre: *c1_pt,
                normal: u1,
                radius: *r1,
                start,
                span: if e1_rev { -total_span } else { total_span },
            })
        }
        _ => None,
    }
}

/// Reverse a `CurveDef`'s parameterization so `rev.point_at(t) == curve.point_at(1 - t)`.
fn reverse_curve_def(curve: &CurveDef) -> Option<CurveDef> {
    match curve {
        CurveDef::Line {
            direction, length, ..
        } => Some(CurveDef::Line {
            origin: curve.point_at(1.0),
            direction: *direction * -1.0,
            length: *length,
        }),
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => Some(CurveDef::Circle {
            centre: *centre,
            normal: *normal,
            radius: *radius,
            start: start + span,
            span: -span,
        }),
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Some(CurveDef::Ellipse {
            centre: *centre,
            normal: *normal,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span,
            span: -span,
        }),
        CurveDef::Nurbs(nurbs) => {
            let u_min = nurbs.knots.first().copied().unwrap_or(0.0);
            let u_max = nurbs.knots.last().copied().unwrap_or(1.0);
            let mut control = nurbs.control.clone();
            control.reverse();
            let mut weights = nurbs.weights.clone();
            weights.reverse();
            let knots = nurbs
                .knots
                .iter()
                .rev()
                .map(|&k| u_min + u_max - k)
                .collect();
            cadio_model::NurbsCurve::new(nurbs.degree, control, weights, knots)
                .ok()
                .map(CurveDef::Nurbs)
        }
        CurveDef::CylinderSeam { .. } => None,
    }
}
