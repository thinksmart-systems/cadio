//! Imported STEP body normalization and hole-preserving UV re-trimming for curved-body
//! secondary edge fillets (`R3` / `bored-bspline-cap.step` & `single_solid.step`).

use std::collections::BTreeMap;

use cadio_model::{
    Body, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Point2, Point3, Sense,
    SurfaceDef, Tolerance, Vertex,
};

use crate::error::KernelError;
use crate::face_split::{FaceSplitError, FaceSplitResult, SplitCurve, split_face};
use crate::heal::pcurve_repair::repair_face_pcurves;
use crate::pcurve;
use crate::surface_eval::SurfaceEval;

use super::{TAU, find_face, first_free_id, flip_pcurve, refuse};

/// Synchronize any missing or disagreeing `PCurve`s across a freshly stitched blend body using
/// exact analytic projections and smooth cubic 2D NURBS reconstruction.
pub(super) fn sync_blend_pcurves(body: &mut Body) {
    crate::pcurve::fill_pcurves(body);
    let scale_tol = body
        .tolerance
        .linear()
        .max(Tolerance::for_scale(body.extent().max(1.0)).linear());
    let sew_tol = (scale_tol * 4.0).max(1e-6);
    let snapshot = body.clone();
    let mut widen_edges: BTreeMap<u64, f64> = BTreeMap::new();
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            // Grade analytic face tolerance upward locally if a fitted blend rail NURBS curve
            // exceeds `face.tolerance` by sub-micron spline fit error within `sew_tol`.
            if let Some(surface) = snapshot.surface(face.surface) {
                let mut max_surf_dev = 0.0_f64;
                for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
                    let Some(edge) = snapshot.edge(coedge.edge) else {
                        continue;
                    };
                    let Some(curve) = snapshot.curve(edge.curve) else {
                        continue;
                    };
                    for step in 0..=4 {
                        let pt = curve.point_at(step as f64 / 4.0);
                        let dev = match surface {
                            SurfaceDef::Plane { origin, normal } => {
                                (pt - *origin).dot(*normal).abs()
                            }
                            SurfaceDef::Cylinder {
                                origin,
                                axis,
                                radius,
                            } => {
                                let dir = axis
                                    .normalized()
                                    .unwrap_or(cadio_model::Vector3::new(0.0, 0.0, 1.0));
                                let out = pt - *origin;
                                ((out - dir * out.dot(dir)).length() - *radius).abs()
                            }
                            SurfaceDef::Sphere { centre, radius } => {
                                (pt.distance(*centre) - *radius).abs()
                            }
                            SurfaceDef::Torus { .. }
                            | SurfaceDef::Revolution { .. }
                            | SurfaceDef::Offset { .. } => surface
                                .closest_point(pt, None, scale_tol.max(1e-7))
                                .map_or(0.0, |pr| pr.distance),
                            _ => 0.0,
                        };
                        max_surf_dev = max_surf_dev.max(dev);
                    }
                }
                let needed_face = max_surf_dev * 1.05;
                if needed_face > face.tolerance.linear() && needed_face <= sew_tol {
                    face.tolerance.widen_linear(needed_face);
                    for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
                        widen_edges
                            .entry(coedge.edge.value())
                            .and_modify(|cur| *cur = cur.max(needed_face))
                            .or_insert(needed_face);
                    }
                }
            }
            repair_face_pcurves(
                &snapshot,
                face.surface,
                face.domain,
                &mut face.loops,
                sew_tol,
            );
            // If a trimmed NURBS edge (e.g. a setback end arc on a rolling-ball ribbon) deviates
            // slightly past a tight caller tolerance while staying within body-scale tolerance,
            // grade that edge's local tolerance so its exact UV PCurve is preserved cleanly.
            let Some(surface) = snapshot.surface(face.surface) else {
                continue;
            };
            if !matches!(surface, SurfaceDef::Nurbs(_)) {
                continue;
            }
            for loop_ in &mut face.loops {
                for coedge in &mut loop_.coedges {
                    let Some(edge) = snapshot.edge(coedge.edge) else {
                        continue;
                    };
                    let Some(curve) = snapshot.curve(edge.curve) else {
                        continue;
                    };
                    let etol = edge.tolerance.linear().max(face.tolerance.linear());
                    let densely_ok = coedge.pcurve.as_ref().is_some_and(|pc| {
                        crate::heal::pcurve_repair::dense_pcurve_error(surface, curve, pc)
                            .is_some_and(|err| err <= etol)
                    });
                    if densely_ok {
                        continue;
                    }
                    if let Some((pc, req_tol)) = crate::heal::pcurve_repair::reconstruct_pcurve(
                        surface,
                        curve,
                        face.domain,
                        etol,
                        sew_tol,
                        snapshot.extent().max(1.0),
                    ) {
                        let needed = req_tol.max(etol);
                        if needed <= sew_tol {
                            coedge.pcurve = Some(pc);
                            if needed > edge.tolerance.linear() {
                                widen_edges
                                    .entry(edge.id.value())
                                    .and_modify(|cur| *cur = cur.max(needed))
                                    .or_insert(needed);
                            }
                        }
                    }
                }
            }
        }
    }
    if !widen_edges.is_empty() {
        let mut widen_verts: BTreeMap<u64, f64> = BTreeMap::new();
        for edge in &mut body.edges {
            if let Some(&tol) = widen_edges.get(&edge.id.value()) {
                edge.tolerance.widen_linear(tol);
                for vid in edge.vertices {
                    widen_verts
                        .entry(vid.value())
                        .and_modify(|cur| *cur = cur.max(tol))
                        .or_insert(tol);
                }
            }
        }
        for vertex in &mut body.vertices {
            if let Some(&tol) = widen_verts.get(&vertex.id.value()) {
                vertex.tolerance.widen_linear(tol);
            }
        }
    }
}

