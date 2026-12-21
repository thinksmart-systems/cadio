//! Face deletion and gap-closure strategies for direct B-Rep modeling.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, Builder, CurveDef, CurveRef, Edge, EntityId, Face, Point3, Sense, SurfaceRef, Vector3,
};

use crate::error::KernelError;
use crate::pcurve::fill_pcurves;

use super::edge_curves::{recompute_edge_curve, update_face_domains};
use super::surface::solve_vertex_intersection;
use super::validation::validate_body;
use super::{Adjacency, find_face, unsupported};

pub(super) fn delete_whole_shell(
    body: &Body,
    deleted: &BTreeSet<EntityId>,
) -> Result<Body, KernelError> {
    let mut out = body.clone();
    out.sweep = None;
    for shell in &mut out.shells {
        shell.faces.retain(|f| !deleted.contains(&f.id));
    }
    out.shells.retain(|s| !s.faces.is_empty());
    prune_unreferenced_entities(&mut out);
    validate_body(&out)?;
    Ok(out)
}

fn is_internal_loop(face: &Face, loop_index: usize) -> bool {
    if face.states_holes() {
        face.loops[loop_index].internal
    } else {
        loop_index > 0
    }
}

pub(super) fn can_close_via_internal_loops(
    body: &Body,
    deleted: &BTreeSet<EntityId>,
    boundary_edges: &BTreeSet<EntityId>,
) -> bool {
    let mut touched_any = false;
    for shell in &body.shells {
        for face in &shell.faces {
            if deleted.contains(&face.id) {
                continue;
            }
            for (idx, loop_) in face.loops.iter().enumerate() {
                let has_boundary = loop_
                    .coedges
                    .iter()
                    .any(|c| boundary_edges.contains(&c.edge));
                if !has_boundary {
                    continue;
                }
                if !is_internal_loop(face, idx) {
                    return false;
                }
                if !loop_
                    .coedges
                    .iter()
                    .all(|c| boundary_edges.contains(&c.edge))
                {
                    return false;
                }
                touched_any = true;
            }
        }
    }
    touched_any
}

pub(super) fn close_via_internal_loops(
    body: &Body,
    deleted: &BTreeSet<EntityId>,
    boundary_edges: &BTreeSet<EntityId>,
) -> Result<Body, KernelError> {
    let mut out = body.clone();
    out.sweep = None;
    for shell in &mut out.shells {
        shell.faces.retain(|f| !deleted.contains(&f.id));
        for face in &mut shell.faces {
            let states = face.states_holes();
            let mut kept_loops = Vec::with_capacity(face.loops.len());
            for (idx, loop_) in face.loops.iter().enumerate() {
                let is_hole = if states { loop_.internal } else { idx > 0 };
                let is_deleted_boundary = is_hole
                    && loop_
                        .coedges
                        .iter()
                        .all(|c| boundary_edges.contains(&c.edge));
                if !is_deleted_boundary {
                    kept_loops.push(loop_.clone());
                }
            }
            face.loops = kept_loops;
        }
    }
    out.shells.retain(|s| !s.faces.is_empty());
    prune_unreferenced_entities(&mut out);
    validate_body(&out)?;
    Ok(out)
}

pub(super) fn close_outer_gap(
    body: &Body,
    deleted: &BTreeSet<EntityId>,
    boundary_edges: &BTreeSet<EntityId>,
    adj: &Adjacency,
) -> Result<Body, KernelError> {
    // Collect surviving faces adjacent to `boundary_edges`.
    let mut surviving_neighbors: BTreeSet<EntityId> = BTreeSet::new();
    for eid in boundary_edges {
        if let Some(faces) = adj.edge_faces.get(eid) {
            for fid in faces {
                if !deleted.contains(fid) {
                    surviving_neighbors.insert(*fid);
                }
            }
        }
    }

    // Try Case 2A: Corner-like deletion (all surviving neighbors meet at one single point `v*`).
    // For example, deleting a triangular corner chamfer where 3 surviving faces meet at 1 corner.
    if surviving_neighbors.len() >= 3
        && can_collapse_to_single_vertex(body, &surviving_neighbors, adj, boundary_edges)
        && let Ok(closed) =
            try_close_corner_gap(body, deleted, boundary_edges, &surviving_neighbors)
    {
        return Ok(closed);
    }

    // Try Case 2B: Edge-chamfer / bevel deletion (4 surviving neighbors: 2 bridge faces + 2 cap faces).
    if surviving_neighbors.len() == 4
        && let Ok(closed) =
            try_close_edge_chamfer_gap(body, deleted, boundary_edges, &surviving_neighbors, adj)
    {
        return Ok(closed);
    }

    Err(unsupported(
        "delete_faces cannot unambiguously close this face set with surviving neighbors",
    ))
}

