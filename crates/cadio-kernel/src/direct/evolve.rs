//! Topology evolution (face disappearance, neighbor re-intersection) and fillet preservation.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, CurveDef, CurveRef, EntityId, Face, Point3, Sense, SurfaceDef, SurfaceRef, Tolerance,
    TopologyJournal, Vector3,
};

use crate::blend;
use crate::error::KernelError;
use crate::pcurve::fill_pcurves;
use crate::recognition;
use crate::surface_eval::SurfaceEval;

use super::delete::{
    close_outer_gap, prune_unreferenced_entities, recompute_touched_edges_and_pcurves,
};
use super::edge_curves::{recompute_edge_curve, recompute_seam_curve, update_face_domains};
use super::rounds;
use super::surface::solve_vertex_intersection;
use super::validation::{self, validate_body};
use super::{Adjacency, delete_faces, journal_id_diff, unsupported};

/// Compute the signed area of `face`'s outer loop using `vertex_pts` projected onto the face's
/// outward normal inside the face. Returns `None` for single-edge closed loops.
pub(crate) fn outer_loop_signed_area(
    body: &Body,
    face: &Face,
    vertex_pts: &BTreeMap<EntityId, Point3>,
) -> Option<f64> {
    let outer = face.loops.first()?;
    if outer.coedges.len() < 2 {
        return None;
    }
    let mut pts: Vec<Point3> = Vec::with_capacity(outer.coedges.len());
    let mut seen_vids: BTreeSet<EntityId> = BTreeSet::new();
    for coedge in &outer.coedges {
        let edge = body.edge(coedge.edge)?;
        if edge.vertices[0] == edge.vertices[1] {
            return None;
        }
        let vid = match coedge.sense {
            Sense::Forward => edge.vertices[0],
            Sense::Reversed => edge.vertices[1],
        };
        if !seen_vids.insert(vid) {
            return None;
        }
        pts.push(*vertex_pts.get(&vid)?);
    }
    if pts.len() < 3 {
        return None;
    }
    let surface = body.surface(face.surface)?;
    // The mean of a curved wall's vertices can be on its axis. Use the
    // trimmed face's interior to orient its chord polygon instead.
    let (u, v) = match surface {
        SurfaceDef::Plane { .. } => (0., 0.),
        _ => crate::classify::sample_interior_point(body, face, body.tolerance)?.1,
    };
    let normal = surface.eval(u, v).normal.normalized()? * face.sense.sign();

    let origin = pts[0];
    let mut area_vec = Vector3::new(0.0, 0.0, 0.0);
    for i in 1..pts.len() - 1 {
        let a = pts[i] - origin;
        let b = pts[i + 1] - origin;
        area_vec = area_vec + a.cross(b);
    }
    Some(0.5 * area_vec.dot(normal))
}