/// Normalize imported STEP edge parameterizations and coedge `PCurve`s before blending while
/// preserving every `EntityId` verbatim so caller-supplied edge/face references remain valid.
pub(super) fn normalize_imported_for_blend(
    body: &Body,
    edges: &[EntityId],
    tolerance: Tolerance,
) -> Body {
    let mut out = body.clone();
    let tol_lin = tolerance.linear().max(body.tolerance.linear()).max(1e-6);

    // 1. Align edge curve direction with `[v0, v1]` whenever an imported edge's 3D curve runs
    //    backwards relative to its stored vertex pair, and canonicalize circular/elliptical start
    //    parameters into `[-pi, pi]` without altering `point_at(0.0)` or `point_at(1.0)`.
    let mut curve_updates: Vec<(usize, CurveDef)> = Vec::new();
    let mut flipped_edges: BTreeMap<u64, bool> = BTreeMap::new();
    for edge in &out.edges {
        let (Some(v0), Some(v1), Some(curve)) = (
            out.vertex(edge.vertices[0]),
            out.vertex(edge.vertices[1]),
            out.curve(edge.curve),
        ) else {
            continue;
        };
        let mut updated = curve.clone();
        let mut changed = false;

        if edge.vertices[0] != edge.vertices[1] {
            let p0 = updated.point_at(0.0);
            let p1 = updated.point_at(1.0);
            let err_fwd = p0.distance(v0.point).max(p1.distance(v1.point));
            let err_rev = p0.distance(v1.point).max(p1.distance(v0.point));
            if err_rev + tol_lin < err_fwd
                && err_rev <= tol_lin * 64.0
                && let Some(rev) = reverse_curve_def(&updated)
            {
                updated = rev;
                changed = true;
                flipped_edges.insert(edge.id.value(), true);
            }
        }

        if let Some(canon) = canonicalize_conic_param(&updated) {
            updated = canon;
            changed = true;
        }

        if changed {
            curve_updates.push((edge.curve.0, updated));
        }
    }
    for (idx, curve) in curve_updates {
        if let Some(slot) = out.curves.get_mut(idx) {
            *slot = curve;
        }
    }
    if !flipped_edges.is_empty() {
        for face in out.shells.iter_mut().flat_map(|s| &mut s.faces) {
            for coedge in face.loops.iter_mut().flat_map(|l| &mut l.coedges) {
                if flipped_edges.contains_key(&coedge.edge.value())
                    && let Some(pc) = coedge.pcurve.as_ref()
                {
                    coedge.pcurve = Some(flip_pcurve(pc));
                }
            }
        }
    }

    // 2. Synchronize missing or divergent `PCurve`s on all faces incident to the target edges so
    //    imported curved/holed faces always enter parting/relimiting with accurate UV trims.
    let index = out.index();
    let mut target_faces: Vec<EntityId> = Vec::new();
    for &eid in edges {
        for &fid in index.faces_of_edge(eid) {
            if !target_faces.contains(&fid) {
                target_faces.push(fid);
            }
        }
    }
    let snapshot = out.clone();
    for fid in target_faces {
        if let Some(face) = out
            .shells
            .iter_mut()
            .flat_map(|s| &mut s.faces)
            .find(|f| f.id == fid)
        {
            repair_face_pcurves(
                &snapshot,
                face.surface,
                face.domain,
                &mut face.loops,
                tol_lin * 16.0,
            );
        }
    }
    out
}