fn can_collapse_to_single_vertex(
    body: &Body,
    surviving_neighbors: &BTreeSet<EntityId>,
    adj: &Adjacency,
    boundary_edges: &BTreeSet<EntityId>,
) -> bool {
    // In a corner chamfer, each surviving neighbor has exactly 1 boundary edge,
    // and no two boundary edges are opposite sides of a 4-sided chamfer.
    let mut count_per_face: BTreeMap<EntityId, usize> = BTreeMap::new();
    for eid in boundary_edges {
        if let Some(faces) = adj.edge_faces.get(eid) {
            for fid in faces {
                if surviving_neighbors.contains(fid) {
                    *count_per_face.entry(*fid).or_default() += 1;
                }
            }
        }
    }
    let _ = body;
    count_per_face.values().all(|&c| c == 1) && surviving_neighbors.len() >= 3
}

fn try_close_corner_gap(
    body: &Body,
    deleted: &BTreeSet<EntityId>,
    boundary_edges: &BTreeSet<EntityId>,
    surviving_neighbors: &BTreeSet<EntityId>,
) -> Result<Body, KernelError> {
    let mut neighbor_surfaces = Vec::with_capacity(surviving_neighbors.len());
    let mut seed = Point3::new(0.0, 0.0, 0.0);
    let mut boundary_vertices: BTreeSet<EntityId> = BTreeSet::new();
    for eid in boundary_edges {
        if let Some(edge) = body.edge(*eid) {
            boundary_vertices.insert(edge.vertices[0]);
            boundary_vertices.insert(edge.vertices[1]);
        }
    }
    for vid in &boundary_vertices {
        if let Some(v) = body.vertex(*vid) {
            seed = seed + Vector3::from(v.point);
        }
    }
    let count = boundary_vertices.len().max(1) as f64;
    seed = Point3::new(seed.x / count, seed.y / count, seed.z / count);

    for fid in surviving_neighbors {
        let face = find_face(body, *fid)?;
        let surf = body
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing surface",
            })?;
        neighbor_surfaces.push(surf.clone());
    }

    let corner_pt = solve_vertex_intersection(seed, &neighbor_surfaces, body.tolerance.linear())?;

    let mut out = body.clone();
    out.sweep = None;

    let mut builder = next_builder(&out);
    let corner_vid = builder.id();
    let max_tol = out
        .vertices
        .iter()
        .filter(|v| boundary_vertices.contains(&v.id))
        .fold(out.tolerance, |acc, v| {
            if v.tolerance.linear() > acc.linear() {
                v.tolerance
            } else {
                acc
            }
        });
    out.vertices.push(cadio_model::Vertex {
        id: corner_vid,
        point: corner_pt,
        tolerance: max_tol,
    });

    // Remove deleted faces and strip boundary_edges from surviving face loops.
    for shell in &mut out.shells {
        shell.faces.retain(|f| !deleted.contains(&f.id));
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                loop_.coedges.retain(|c| !boundary_edges.contains(&c.edge));
            }
        }
    }
    out.shells.retain(|s| !s.faces.is_empty());

    // Remap boundary vertices on surviving edges to `corner_vid` and recompute their curves.
    let mut touched_edges: BTreeSet<EntityId> = BTreeSet::new();
    for edge in &mut out.edges {
        if boundary_edges.contains(&edge.id) {
            continue;
        }
        let mut changed = false;
        for v in &mut edge.vertices {
            if boundary_vertices.contains(v) {
                *v = corner_vid;
                changed = true;
            }
        }
        if changed {
            touched_edges.insert(edge.id);
        }
    }

    recompute_touched_edges_and_pcurves(&mut out, &touched_edges, surviving_neighbors)?;
    prune_unreferenced_entities(&mut out);
    validate_body(&out)?;
    Ok(out)
}