/// Detect faces in `working_body` whose outer loop area is `<= 0` (within `tol^2`), or whose
/// outer-loop edges all inverted `(v'_1 - v'_0) . (v_1 - v_0) < 0` or shrank `<= tol`.
pub(crate) fn detect_collapsed_faces(
    orig_body: &Body,
    working_body: &Body,
    new_vertex_pts: &BTreeMap<EntityId, Point3>,
    tol: f64,
) -> BTreeSet<EntityId> {
    let orig_pts: BTreeMap<EntityId, Point3> =
        orig_body.vertices.iter().map(|v| (v.id, v.point)).collect();
    let orig_faces: BTreeMap<EntityId, &Face> = orig_body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .map(|f| (f.id, f))
        .collect();
    let area_tol = tol * tol;
    let mut collapsed = BTreeSet::new();

    for shell in &working_body.shells {
        for face in &shell.faces {
            if matches!(
                working_body.surface(face.surface),
                Some(SurfaceDef::Torus { .. } | SurfaceDef::Sphere { .. })
            ) {
                continue;
            }
            if let Some(new_area) = outer_loop_signed_area(working_body, face, new_vertex_pts) {
                let orig_area = orig_faces
                    .get(&face.id)
                    .and_then(|of| outer_loop_signed_area(orig_body, of, &orig_pts));
                let area_collapsed = match orig_area {
                    Some(oa) if oa.abs() > area_tol => {
                        new_area.abs() <= area_tol || new_area * oa <= 0.0
                    }
                    _ => new_area.abs() <= area_tol,
                };
                if area_collapsed {
                    collapsed.insert(face.id);
                    continue;
                }
            }
            let Some(outer) = face.loops.first() else {
                continue;
            };
            if outer.coedges.len() < 2 {
                continue;
            }
            let mut open_edges = 0usize;
            let mut bad_edges = 0usize;
            for coedge in &outer.coedges {
                let Some(edge) = working_body.edge(coedge.edge) else {
                    continue;
                };
                if edge.vertices[0] == edge.vertices[1] {
                    continue;
                }
                open_edges += 1;
                let (Some(&p0_new), Some(&p1_new)) = (
                    new_vertex_pts.get(&edge.vertices[0]),
                    new_vertex_pts.get(&edge.vertices[1]),
                ) else {
                    continue;
                };
                let d_new = p1_new - p0_new;
                if d_new.length() <= tol {
                    bad_edges += 1;
                    continue;
                }
                if let (Some(&p0_old), Some(&p1_old)) = (
                    orig_pts.get(&edge.vertices[0]),
                    orig_pts.get(&edge.vertices[1]),
                ) {
                    let d_old = p1_old - p0_old;
                    if d_new.dot(d_old) < 0.0 {
                        bad_edges += 1;
                    }
                }
            }
            if open_edges >= 2 && bad_edges == open_edges {
                collapsed.insert(face.id);
            }
        }
    }
    collapsed
}

