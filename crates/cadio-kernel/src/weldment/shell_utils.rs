//! Deterministic shell compaction, connected-component splitting, and outer-envelope extraction.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, CurveDef, CurveRef, Edge, EntityId, Face, Point3, Shell, SolidBoundary,
    SurfaceDef, SurfaceRef, Tolerance, Vertex,
};

use crate::classify::{PointLocation, classify_point};
use crate::error::KernelError;
use crate::mass::try_volume;
use crate::spatial::Aabb3;
use crate::wall::face_box;

/// Compute the combined world-space AABB of all faces in `body`.
pub(crate) fn body_aabb(body: &Body, tolerance: Tolerance) -> Option<Aabb3> {
    let mut combined: Option<Aabb3> = None;
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(surface) = body.surface(face.surface) else {
                continue;
            };
            let b = face_box(body, face, surface, tolerance);
            combined = Some(match combined {
                None => b,
                Some(acc) => acc.union(b),
            });
        }
    }
    if combined.is_some() {
        return combined;
    }
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for v in &body.vertices {
        min[0] = min[0].min(v.point.x);
        min[1] = min[1].min(v.point.y);
        min[2] = min[2].min(v.point.z);
        max[0] = max[0].max(v.point.x);
        max[1] = max[1].max(v.point.y);
        max[2] = max[2].max(v.point.z);
    }
    if min[0].is_finite() {
        Some(Aabb3::new(
            Point3::new(min[0], min[1], min[2]),
            Point3::new(max[0], max[1], max[2]),
        ))
    } else {
        None
    }
}

/// Rebuild a compacted [`Body`] containing only the specified `faces` from `source`.
pub(crate) fn compact_body_from_faces(source: &Body, faces: Vec<Face>) -> Body {
    compact_body_from_shells(
        source,
        vec![Shell {
            faces,
            boundary: None,
        }],
    )
}

/// Rebuild a compacted [`Body`] containing the specified `shells` from `source`, preserving
/// [`SolidBoundary`] annotations on each shell.
pub(crate) fn compact_body_from_shells(source: &Body, shells: Vec<Shell>) -> Body {
    let mut surface_map: BTreeMap<usize, SurfaceRef> = BTreeMap::new();
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut edge_ids: BTreeSet<EntityId> = BTreeSet::new();

    for shell in &shells {
        for face in &shell.faces {
            for lp in &face.loops {
                for coedge in &lp.coedges {
                    edge_ids.insert(coedge.edge);
                }
            }
        }
    }

    let mut curve_map: BTreeMap<usize, CurveRef> = BTreeMap::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut vertex_ids: BTreeSet<EntityId> = BTreeSet::new();
    let mut edges: Vec<Edge> = Vec::new();

    for edge in &source.edges {
        if !edge_ids.contains(&edge.id) {
            continue;
        }
        let new_curve = match curve_map.get(&edge.curve.0) {
            Some(&r) => r,
            None => {
                let idx = curves.len();
                if let Some(c) = source.curves.get(edge.curve.0) {
                    curves.push(c.clone());
                }
                let r = CurveRef(idx);
                curve_map.insert(edge.curve.0, r);
                r
            }
        };
        vertex_ids.insert(edge.vertices[0]);
        vertex_ids.insert(edge.vertices[1]);
        let mut new_edge = edge.clone();
        new_edge.curve = new_curve;
        edges.push(new_edge);
    }

    let vertices: Vec<Vertex> = source
        .vertices
        .iter()
        .filter(|v| vertex_ids.contains(&v.id))
        .cloned()
        .collect();

    let remapped_shells: Vec<Shell> = shells
        .into_iter()
        .map(|shell| {
            let faces = shell
                .faces
                .into_iter()
                .map(|mut face| {
                    let new_surface = match surface_map.get(&face.surface.0) {
                        Some(&r) => r,
                        None => {
                            let idx = surfaces.len();
                            if let Some(s) = source.surfaces.get(face.surface.0) {
                                surfaces.push(s.clone());
                            }
                            let r = SurfaceRef(idx);
                            surface_map.insert(face.surface.0, r);
                            r
                        }
                    };
                    face.surface = new_surface;
                    face
                })
                .collect();
            Shell {
                faces,
                boundary: shell.boundary,
            }
        })
        .collect();

    Body {
        id: source.id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: remapped_shells,
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: source.tolerance,
    }
}

