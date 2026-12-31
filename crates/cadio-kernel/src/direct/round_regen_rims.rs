//! Closed circular rim round detection & stripping (toroidal rim fillets & conical rim chamfers).

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;

use cadio_model::{
    Body, CurveDef, CurveRef, Edge, EntityId, Face, Point3, SurfaceDef, Tolerance, Vector3, Vertex,
};

use crate::error::KernelError;
use crate::pcurve::fill_pcurves;

use super::delete::{prune_unreferenced_entities, recompute_touched_edges_and_pcurves};
use super::edge_curves::update_face_domains;
use super::round_regen::{RoundKind, face_edge_ids, next_builder};
use super::validation::validate_body;
use super::{Adjacency, find_face, unsupported};

pub(super) struct CircularRimRound {
    pub kind: RoundKind,
    pub size: f64,
    pub rim_faces: Vec<EntityId>,
    pub plane_face: EntityId,
    pub cyl_faces: Vec<EntityId>,
}

pub(super) fn detect_circular_rim_rounds(
    body: &Body,
    edited_set: &BTreeSet<EntityId>,
    include_chamfers: bool,
    tol: Tolerance,
) -> Vec<CircularRimRound> {
    let adj = Adjacency::build(body);
    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    let lin_tol = tol.linear().max(1e-5);
    let ang_tol = tol.angular().max(1e-4);

    // Collect candidate torus and cone faces (never stripping faces explicitly edited).
    let mut candidates: Vec<(EntityId, RoundKind, f64, Point3, Vector3)> = Vec::new();
    for face in &faces {
        if edited_set.contains(&face.id) {
            continue;
        }
        match body.surface(face.surface) {
            Some(SurfaceDef::Torus {
                centre,
                axis,
                minor_radius,
                ..
            }) => {
                if let Some(ax) = axis.normalized()
                    && minor_radius.is_finite()
                    && *minor_radius > lin_tol
                {
                    candidates.push((face.id, RoundKind::Fillet, *minor_radius, *centre, ax));
                }
            }
            Some(SurfaceDef::Cone { apex, axis, slope }) if include_chamfers => {
                if let Some(ax) = axis.normalized()
                    && (slope.abs() - 1.0).abs() <= ang_tol * 2.0
                {
                    candidates.push((face.id, RoundKind::Chamfer, 0.0, *apex, ax));
                }
            }
            _ => {}
        }
    }

    let cand_map: BTreeMap<EntityId, (RoundKind, f64, Point3, Vector3)> = candidates
        .iter()
        .map(|&(id, k, r, o, a)| (id, (k, r, o, a)))
        .collect();

    // Group connected coaxial candidates of the same kind and identical carrier surface geometry.
    let mut visited: BTreeSet<EntityId> = BTreeSet::new();
    let mut result: Vec<CircularRimRound> = Vec::new();

    for &(start_id, kind, cand_size, origin, axis) in &candidates {
        if !visited.insert(start_id) {
            continue;
        }
        let mut group = vec![start_id];
        let mut queue = vec![start_id];
        while let Some(curr) = queue.pop() {
            let Ok(face) = find_face(body, curr) else {
                continue;
            };
            for edge_id in face_edge_ids(face) {
                let Some(users) = adj.edge_faces.get(&edge_id) else {
                    continue;
                };
                for &other in users {
                    if other == curr || visited.contains(&other) {
                        continue;
                    }
                    let Some(&(okind, osize, oorig, oax)) = cand_map.get(&other) else {
                        continue;
                    };
                    if okind != kind {
                        continue;
                    }
                    if kind == RoundKind::Fillet && (osize - cand_size).abs() > lin_tol * 10.0 {
                        continue;
                    }
                    if oax.dot(axis).abs() < 1.0 - ang_tol {
                        continue;
                    }
                    let off = oorig - origin;
                    let off_perp = (off - axis * off.dot(axis)).length();
                    if off_perp > lin_tol * 10.0 {
                        continue;
                    }
                    if kind == RoundKind::Fillet && off.dot(axis).abs() > lin_tol * 10.0 {
                        continue;
                    }
                    visited.insert(other);
                    group.push(other);
                    queue.push(other);
                }
            }
        }
        group.sort_unstable();
        let group_set: BTreeSet<EntityId> = group.iter().copied().collect();

        // Inspect all boundary edges between `group_set` and non-group faces.
        let mut plane_faces: BTreeSet<EntityId> = BTreeSet::new();
        let mut cyl_faces: BTreeSet<EntityId> = BTreeSet::new();
        let mut other_neighbors = false;
        let mut plane_span = 0.0f64;
        let mut cyl_span = 0.0f64;
        let mut plane_radius_sample: Option<f64> = None;
        let mut cyl_radius_sample: Option<f64> = None;
        let mut plane_z_sample: Option<f64> = None;
        let mut cyl_z_sample: Option<f64> = None;

        for &fid in &group {
            let Ok(face) = find_face(body, fid) else {
                other_neighbors = true;
                break;
            };
            for eid in face_edge_ids(face) {
                let Some(users) = adj.edge_faces.get(&eid) else {
                    continue;
                };
                for &other in users {
                    if group_set.contains(&other) {
                        continue;
                    }
                    let Ok(oface) = find_face(body, other) else {
                        other_neighbors = true;
                        continue;
                    };
                    let Some(edge) = body.edge(eid) else {
                        other_neighbors = true;
                        continue;
                    };
                    let Some(CurveDef::Circle {
                        centre: c_c,
                        normal: c_n,
                        radius: c_r,
                        span: c_s,
                        ..
                    }) = body.curve(edge.curve)
                    else {
                        other_neighbors = true;
                        continue;
                    };
                    if c_n
                        .normalized()
                        .is_none_or(|n| n.dot(axis).abs() < 1.0 - ang_tol)
                    {
                        other_neighbors = true;
                        continue;
                    }
                    match body.surface(oface.surface) {
                        Some(SurfaceDef::Plane { normal, .. }) => {
                            if normal
                                .normalized()
                                .is_none_or(|n| n.dot(axis).abs() < 1.0 - ang_tol)
                            {
                                other_neighbors = true;
                                continue;
                            }
                            plane_faces.insert(other);
                            plane_span += c_s.abs();
                            plane_radius_sample = Some(*c_r);
                            plane_z_sample = Some((*c_c - origin).dot(axis));
                        }
                        Some(SurfaceDef::Cylinder {
                            origin: co,
                            axis: ca,
                            radius: cr,
                        }) => {
                            let Some(ca_u) = ca.normalized() else {
                                other_neighbors = true;
                                continue;
                            };
                            let coff = *co - origin;
                            let cperp = (coff - axis * coff.dot(axis)).length();
                            if ca_u.dot(axis).abs() < 1.0 - ang_tol
                                || cperp > lin_tol * 20.0 * (1.0 + *cr)
                                || (*cr - *c_r).abs() > lin_tol * 20.0 * (1.0 + *cr)
                            {
                                other_neighbors = true;
                                continue;
                            }
                            cyl_faces.insert(other);
                            cyl_span += c_s.abs();
                            cyl_radius_sample = Some(*cr);
                            cyl_z_sample = Some((*c_c - origin).dot(axis));
                        }
                        _ => {
                            other_neighbors = true;
                        }
                    }
                }
            }
        }

        if other_neighbors || plane_faces.len() != 1 || cyl_faces.is_empty() {
            continue;
        }
        if (plane_span - TAU).abs() > 1e-4 || (cyl_span - TAU).abs() > 1e-4 {
            continue;
        }
        let Some(&plane_face) = plane_faces.iter().next() else {
            continue;
        };
        let cyl_vec: Vec<EntityId> = cyl_faces.iter().copied().collect();

        // Only strip if at least one support face (`plane_face` or any `cyl_faces`) is edited.
        let touches_edited =
            edited_set.contains(&plane_face) || cyl_vec.iter().any(|c| edited_set.contains(c));
        if !touches_edited {
            continue;
        }

        let (Some(r_p), Some(r_c), Some(z_p), Some(z_c)) = (
            plane_radius_sample,
            cyl_radius_sample,
            plane_z_sample,
            cyl_z_sample,
        ) else {
            continue;
        };
        let dr = (r_p - r_c).abs();
        let dz = (z_p - z_c).abs();
        let eq_tol = tol.linear().max(1e-6) * 5.0;
        let check_tol = lin_tol * 50.0 * (1.0 + r_c.max(dr));
        if dr <= lin_tol || (dr - dz).abs() > eq_tol {
            continue;
        }

        let size = match kind {
            RoundKind::Fillet => {
                if (cand_size - dr).abs() > check_tol {
                    continue;
                }
                cand_size
            }
            RoundKind::Chamfer => 0.5 * (dr + dz),
        };

        result.push(CircularRimRound {
            kind,
            size,
            rim_faces: group,
            plane_face,
            cyl_faces: cyl_vec,
        });
    }

    result
}