/// Evolve topology after carrier surfaces in `out` have been updated for `edited_faces`.
///
/// Computes tentative 3-face vertices, detects collapsed/inverted faces, removes them via
/// `delete_faces`-style rewiring, re-intersects newly-adjacent surviving faces, iterates until
/// all loops are positive/valid, rebuilds `PCurve`s, and validates.
pub(crate) fn evolve_topology_after_surface_edits(
    orig_body: &Body,
    mut out: Body,
    edited_faces: &BTreeSet<EntityId>,
    rigid_translation: Option<Vector3>,
    initial_vertex_pts: Option<&BTreeMap<EntityId, Point3>>,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let mut current_edited = edited_faces.clone();
    let max_iters = out.face_count().max(1);
    let mut final_vertex_positions: BTreeMap<EntityId, Point3> = BTreeMap::new();
    let mut final_affected_edges: BTreeSet<EntityId> = BTreeSet::new();
    let mut final_affected_faces: BTreeSet<EntityId> = current_edited.clone();

    for iter in 0..=max_iters {
        let adj = Adjacency::build(&out);
        let mut face_surface_map: BTreeMap<EntityId, SurfaceRef> = BTreeMap::new();
        for shell in &out.shells {
            for face in &shell.faces {
                face_surface_map.insert(face.id, face.surface);
            }
        }

        let mut affected_edges: BTreeSet<EntityId> = BTreeSet::new();
        let mut affected_vertices: BTreeSet<EntityId> = BTreeSet::new();
        for edge in &out.edges {
            let faces = adj
                .edge_faces
                .get(&edge.id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if faces.iter().any(|f| current_edited.contains(f)) {
                affected_edges.insert(edge.id);
                affected_vertices.insert(edge.vertices[0]);
                affected_vertices.insert(edge.vertices[1]);
            }
        }
        for (vid, vfaces) in &adj.vertex_faces {
            if vfaces.iter().any(|f| current_edited.contains(f)) {
                affected_vertices.insert(*vid);
            }
        }
        for edge in &out.edges {
            if affected_vertices.contains(&edge.vertices[0])
                || affected_vertices.contains(&edge.vertices[1])
            {
                affected_edges.insert(edge.id);
            }
        }

        let mut new_vertex_positions: BTreeMap<EntityId, Point3> = BTreeMap::new();
        if iter == 0
            && let Some(init_pts) = initial_vertex_pts
        {
            new_vertex_positions = init_pts.clone();
        } else {
            for vertex in &out.vertices {
                if !affected_vertices.contains(&vertex.id) {
                    new_vertex_positions.insert(vertex.id, vertex.point);
                    continue;
                }
                let incident_face_ids =
                    adj.vertex_faces
                        .get(&vertex.id)
                        .ok_or(KernelError::InvalidTopology {
                            check: "dangling vertex",
                        })?;
                if iter == 0
                    && let Some(t) = rigid_translation
                    && incident_face_ids
                        .iter()
                        .all(|fid| current_edited.contains(fid))
                {
                    new_vertex_positions.insert(vertex.id, vertex.point + t);
                    continue;
                }
                let mut incident_surfaces: Vec<SurfaceDef> =
                    Vec::with_capacity(incident_face_ids.len());
                for fid in incident_face_ids {
                    let sref = face_surface_map[fid];
                    incident_surfaces.push(out.surfaces[sref.0].clone());
                }
                let new_pt = solve_vertex_intersection(
                    vertex.point,
                    &incident_surfaces,
                    vertex.tolerance.linear().max(out.tolerance.linear()),
                )?;
                new_vertex_positions.insert(vertex.id, new_pt);
            }
        }

        let collapsed = detect_collapsed_faces(
            orig_body,
            &out,
            &new_vertex_positions,
            tolerance.linear().max(out.tolerance.linear()),
        );

        if !collapsed.is_empty() {
            if iter == max_iters || out.face_count() <= collapsed.len() + 3 {
                return Err(KernelError::Degenerate {
                    what: "edit collapsed the solid",
                });
            }
            // Update vertices to tentative positions to serve as seeds for gap closure.
            for vertex in &mut out.vertices {
                if let Some(pt) = new_vertex_positions.get(&vertex.id) {
                    vertex.point = *pt;
                }
            }
            let mut closed_one = None;
            let mut last_err = None;
            for fid in &collapsed {
                let del_set = BTreeSet::from([*fid]);
                let mut boundary_edges: BTreeSet<EntityId> = BTreeSet::new();
                for (edge_id, edge_faces) in &adj.edge_faces {
                    let any_del = edge_faces.iter().any(|f| del_set.contains(f));
                    let any_surv = edge_faces.iter().any(|f| !del_set.contains(f));
                    if any_del && any_surv {
                        boundary_edges.insert(*edge_id);
                    }
                }
                match close_outer_gap(&out, &del_set, &boundary_edges, &adj) {
                    Ok(next_body) => {
                        closed_one = Some(next_body);
                        break;
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            let Some(next_body) = closed_one else {
                let _ = last_err;
                return Err(KernelError::Degenerate {
                    what: "edit collapsed the solid",
                });
            };
            out = next_body;
            current_edited.retain(|fid| {
                out.shells
                    .iter()
                    .flat_map(|s| &s.faces)
                    .any(|f| f.id == *fid)
            });
            continue;
        }

        // Check for a single edge shrinking to zero while both incident faces remain positive.
        let mut short_edge: Option<EntityId> = None;
        for edge in &out.edges {
            if !affected_edges.contains(&edge.id) || edge.vertices[0] == edge.vertices[1] {
                continue;
            }
            let p0 = new_vertex_positions[&edge.vertices[0]];
            let p1 = new_vertex_positions[&edge.vertices[1]];
            if p0.distance(p1) <= edge.tolerance.linear().max(tolerance.linear()) {
                short_edge = Some(edge.id);
                break;
            }
        }
        if let Some(eid) = short_edge {
            if iter == max_iters {
                return Err(KernelError::Degenerate {
                    what: "edge collapsed to zero length",
                });
            }
            for vertex in &mut out.vertices {
                if let Some(pt) = new_vertex_positions.get(&vertex.id) {
                    vertex.point = *pt;
                }
            }
            out = collapse_short_edge(&out, eid)?;
            continue;
        }

        final_vertex_positions = new_vertex_positions;
        final_affected_edges = affected_edges;
        final_affected_faces = current_edited.clone();
        break;
    }

    for vertex in &mut out.vertices {
        if let Some(pt) = final_vertex_positions.get(&vertex.id) {
            vertex.point = *pt;
        }
    }

    let adj = Adjacency::build(&out);
    let mut face_surface_map: BTreeMap<EntityId, SurfaceRef> = BTreeMap::new();
    for shell in &out.shells {
        for face in &shell.faces {
            face_surface_map.insert(face.id, face.surface);
        }
    }

    let mut new_curves: Vec<(usize, CurveDef)> = Vec::new();
    for (edge_idx, edge) in out.edges.iter().enumerate() {
        if !final_affected_edges.contains(&edge.id) {
            continue;
        }
        let old_curve = out
            .curve(edge.curve)
            .ok_or(KernelError::InvalidTopology {
                check: "missing edge curve",
            })?
            .clone();
        let faces = adj
            .edge_faces
            .get(&edge.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if faces.is_empty() {
            continue;
        }

        let p0 = final_vertex_positions[&edge.vertices[0]];
        let p1 = final_vertex_positions[&edge.vertices[1]];
        if edge.vertices[0] != edge.vertices[1] && p0.distance(p1) <= edge.tolerance.linear() {
            return Err(KernelError::Degenerate {
                what: "edge collapsed to zero length",
            });
        }

        let updated_curve = if faces.len() == 1 {
            let surf = &out.surfaces[face_surface_map[&faces[0]].0];
            recompute_seam_curve(surf, &old_curve, p0, p1)?
        } else {
            let s_a = &out.surfaces[face_surface_map[&faces[0]].0];
            let s_b = &out.surfaces[face_surface_map[&faces[1]].0];
            recompute_edge_curve(
                [s_a, s_b],
                Some((orig_body, [faces[0], faces[1]])),
                &old_curve,
                p0,
                p1,
                edge.vertices[0] == edge.vertices[1],
                edge.tolerance.linear().max(out.tolerance.linear()),
            )?
        };

        if let (
            CurveDef::Line {
                direction: old_dir, ..
            },
            CurveDef::Line {
                direction: new_dir, ..
            },
        ) = (&old_curve, &updated_curve)
            && old_dir.dot(*new_dir) < -0.5
        {
            return Err(KernelError::Degenerate {
                what: "edit inverted an adjacent edge",
            });
        }

        new_curves.push((edge_idx, updated_curve));
    }

    for (edge_idx, curve) in new_curves {
        let cref = CurveRef(out.curves.len());
        out.curves.push(curve);
        out.edges[edge_idx].curve = cref;
    }

    for shell in &mut out.shells {
        for face in &mut shell.faces {
            let mut face_touched = final_affected_faces.contains(&face.id);
            for loop_ in &mut face.loops {
                for coedge in &mut loop_.coedges {
                    if final_affected_edges.contains(&coedge.edge) {
                        coedge.pcurve = None;
                        face_touched = true;
                    }
                }
            }
            if face_touched {
                final_affected_faces.insert(face.id);
            }
        }
    }

    fill_pcurves(&mut out);
    update_face_domains(&mut out, &final_affected_faces);
    validation::validate_edit(&out, &final_affected_faces)?;
    Ok(out)
}

fn collapse_short_edge(body: &Body, edge_id: EntityId) -> Result<Body, KernelError> {
    let edge = body.edge(edge_id).ok_or(KernelError::InvalidTopology {
        check: "missing short edge",
    })?;
    let v_keep = edge.vertices[0];
    let v_drop = edge.vertices[1];
    if v_keep == v_drop {
        return Err(KernelError::Degenerate {
            what: "cannot collapse closed edge",
        });
    }

    let mut out = body.clone();
    out.sweep = None;
    for shell in &mut out.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                loop_.coedges.retain(|c| c.edge != edge_id);
            }
        }
    }
    let mut touched_edges = BTreeSet::new();
    for e in &mut out.edges {
        if e.id == edge_id {
            continue;
        }
        let mut changed = false;
        for v in &mut e.vertices {
            if *v == v_drop {
                *v = v_keep;
                changed = true;
            }
        }
        if changed {
            touched_edges.insert(e.id);
        }
    }
    prune_unreferenced_entities(&mut out);

    // Recompute the merged vertex position from all incident surviving faces.
    let adj = Adjacency::build(&out);
    let mut face_surface_map: BTreeMap<EntityId, SurfaceRef> = BTreeMap::new();
    let mut affected_faces = BTreeSet::new();
    for shell in &out.shells {
        for face in &shell.faces {
            face_surface_map.insert(face.id, face.surface);
            for loop_ in &face.loops {
                if loop_
                    .coedges
                    .iter()
                    .any(|c| touched_edges.contains(&c.edge))
                {
                    affected_faces.insert(face.id);
                }
            }
        }
    }
    if let Some(incident_faces) = adj.vertex_faces.get(&v_keep)
        && let Some(seed) = out.vertex(v_keep).map(|v| v.point)
    {
        let surfs: Vec<SurfaceDef> = incident_faces
            .iter()
            .map(|fid| out.surfaces[face_surface_map[fid].0].clone())
            .collect();
        if let Ok(pt) = solve_vertex_intersection(seed, &surfs, out.tolerance.linear())
            && let Some(v) = out.vertices.iter_mut().find(|v| v.id == v_keep)
        {
            v.point = pt;
        }
    }
    recompute_touched_edges_and_pcurves(&mut out, &touched_edges, &affected_faces)?;
    Ok(out)
}

// -------------------------------------------------------------------------------------------------
// Recognition-driven fillet preservation
// -------------------------------------------------------------------------------------------------

/// A recognized fillet that was temporarily removed before a direct or draft edit.
#[derive(Clone, Debug)]
pub(crate) struct PreservedFillet {
    pub radius: f64,
    pub support_faces: Vec<EntityId>,
}

/// Recognize fillets whose `support_faces` touch `edited_faces`, temporarily delete them via
/// [`delete_faces`], and return the defilleted body along with the recorded fillet specs.
pub(crate) fn prepare_fillet_preserving_edit(
    body: &Body,
    edited_faces: &[EntityId],
    tol: Tolerance,
) -> Result<(Body, Vec<PreservedFillet>), KernelError> {
    let edited_set: BTreeSet<EntityId> = edited_faces.iter().copied().collect();
    let Ok(report) = recognition::recognize_features(body, tol) else {
        return Ok((body.clone(), Vec::new()));
    };
    let mut matching: Vec<_> = report
        .fillets
        .into_iter()
        .filter(|f| {
            !f.faces.is_empty()
                && !f.faces.iter().any(|fid| edited_set.contains(fid))
                && f.support_faces.iter().any(|sf| edited_set.contains(sf))
        })
        .collect();
    if matching.is_empty() {
        return Ok((body.clone(), Vec::new()));
    }

    let mut cur = body.clone();
    let mut preserved = Vec::new();
    for fillet in matching.drain(..) {
        // Delete single-face or chain fillet faces one by one if multi-face, or all at once.
        let deleted = if fillet.faces.len() == 1 {
            delete_faces(&cur, &fillet.faces)
        } else {
            let mut tmp = cur.clone();
            let mut ok = true;
            for fid in &fillet.faces {
                match delete_faces(&tmp, &[*fid]) {
                    Ok(next) => tmp = next,
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                Ok(tmp)
            } else {
                delete_faces(&cur, &fillet.faces)
            }
        };
        if let Ok(next) = deleted {
            cur = next;
            preserved.push(PreservedFillet {
                radius: fillet.radius,
                support_faces: fillet.support_faces,
            });
        }
    }
    Ok((cur, preserved))
}

/// Temporary sharp corners are internal to the edit. Only the transition
/// between the original and the finished body belongs in its journal.
pub(crate) fn reapply_preserved_fillets(
    original: &Body,
    mut cur: Body,
    preserved: &[PreservedFillet],
    tol: Tolerance,
) -> Result<(Body, TopologyJournal), KernelError> {
    if preserved.is_empty() {
        let journal = journal_id_diff(original, &cur);
        return Ok((cur, journal));
    }
    let retained = rounds::faces(&cur);
    for fillet in preserved {
        let edges: Vec<_> = Adjacency::build(&cur)
            .edge_faces
            .into_iter()
            .filter(|(_, users)| {
                users.len() == 2 && users.iter().all(|face| fillet.support_faces.contains(face))
            })
            .map(|(edge, _)| edge)
            .collect();
        if edges.is_empty() {
            return Err(unsupported(
                "the edited supports no longer share a fillet edge",
            ));
        }
        cur = blend::fillet_edges(&cur, &edges, fillet.radius, tol)?.body;
    }
    rounds::restore(original, &retained, &mut cur)?;
    validate_body(&cur)?;
    let journal = journal_id_diff(original, &cur);
    Ok((cur, journal))
}