/// Partition a solid body's faces into edge-connected shell components.
pub(crate) fn split_connected_shells(body: &Body) -> Vec<Body> {
    let all_faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    if all_faces.is_empty() {
        return Vec::new();
    }

    // Build edge -> incident face indices map deterministically.
    let mut edge_to_faces: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
    for (idx, face) in all_faces.iter().enumerate() {
        for lp in &face.loops {
            for coedge in &lp.coedges {
                edge_to_faces.entry(coedge.edge).or_default().push(idx);
            }
        }
    }

    let mut visited = vec![false; all_faces.len()];
    let mut components: Vec<Body> = Vec::new();

    for start in 0..all_faces.len() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut queue = vec![start];
        let mut comp_indices = Vec::new();
        while let Some(curr) = queue.pop() {
            comp_indices.push(curr);
            for lp in &all_faces[curr].loops {
                for coedge in &lp.coedges {
                    if let Some(neighbors) = edge_to_faces.get(&coedge.edge) {
                        for &n in neighbors {
                            if !visited[n] {
                                visited[n] = true;
                                queue.push(n);
                            }
                        }
                    }
                }
            }
        }
        comp_indices.sort_unstable();
        let comp_faces: Vec<Face> = comp_indices
            .into_iter()
            .map(|i| all_faces[i].clone())
            .collect();
        components.push(compact_body_from_faces(body, comp_faces));
    }

    components
}