/// Whether a circular or elliptical edge (alone or with coaxial sibling split arcs on the same
/// face pair) forms a full closed `2*pi` rim rather than an open partial arc.
pub(super) fn is_closed_circular_rim(body: &Body, edge_id: EntityId) -> bool {
    let Some(edge) = body.edge(edge_id) else {
        return false;
    };
    let Some(curve) = body.curve(edge.curve) else {
        return false;
    };
    match curve {
        CurveDef::Circle {
            centre,
            normal,
            radius,
            span,
            ..
        } => {
            if edge.vertices[0] == edge.vertices[1] || (span.abs() - TAU).abs() <= 1e-4 {
                return true;
            }
            let Some(n0) = normal.normalized() else {
                return false;
            };
            let index = body.index();
            let mut f0 = index.faces_of_edge(edge_id).to_vec();
            f0.sort_by_key(|f| f.value());
            let mut total_span = 0.0_f64;
            for other in &body.edges {
                let Some(CurveDef::Circle {
                    centre: c2,
                    normal: n2,
                    radius: r2,
                    span: s2,
                    ..
                }) = body.curve(other.curve)
                else {
                    continue;
                };
                let Some(n2) = n2.normalized() else {
                    continue;
                };
                if c2.distance(*centre) > 1e-6 * (1.0 + radius)
                    || (r2 - radius).abs() > 1e-6 * (1.0 + radius)
                    || n2.dot(n0).abs() < 1.0 - 1e-6
                {
                    continue;
                }
                let mut f2 = index.faces_of_edge(other.id).to_vec();
                f2.sort_by_key(|f| f.value());
                if f2 == f0 {
                    total_span += s2.abs();
                }
            }
            if (total_span - TAU).abs() <= 1e-3 {
                return true;
            }
            // Also recognize a split circular rim shared with coaxial half-cylinder wall faces
            // meeting one common planar face (handled analytically by `rims::rim`).
            let mut shared_span = 0.0_f64;
            for other in &body.edges {
                let Some(CurveDef::Circle {
                    centre: c2,
                    normal: n2,
                    radius: r2,
                    span: s2,
                    ..
                }) = body.curve(other.curve)
                else {
                    continue;
                };
                let Some(n2) = n2.normalized() else {
                    continue;
                };
                if c2.distance(*centre) > 1e-6 * (1.0 + radius)
                    || (r2 - radius).abs() > 1e-6 * (1.0 + radius)
                    || n2.dot(n0).abs() < 1.0 - 1e-6
                {
                    continue;
                }
                let f2 = index.faces_of_edge(other.id);
                if f2.iter().any(|f| f0.contains(f)) {
                    shared_span += s2.abs();
                }
            }
            (shared_span - TAU).abs() <= 1e-3
        }
        CurveDef::Ellipse { span, .. } => {
            edge.vertices[0] == edge.vertices[1] || (span.abs() - TAU).abs() <= 1e-4
        }
        _ => false,
    }
}

