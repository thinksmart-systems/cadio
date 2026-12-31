//! Self-intersecting and figure-8 loop detection and splitting.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Loop, Point2, Point3, Sense, SurfaceDef,
    Vector3, Vertex,
};

use crate::pcurve;
use crate::surface_eval::SurfaceEval;

use super::closure::split_curve_def;
use super::{Repair, inflated, max_entity_id, unwrap_near};

impl Repair {
    pub(super) fn run_split_self_intersecting_loops(&mut self, body: &mut Body) {
        let checked = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .map(|f| f.loops.len())
            .sum();
        let before_faces = body.face_count();
        let before_loops: usize = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .map(|f| f.loops.len())
            .sum();
        self.split_self_intersecting_loops(body);
        let after_loops: usize = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .map(|f| f.loops.len())
            .sum();
        let fixed = (body.face_count().saturating_sub(before_faces))
            + (after_loops.saturating_sub(before_loops));
        self.record_rule_stats("split_self_intersecting_loops", checked, fixed, 0);
    }

    /// Detect figure-8 / crossing 2D/3D loops and split them into simple outer/inner loops.
    fn split_self_intersecting_loops(&mut self, body: &mut Body) {
        let mut next_id = max_entity_id(body) + 1;
        let tol = self.options.sew_tolerance.max(1e-3);

        // Pass 1: split geometrically crossing edges inside any loop.
        let mut guard = 0usize;
        while guard < 16 {
            guard += 1;
            let mut crossing: Option<(EntityId, usize, usize, f64, f64, Point3)> = None;
            'outer: for shell in &body.shells {
                for face in &shell.faces {
                    let Some(surface) = body.surface(face.surface) else {
                        continue;
                    };
                    for loop_ in &face.loops {
                        let n = loop_.coedges.len();
                        if n < 4 {
                            continue;
                        }
                        let poly2d: Vec<Vec<(f64, Point2)>> = loop_
                            .coedges
                            .iter()
                            .map(|c| sample_coedge_2d(body, surface, c))
                            .collect();
                        for i in 0..n {
                            for j in (i + 2)..n {
                                if i == 0 && j == n - 1 {
                                    continue;
                                }
                                if let Some((s_co, t_co, pt3)) = find_coedge_crossing(
                                    body,
                                    &loop_.coedges[i],
                                    &loop_.coedges[j],
                                    &poly2d[i],
                                    &poly2d[j],
                                    tol,
                                ) {
                                    let edge_i = loop_.coedges[i].edge;
                                    let edge_j = loop_.coedges[j].edge;
                                    if edge_i != edge_j {
                                        crossing = Some((edge_i, i, j, s_co, t_co, pt3));
                                        self.apply_edge_crossing_split(
                                            body,
                                            edge_i,
                                            loop_.coedges[i].sense,
                                            s_co,
                                            edge_j,
                                            loop_.coedges[j].sense,
                                            t_co,
                                            pt3,
                                            &mut next_id,
                                        );
                                        break 'outer;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if crossing.is_none() {
                break;
            }
        }

        // Pass 2: split topological figure-8 loops at repeated vertices into simple loops.
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                let surface = body.surfaces.get(face.surface.0).cloned();
                let mut new_loops = Vec::new();
                let mut face_changed = false;
                for loop_ in &face.loops {
                    // A periodic seam-slit loop traverses the same seam edge in both senses;
                    // splitting it at its repeated seam vertex would destroy the seam slit
                    // needed by `cone_apex_fan` / `seam_split_belt_rings` / periodic trimmers.
                    if loop_has_seam_slit(loop_) {
                        new_loops.push(loop_.clone());
                        continue;
                    }
                    let parts = split_loop_at_repeated_vertices(&body.edges, loop_);
                    if parts.len() <= 1 {
                        new_loops.push(loop_.clone());
                        continue;
                    }
                    face_changed = true;
                    let mut areas: Vec<f64> = Vec::with_capacity(parts.len());
                    let mut polys: Vec<Vec<Point2>> = Vec::with_capacity(parts.len());
                    for part in &parts {
                        let pts = loop_2d_polygon(
                            &body.edges,
                            &body.curves,
                            &body.vertices,
                            surface.as_ref(),
                            part,
                        );
                        areas.push(polygon_signed_area(&pts));
                        polys.push(pts);
                    }
                    let largest_idx = (0..parts.len())
                        .max_by(|&a, &b| areas[a].abs().total_cmp(&areas[b].abs()))
                        .unwrap_or(0);
                    let largest_sign = areas[largest_idx].signum();
                    for (idx, mut part) in parts.into_iter().enumerate() {
                        part.split = None;
                        if idx == largest_idx {
                            part.internal = loop_.internal;
                        } else {
                            let inside = polygon_interior_sample(&polys[idx])
                                .is_some_and(|p| point_in_polygon(p, &polys[largest_idx]));
                            let opposite_sign = areas[idx].signum() * largest_sign < 0.0;
                            part.internal = if loop_.internal { true } else { inside };
                            // Disjoint exterior lobes wind consistently with the largest lobe.
                            if !loop_.internal && !inside && opposite_sign {
                                part.coedges.reverse();
                                for coedge in &mut part.coedges {
                                    coedge.sense = coedge.sense.flipped();
                                }
                            }
                        }
                        new_loops.push(part);
                    }
                }
                if face_changed {
                    face.loops = new_loops;
                    self.modified = true;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_edge_crossing_split(
        &mut self,
        body: &mut Body,
        edge_i_id: EntityId,
        sense_i: Sense,
        s_co: f64,
        edge_j_id: EntityId,
        sense_j: Sense,
        t_co: f64,
        cross_pt: Point3,
        next_id: &mut u64,
    ) {
        let Some(edge_i) = body.edge(edge_i_id).cloned() else {
            return;
        };
        let Some(edge_j) = body.edge(edge_j_id).cloned() else {
            return;
        };
        let Some(curve_i) = body.curve(edge_i.curve).cloned() else {
            return;
        };
        let Some(curve_j) = body.curve(edge_j.curve).cloned() else {
            return;
        };
        let u_i = match sense_i {
            Sense::Forward => s_co,
            Sense::Reversed => 1.0 - s_co,
        };
        let u_j = match sense_j {
            Sense::Forward => t_co,
            Sense::Reversed => 1.0 - t_co,
        };
        let Some((ci_a, ci_b)) = split_curve_def(&curve_i, u_i) else {
            return;
        };
        let Some((cj_a, cj_b)) = split_curve_def(&curve_j, u_j) else {
            return;
        };

        let crossing_gap = curve_i.point_at(u_i).distance(curve_j.point_at(u_j));
        let v_cross_id = EntityId::new(*next_id);
        *next_id += 1;
        let v_tol = inflated(
            edge_i
                .tolerance
                .linear()
                .max(edge_j.tolerance.linear())
                .max(body.tolerance.linear()),
            0.5 * crossing_gap,
        );
        body.vertices.push(Vertex {
            id: v_cross_id,
            point: cross_pt,
            tolerance: body.tolerance.with_linear(v_tol).unwrap_or(body.tolerance),
        });
        self.journal.created(v_cross_id);

        let ci_a_ref = CurveRef(body.curves.len());
        body.curves.push(ci_a);
        let ci_b_ref = CurveRef(body.curves.len());
        body.curves.push(ci_b);
        let cj_a_ref = CurveRef(body.curves.len());
        body.curves.push(cj_a);
        let cj_b_ref = CurveRef(body.curves.len());
        body.curves.push(cj_b);

        let ei_a = EntityId::new(*next_id);
        *next_id += 1;
        let ei_b = EntityId::new(*next_id);
        *next_id += 1;
        let ej_a = EntityId::new(*next_id);
        *next_id += 1;
        let ej_b = EntityId::new(*next_id);
        *next_id += 1;

        body.edges
            .retain(|e| e.id != edge_i_id && e.id != edge_j_id);
        body.edges.push(Edge {
            id: ei_a,
            curve: ci_a_ref,
            vertices: [edge_i.vertices[0], v_cross_id],
            tolerance: edge_i.tolerance,
        });
        body.edges.push(Edge {
            id: ei_b,
            curve: ci_b_ref,
            vertices: [v_cross_id, edge_i.vertices[1]],
            tolerance: edge_i.tolerance,
        });
        body.edges.push(Edge {
            id: ej_a,
            curve: cj_a_ref,
            vertices: [edge_j.vertices[0], v_cross_id],
            tolerance: edge_j.tolerance,
        });
        body.edges.push(Edge {
            id: ej_b,
            curve: cj_b_ref,
            vertices: [v_cross_id, edge_j.vertices[1]],
            tolerance: edge_j.tolerance,
        });

        self.journal.split(edge_i_id, vec![ei_a, ei_b]);
        self.journal.split(edge_j_id, vec![ej_a, ej_b]);

        for shell in &mut body.shells {
            for face in &mut shell.faces {
                for loop_ in &mut face.loops {
                    let mut expanded = Vec::with_capacity(loop_.coedges.len() + 2);
                    for coedge in &loop_.coedges {
                        if coedge.edge == edge_i_id {
                            let (first, second) = match coedge.sense {
                                Sense::Forward => (ei_a, ei_b),
                                Sense::Reversed => (ei_b, ei_a),
                            };
                            expanded.push(Coedge {
                                edge: first,
                                sense: coedge.sense,
                                pcurve: None,
                            });
                            expanded.push(Coedge {
                                edge: second,
                                sense: coedge.sense,
                                pcurve: None,
                            });
                        } else if coedge.edge == edge_j_id {
                            let (first, second) = match coedge.sense {
                                Sense::Forward => (ej_a, ej_b),
                                Sense::Reversed => (ej_b, ej_a),
                            };
                            expanded.push(Coedge {
                                edge: first,
                                sense: coedge.sense,
                                pcurve: None,
                            });
                            expanded.push(Coedge {
                                edge: second,
                                sense: coedge.sense,
                                pcurve: None,
                            });
                        } else {
                            expanded.push(coedge.clone());
                        }
                    }
                    loop_.coedges = expanded;
                    loop_.split = None;
                }
            }
        }
        self.modified = true;
    }
}

fn sample_coedge_2d(body: &Body, surface: &SurfaceDef, coedge: &Coedge) -> Vec<(f64, Point2)> {
    let steps = 8usize;
    if let Some(pcurve) = &coedge.pcurve {
        return (0..=steps)
            .map(|k| {
                let s = k as f64 / steps as f64;
                let t = match coedge.sense {
                    Sense::Forward => s,
                    Sense::Reversed => 1.0 - s,
                };
                (s, pcurve.point_at(t))
            })
            .collect();
    }
    let Some(edge) = body.edge(coedge.edge) else {
        return Vec::new();
    };
    let Some(curve) = body.curve(edge.curve) else {
        return Vec::new();
    };
    let (period_u, period_v) = surface.period();
    let mut out: Vec<(f64, Point2)> = Vec::with_capacity(steps + 1);
    for k in 0..=steps {
        let s = k as f64 / steps as f64;
        let t = match coedge.sense {
            Sense::Forward => s,
            Sense::Reversed => 1.0 - s,
        };
        let pt = curve.point_at(t);
        let uv = pcurve::parameters(surface, pt)
            .or_else(|| SurfaceEval::closest_point(surface, pt, None, 1.0).map(|p| (p.u, p.v)));
        if let Some((mut u, mut v)) = uv {
            if let Some((_, prev)) = out.last() {
                u = unwrap_near(prev.x, u, period_u);
                v = unwrap_near(prev.y, v, period_v);
            }
            out.push((s, Point2::new(u, v)));
        }
    }
    out
}

fn find_coedge_crossing(
    body: &Body,
    ci: &Coedge,
    cj: &Coedge,
    pi: &[(f64, Point2)],
    pj: &[(f64, Point2)],
    tol3d: f64,
) -> Option<(f64, f64, Point3)> {
    if pi.len() < 2 || pj.len() < 2 {
        return None;
    }
    let curve_i = body.curve(body.edge(ci.edge)?.curve)?;
    let curve_j = body.curve(body.edge(cj.edge)?.curve)?;
    for a in 0..(pi.len() - 1) {
        let (sa0, pa0) = pi[a];
        let (sa1, pa1) = pi[a + 1];
        for b in 0..(pj.len() - 1) {
            let (tb0, pb0) = pj[b];
            let (tb1, pb1) = pj[b + 1];
            let Some((alpha, beta)) = segment_intersection_2d(pa0, pa1, pb0, pb1) else {
                continue;
            };
            let s_co = sa0 + (sa1 - sa0) * alpha;
            let t_co = tb0 + (tb1 - tb0) * beta;
            if s_co <= 1e-4 || s_co >= 1.0 - 1e-4 || t_co <= 1e-4 || t_co >= 1.0 - 1e-4 {
                continue;
            }
            let u_i = match ci.sense {
                Sense::Forward => s_co,
                Sense::Reversed => 1.0 - s_co,
            };
            let u_j = match cj.sense {
                Sense::Forward => t_co,
                Sense::Reversed => 1.0 - t_co,
            };
            let pt_i = curve_i.point_at(u_i);
            let pt_j = curve_j.point_at(u_j);
            if pt_i.distance(pt_j) <= tol3d {
                return Some((
                    s_co,
                    t_co,
                    Point3::new(
                        0.5 * (pt_i.x + pt_j.x),
                        0.5 * (pt_i.y + pt_j.y),
                        0.5 * (pt_i.z + pt_j.z),
                    ),
                ));
            }
        }
    }
    None
}

fn segment_intersection_2d(a0: Point2, a1: Point2, b0: Point2, b1: Point2) -> Option<(f64, f64)> {
    let dax = a1.x - a0.x;
    let day = a1.y - a0.y;
    let dbx = b1.x - b0.x;
    let dby = b1.y - b0.y;
    let denom = dax * dby - day * dbx;
    if denom.abs() <= 1e-12 {
        return None;
    }
    let dx = b0.x - a0.x;
    let dy = b0.y - a0.y;
    let alpha = (dx * dby - dy * dbx) / denom;
    let beta = (dx * day - dy * dax) / denom;
    if (-1e-9..=1.0 + 1e-9).contains(&alpha) && (-1e-9..=1.0 + 1e-9).contains(&beta) {
        Some((alpha.clamp(0.0, 1.0), beta.clamp(0.0, 1.0)))
    } else {
        None
    }
}

fn loop_has_seam_slit(loop_: &Loop) -> bool {
    let mut dirs: BTreeMap<u64, (bool, bool)> = BTreeMap::new();
    for c in &loop_.coedges {
        let entry = dirs.entry(c.edge.value()).or_default();
        match c.sense {
            Sense::Forward => entry.0 = true,
            Sense::Reversed => entry.1 = true,
        }
    }
    dirs.values().any(|&(f, r)| f && r)
}

fn split_loop_at_repeated_vertices(edges: &[Edge], loop_: &Loop) -> Vec<Loop> {
    let coedges = &loop_.coedges;
    let n = coedges.len();
    if n < 2 {
        return vec![loop_.clone()];
    }
    let start_vertex = |coedge: &Coedge| -> Option<u64> {
        let edge = edges.iter().find(|e| e.id == coedge.edge)?;
        Some(match coedge.sense {
            Sense::Forward => edge.vertices[0].value(),
            Sense::Reversed => edge.vertices[1].value(),
        })
    };
    let mut seen: BTreeMap<u64, usize> = BTreeMap::new();
    for (idx, coedge) in coedges.iter().enumerate() {
        let Some(v) = start_vertex(coedge) else {
            return vec![loop_.clone()];
        };
        if let Some(&prev_idx) = seen.get(&v) {
            let inner = Loop {
                coedges: coedges[prev_idx..idx].to_vec(),
                split: None,
                internal: loop_.internal,
            };
            let mut outer_coedges = coedges[idx..].to_vec();
            outer_coedges.extend_from_slice(&coedges[..prev_idx]);
            let outer = Loop {
                coedges: outer_coedges,
                split: None,
                internal: loop_.internal,
            };
            let mut result = split_loop_at_repeated_vertices(edges, &inner);
            result.extend(split_loop_at_repeated_vertices(edges, &outer));
            return result;
        }
        seen.insert(v, idx);
    }
    vec![loop_.clone()]
}

fn loop_2d_polygon(
    edges: &[Edge],
    curves: &[CurveDef],
    vertices: &[Vertex],
    surface: Option<&SurfaceDef>,
    loop_: &Loop,
) -> Vec<Point2> {
    let mut pts = Vec::new();
    for coedge in &loop_.coedges {
        if let Some(pcurve) = &coedge.pcurve {
            let t = match coedge.sense {
                Sense::Forward => 0.0,
                Sense::Reversed => 1.0,
            };
            pts.push(pcurve.point_at(t));
            let t_mid = 0.5;
            pts.push(pcurve.point_at(t_mid));
            continue;
        }
        let Some(edge) = edges.iter().find(|e| e.id == coedge.edge) else {
            continue;
        };
        let p3 = if let Some(curve) = curves.get(edge.curve.0) {
            let t = match coedge.sense {
                Sense::Forward => 0.0,
                Sense::Reversed => 1.0,
            };
            curve.point_at(t)
        } else if let Some(v) = vertices.iter().find(|v| {
            v.id == match coedge.sense {
                Sense::Forward => edge.vertices[0],
                Sense::Reversed => edge.vertices[1],
            }
        }) {
            v.point
        } else {
            continue;
        };
        if let Some(surf) = surface
            && let Some((u, v)) = pcurve::parameters(surf, p3)
                .or_else(|| SurfaceEval::closest_point(surf, p3, None, 1.0).map(|p| (p.u, p.v)))
        {
            pts.push(Point2::new(u, v));
        } else {
            pts.push(Point2::new(p3.x, p3.y));
        }
    }
    pts
}

fn polygon_signed_area(pts: &[Point2]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut area2 = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        area2 += a.x * b.y - b.x * a.y;
    }
    0.5 * area2
}

fn polygon_interior_sample(poly: &[Point2]) -> Option<Point2> {
    if poly.is_empty() {
        return None;
    }
    let inv = 1.0 / poly.len() as f64;
    let centroid = Point2::new(
        poly.iter().map(|p| p.x).sum::<f64>() * inv,
        poly.iter().map(|p| p.y).sum::<f64>() * inv,
    );
    if poly.len() < 3 || point_in_polygon(centroid, poly) {
        return Some(centroid);
    }
    let sign = polygon_signed_area(poly).signum();
    let a = poly[0];
    let b = poly[1];
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len > 1e-12 {
        let nx = -dy / len * sign;
        let ny = dx / len * sign;
        let cand = Point2::new(
            0.5 * (a.x + b.x) + nx * 1e-4 * len,
            0.5 * (a.y + b.y) + ny * 1e-4 * len,
        );
        if point_in_polygon(cand, poly) {
            return Some(cand);
        }
    }
    Some(centroid)
}

fn point_in_polygon(pt: Point2, poly: &[Point2]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if ((a.y > pt.y) != (b.y > pt.y)) && (pt.x < (b.x - a.x) * (pt.y - a.y) / (b.y - a.y) + a.x)
        {
            inside = !inside;
        }
    }
    inside
}

fn flip_sense(sense: Sense) -> Sense {
    match sense {
        Sense::Forward => Sense::Reversed,
        Sense::Reversed => Sense::Forward,
    }
}

fn loop_projected_signed_area(body: &Body, loop_: &Loop, u_axis: Vector3, v_axis: Vector3) -> f64 {
    let mut pts2: Vec<(f64, f64)> = Vec::new();
    for coedge in &loop_.coedges {
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        if let Some(curve) = body.curve(edge.curve) {
            let params: [f64; 4] = match coedge.sense {
                Sense::Forward => [0.0, 0.25, 0.5, 0.75],
                Sense::Reversed => [1.0, 0.75, 0.5, 0.25],
            };
            for t in params {
                let p = Vector3::from(curve.point_at(t));
                pts2.push((p.dot(u_axis), p.dot(v_axis)));
            }
        } else {
            let v_id = match coedge.sense {
                Sense::Forward => edge.vertices[0],
                Sense::Reversed => edge.vertices[1],
            };
            if let Some(v) = body.vertex(v_id) {
                let p = Vector3::from(v.point);
                pts2.push((p.dot(u_axis), p.dot(v_axis)));
            }
        }
    }
    if pts2.len() < 3 {
        return 0.0;
    }
    let (ox, oy) = pts2[0];
    let mut doubled = 0.0;
    for i in 0..pts2.len() {
        let j = (i + 1) % pts2.len();
        let (x0, y0) = (pts2[i].0 - ox, pts2[i].1 - oy);
        let (x1, y1) = (pts2[j].0 - ox, pts2[j].1 - oy);
        doubled += x0 * y1 - x1 * y0;
    }
    0.5 * doubled
}

fn coedge_vertices(body: &Body, coedge: &cadio_model::Coedge) -> Option<(EntityId, EntityId)> {
    let edge = body.edge(coedge.edge)?;
    Some(match coedge.sense {
        Sense::Forward => (edge.vertices[0], edge.vertices[1]),
        Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
    })
}

/// Heal planar inner hole loops whose winding matches their outer boundary (e.g., imported
/// solids where a hole rim was written with the same sense as the outer loop, causing the
/// adjacent cylindrical bore wall's seam loop to wind 4π instead of 0).
///
/// Reverses each inverted inner loop together with its matching closed rim sub-chain on the
/// adjacent face to preserve exact manifold opposite-sense pairing and vertex-to-vertex
/// continuity. Returns `(face_id, adjacent_face_id)` for every repaired inner loop.
pub fn heal_inverted_inner_loops(body: &mut Body) -> Vec<(EntityId, EntityId)> {
    let area_eps = body.tolerance.resolution().powi(2).max(1e-12);
    let mut repaired: Vec<(EntityId, EntityId)> = Vec::new();

    for shell_idx in 0..body.shells.len() {
        let mut flips: Vec<(usize, usize, usize, usize, usize, usize)> = Vec::new();
        {
            let faces = &body.shells[shell_idx].faces;
            for (face_idx, face) in faces.iter().enumerate() {
                if face.loops.len() < 2 {
                    continue;
                }
                let normal = match body.surface(face.surface) {
                    Some(SurfaceDef::Plane { normal, .. }) => normal.normalized(),
                    Some(SurfaceDef::Nurbs(ns)) => {
                        crate::nurbs::support_plane(ns, body.tolerance.linear())
                            .map(|(_, normal)| normal)
                    }
                    _ => None,
                };
                let Some(n) = normal else {
                    continue;
                };
                let (u_axis, v_axis) = CurveDef::basis(n);
                let outer_idx = face.loops.iter().position(|l| !l.internal).unwrap_or(0);
                let outer_signed =
                    loop_projected_signed_area(body, &face.loops[outer_idx], u_axis, v_axis);
                if outer_signed.abs() <= area_eps {
                    continue;
                }
                for (loop_idx, inner_loop) in face.loops.iter().enumerate() {
                    if loop_idx == outer_idx
                        || !inner_loop.internal
                        || inner_loop.coedges.is_empty()
                    {
                        continue;
                    }
                    let inner_signed = loop_projected_signed_area(body, inner_loop, u_axis, v_axis);
                    if inner_signed.abs() <= area_eps || outer_signed * inner_signed <= 0.0 {
                        continue;
                    }
                    let edge_set: BTreeSet<EntityId> =
                        inner_loop.coedges.iter().map(|c| c.edge).collect();
                    if edge_set.len() != inner_loop.coedges.len() {
                        continue;
                    }
                    let mut candidate: Option<(usize, usize, usize, usize)> = None;
                    let mut ambiguous = false;
                    for (sib_f, sib_face) in faces.iter().enumerate() {
                        if sib_f == face_idx {
                            continue;
                        }
                        for (sib_l, sib_loop) in sib_face.loops.iter().enumerate() {
                            let matching: Vec<usize> = sib_loop
                                .coedges
                                .iter()
                                .enumerate()
                                .filter_map(|(i, c)| edge_set.contains(&c.edge).then_some(i))
                                .collect();
                            if matching.is_empty() {
                                continue;
                            }
                            if matching.len() != edge_set.len() || candidate.is_some() {
                                ambiguous = true;
                                break;
                            }
                            let n = sib_loop.coedges.len();
                            let k = matching.len();
                            // Find a contiguous cyclic run of length `k` in `sib_loop.coedges`
                            // (including runs that wrap around index 0).
                            let start_idx = if k == n {
                                Some(0)
                            } else {
                                (0..n).find(|&s| {
                                    edge_set.contains(&sib_loop.coedges[s].edge)
                                        && !edge_set
                                            .contains(&sib_loop.coedges[(s + n - 1) % n].edge)
                                        && (0..k).all(|off| {
                                            edge_set.contains(&sib_loop.coedges[(s + off) % n].edge)
                                        })
                                })
                            };
                            let Some(start_idx) = start_idx else {
                                ambiguous = true;
                                break;
                            };
                            let end_idx = (start_idx + k - 1) % n;
                            let closed_rim = match (
                                coedge_vertices(body, &sib_loop.coedges[start_idx]),
                                coedge_vertices(body, &sib_loop.coedges[end_idx]),
                            ) {
                                (Some((v_start, _)), Some((_, v_end))) => v_start == v_end,
                                _ => false,
                            };
                            if !closed_rim {
                                ambiguous = true;
                                break;
                            }
                            candidate = Some((sib_f, sib_l, start_idx, k));
                        }
                        if ambiguous {
                            break;
                        }
                    }
                    if !ambiguous && let Some((sib_f, sib_l, sib_start, sib_len)) = candidate {
                        flips.push((face_idx, loop_idx, sib_f, sib_l, sib_start, sib_len));
                    }
                }
            }
        }
        let faces = &mut body.shells[shell_idx].faces;
        for (face_idx, loop_idx, sib_f, sib_l, sib_start, sib_len) in flips {
            let inner_coedges = &mut faces[face_idx].loops[loop_idx].coedges;
            inner_coedges.reverse();
            for c in inner_coedges.iter_mut() {
                c.sense = flip_sense(c.sense);
                c.pcurve = None;
            }
            let sib_coedges = &mut faces[sib_f].loops[sib_l].coedges;
            let n = sib_coedges.len();
            for off in 0..(sib_len / 2) {
                let a = (sib_start + off) % n;
                let b = (sib_start + sib_len - 1 - off) % n;
                sib_coedges.swap(a, b);
            }
            for off in 0..sib_len {
                let idx = (sib_start + off) % n;
                sib_coedges[idx].sense = flip_sense(sib_coedges[idx].sense);
                sib_coedges[idx].pcurve = None;
            }
            repaired.push((faces[face_idx].id, faces[sib_f].id));
        }
    }

    repaired
}

/// Reverse a complete shared rim only when both incident bands identify it
/// as inverted. An open chain, a hole or a lone winding rim is insufficient.
pub fn heal_inverted_band_rims(body: &mut Body) -> Vec<(EntityId, EntityId)> {
    let mut repaired = Vec::new();
    for shell_idx in 0..body.shells.len() {
        let shell = &body.shells[shell_idx];
        let mut pending = BTreeMap::new();
        let mut pairs = Vec::new();
        for (i, face) in shell.faces.iter().enumerate() {
            let Some([first, second]) = crate::classify::band_senses(body, face) else {
                continue;
            };
            if first == second {
                continue;
            }
            // One rim disagrees with the material side. Its neighbour
            // must independently select the opposite use of every edge.
            let index = if first != face.sense { 0 } else { 1 };
            let rim = &face.loops[index];
            let mut direct = BTreeSet::new();
            let mut opposite = BTreeSet::new();
            for c in &rim.coedges {
                direct.insert((c.edge, c.sense == Sense::Forward));
                opposite.insert((c.edge, c.sense == Sense::Reversed));
            }
            if let Some(other) = pending.remove(&opposite) {
                pairs.push((other, (i, index)));
            } else {
                pending.insert(direct, (i, index));
            }
        }
        if pairs.is_empty() || !super::pcurve_repair::is_closed_shell(shell) {
            continue;
        }
        let faces = &mut body.shells[shell_idx].faces;
        for (a, b) in pairs {
            repaired.push((faces[a.0].id, faces[b.0].id));
            for (i, index) in [a, b] {
                let coedges = &mut faces[i].loops[index].coedges;
                coedges.reverse();
                for c in coedges {
                    c.sense = c.sense.flipped();
                }
            }
        }
    }
    repaired
}