/// Retain only the single closed solid (its outer shell plus any enclosed `Void` cavity shells)
/// containing `keep_anchor`.
///
/// Guarantees zero floating internal islands remain when trimming or coping against hollow bodies,
/// while preserving intentional internal cavities (such as `torus_tube`'s `SolidBoundary::Void`).
pub(crate) fn keep_shell_containing_anchor(
    body: &Body,
    keep_anchor: Point3,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    // Fast path: when shells carry explicit `SolidBoundary::{Outer, Void}(owner)` annotations,
    // group each outer shell together with its owned void shells before selecting by `keep_anchor`.
    if body.shells.len() > 1 && body.shells.iter().all(|s| s.boundary.is_some()) {
        let mut by_owner: BTreeMap<EntityId, Vec<Shell>> = BTreeMap::new();
        for shell in &body.shells {
            if let Some(SolidBoundary::Outer(owner) | SolidBoundary::Void(owner)) = shell.boundary {
                by_owner.entry(owner).or_default().push(shell.clone());
            }
        }
        let groups: Vec<Body> = by_owner
            .into_values()
            .map(|shells| compact_body_from_shells(body, shells))
            .collect();
        for group in &groups {
            if matches!(
                classify_point(group, keep_anchor, tolerance),
                Ok(PointLocation::Inside)
            ) && crate::validate::validate(group).is_ok()
            {
                return Ok(group.clone());
            }
        }
        for group in &groups {
            if matches!(
                classify_point(group, keep_anchor, tolerance),
                Ok(PointLocation::OnBoundary { .. })
            ) && crate::validate::validate(group).is_ok()
            {
                return Ok(group.clone());
            }
        }
    }

    let components = split_connected_shells(body);
    if components.is_empty() {
        return Err(KernelError::Degenerate {
            what: "trim or cope operation produced an empty body",
        });
    }

    // Identify the outer shell component containing `keep_anchor` (strictly inside first,
    // then on boundary).
    let selected_idx = components
        .iter()
        .position(|comp| {
            matches!(
                classify_point(comp, keep_anchor, tolerance),
                Ok(PointLocation::Inside)
            ) && crate::validate::validate(comp).is_ok()
        })
        .or_else(|| {
            components.iter().position(|comp| {
                matches!(
                    classify_point(comp, keep_anchor, tolerance),
                    Ok(PointLocation::OnBoundary { .. })
                ) && crate::validate::validate(comp).is_ok()
            })
        });

    if let Some(outer_idx) = selected_idx {
        let outer = &components[outer_idx];
        // Attach any inward-facing void cavity shells enclosed strictly inside `outer`
        // (for post-boolean bodies whose shells carry `boundary: None`).
        if components.len() > 1 {
            let mut attached_shells: Vec<Shell> = outer.shells.clone();
            for (idx, comp) in components.iter().enumerate() {
                if idx == outer_idx {
                    continue;
                }
                let is_void_cavity = try_volume(comp)
                    .is_ok_and(|v| v < -tolerance.linear().powi(3))
                    && comp.vertices.first().is_some_and(|v| {
                        matches!(
                            classify_point(outer, v.point, tolerance),
                            Ok(PointLocation::Inside)
                        )
                    });
                if is_void_cavity {
                    attached_shells.extend(comp.shells.iter().cloned());
                }
            }
            if attached_shells.len() > outer.shells.len() {
                let mut combined_faces_shells = Vec::with_capacity(attached_shells.len());
                for sh in attached_shells {
                    combined_faces_shells.push(sh);
                }
                // Rebuild from `body` so edge/vertex/surface/curve refs remain consistent.
                let mut kept_shell_face_ids: Vec<BTreeSet<EntityId>> = combined_faces_shells
                    .iter()
                    .map(|sh| sh.faces.iter().map(|f| f.id).collect())
                    .collect();
                let all_src_faces: BTreeMap<EntityId, &Face> = body
                    .shells
                    .iter()
                    .flat_map(|s| &s.faces)
                    .map(|f| (f.id, f))
                    .collect();
                let rebuilt_shells: Vec<Shell> = kept_shell_face_ids
                    .drain(..)
                    .map(|fids| Shell {
                        faces: fids
                            .into_iter()
                            .filter_map(|id| all_src_faces.get(&id).map(|f| (*f).clone()))
                            .collect(),
                        boundary: None,
                    })
                    .collect();
                let combined = compact_body_from_shells(body, rebuilt_shells);
                if crate::validate::validate(&combined).is_ok()
                    && matches!(
                        classify_point(&combined, keep_anchor, tolerance),
                        Ok(PointLocation::Inside | PointLocation::OnBoundary { .. })
                    )
                {
                    return Ok(combined);
                }
            }
        }
        return Ok(outer.clone());
    }

    // Third pass: if there is a single valid component, check if anchor is very close to it.
    if components.len() == 1 {
        let comp = &components[0];
        crate::validate::validate(comp).map_err(|error| KernelError::InvalidTopology {
            check: error.check(),
        })?;
        return Err(KernelError::Degenerate {
            what: "keep_anchor does not lie inside the trimmed member",
        });
    }

    Err(KernelError::Degenerate {
        what: "no valid closed shell contains keep_anchor after trim or cope",
    })
}