fn try_close_edge_chamfer_gap(
    body: &Body,
    deleted: &BTreeSet<EntityId>,
    boundary_edges: &BTreeSet<EntityId>,
    surviving_neighbors: &BTreeSet<EntityId>,
    adj: &Adjacency,
) -> Result<Body, KernelError> {
    // Only single-face or connected strip with 4 boundary edges around a quad-like gap:
    // 2 opposite "bridge" faces (f_a, f_b) that will meet along a new edge, and 2 "cap" faces.
    let Some(&del_face_id) = deleted
        .iter()
        .next()
        .filter(|_| deleted.len() == 1 && boundary_edges.len() == 4)
    else {
        return Err(unsupported("unsupported gap topology for delete_faces"));
    };
    let del_face = find_face(body, del_face_id)?;
    if del_face.loops.len() != 1 || del_face.loops[0].coedges.len() != 4 {
        return Err(unsupported("unsupported gap loop for delete_faces"));
    }

    // Order the 4 surviving neighbor faces around the deleted face's loop.
    let mut ordered_edges: Vec<EntityId> = Vec::with_capacity(4);
    let mut ordered_neighbors: Vec<EntityId> = Vec::with_capacity(4);
    for coedge in &del_face.loops[0].coedges {
        ordered_edges.push(coedge.edge);
        let other = adj
            .edge_faces
            .get(&coedge.edge)
            .and_then(|fs| fs.iter().find(|&&f| f != del_face_id))
            .copied()
            .ok_or(KernelError::InvalidTopology {
                check: "missing neighbor face",
            })?;
        ordered_neighbors.push(other);
    }

    // Try pairing (0, 2) as bridge faces with (1, 3) as caps, and (1, 3) as bridges with (0, 2) as caps.
    let mut valid_candidates: Vec<Body> = Vec::new();
    for (bridge_i, bridge_j, cap_k, cap_l) in [(0, 2, 1, 3), (1, 3, 0, 2)] {
        let f_a = ordered_neighbors[bridge_i];
        let f_b = ordered_neighbors[bridge_j];
        let f_cap1 = ordered_neighbors[cap_k];
        let f_cap2 = ordered_neighbors[cap_l];

        let s_a = body.surface(find_face(body, f_a)?.surface).cloned();
        let s_b = body.surface(find_face(body, f_b)?.surface).cloned();
        let s_c1 = body.surface(find_face(body, f_cap1)?.surface).cloned();
        let s_c2 = body.surface(find_face(body, f_cap2)?.surface).cloned();
        let (Some(sa), Some(sb), Some(sc1), Some(sc2)) = (s_a, s_b, s_c1, s_c2) else {
            continue;
        };

        let edge_c1 = body
            .edge(ordered_edges[cap_k])
            .ok_or(KernelError::InvalidTopology {
                check: "missing cap edge",
            })?;
        let edge_c2 = body
            .edge(ordered_edges[cap_l])
            .ok_or(KernelError::InvalidTopology {
                check: "missing cap edge",
            })?;
        let seed1 = body
            .vertex(edge_c1.vertices[0])
            .map(|v| v.point)
            .unwrap_or(Point3::new(0.0, 0.0, 0.0));
        let seed2 = body
            .vertex(edge_c2.vertices[0])
            .map(|v| v.point)
            .unwrap_or(Point3::new(0.0, 0.0, 0.0));

        let tol = body.tolerance.linear();
        let Ok(v1_pt) = solve_vertex_intersection(seed1, &[sa.clone(), sb.clone(), sc1], tol)
        else {
            continue;
        };
        let Ok(v2_pt) = solve_vertex_intersection(seed2, &[sa.clone(), sb.clone(), sc2], tol)
        else {
            continue;
        };
        if v1_pt.distance(v2_pt) <= tol {
            continue;
        }

        // Build the healed body candidate.
        let mut out = body.clone();
        out.sweep = None;
        let mut builder = next_builder(&out);

        let v1_id = builder.id();
        let v2_id = builder.id();
        out.vertices.push(cadio_model::Vertex {
            id: v1_id,
            point: v1_pt,
            tolerance: out.tolerance,
        });
        out.vertices.push(cadio_model::Vertex {
            id: v2_id,
            point: v2_pt,
            tolerance: out.tolerance,
        });

        let e_a = ordered_edges[bridge_i];
        let e_b = ordered_edges[bridge_j];
        let e_c1 = ordered_edges[cap_k];
        let e_c2 = ordered_edges[cap_l];

        let c1_verts: BTreeSet<EntityId> = edge_c1.vertices.into_iter().collect();
        let c2_verts: BTreeSet<EntityId> = edge_c2.vertices.into_iter().collect();

        // Determine orientation of the new bridge edge `e_new: v1 -> v2` on `f_a`.
        let new_curve = CurveDef::line(v1_pt, v2_pt);
        let new_cref = CurveRef(out.curves.len());
        out.curves.push(new_curve);
        let new_eid = builder.id();
        out.edges.push(Edge {
            id: new_eid,
            curve: new_cref,
            vertices: [v1_id, v2_id],
            tolerance: out.tolerance,
        });

        // Determine sense of `e_new` on `f_a` by checking which end of `e_a` is in `c1_verts`.
        let Some(edge_a_obj) = body.edge(e_a) else {
            continue;
        };
        let mut sense_on_a = Sense::Forward;
        for coedge in out
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .filter(|f| f.id == f_a)
            .flat_map(|f| &f.loops)
            .flat_map(|l| &l.coedges)
            .filter(|c| c.edge == e_a)
        {
            let start_v = edge_a_obj.vertices[usize::from(coedge.sense == Sense::Reversed)];
            sense_on_a = if c1_verts.contains(&start_v) {
                Sense::Forward
            } else {
                Sense::Reversed
            };
        }
        let sense_on_b = sense_on_a.flipped();

        // Update faces: remove deleted face, replace `e_a`/`e_b` with `new_eid`, strip `e_c1`/`e_c2`.
        for shell in &mut out.shells {
            shell.faces.retain(|f| !deleted.contains(&f.id));
            for face in &mut shell.faces {
                for loop_ in &mut face.loops {
                    if face.id == f_a {
                        for coedge in &mut loop_.coedges {
                            if coedge.edge == e_a {
                                coedge.edge = new_eid;
                                coedge.sense = sense_on_a;
                                coedge.pcurve = None;
                            }
                        }
                    } else if face.id == f_b {
                        for coedge in &mut loop_.coedges {
                            if coedge.edge == e_b {
                                coedge.edge = new_eid;
                                coedge.sense = sense_on_b;
                                coedge.pcurve = None;
                            }
                        }
                    } else {
                        loop_.coedges.retain(|c| c.edge != e_c1 && c.edge != e_c2);
                    }
                }
            }
        }
        out.shells.retain(|s| !s.faces.is_empty());

        // Remap vertices on surviving edges.
        let mut touched_edges: BTreeSet<EntityId> = BTreeSet::new();
        touched_edges.insert(new_eid);
        for edge in &mut out.edges {
            if boundary_edges.contains(&edge.id) || edge.id == new_eid {
                continue;
            }
            let mut changed = false;
            for v in &mut edge.vertices {
                if c1_verts.contains(v) {
                    *v = v1_id;
                    changed = true;
                } else if c2_verts.contains(v) {
                    *v = v2_id;
                    changed = true;
                }
            }
            if changed {
                touched_edges.insert(edge.id);
            }
        }

        if recompute_touched_edges_and_pcurves(&mut out, &touched_edges, surviving_neighbors)
            .is_err()
        {
            continue;
        }
        prune_unreferenced_entities(&mut out);
        if validate_body(&out).is_err() {
            continue;
        }
        valid_candidates.push(out);
    }

    match valid_candidates.len() {
        1 => Ok(valid_candidates.swap_remove(0)),
        0 => Err(unsupported(
            "delete_faces could not find a valid bridge pairing to close the gap",
        )),
        _ => Err(unsupported(
            "delete_faces is ambiguous: multiple valid bridge pairings close this gap",
        )),
    }
}