pub(super) fn strip_circular_rim_round(
    body: &Body,
    rim: &CircularRimRound,
    tol: Tolerance,
) -> Result<Body, KernelError> {
    let adj = Adjacency::build(body);
    let rim_set: BTreeSet<EntityId> = rim.rim_faces.iter().copied().collect();
    let cyl_set: BTreeSet<EntityId> = rim.cyl_faces.iter().copied().collect();

    let plane_face = find_face(body, rim.plane_face)?;
    let Some(SurfaceDef::Plane {
        origin: p_orig,
        normal: p_norm,
    }) = body.surface(plane_face.surface)
    else {
        return Err(unsupported("circular rim plane support missing"));
    };
    let (p_orig, p_norm) = (*p_orig, *p_norm);
    let p_norm_u = p_norm.normalized().ok_or(KernelError::Degenerate {
        what: "zero plane normal",
    })?;

    let first_cyl = find_face(body, rim.cyl_faces[0])?;
    let Some(SurfaceDef::Cylinder {
        origin: c_orig,
        axis: c_ax,
        radius: c_rad,
    }) = body.surface(first_cyl.surface)
    else {
        return Err(unsupported("circular rim cylinder support missing"));
    };
    let (c_orig, c_ax, c_rad) = (*c_orig, *c_ax, *c_rad);
    let ax = c_ax.normalized().ok_or(KernelError::Degenerate {
        what: "zero cylinder axis",
    })?;
    if p_norm_u.dot(ax).abs() < 1.0 - tol.angular().max(1e-4) {
        return Err(unsupported("circular rim plane is not square to cylinder"));
    }

    let along = (p_orig - c_orig).dot(ax);
    let centre_sharp = c_orig + ax * along;

    let mut out = body.clone();
    out.sweep = None;
    let mut builder = next_builder(&out);
    let mut touched_edges: BTreeSet<EntityId> = BTreeSet::new();
    let mut affected_faces: BTreeSet<EntityId> = BTreeSet::from([rim.plane_face]);
    affected_faces.extend(rim.cyl_faces.iter().copied());

    if rim.rim_faces.len() == 1 && rim.cyl_faces.len() == 1 {
        // Single-panel closed circular rim: one full circle on plane, one full circle on cylinder.
        let rim_face = find_face(body, rim.rim_faces[0])?;
        let mut wall_edge_id: Option<EntityId> = None;
        let mut plane_edge_id: Option<EntityId> = None;
        for eid in face_edge_ids(rim_face) {
            let Some(users) = adj.edge_faces.get(&eid) else {
                continue;
            };
            if users.contains(&rim.plane_face) {
                plane_edge_id = Some(eid);
            } else if users.iter().any(|u| cyl_set.contains(u)) {
                wall_edge_id = Some(eid);
            }
        }
        let (Some(wall_eid), Some(plane_eid)) = (wall_edge_id, plane_edge_id) else {
            return Err(unsupported("circular rim missing wall or plane boundary"));
        };
        let wall_edge = body.edge(wall_eid).ok_or(KernelError::InvalidTopology {
            check: "missing wall rim edge",
        })?;
        let plane_edge = body.edge(plane_eid).ok_or(KernelError::InvalidTopology {
            check: "missing plane rim edge",
        })?;
        if wall_edge.vertices[0] != wall_edge.vertices[1]
            || plane_edge.vertices[0] != plane_edge.vertices[1]
        {
            return Err(unsupported("single-panel rim edges are not closed circles"));
        }
        let Some(CurveDef::Circle {
            normal: w_norm,
            start: w_start,
            span: w_span,
            ..
        }) = body.curve(wall_edge.curve)
        else {
            return Err(unsupported("wall rim edge is not a circle"));
        };
        let (w_norm, w_start, w_span) = (*w_norm, *w_start, *w_span);
        let Some(CurveDef::Circle {
            normal: p_c_norm,
            span: p_span,
            ..
        }) = body.curve(plane_edge.curve)
        else {
            return Err(unsupported("plane rim edge is not a circle"));
        };
        let (p_c_norm, p_span) = (*p_c_norm, *p_span);

        let w_vid = wall_edge.vertices[0];
        let w_pt = body
            .vertex(w_vid)
            .ok_or(KernelError::InvalidTopology {
                check: "missing wall vertex",
            })?
            .point;
        let off = w_pt - centre_sharp;
        let rad_vec = off - ax * off.dot(ax);
        let rad_dir = rad_vec.normalized().ok_or(KernelError::Degenerate {
            what: "wall rim vertex lies on cylinder axis",
        })?;
        let sharp_pt = centre_sharp + rad_dir * c_rad;

        let sharp_vid = builder.id();
        out.vertices.push(Vertex {
            id: sharp_vid,
            point: sharp_pt,
            tolerance: out.tolerance,
        });

        let sharp_curve = CurveDef::Circle {
            centre: centre_sharp,
            normal: w_norm,
            radius: c_rad,
            start: w_start,
            span: w_span,
        };
        let sharp_cref = CurveRef(out.curves.len());
        out.curves.push(sharp_curve);
        let sharp_eid = builder.id();
        out.edges.push(Edge {
            id: sharp_eid,
            curve: sharp_cref,
            vertices: [sharp_vid, sharp_vid],
            tolerance: out.tolerance,
        });

        // Align plane coedge traversal direction with `sharp_curve`.
        let same_orientation = w_norm.dot(p_c_norm) * w_span * p_span >= 0.0;

        for shell in &mut out.shells {
            shell.faces.retain(|f| !rim_set.contains(&f.id));
            for face in &mut shell.faces {
                if face.id == rim.cyl_faces[0] {
                    for loop_ in &mut face.loops {
                        for coedge in &mut loop_.coedges {
                            if coedge.edge == wall_eid {
                                coedge.edge = sharp_eid;
                                coedge.pcurve = None;
                            }
                        }
                    }
                } else if face.id == rim.plane_face {
                    for loop_ in &mut face.loops {
                        for coedge in &mut loop_.coedges {
                            if coedge.edge == plane_eid {
                                coedge.edge = sharp_eid;
                                if !same_orientation {
                                    coedge.sense = coedge.sense.flipped();
                                }
                                coedge.pcurve = None;
                            }
                        }
                    }
                }
            }
        }

        // Remap cylinder seam edge endpoint from `w_vid` to `sharp_vid`.
        for edge in &mut out.edges {
            if edge.id == wall_eid || edge.id == plane_eid || edge.id == sharp_eid {
                continue;
            }
            let mut changed = false;
            for v in &mut edge.vertices {
                if *v == w_vid {
                    *v = sharp_vid;
                    changed = true;
                }
            }
            if changed {
                touched_edges.insert(edge.id);
            }
        }
    } else {
        // Split-panel circular rim (`k >= 2` panels separated by meridian edges).
        let mut wall_to_sharp: BTreeMap<EntityId, EntityId> = BTreeMap::new();
        let mut plane_to_sharp: BTreeMap<EntityId, EntityId> = BTreeMap::new();

        let mut wall_verts: BTreeSet<EntityId> = BTreeSet::new();
        let mut plane_verts: BTreeSet<EntityId> = BTreeSet::new();
        struct PanelEdges {
            wall_edge: EntityId,
            plane_edge: EntityId,
        }
        let mut panels: Vec<PanelEdges> = Vec::new();
        let mut meridian_edges: Vec<EntityId> = Vec::new();

        for &fid in &rim.rim_faces {
            let face = find_face(body, fid)?;
            let mut w_edge = None;
            let mut p_edge = None;
            for eid in face_edge_ids(face) {
                let Some(users) = adj.edge_faces.get(&eid) else {
                    continue;
                };
                if users.iter().all(|u| rim_set.contains(u)) {
                    if !meridian_edges.contains(&eid) {
                        meridian_edges.push(eid);
                    }
                } else if users.contains(&rim.plane_face) {
                    p_edge = Some(eid);
                    if let Some(e) = body.edge(eid) {
                        plane_verts.insert(e.vertices[0]);
                        plane_verts.insert(e.vertices[1]);
                    }
                } else if users.iter().any(|u| cyl_set.contains(u)) {
                    w_edge = Some(eid);
                    if let Some(e) = body.edge(eid) {
                        wall_verts.insert(e.vertices[0]);
                        wall_verts.insert(e.vertices[1]);
                    }
                }
            }
            let (Some(wall_edge), Some(plane_edge)) = (w_edge, p_edge) else {
                return Err(unsupported("split circular rim panel has unexpected edges"));
            };
            panels.push(PanelEdges {
                wall_edge,
                plane_edge,
            });
        }

        // Pair each meridian edge's wall vertex and plane vertex to one exact sharp rim vertex.
        for eid in &meridian_edges {
            let Some(edge) = body.edge(*eid) else {
                continue;
            };
            let [v0, v1] = edge.vertices;
            let (w_v, p_v) = if wall_verts.contains(&v0) && plane_verts.contains(&v1) {
                (v0, v1)
            } else if wall_verts.contains(&v1) && plane_verts.contains(&v0) {
                (v1, v0)
            } else {
                return Err(unsupported("meridian edge does not join wall and plane"));
            };
            let w_pt = body
                .vertex(w_v)
                .ok_or(KernelError::InvalidTopology {
                    check: "missing meridian wall vertex",
                })?
                .point;
            let off = w_pt - centre_sharp;
            let rad_vec = off - ax * off.dot(ax);
            let rad_dir = rad_vec.normalized().ok_or(KernelError::Degenerate {
                what: "meridian vertex lies on cylinder axis",
            })?;
            let sharp_pt = centre_sharp + rad_dir * c_rad;
            let sharp_vid = builder.id();
            out.vertices.push(Vertex {
                id: sharp_vid,
                point: sharp_pt,
                tolerance: out.tolerance,
            });
            wall_to_sharp.insert(w_v, sharp_vid);
            plane_to_sharp.insert(p_v, sharp_vid);
        }

        // Mint one sharp arc edge per panel.
        let mut wall_replace: BTreeMap<EntityId, EntityId> = BTreeMap::new();
        let mut plane_replace: BTreeMap<EntityId, (EntityId, bool)> = BTreeMap::new();
        for panel in &panels {
            let w_edge = body
                .edge(panel.wall_edge)
                .ok_or(KernelError::InvalidTopology {
                    check: "missing split wall edge",
                })?;
            let p_edge = body
                .edge(panel.plane_edge)
                .ok_or(KernelError::InvalidTopology {
                    check: "missing split plane edge",
                })?;
            let Some(CurveDef::Circle {
                normal: w_norm,
                start: w_start,
                span: w_span,
                ..
            }) = body.curve(w_edge.curve)
            else {
                return Err(unsupported("split wall edge is not circular"));
            };
            let (w_norm, w_start, w_span) = (*w_norm, *w_start, *w_span);
            let (Some(&sv0), Some(&sv1)) = (
                wall_to_sharp.get(&w_edge.vertices[0]),
                wall_to_sharp.get(&w_edge.vertices[1]),
            ) else {
                return Err(unsupported("missing mapped sharp vertex for wall arc"));
            };
            let (Some(&pv0), Some(&pv1)) = (
                plane_to_sharp.get(&p_edge.vertices[0]),
                plane_to_sharp.get(&p_edge.vertices[1]),
            ) else {
                return Err(unsupported("missing mapped sharp vertex for plane arc"));
            };
            let flip_plane = if pv0 == sv0 && pv1 == sv1 {
                false
            } else if pv0 == sv1 && pv1 == sv0 {
                true
            } else {
                return Err(unsupported("plane arc endpoints do not match wall arc"));
            };
            let sharp_curve = CurveDef::Circle {
                centre: centre_sharp,
                normal: w_norm,
                radius: c_rad,
                start: w_start,
                span: w_span,
            };
            let cref = CurveRef(out.curves.len());
            out.curves.push(sharp_curve);
            let sharp_eid = builder.id();
            out.edges.push(Edge {
                id: sharp_eid,
                curve: cref,
                vertices: [sv0, sv1],
                tolerance: out.tolerance,
            });
            wall_replace.insert(panel.wall_edge, sharp_eid);
            plane_replace.insert(panel.plane_edge, (sharp_eid, flip_plane));
        }

        let old_rim_edges: BTreeSet<EntityId> = wall_replace
            .keys()
            .chain(plane_replace.keys())
            .chain(meridian_edges.iter())
            .copied()
            .collect();

        for shell in &mut out.shells {
            shell.faces.retain(|f| !rim_set.contains(&f.id));
            for face in &mut shell.faces {
                if cyl_set.contains(&face.id) {
                    for loop_ in &mut face.loops {
                        for coedge in &mut loop_.coedges {
                            if let Some(&new_eid) = wall_replace.get(&coedge.edge) {
                                coedge.edge = new_eid;
                                coedge.pcurve = None;
                            }
                        }
                    }
                } else if face.id == rim.plane_face {
                    for loop_ in &mut face.loops {
                        for coedge in &mut loop_.coedges {
                            if let Some(&(new_eid, flip)) = plane_replace.get(&coedge.edge) {
                                coedge.edge = new_eid;
                                if flip {
                                    coedge.sense = coedge.sense.flipped();
                                }
                                coedge.pcurve = None;
                            }
                        }
                    }
                }
            }
        }

        for edge in &mut out.edges {
            if old_rim_edges.contains(&edge.id) {
                continue;
            }
            let mut changed = false;
            for v in &mut edge.vertices {
                if let Some(&sv) = wall_to_sharp.get(v) {
                    *v = sv;
                    changed = true;
                }
            }
            if changed {
                touched_edges.insert(edge.id);
            }
        }
    }

    out.shells.retain(|s| !s.faces.is_empty());
    prune_unreferenced_entities(&mut out);
    recompute_touched_edges_and_pcurves(&mut out, &touched_edges, &affected_faces)?;
    fill_pcurves(&mut out);
    update_face_domains(&mut out, &affected_faces);
    super::round_regen::grade_tolerance_order(&mut out);
    validate_body(&out)?;
    Ok(out)
}