/// Extract a closed solid outer envelope from a potentially hollow primary body.
///
/// - For multi-shell bodies (such as `torus_tube`, which has an outer shell and a `Void` inner
///   shell), returns the single outer shell as a valid solid.
/// - For single-shell hollow tubes (extruded or swept with annular end caps where `loops.len() > 1`),
///   strips inner bore faces and inner hole loops on the end caps so the resulting solid fills the
///   outer perimeter completely.
/// - Returns `None` if `primary` is already solid or if envelope extraction does not yield a
///   strictly larger valid solid.
pub(crate) fn extract_outer_solid_envelope(primary: &Body, tolerance: Tolerance) -> Option<Body> {
    let original_vol = try_volume(primary).ok().unwrap_or(0.0);

    // Case 1: Multi-shell solid (e.g. torus_tube or solid with Void shell).
    if primary.shells.len() > 1 {
        let mut best: Option<(f64, Body)> = None;
        for shell in &primary.shells {
            if matches!(shell.boundary, Some(SolidBoundary::Void(_))) {
                continue;
            }
            let candidate = compact_body_from_faces(primary, shell.faces.clone());
            if crate::validate::validate(&candidate).is_err() {
                continue;
            }
            let vol = try_volume(&candidate).ok().unwrap_or(0.0);
            if vol > original_vol + tolerance.linear().powi(3) {
                match &best {
                    Some((best_vol, _)) if vol <= *best_vol => {}
                    _ => best = Some((vol, candidate)),
                }
            }
        }
        if let Some((_, env)) = best {
            return Some(env);
        }
    }

    // Case 2: Single-shell hollow tube with annular end caps (`face.loops.len() > 1`).
    let all_faces: Vec<&Face> = primary.shells.iter().flat_map(|s| &s.faces).collect();
    let multi_loop_indices: BTreeSet<usize> = all_faces
        .iter()
        .enumerate()
        .filter_map(|(i, f)| (f.loops.len() > 1).then_some(i))
        .collect();

    if multi_loop_indices.is_empty() {
        return None;
    }

    let mut edge_to_faces: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
    for (idx, face) in all_faces.iter().enumerate() {
        for lp in &face.loops {
            for coedge in &lp.coedges {
                edge_to_faces.entry(coedge.edge).or_default().push(idx);
            }
        }
    }

    // Barrier edges are outer-loop edges of annular cap faces.
    let mut barrier_edges: BTreeSet<EntityId> = BTreeSet::new();
    let mut inner_seed_edges: BTreeSet<EntityId> = BTreeSet::new();
    for &idx in &multi_loop_indices {
        let face = all_faces[idx];
        if let Some(outer) = face.loops.first() {
            for coedge in &outer.coedges {
                barrier_edges.insert(coedge.edge);
            }
        }
        for inner_loop in face.loops.iter().skip(1) {
            for coedge in &inner_loop.coedges {
                inner_seed_edges.insert(coedge.edge);
            }
        }
    }

    // Flood-fill from faces adjacent to inner-loop edges without crossing multi-loop cap faces.
    let mut inner_bore_faces: BTreeSet<usize> = BTreeSet::new();
    let mut queue: Vec<usize> = Vec::new();
    for edge_id in &inner_seed_edges {
        if let Some(incident) = edge_to_faces.get(edge_id) {
            for &f_idx in incident {
                if !multi_loop_indices.contains(&f_idx) && inner_bore_faces.insert(f_idx) {
                    queue.push(f_idx);
                }
            }
        }
    }

    while let Some(curr) = queue.pop() {
        for lp in &all_faces[curr].loops {
            for coedge in &lp.coedges {
                if barrier_edges.contains(&coedge.edge) {
                    continue;
                }
                if let Some(incident) = edge_to_faces.get(&coedge.edge) {
                    for &n in incident {
                        if !multi_loop_indices.contains(&n) && inner_bore_faces.insert(n) {
                            queue.push(n);
                        }
                    }
                }
            }
        }
    }

    if inner_bore_faces.is_empty() {
        return None;
    }

    let mut outer_faces: Vec<Face> = Vec::with_capacity(all_faces.len() - inner_bore_faces.len());
    for (idx, face) in all_faces.iter().enumerate() {
        if inner_bore_faces.contains(&idx) {
            continue;
        }
        let mut kept = (*face).clone();
        if multi_loop_indices.contains(&idx) {
            kept.loops.truncate(1);
        }
        outer_faces.push(kept);
    }

    let candidate = compact_body_from_faces(primary, outer_faces);
    if crate::validate::validate(&candidate).is_err() {
        return None;
    }
    let env_vol = try_volume(&candidate).ok().unwrap_or(0.0);
    if env_vol > original_vol + tolerance.linear().powi(3) {
        Some(candidate)
    } else {
        None
    }
}