pub(super) fn recompute_touched_edges_and_pcurves(
    out: &mut Body,
    touched_edges: &BTreeSet<EntityId>,
    affected_faces: &BTreeSet<EntityId>,
) -> Result<(), KernelError> {
    let vert_map: BTreeMap<EntityId, Point3> =
        out.vertices.iter().map(|v| (v.id, v.point)).collect();
    let adj = Adjacency::build(out);
    let mut face_surface_map: BTreeMap<EntityId, SurfaceRef> = BTreeMap::new();
    for shell in &out.shells {
        for face in &shell.faces {
            face_surface_map.insert(face.id, face.surface);
        }
    }

    let mut all_touched = touched_edges.clone();
    for edge in &out.edges {
        if all_touched.contains(&edge.id) || !adj.edge_faces.contains_key(&edge.id) {
            continue;
        }
        let p0 = vert_map[&edge.vertices[0]];
        let p1 = vert_map[&edge.vertices[1]];
        if let Some(c) = out.curve(edge.curve) {
            let tol = edge.tolerance.linear().max(out.tolerance.linear());
            if c.point_at(0.0).distance(p0) > tol || c.point_at(1.0).distance(p1) > tol {
                all_touched.insert(edge.id);
            }
        }
    }

    let mut updates: Vec<(usize, CurveDef)> = Vec::new();
    for (idx, edge) in out.edges.iter().enumerate() {
        if !all_touched.contains(&edge.id) {
            continue;
        }
        let faces = adj
            .edge_faces
            .get(&edge.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if faces.is_empty() {
            continue;
        }
        let p0 = vert_map[&edge.vertices[0]];
        let p1 = vert_map[&edge.vertices[1]];
        if edge.vertices[0] != edge.vertices[1] && p0.distance(p1) <= edge.tolerance.linear() {
            return Err(KernelError::Degenerate {
                what: "edge collapsed during gap closure",
            });
        }
        let old_curve = out.curves[edge.curve.0].clone();
        let faces = adj
            .edge_faces
            .get(&edge.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let new_curve = if faces.len() >= 2 {
            let s_a = &out.surfaces[face_surface_map[&faces[0]].0];
            let s_b = &out.surfaces[face_surface_map[&faces[1]].0];
            recompute_edge_curve(
                [s_a, s_b],
                None,
                &old_curve,
                p0,
                p1,
                edge.vertices[0] == edge.vertices[1],
                edge.tolerance.linear().max(out.tolerance.linear()),
            )?
        } else {
            CurveDef::line(p0, p1)
        };
        if let (
            CurveDef::Line {
                direction: old_dir, ..
            },
            CurveDef::Line {
                direction: new_dir, ..
            },
        ) = (&old_curve, &new_curve)
            && old_dir.dot(*new_dir) < -0.5
        {
            return Err(KernelError::Degenerate {
                what: "gap closure inverted an adjacent edge",
            });
        }
        updates.push((idx, new_curve));
    }
    for (idx, curve) in updates {
        let cref = CurveRef(out.curves.len());
        out.curves.push(curve);
        out.edges[idx].curve = cref;
    }

    for shell in &mut out.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                for coedge in &mut loop_.coedges {
                    if all_touched.contains(&coedge.edge) {
                        coedge.pcurve = None;
                    }
                }
            }
        }
    }

    fill_pcurves(out);
    update_face_domains(out, affected_faces);
    Ok(())
}

fn next_builder(body: &Body) -> Builder {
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

pub(super) fn prune_unreferenced_entities(body: &mut Body) {
    let mut used_edges: BTreeSet<EntityId> = BTreeSet::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    used_edges.insert(coedge.edge);
                }
            }
        }
    }
    body.edges.retain(|e| used_edges.contains(&e.id));

    let mut used_vertices: BTreeSet<EntityId> = BTreeSet::new();
    for edge in &body.edges {
        used_vertices.insert(edge.vertices[0]);
        used_vertices.insert(edge.vertices[1]);
    }
    body.vertices.retain(|v| used_vertices.contains(&v.id));
}