/// Verify that a rolling-ball contact rail (and the swept strip between `edge_curve` and
/// `rail_curve`) does not touch, enter, or jump across any untouched internal hole loop of `face`.
#[allow(clippy::too_many_arguments)]
pub(super) fn check_hole_invasion(
    body: &Body,
    face: &Face,
    surf: &SurfaceDef,
    dom: Option<Domain>,
    edge_id: EntityId,
    edge_curve: &CurveDef,
    rail_curve: &CurveDef,
    radius: f64,
    tolerance: Tolerance,
) -> Result<(), KernelError> {
    let holes: Vec<&Loop> = face
        .loops
        .iter()
        .filter(|l| l.internal && !l.coedges.iter().any(|c| c.edge == edge_id))
        .collect();
    if holes.is_empty() {
        return Ok(());
    }
    let clearance = (tolerance.linear() * 16.0).max(1e-4);
    let proj_tol = tolerance.linear().clamp(1e-9, 1e-6);
    let (period_u, period_v) = surf.period();

    for hole in holes {
        let (hole_uv, hole_3d) = sample_loop_uv_and_3d(body, surf, dom, hole, proj_tol);
        if hole_uv.len() < 3 || hole_3d.is_empty() {
            continue;
        }
        let uv_centroid = polygon_centroid(&hole_uv);

        let proj_near = |pt: Point3| -> Option<Point2> {
            let pr = dom
                .and_then(|d| surf.closest_point(pt, Some(d), proj_tol))
                .or_else(|| surf.closest_point(pt, None, proj_tol))?;
            let u = unwrap_near(uv_centroid.x, pr.u, period_u);
            let v = unwrap_near(uv_centroid.y, pr.v, period_v);
            Some(Point2::new(u, v))
        };

        const STATIONS: usize = 32;
        for k in 0..=STATIONS {
            let t = k as f64 / STATIONS as f64;
            let p_rail = rail_curve.point_at(t);
            let min_3d = hole_3d
                .iter()
                .map(|hp| hp.distance(p_rail))
                .fold(f64::INFINITY, f64::min);
            if min_3d <= clearance {
                return Err(refuse(format!(
                    "fillet radius {radius:.4} on Edge({}) invades internal hole loop of Face({}) \
                     (clearance {min_3d:.6} <= {clearance:.6})",
                    edge_id.value(),
                    face.id.value()
                )));
            }
            if let Some(uv_r) = proj_near(p_rail) {
                if point_in_polygon_2d(uv_r, &hole_uv) {
                    return Err(refuse(format!(
                        "fillet radius {radius:.4} on Edge({}) places contact rail inside \
                         internal hole loop of Face({})",
                        edge_id.value(),
                        face.id.value()
                    )));
                }
                if let Some(uv_e) = proj_near(edge_curve.point_at(t)) {
                    for s in [0.15, 0.3, 0.45, 0.6, 0.75, 0.9] {
                        let mid = Point2::new(
                            uv_e.x + (uv_r.x - uv_e.x) * s,
                            uv_e.y + (uv_r.y - uv_e.y) * s,
                        );
                        if point_in_polygon_2d(mid, &hole_uv) {
                            return Err(refuse(format!(
                                "fillet radius {radius:.4} on Edge({}) sweeps across internal \
                                 hole loop of Face({})",
                                edge_id.value(),
                                face.id.value()
                            )));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Relimit `face_id` along `splits` while preserving any untouched `Loop::internal = true` hole
/// loops verbatim (preventing `nurbs_trim` from splitting closed hole circles into unmatched
/// semicircles and verifying that every preserved hole remains strictly inside its trimmed subface).
pub(super) fn relimit_face_preserving_holes(
    body: &Body,
    face_id: EntityId,
    splits: &[SplitCurve],
    tolerance: Tolerance,
) -> Result<FaceSplitResult, FaceSplitError> {
    let Some(face) = find_face(body, face_id) else {
        return split_face(body, face_id, splits, tolerance);
    };
    let Some(surf) = body.surface(face.surface).cloned() else {
        return split_face(body, face_id, splits, tolerance);
    };

    let mut untouched_holes: Vec<Loop> = Vec::new();
    let mut kept_loops: Vec<Loop> = Vec::new();
    let proj_tol = tolerance.linear().clamp(1e-9, 1e-6);
    let clearance = (tolerance.linear() * 16.0).max(1e-4);

    let (period_u, period_v) = surf.period();
    for loop_ in &face.loops {
        if !loop_.internal {
            kept_loops.push(loop_.clone());
            continue;
        }
        let (hole_uv, hole_3d) = sample_loop_uv_and_3d(body, &surf, face.domain, loop_, proj_tol);
        let hole_c = polygon_centroid(&hole_uv);
        let invaded = splits.iter().any(|sp| {
            (0..=32).any(|k| {
                let t = k as f64 / 32.0;
                let pt = sp.curve_3d.point_at(t);
                if hole_3d.iter().any(|hp| hp.distance(pt) <= clearance) {
                    return true;
                }
                let uv = sp.pcurve.point_at(t);
                let q = Point2::new(
                    unwrap_near(hole_c.x, uv.x, period_u),
                    unwrap_near(hole_c.y, uv.y, period_v),
                );
                hole_uv.len() >= 3 && point_in_polygon_2d(q, &hole_uv)
            })
        });
        if invaded {
            return Err(FaceSplitError::DegenerateSplit(
                "split curve invades internal hole loop",
            ));
        }
        untouched_holes.push(loop_.clone());
    }

    if untouched_holes.is_empty() {
        return split_face(body, face_id, splits, tolerance);
    }

    let mut outer_body = body.clone();
    if let Some(f) = outer_body
        .shells
        .iter_mut()
        .flat_map(|s| &mut s.faces)
        .find(|f| f.id == face_id)
    {
        f.loops = kept_loops;
    }

    let mut res = split_face(&outer_body, face_id, splits, tolerance)?;

    // Re-attach each untouched internal hole loop to the unique resulting subface that strictly
    // encloses it, injecting its original edge/vertex/curve definitions into `res.sheet` so
    // `Sink::sew_edge` matches the exact existing shared bore edge without splitting it.
    let mut next_id = first_free_id(&res.sheet) + 100;
    let mut vertex_map: BTreeMap<u64, EntityId> = BTreeMap::new();
    let mut edge_map: BTreeMap<u64, EntityId> = BTreeMap::new();

    let (period_u, period_v) = surf.period();
    type SubfacePolys = (EntityId, Vec<(bool, Vec<Point2>)>);
    let mut subface_polygons: Vec<SubfacePolys> = Vec::new();
    for &sub_id in &res.face_ids {
        let Some(sub_f) = find_face(&res.sheet, sub_id) else {
            continue;
        };
        let mut polys = Vec::with_capacity(sub_f.loops.len());
        for l in &sub_f.loops {
            let (uv_poly, _) = sample_loop_uv_and_3d(&res.sheet, &surf, sub_f.domain, l, proj_tol);
            polys.push((l.internal, uv_poly));
        }
        subface_polygons.push((sub_id, polys));
    }

    for hole in untouched_holes {
        let (hole_uv, _) = sample_loop_uv_and_3d(body, &surf, face.domain, &hole, proj_tol);
        if hole_uv.len() < 3 {
            continue;
        }
        let mut target_sub: Option<EntityId> = None;
        for (sub_id, polys) in &subface_polygons {
            if hole_strictly_inside_subface(&hole_uv, polys, period_u, period_v) {
                target_sub = Some(*sub_id);
                break;
            }
        }
        let Some(sub_id) = target_sub else {
            return Err(FaceSplitError::DegenerateSplit(
                "internal hole loop not enclosed by any trimmed subface",
            ));
        };

        let mut new_coedges = Vec::with_capacity(hole.coedges.len());
        for coedge in &hole.coedges {
            let mapped_eid = if let Some(&existing) = edge_map.get(&coedge.edge.value()) {
                existing
            } else {
                let orig_edge = body
                    .edge(coedge.edge)
                    .ok_or(FaceSplitError::FaceNotFound { face: face_id })?;
                let orig_curve = body
                    .curve(orig_edge.curve)
                    .ok_or(FaceSplitError::FaceNotFound { face: face_id })?
                    .clone();
                let mut mapped_verts = [EntityId::new(0); 2];
                for (slot, orig_vid) in orig_edge.vertices.iter().enumerate() {
                    mapped_verts[slot] = if let Some(&v) = vertex_map.get(&orig_vid.value()) {
                        v
                    } else {
                        let orig_v = body
                            .vertex(*orig_vid)
                            .ok_or(FaceSplitError::FaceNotFound { face: face_id })?;
                        let fresh_v = EntityId::new(next_id);
                        next_id += 1;
                        res.sheet.vertices.push(Vertex {
                            id: fresh_v,
                            point: orig_v.point,
                            tolerance: orig_v.tolerance,
                        });
                        vertex_map.insert(orig_vid.value(), fresh_v);
                        fresh_v
                    };
                }
                let cref = CurveRef(res.sheet.curves.len());
                res.sheet.curves.push(orig_curve);
                let fresh_e = EntityId::new(next_id);
                next_id += 1;
                res.sheet.edges.push(Edge {
                    id: fresh_e,
                    curve: cref,
                    vertices: mapped_verts,
                    tolerance: orig_edge.tolerance,
                });
                edge_map.insert(coedge.edge.value(), fresh_e);
                fresh_e
            };
            new_coedges.push(cadio_model::Coedge {
                edge: mapped_eid,
                sense: coedge.sense,
                pcurve: coedge.pcurve.clone(),
            });
        }

        let reattached = Loop {
            coedges: new_coedges,
            split: hole.split,
            internal: true,
        };
        let sheet_snapshot = res.sheet.clone();
        if let Some(sub_face) = res
            .sheet
            .shells
            .iter_mut()
            .flat_map(|s| &mut s.faces)
            .find(|f| f.id == sub_id)
        {
            let mut single = [reattached];
            repair_face_pcurves(
                &sheet_snapshot,
                sub_face.surface,
                sub_face.domain,
                &mut single,
                tolerance.linear() * 16.0,
            );
            let [reattached] = single;
            sub_face.loops.push(reattached);
        }
    }

    Ok(res)
}

/// Directly relimit a closed single-edge `internal: true` hole loop on `face` by replacing it
/// with `rail_curve` when the new closed rail remains strictly inside `face`'s outer loop and
/// disjoint from all other loops (preserving untouched closed outer/hole boundaries verbatim).
#[allow(clippy::too_many_arguments)]
pub(super) fn try_relimit_internal_hole_loop(
    body: &Body,
    face: &Face,
    surf: &SurfaceDef,
    dom: Option<Domain>,
    edge_id: EntityId,
    rail_curve: &CurveDef,
    pc: &cadio_model::PCurve,
    tolerance: Tolerance,
) -> Option<(Face, Body)> {
    let hole_idx = face
        .loops
        .iter()
        .position(|l| l.internal && l.coedges.len() == 1 && l.coedges[0].edge == edge_id)?;
    let outer_loop = face.loops.iter().find(|l| !l.internal)?;
    let proj_tol = tolerance.linear().clamp(1e-9, 1e-6);
    let clearance = (tolerance.linear() * 16.0).max(1e-4);
    let (period_u, period_v) = surf.period();
    let (outer_uv, outer_3d) = sample_loop_uv_and_3d(body, surf, dom, outer_loop, proj_tol);
    if outer_uv.len() < 3 {
        return None;
    }
    let outer_c = polygon_centroid(&outer_uv);
    let (hole_uv, _) = sample_loop_uv_and_3d(body, surf, dom, &face.loops[hole_idx], proj_tol);
    if hole_uv.len() < 3 {
        return None;
    }
    let hole_c = polygon_centroid(&hole_uv);

    let mut rail_uv = Vec::with_capacity(32);
    for k in 0..32 {
        let t = k as f64 / 32.0;
        let pt = rail_curve.point_at(t);
        if outer_3d.iter().any(|op| op.distance(pt) <= clearance) {
            return None;
        }
        let uv = pc.point_at(t);
        let q_outer = Point2::new(
            unwrap_near(outer_c.x, uv.x, period_u),
            unwrap_near(outer_c.y, uv.y, period_v),
        );
        if !point_in_polygon_2d(q_outer, &outer_uv) {
            return None;
        }
        rail_uv.push(Point2::new(
            unwrap_near(hole_c.x, uv.x, period_u),
            unwrap_near(hole_c.y, uv.y, period_v),
        ));
    }
    if !point_in_polygon_2d(hole_c, &rail_uv) {
        return None;
    }

    let mut sheet = body.clone();
    let base_id = first_free_id(&sheet) + 1000;
    let rail_pt = rail_curve.point_at(0.0);
    let new_v = EntityId::new(base_id);
    sheet.vertices.push(Vertex {
        id: new_v,
        point: rail_pt,
        tolerance,
    });
    let new_e = EntityId::new(base_id + 1);
    let cref = CurveRef(sheet.curves.len());
    sheet.curves.push(rail_curve.clone());
    sheet.edges.push(Edge {
        id: new_e,
        curve: cref,
        vertices: [new_v, new_v],
        tolerance,
    });
    let mut new_face = face.clone();
    new_face.loops[hole_idx] = Loop {
        coedges: vec![cadio_model::Coedge {
            edge: new_e,
            sense: Sense::Forward,
            pcurve: Some(pc.clone()),
        }],
        split: None,
        internal: true,
    };
    Some((new_face, sheet))
}

fn hole_strictly_inside_subface(
    hole_uv: &[Point2],
    sub_polys: &[(bool, Vec<Point2>)],
    period_u: Option<f64>,
    period_v: Option<f64>,
) -> bool {
    let Some((_, outer)) = sub_polys.iter().find(|(internal, _)| !*internal) else {
        return false;
    };
    if outer.len() < 3 {
        return false;
    }
    let outer_c = polygon_centroid(outer);
    let stride = (hole_uv.len() / 16).max(1);
    for pt in hole_uv.iter().step_by(stride) {
        let q = Point2::new(
            unwrap_near(outer_c.x, pt.x, period_u),
            unwrap_near(outer_c.y, pt.y, period_v),
        );
        if !point_in_polygon_2d(q, outer) {
            return false;
        }
        for (internal, inner) in sub_polys {
            if *internal && inner.len() >= 3 && point_in_polygon_2d(q, inner) {
                return false;
            }
        }
    }
    true
}

fn sample_loop_uv_and_3d(
    body: &Body,
    surf: &SurfaceDef,
    dom: Option<Domain>,
    loop_: &Loop,
    reach: f64,
) -> (Vec<Point2>, Vec<Point3>) {
    const PER_COEDGE: usize = 32;
    let (period_u, period_v) = surf.period();
    let mut uvs: Vec<Point2> = Vec::with_capacity(loop_.coedges.len() * PER_COEDGE);
    let mut pts = Vec::with_capacity(loop_.coedges.len() * PER_COEDGE);
    for coedge in &loop_.coedges {
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        let Some(curve) = body.curve(edge.curve) else {
            continue;
        };
        let use_pc = coedge
            .pcurve
            .as_ref()
            .filter(|pc| pcurve::agrees(surf, curve, pc, edge.tolerance.linear().max(1e-4)));
        for step in 0..PER_COEDGE {
            let u_frac = step as f64 / PER_COEDGE as f64;
            let t = match coedge.sense {
                Sense::Forward => u_frac,
                Sense::Reversed => 1.0 - u_frac,
            };
            let p3 = curve.point_at(t);
            pts.push(p3);
            let mut uv = if let Some(pc) = use_pc {
                pc.point_at(t)
            } else if let Some(pr) = dom
                .and_then(|d| surf.closest_point(p3, Some(d), reach))
                .or_else(|| surf.closest_point(p3, None, reach))
            {
                Point2::new(pr.u, pr.v)
            } else {
                continue;
            };
            if let Some(prev) = uvs.last().copied() {
                uv.x = unwrap_near(prev.x, uv.x, period_u);
                uv.y = unwrap_near(prev.y, uv.y, period_v);
            }
            uvs.push(uv);
        }
    }
    (uvs, pts)
}

fn polygon_centroid(poly: &[Point2]) -> Point2 {
    if poly.is_empty() {
        return Point2::new(0.0, 0.0);
    }
    let inv = 1.0 / poly.len() as f64;
    let sx: f64 = poly.iter().map(|p| p.x).sum();
    let sy: f64 = poly.iter().map(|p| p.y).sum();
    Point2::new(sx * inv, sy * inv)
}

fn point_in_polygon_2d(pt: Point2, poly: &[Point2]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let a = poly[i];
        let b = poly[j];
        if ((a.y > pt.y) != (b.y > pt.y)) && (pt.x < (b.x - a.x) * (pt.y - a.y) / (b.y - a.y) + a.x)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn unwrap_near(reference: f64, value: f64, period: Option<f64>) -> f64 {
    let Some(p) = period else {
        return value;
    };
    if !(p.is_finite() && p > 0.0) {
        return value;
    }
    let k = ((reference - value) / p).round();
    value + k * p
}

fn reverse_curve_def(curve: &CurveDef) -> Option<CurveDef> {
    match curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => Some(CurveDef::Line {
            origin: *origin + *direction * *length,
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
            start: *start + *span,
            span: -*span,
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
            start: *start + *span,
            span: -*span,
        }),
        CurveDef::Nurbs(nc) => {
            let k_min = *nc.knots.first()?;
            let k_max = *nc.knots.last()?;
            let mut control = nc.control.clone();
            control.reverse();
            let mut weights = nc.weights.clone();
            weights.reverse();
            let knots: Vec<f64> = nc.knots.iter().rev().map(|&k| k_min + k_max - k).collect();
            cadio_model::NurbsCurve::new(nc.degree, control, weights, knots)
                .ok()
                .map(CurveDef::Nurbs)
        }
        CurveDef::CylinderSeam { .. } => None,
    }
}

fn canonicalize_conic_param(curve: &CurveDef) -> Option<CurveDef> {
    match curve {
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            let wrapped = wrap_angle(*start);
            if (wrapped - *start).abs() <= 1e-12 {
                return None;
            }
            Some(CurveDef::Circle {
                centre: *centre,
                normal: *normal,
                radius: *radius,
                start: wrapped,
                span: *span,
            })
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
            let wrapped = wrap_angle(*start);
            if (wrapped - *start).abs() <= 1e-12 {
                return None;
            }
            Some(CurveDef::Ellipse {
                centre: *centre,
                normal: *normal,
                x_axis: *x_axis,
                major: *major,
                minor: *minor,
                start: wrapped,
                span: *span,
            })
        }
        _ => None,
    }
}

fn wrap_angle(angle: f64) -> f64 {
    let mut a = angle.rem_euclid(TAU);
    if a > std::f64::consts::PI {
        a -= TAU;
    }
    a
}
