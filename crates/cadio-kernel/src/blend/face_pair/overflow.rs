//! Intervening bridge discovery, periodic/non-periodic support relimitation, signed rib contact
//! separation measurement, and structured [`BlendIntentReport`] diagnostics.

use std::collections::VecDeque;

use super::super::*;
use super::rails::circumradius;
use crate::surface_eval::SurfaceEval;

/// Structured geometric and intent-compliance diagnostics for a rolling-ball face-to-face blend.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendIntentReport {
    /// Requested strict rolling-ball radius (mm).
    pub requested_radius: f64,
    /// Minimum measured rolling-ball distance / section radius across sampled stations (mm).
    pub measured_radius_min: f64,
    /// Maximum measured rolling-ball distance / section radius across sampled stations (mm).
    pub measured_radius_max: f64,
    /// Maximum deviation `|r_measured - requested_radius|` (mm).
    pub radius_deviation_max: f64,
    /// Maximum G1 normal angle deviation along contact rail on `face_a` (degrees).
    pub max_g1_angle_deg_a: f64,
    /// Maximum G1 normal angle deviation along contact rail on `face_b` (degrees).
    pub max_g1_angle_deg_b: f64,
    /// Minimum signed remaining contact-land separation on support faces against opposing
    /// boundaries or adjacent rib contacts (mm). Positive means land remains; zero means tangent
    /// contact; negative means contacts crossed.
    pub signed_contact_separation_mm: Option<f64>,
    /// Whether all measured contact lands remained non-negative and ordered.
    pub contacts_ordered: bool,
    /// Whether the delivered blend surface met `requested_radius` strictly within tolerance.
    pub strict_radius_met: bool,
    /// Intervening bridge / chamfer faces consumed between `face_a` and `face_b`.
    pub consumed_bridge_faces: Vec<EntityId>,
    /// Number of stations sampled during verification.
    pub sample_count: usize,
}

/// Discovered intervening bridge / chamfer strip separating `face_a` and `face_b`.
pub(super) struct BridgeTopology {
    pub(super) bridge_faces: Vec<EntityId>,
    pub(super) e_ac_id: EntityId,
    pub(super) e_bc_id: EntityId,
    pub(super) bridge_edges: BTreeSet<u64>,
    pub(super) bridge_verts: BTreeSet<u64>,
    pub(super) bridge_end_edges: BTreeSet<u64>,
    pub(super) hint_mid: Point3,
}

/// Closest point and unit tangent on `curve` to `pt` via coarse sampling plus ternary refinement.
pub(super) fn closest_point_and_tangent_on_curve(
    curve: &CurveDef,
    pt: Point3,
) -> (f64, Point3, Vector3) {
    let mut best_k = 0usize;
    let mut best_d = f64::INFINITY;
    for k in 0..=64 {
        let d = curve.point_at(k as f64 / 64.0).distance(pt);
        if d < best_d {
            best_d = d;
            best_k = k;
        }
    }
    let mut lo = (best_k.saturating_sub(1) as f64) / 64.0;
    let mut hi = ((best_k + 1).min(64) as f64) / 64.0;
    for _ in 0..40 {
        let m1 = lo + (hi - lo) / 3.0;
        let m2 = hi - (hi - lo) / 3.0;
        if curve.point_at(m1).distance(pt) <= curve.point_at(m2).distance(pt) {
            hi = m2;
        } else {
            lo = m1;
        }
    }
    let t_best = 0.5 * (lo + hi);
    let p_best = curve.point_at(t_best);
    let dt = 1e-5;
    let t0 = (t_best - dt).max(0.0);
    let t1 = (t_best + dt).min(1.0);
    let tangent = (curve.point_at(t1) - curve.point_at(t0))
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    (p_best.distance(pt), p_best, tangent)
}

/// Closest Euclidean distance from `pt` to `curve` via coarse sampling plus ternary refinement.
pub(in crate::blend) fn point_distance_to_curve(curve: &CurveDef, pt: Point3) -> f64 {
    closest_point_and_tangent_on_curve(curve, pt).0
}

/// Select the kept subface from a parting split by rejecting pieces that still border `old_curve`.
pub(in crate::blend) fn pick_relimit_subface(
    res: &crate::face_split::FaceSplitResult,
    old_curve: Option<&CurveDef>,
    fallback_mid: Point3,
    linear_tol: f64,
) -> Option<Face> {
    let mut best: Option<((bool, f64, f64), Face)> = None;
    for fid in &res.face_ids {
        let Some(f) = find_face(&res.sheet, *fid) else {
            continue;
        };
        let mut has_old_edge = false;
        let mut min_curve_dist = f64::INFINITY;
        let mut max_v_dist = 0.0_f64;
        for l in &f.loops {
            for c in &l.coedges {
                if let Some(e) = res.sheet.edge(c.edge) {
                    if let Some(ec) = res.sheet.curve(e.curve) {
                        if let Some(old_c) = old_curve
                            && point_distance_to_curve(old_c, ec.point_at(0.5)) <= linear_tol * 32.0
                        {
                            has_old_edge = true;
                        }
                        for s in [0.25, 0.5, 0.75] {
                            min_curve_dist =
                                min_curve_dist.min(ec.point_at(s).distance(fallback_mid));
                        }
                    }
                    for vid in e.vertices {
                        if let Some(v) = res.sheet.vertex(vid) {
                            max_v_dist = max_v_dist.max(v.point.distance(fallback_mid));
                        }
                    }
                }
            }
        }
        let key = (!has_old_edge, min_curve_dist, max_v_dist);
        if best.as_ref().is_none_or(|(b, _)| key > *b) {
            best = Some((key, f.clone()));
        }
    }
    best.map(|(_, f)| f)
}

/// Discover one or a contiguous strip of intervening bridge/chamfer faces separating `face_a` and `face_b`.
pub(super) fn discover_bridge_topology(
    body: &Body,
    index: &BodyIndex,
    face_a_id: EntityId,
    face_b_id: EntityId,
) -> Result<BridgeTopology, KernelError> {
    let single_candidates: Vec<&Face> = body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| f.id != face_a_id && f.id != face_b_id)
        .filter(|f| {
            let mut touches_a = false;
            let mut touches_b = false;
            for c in f.loops.iter().flat_map(|l| &l.coedges) {
                let fs = index.faces_of_edge(c.edge);
                if fs.contains(&face_a_id) {
                    touches_a = true;
                }
                if fs.contains(&face_b_id) {
                    touches_b = true;
                }
            }
            touches_a && touches_b
        })
        .collect();

    let single = if single_candidates.len() == 1 {
        Some(single_candidates[0])
    } else if single_candidates.len() <= 3 {
        let mut chosen: Option<&Face> = None;
        for &cand in &single_candidates {
            let cand_edges: BTreeSet<u64> = cand
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .map(|c| c.edge.value())
                .collect();
            let touches_all_others = single_candidates.iter().all(|&other| {
                other.id == cand.id
                    || other
                        .loops
                        .iter()
                        .flat_map(|l| &l.coedges)
                        .any(|c| cand_edges.contains(&c.edge.value()))
            });
            if !touches_all_others {
                continue;
            }
            let e_a_cnt = cand
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter(|c| index.faces_of_edge(c.edge).contains(&face_a_id))
                .count();
            let e_b_cnt = cand
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter(|c| index.faces_of_edge(c.edge).contains(&face_b_id))
                .count();
            if e_a_cnt == 1 && e_b_cnt == 1 {
                chosen = Some(cand);
                if single_candidates.len() == 3 {
                    break;
                }
            }
        }
        chosen
    } else {
        None
    };

    if let Some(fc) = single {
        return build_bridge_topology(body, index, face_a_id, face_b_id, vec![fc]);
    }

    // Fallback: bounded deterministic BFS for a 2..3-face intervening chamfer/bridge chain
    // separating `face_a` and `face_b` (ignoring end-cap faces that touch both supports directly
    // at multiple edges).
    if let Some(chain) = find_multi_face_bridge_chain(body, index, face_a_id, face_b_id) {
        return build_bridge_topology(body, index, face_a_id, face_b_id, chain);
    }

    Err(refuse(
        "the two faces do not share an edge or a valid rolling-ball bridge strip to blend",
    ))
}

fn find_multi_face_bridge_chain<'a>(
    body: &'a Body,
    index: &BodyIndex,
    face_a_id: EntityId,
    face_b_id: EntityId,
) -> Option<Vec<&'a Face>> {
    let mut adj: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
    for edge in &body.edges {
        let fs = index.faces_of_edge(edge.id);
        if fs.len() == 2 && fs[0] != fs[1] {
            adj.entry(fs[0].value()).or_default().insert(fs[1].value());
            adj.entry(fs[1].value()).or_default().insert(fs[0].value());
        }
    }
    let a_neighbors = adj.get(&face_a_id.value())?;
    let b_neighbors = adj.get(&face_b_id.value())?;

    // Find shortest path of length 2..=3 strictly excluding end faces that already touch both A and B.
    let mut queue: VecDeque<Vec<u64>> = VecDeque::new();
    for &n in a_neighbors {
        if n != face_b_id.value() && !b_neighbors.contains(&n) {
            queue.push_back(vec![n]);
        }
    }
    while let Some(path) = queue.pop_front() {
        let last = *path.last()?;
        if path.len() >= 2 && b_neighbors.contains(&last) {
            let faces: Vec<&Face> = path
                .iter()
                .filter_map(|&fid| find_face(body, EntityId::new(fid)))
                .collect();
            if faces.len() == path.len() {
                // Verify chain connects cleanly with 1 edge on A and 1 edge on B.
                let e_a = faces
                    .iter()
                    .flat_map(|f| f.loops.iter().flat_map(|l| &l.coedges))
                    .filter(|c| index.faces_of_edge(c.edge).contains(&face_a_id))
                    .count();
                let e_b = faces
                    .iter()
                    .flat_map(|f| f.loops.iter().flat_map(|l| &l.coedges))
                    .filter(|c| index.faces_of_edge(c.edge).contains(&face_b_id))
                    .count();
                if e_a == 1 && e_b == 1 {
                    return Some(faces);
                }
            }
        }
        if path.len() >= 3 {
            continue;
        }
        if let Some(nbrs) = adj.get(&last) {
            for &nxt in nbrs {
                if nxt == face_a_id.value()
                    || nxt == face_b_id.value()
                    || path.contains(&nxt)
                    || (a_neighbors.contains(&nxt) && b_neighbors.contains(&nxt))
                {
                    continue;
                }
                let mut next_path = path.clone();
                next_path.push(nxt);
                queue.push_back(next_path);
            }
        }
    }
    None
}

fn build_bridge_topology(
    body: &Body,
    index: &BodyIndex,
    face_a_id: EntityId,
    face_b_id: EntityId,
    faces: Vec<&Face>,
) -> Result<BridgeTopology, KernelError> {
    let mut fc_edges_a = Vec::new();
    let mut fc_edges_b = Vec::new();
    let mut bridge_edges = BTreeSet::new();
    let mut bridge_verts = BTreeSet::new();
    for f in &faces {
        for c in f.loops.iter().flat_map(|l| &l.coedges) {
            bridge_edges.insert(c.edge.value());
            let fs = index.faces_of_edge(c.edge);
            if fs.contains(&face_a_id) && !fc_edges_a.contains(&c.edge) {
                fc_edges_a.push(c.edge);
            }
            if fs.contains(&face_b_id) && !fc_edges_b.contains(&c.edge) {
                fc_edges_b.push(c.edge);
            }
            if let Some(e) = body.edge(c.edge) {
                for v in e.vertices {
                    bridge_verts.insert(v.value());
                }
            }
        }
    }
    if fc_edges_a.len() != 1 || fc_edges_b.len() != 1 {
        return Err(refuse(
            "face-to-face rolling-ball blend requires one bridge edge per support face",
        ));
    }
    let e_ac_id = fc_edges_a[0];
    let e_bc_id = fc_edges_b[0];
    let bridge_face_set: BTreeSet<u64> = faces.iter().map(|f| f.id.value()).collect();

    // End edges of the bridge strip are edges bounding a bridge face and an external side face.
    let mut bridge_end_edges = BTreeSet::new();
    for &eid_u64 in &bridge_edges {
        if eid_u64 == e_ac_id.value() || eid_u64 == e_bc_id.value() {
            continue;
        }
        let fs = index.faces_of_edge(EntityId::new(eid_u64));
        if fs.iter().any(|fid| {
            fid.value() != face_a_id.value()
                && fid.value() != face_b_id.value()
                && !bridge_face_set.contains(&fid.value())
        }) {
            bridge_end_edges.insert(eid_u64);
        }
    }

    let p_a = body
        .edge(e_ac_id)
        .and_then(|e| body.curve(e.curve))
        .map_or(Point3::new(0.0, 0.0, 0.0), |c| c.point_at(0.5));
    let p_b = body
        .edge(e_bc_id)
        .and_then(|e| body.curve(e.curve))
        .map_or(Point3::new(0.0, 0.0, 0.0), |c| c.point_at(0.5));

    Ok(BridgeTopology {
        bridge_faces: faces.into_iter().map(|f| f.id).collect(),
        e_ac_id,
        e_bc_id,
        bridge_edges,
        bridge_verts,
        bridge_end_edges,
        hint_mid: p_a.midpoint(p_b),
    })
}

/// Relimit support `face` along contact `rail`, handling both open/interior splits via `face_split`
/// and closed periodic revolution/cylinder/cone/torus loops that wrap across the periodic UV seam.
#[allow(clippy::too_many_arguments)]
pub(super) fn relimit_support_face(
    body: &Body,
    split_body: &Body,
    ctx: &parting::PartingContext,
    face: &Face,
    surf: &SurfaceDef,
    rail: &CurveDef,
    pc: &cadio_model::PCurve,
    bridge_edge_id: EntityId,
    closed: bool,
    fallback_mid: Point3,
    tol: Tolerance,
) -> Result<(Face, Body), KernelError> {
    let (pu, pv) = surf.period();
    let is_seam = closed
        && (pu.is_some_and(|p| (pc.point_at(1.0).x - pc.point_at(0.0).x).abs() > 0.5 * p)
            || pv.is_some_and(|p| (pc.point_at(1.0).y - pc.point_at(0.0).y).abs() > 0.5 * p));
    let bridge_curve = body.edge(bridge_edge_id).and_then(|e| body.curve(e.curve));
    let bridge_mid = bridge_curve.map_or(fallback_mid, |c| c.point_at(0.5));

    if closed
        && matches!(surf, SurfaceDef::Plane { .. })
        && let CurveDef::Circle {
            centre: rail_c,
            normal: rail_n,
            radius: rail_r,
            ..
        } = *rail
        && let Some(res) = relimit_planar_concentric_circle(
            body,
            face,
            surf,
            rail,
            pc,
            rail_c,
            rail_n,
            rail_r,
            bridge_edge_id,
            tol,
        )
    {
        return res;
    }

    if !is_seam {
        let split = crate::face_split::SplitCurve::new(rail.clone(), pc.clone(), closed);
        if let Ok(res) = ctx.relimit_face(split_body, face.id, &[split], tol)
            && let Some(kept) = pick_relimit_subface(&res, bridge_curve, bridge_mid, tol.linear())
        {
            return Ok((kept, res.sheet));
        }
    }

    if closed && is_seam {
        return relimit_periodic_closed_face(body, face, surf, rail, pc, bridge_edge_id, tol);
    }

    Err(refuse(format!(
        "face-to-face parting relimit failed on Face({})",
        face.id.value()
    )))
}

/// Exact planar concentric-circle relimitation for closed coaxial Plane-Cylinder blends (e.g.,
/// chamfered cylinder top or recessed bore face) where the bridge loop is a single circle.
#[allow(clippy::too_many_arguments)]
fn relimit_planar_concentric_circle(
    body: &Body,
    face: &Face,
    surf: &SurfaceDef,
    rail: &CurveDef,
    pc: &cadio_model::PCurve,
    rail_c: Point3,
    rail_n: Vector3,
    rail_r: f64,
    bridge_edge_id: EntityId,
    tol: Tolerance,
) -> Option<Result<(Face, Body), KernelError>> {
    let target_loop_idx = face
        .loops
        .iter()
        .position(|l| l.coedges.iter().any(|c| c.edge == bridge_edge_id))?;
    if face.loops[target_loop_idx].coedges.len() != 1 {
        return None;
    }
    let old_edge = body.edge(bridge_edge_id)?;
    let CurveDef::Circle {
        centre: old_c,
        normal: old_n,
        radius: old_r,
        ..
    } = *body.curve(old_edge.curve)?
    else {
        return None;
    };
    if old_c.distance(rail_c) > tol.linear() * 64.0
        || old_n.normalized()?.dot(rail_n.normalized()?).abs() < 1.0 - tol.angular().max(1e-5)
    {
        return None;
    }
    let is_outer = !face.loops[target_loop_idx].internal;
    if is_outer && (rail_r <= tol.linear() * 4.0 || rail_r >= old_r + tol.linear() * 64.0) {
        return Some(Err(refuse(format!(
            "rolling-ball planar contact circle radius {rail_r:.4} overflows circular Face({}) (old radius {old_r:.4})",
            face.id.value()
        ))));
    }
    // Verify a shrunk outer circle does not cross any internal hole loop on the same planar face.
    if is_outer {
        for (idx, l) in face.loops.iter().enumerate() {
            if idx == target_loop_idx {
                continue;
            }
            for c in &l.coedges {
                if let Some(e) = body.edge(c.edge)
                    && let Some(cv) = body.curve(e.curve)
                {
                    for k in 0..=8 {
                        let d = cv.point_at(k as f64 / 8.0).distance(rail_c);
                        if d >= rail_r - tol.linear() * 4.0 {
                            return Some(Err(refuse(format!(
                                "rolling-ball contact circle on Face({}) crosses an internal feature boundary",
                                face.id.value()
                            ))));
                        }
                    }
                }
            }
        }
    }

    let old_sense = face.loops[target_loop_idx].coedges[0].sense;
    let old_tan = body.curve(old_edge.curve).map(|c| {
        let t = c.point_at(0.05) - c.point_at(0.0);
        if old_sense == Sense::Forward {
            t
        } else {
            t * -1.0
        }
    });
    let new_tan = rail.point_at(0.05) - rail.point_at(0.0);
    let new_sense = match old_tan {
        Some(ot) if ot.dot(new_tan) < 0.0 => Sense::Reversed,
        _ => Sense::Forward,
    };

    let mut sheet = body.clone();
    sheet.kind = BodyKind::Sheet;
    let mut builder = Builder::starting_at(first_free_id(body));
    let v_id = builder.id();
    sheet.vertices.push(Vertex {
        id: v_id,
        point: rail.point_at(0.0),
        tolerance: tol,
    });
    let e_id = builder.id();
    let cref = CurveRef(sheet.curves.len());
    sheet.curves.push(rail.clone());
    sheet.edges.push(Edge {
        id: e_id,
        curve: cref,
        vertices: [v_id, v_id],
        tolerance: tol,
    });

    let mut kept = face.clone();
    kept.loops[target_loop_idx].coedges = vec![Coedge {
        edge: e_id,
        sense: new_sense,
        pcurve: Some(pc.clone()),
    }];
    let _ = surf;
    kept.domain = None;
    sheet.shells = vec![Shell::new(vec![kept.clone()])];
    Some(Ok((kept, sheet)))
}

/// Trim a periodic surface (`Cylinder`, `Cone`, `Torus`, `Revolution`, `Sphere`) along a closed
/// contact loop that wraps across its periodic seam, replacing the loop (or seamed 4-coedge rim)
/// containing `bridge_edge_id`.
fn relimit_periodic_closed_face(
    body: &Body,
    face: &Face,
    surf: &SurfaceDef,
    rail: &CurveDef,
    pc: &cadio_model::PCurve,
    bridge_edge_id: EntityId,
    tol: Tolerance,
) -> Result<(Face, Body), KernelError> {
    let target_loop_idx = face
        .loops
        .iter()
        .position(|l| l.coedges.iter().any(|c| c.edge == bridge_edge_id))
        .ok_or_else(|| {
            refuse(format!(
                "bridge edge {} not found on periodic Face({})",
                bridge_edge_id.value(),
                face.id.value()
            ))
        })?;
    let target_loop = &face.loops[target_loop_idx];
    let loop_len = target_loop.coedges.len();

    // Support both unseamed single-edge periodic loops (len == 1) and extruded seamed periodic
    // loops (`[seam_fwd, top_circle, seam_rev, bottom_circle]`, len == 4).
    let seamed_info = if loop_len == 4 {
        let bpos = target_loop
            .coedges
            .iter()
            .position(|c| c.edge == bridge_edge_id)
            .ok_or_else(|| refuse("bridge edge missing from periodic loop"))?;
        let prev_pos = (bpos + 3) % 4;
        let next_pos = (bpos + 1) % 4;
        let opp_pos = (bpos + 2) % 4;
        let prev_c = &target_loop.coedges[prev_pos];
        let next_c = &target_loop.coedges[next_pos];
        let opp_c = &target_loop.coedges[opp_pos];
        if prev_c.edge == next_c.edge && prev_c.sense != next_c.sense {
            Some((bpos, prev_pos, next_pos, opp_pos, prev_c.edge, opp_c.edge))
        } else {
            None
        }
    } else {
        None
    };

    if loop_len != 1 && seamed_info.is_none() {
        return Err(refuse(format!(
            "periodic closed relimit on Face({}) requires a single-edge or seamed periodic bridge loop",
            face.id.value()
        )));
    }
    let bridge_coedge = target_loop
        .coedges
        .iter()
        .find(|c| c.edge == bridge_edge_id)
        .ok_or_else(|| refuse("bridge coedge missing"))?;
    let old_sense = bridge_coedge.sense;

    // Verify the new rail lies strictly inside the non-periodic v-interval of `face`.
    let old_v = body
        .edge(bridge_edge_id)
        .and_then(|e| body.curve(e.curve))
        .and_then(|c| surf.closest_point(c.point_at(0.0), None, tol.linear()))
        .map(|p| p.v);
    let new_v = surf
        .closest_point(rail.point_at(0.0), None, tol.linear())
        .map(|p| p.v);
    let other_v = if let Some((_, _, _, _, _, opp_eid)) = seamed_info {
        body.edge(opp_eid)
            .and_then(|e| body.curve(e.curve))
            .and_then(|cv| surf.closest_point(cv.point_at(0.0), None, tol.linear()))
            .map(|p| p.v)
    } else {
        face.loops
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != target_loop_idx)
            .flat_map(|(_, l)| &l.coedges)
            .filter_map(|c| body.edge(c.edge))
            .filter_map(|e| body.curve(e.curve))
            .filter_map(|cv| surf.closest_point(cv.point_at(0.0), None, tol.linear()))
            .map(|p| p.v)
            .next()
    };

    let (u0_dom, u1_dom) = face.domain.map_or((0.0, TAU), |d| (d.u0, d.u1));
    let new_domain = match (old_v, new_v, other_v) {
        (Some(ov), Some(nv), Some(kv)) => {
            let lo = ov.min(kv);
            let hi = ov.max(kv);
            if nv <= lo + tol.linear() * 4.0 || nv >= hi - tol.linear() * 4.0 {
                return Err(refuse(format!(
                    "rolling-ball contact rail overflows periodic Face({}) (v={nv:.4} outside ({lo:.4}, {hi:.4}))",
                    face.id.value()
                )));
            }
            Some(Domain::new(u0_dom, u1_dom, nv.min(kv), nv.max(kv)))
        }
        _ => face.domain,
    };

    // Align rail start point with the surviving seam meridian when `face` carries a seam edge.
    let aligned_rail = if let Some((_, _, _, _, seam_eid, _)) = seamed_info
        && let Some(old_seam) = body.edge(seam_eid)
        && let Some(old_bridge) = body.edge(bridge_edge_id)
        && let CurveDef::Circle {
            centre,
            normal,
            radius,
            span,
            ..
        } = *rail
    {
        let old_bv = old_bridge.vertices[0];
        let surv_v = if old_seam.vertices[0] == old_bv {
            old_seam.vertices[1]
        } else {
            old_seam.vertices[0]
        };
        if let Some(surv_pt) = body.vertex(surv_v).map(|v| v.point)
            && let Some(n) = normal.normalized()
        {
            let (right, up) = CurveDef::basis(n);
            let off = surv_pt - centre;
            let start = off.dot(up).atan2(off.dot(right));
            CurveDef::Circle {
                centre,
                normal: n,
                radius,
                start,
                span,
            }
        } else {
            rail.clone()
        }
    } else {
        rail.clone()
    };

    let mut sheet = body.clone();
    sheet.kind = BodyKind::Sheet;
    let mut builder = Builder::starting_at(first_free_id(body));
    let v_id = builder.id();
    let v_pt = aligned_rail.point_at(0.0);
    sheet.vertices.push(Vertex {
        id: v_id,
        point: v_pt,
        tolerance: tol,
    });
    let e_id = builder.id();
    let cref = CurveRef(sheet.curves.len());
    sheet.curves.push(aligned_rail.clone());
    sheet.edges.push(Edge {
        id: e_id,
        curve: cref,
        vertices: [v_id, v_id],
        tolerance: tol,
    });

    // Align rail coedge sense with original bridge loop tangent direction.
    let old_tan = body
        .edge(bridge_edge_id)
        .and_then(|e| body.curve(e.curve))
        .map(|c| {
            let t = c.point_at(0.05) - c.point_at(0.0);
            if old_sense == Sense::Forward {
                t
            } else {
                t * -1.0
            }
        });
    let new_tan = aligned_rail.point_at(0.05) - aligned_rail.point_at(0.0);
    let new_sense = match old_tan {
        Some(ot) if ot.dot(new_tan) < 0.0 => Sense::Reversed,
        _ => Sense::Forward,
    };

    let mut kept = face.clone();
    if let Some((bpos, prev_pos, next_pos, opp_pos, seam_eid, _)) = seamed_info {
        let old_seam = body.edge(seam_eid).ok_or(KernelError::Degenerate {
            what: "missing periodic seam edge",
        })?;
        let old_bridge = body.edge(bridge_edge_id).ok_or(KernelError::Degenerate {
            what: "missing periodic bridge edge",
        })?;
        let old_bv = old_bridge.vertices[0];
        let (s_v0, s_v1) = if old_seam.vertices[0] == old_bv {
            (v_id, old_seam.vertices[1])
        } else {
            (old_seam.vertices[0], v_id)
        };
        let p0 = sheet
            .vertex(s_v0)
            .map(|v| v.point)
            .ok_or(KernelError::Degenerate {
                what: "missing periodic seam start vertex",
            })?;
        let p1 = sheet
            .vertex(s_v1)
            .map(|v| v.point)
            .ok_or(KernelError::Degenerate {
                what: "missing periodic seam end vertex",
            })?;
        let new_seam_eid = builder.id();
        let seam_cref = CurveRef(sheet.curves.len());
        sheet.curves.push(line_between(p0, p1));
        sheet.edges.push(Edge {
            id: new_seam_eid,
            curve: seam_cref,
            vertices: [s_v0, s_v1],
            tolerance: tol,
        });

        let loop_coedges = &mut kept.loops[target_loop_idx].coedges;
        loop_coedges[bpos] = Coedge {
            edge: e_id,
            sense: new_sense,
            pcurve: None,
        };
        loop_coedges[prev_pos].edge = new_seam_eid;
        loop_coedges[prev_pos].pcurve = None;
        loop_coedges[next_pos].edge = new_seam_eid;
        loop_coedges[next_pos].pcurve = None;
        loop_coedges[opp_pos].pcurve = None;
    } else {
        kept.loops[target_loop_idx].coedges = vec![Coedge {
            edge: e_id,
            sense: new_sense,
            pcurve: Some(pc.clone()),
        }];
    }
    kept.domain = new_domain;
    sheet.shells = vec![Shell::new(vec![kept.clone()])];
    Ok((kept, sheet))
}

/// Measure minimum signed remaining contact-land separation on `face` between the new contact
/// points `contact_pts` and any opposing non-adjacent boundary edges of `face`.
///
/// Positive = remaining land width (mm); zero = tangent contact; negative = contact crossed past
/// an opposing boundary or adjacent rib contact.
pub(super) fn measure_signed_contact_land(
    body: &Body,
    face: &Face,
    surf: &SurfaceDef,
    contact_pts: &[Point3],
    consumed_edges: &BTreeSet<u64>,
    tol: Tolerance,
) -> Option<f64> {
    if contact_pts.is_empty() {
        return None;
    }
    // Planar fast path with exact per-contact inward ray projection from the nearest consumed edge
    // point, supporting both straight/curved strips and closed circular inner/outer loops.
    if let SurfaceDef::Plane { normal, .. } = surf {
        let n_out = match face.sense {
            Sense::Forward => normal.normalized()?,
            Sense::Reversed => normal.normalized()? * -1.0,
        };
        let mut consumed_verts = BTreeSet::new();
        let mut consumed_curves: Vec<&CurveDef> = Vec::new();
        for &eid_u64 in consumed_edges {
            if let Some(e) = body.edge(EntityId::new(eid_u64)) {
                consumed_verts.insert(e.vertices[0].value());
                consumed_verts.insert(e.vertices[1].value());
                if let Some(cv) = body.curve(e.curve) {
                    consumed_curves.push(cv);
                }
            }
        }
        if consumed_curves.is_empty() {
            return None;
        }

        // Collect all opposing boundary segments (edges of `face` not in `consumed_edges` and not
        // sharing a vertex with `consumed_edges`).
        let mut opp_edges: Vec<(Point3, Point3)> = Vec::new();
        for c in face.loops.iter().flat_map(|l| &l.coedges) {
            if consumed_edges.contains(&c.edge.value()) {
                continue;
            }
            let Some(e) = body.edge(c.edge) else {
                continue;
            };
            let touches_consumed = e
                .vertices
                .iter()
                .any(|v| consumed_verts.contains(&v.value()));
            if touches_consumed {
                continue;
            }
            if let Some(cv) = body.curve(e.curve) {
                let segs = if matches!(cv, CurveDef::Line { .. }) {
                    1usize
                } else {
                    16usize
                };
                for k in 0..segs {
                    let a = cv.point_at(k as f64 / segs as f64);
                    let b = cv.point_at((k + 1) as f64 / segs as f64);
                    opp_edges.push((a, b));
                }
            }
        }
        if opp_edges.is_empty() {
            return None;
        }

        let probe_eps = (tol.linear() * 100.0).clamp(1e-5, 1e-3);
        let eps_p = tol.linear() * 16.0;
        let mut min_land = f64::INFINITY;
        for &q in contact_pts {
            let mut best_c: Option<(f64, Point3, Vector3)> = None;
            for &cv in &consumed_curves {
                let cand = closest_point_and_tangent_on_curve(cv, q);
                if best_c.as_ref().is_none_or(|b| cand.0 < b.0) {
                    best_c = Some(cand);
                }
            }
            let Some((_, p_c, t_c)) = best_c else {
                continue;
            };
            let raw_in = q - p_c;
            let proj = raw_in - n_out * raw_in.dot(n_out);
            let u_in = if proj.length() > tol.linear() * 4.0 {
                let Some(dir) = proj.normalized() else {
                    continue;
                };
                if point_inside_face_uv(
                    body,
                    face,
                    surf,
                    p_c + dir * probe_eps,
                    tol.linear() * 4.0,
                    tol,
                ) {
                    dir
                } else if point_inside_face_uv(
                    body,
                    face,
                    surf,
                    p_c + dir * (-probe_eps),
                    tol.linear() * 4.0,
                    tol,
                ) {
                    dir * -1.0
                } else {
                    dir
                }
            } else {
                let Some(dir) = n_out.cross(t_c).normalized() else {
                    continue;
                };
                if point_inside_face_uv(
                    body,
                    face,
                    surf,
                    p_c + dir * probe_eps,
                    tol.linear() * 4.0,
                    tol,
                ) {
                    dir
                } else if point_inside_face_uv(
                    body,
                    face,
                    surf,
                    p_c + dir * (-probe_eps),
                    tol.linear() * 4.0,
                    tol,
                ) {
                    dir * -1.0
                } else {
                    dir
                }
            };
            let Some(perp) = n_out.cross(u_in).normalized() else {
                continue;
            };

            let mut nearest_hit = f64::INFINITY;
            for &(a, b) in &opp_edges {
                let a_rel = a - p_c;
                let b_rel = b - p_c;
                let (au, ap) = (a_rel.dot(u_in), a_rel.dot(perp));
                let (bu, bp) = (b_rel.dot(u_in), b_rel.dot(perp));
                if ap.min(bp) > eps_p || ap.max(bp) < -eps_p {
                    continue;
                }
                let denom = bp - ap;
                let t_hit = if denom.abs() > 1e-12 {
                    let frac = (-ap / denom).clamp(0.0, 1.0);
                    au + (bu - au) * frac
                } else if au.min(bu) > eps_p {
                    au.min(bu)
                } else {
                    au.max(bu)
                };
                if t_hit > eps_p {
                    nearest_hit = nearest_hit.min(t_hit);
                }
            }
            if nearest_hit.is_finite() {
                let t_q = (q - p_c).dot(u_in);
                min_land = min_land.min(nearest_hit - t_q);
            }
        }
        return min_land.is_finite().then_some(min_land);
    }

    // General curved support face: signed distance to nearest opposing non-adjacent boundary curve.
    let mut consumed_verts = BTreeSet::new();
    for &eid_u64 in consumed_edges {
        if let Some(e) = body.edge(EntityId::new(eid_u64)) {
            consumed_verts.insert(e.vertices[0].value());
            consumed_verts.insert(e.vertices[1].value());
        }
    }
    let mut opp_curves = Vec::new();
    for c in face.loops.iter().flat_map(|l| &l.coedges) {
        if consumed_edges.contains(&c.edge.value()) {
            continue;
        }
        let Some(e) = body.edge(c.edge) else {
            continue;
        };
        if e.vertices
            .iter()
            .any(|v| consumed_verts.contains(&v.value()))
        {
            continue;
        }
        if let Some(cv) = body.curve(e.curve) {
            opp_curves.push(cv);
        }
    }
    if opp_curves.is_empty() {
        return None;
    }
    let mut min_dist = f64::INFINITY;
    for &q in contact_pts {
        let inside = point_inside_face_uv(body, face, surf, q, tol.linear() * 32.0, tol);
        let d = opp_curves
            .iter()
            .map(|cv| point_distance_to_curve(cv, q))
            .fold(f64::INFINITY, f64::min);
        let signed = if inside { d } else { -d };
        min_dist = min_dist.min(signed);
    }
    min_dist.is_finite().then_some(min_dist)
}

/// Extract the active UV bounding box of `face` from its loop `PCurve`s, clamped to `surf_dom`.
fn face_pcurve_uv_bounds(face: &Face, surf_dom: ([f64; 2], [f64; 2])) -> ([f64; 2], [f64; 2]) {
    let ([su0, su1], [sv0, sv1]) = surf_dom;
    let mut u_lo = f64::INFINITY;
    let mut u_hi = f64::NEG_INFINITY;
    let mut v_lo = f64::INFINITY;
    let mut v_hi = f64::NEG_INFINITY;
    for pc in face
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .filter_map(|c| c.pcurve.as_ref())
    {
        for k in 0..=8 {
            let uv = pc.point_at(k as f64 / 8.0);
            u_lo = u_lo.min(uv.x);
            u_hi = u_hi.max(uv.x);
            v_lo = v_lo.min(uv.y);
            v_hi = v_hi.max(uv.y);
        }
    }
    if u_lo.is_finite() && u_hi > u_lo + 1e-9 && v_lo.is_finite() && v_hi > v_lo + 1e-9 {
        (
            [u_lo.clamp(su0, su1), u_hi.clamp(su0, su1)],
            [v_lo.clamp(sv0, sv1), v_hi.clamp(sv0, sv1)],
        )
    } else {
        surf_dom
    }
}

/// Measure [`BlendIntentReport`] directly from a completed shared-edge blend result so strict
/// radius, G1 tangency, and signed contact-land separation are independently verified.
#[allow(clippy::too_many_arguments)]
pub(super) fn measure_shared_edge_intent(
    orig_body: &Body,
    result_body: &Body,
    journal: &TopologyJournal,
    face_a_id: EntityId,
    face_b_id: EntityId,
    shared_edges: &[EntityId],
    radius: f64,
    tol: Tolerance,
) -> BlendIntentReport {
    let orig_face_ids: BTreeSet<u64> = orig_body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .map(|f| f.id.value())
        .collect();
    let orig_surface_count = orig_body.surfaces.len();
    let orig_fa_surf = find_face(orig_body, face_a_id).map(|f| f.surface);
    let orig_fb_surf = find_face(orig_body, face_b_id).map(|f| f.surface);

    // Collect trimmed/split support faces from both `TopologyChange::Split` and carrier-surface
    // reuse (e.g. `split_periodic_cyl_face` minting a second half-wall on an original surface).
    let mut split_face_ids: BTreeSet<u64> = BTreeSet::new();
    let mut support_a_ids: BTreeSet<u64> = std::iter::once(face_a_id.value()).collect();
    let mut support_b_ids: BTreeSet<u64> = std::iter::once(face_b_id.value()).collect();
    for change in journal.changes() {
        if let TopologyChange::Split { from, into } = change {
            for id in into {
                split_face_ids.insert(id.value());
                if support_a_ids.contains(&from.value()) {
                    support_a_ids.insert(id.value());
                }
                if support_b_ids.contains(&from.value()) {
                    support_b_ids.insert(id.value());
                }
            }
        }
    }
    for face in result_body.shells.iter().flat_map(|s| &s.faces) {
        if orig_fa_surf == Some(face.surface) && !orig_face_ids.contains(&face.id.value()) {
            support_a_ids.insert(face.id.value());
        }
        if orig_fb_surf == Some(face.surface) && !orig_face_ids.contains(&face.id.value()) {
            support_b_ids.insert(face.id.value());
        }
    }

    let mut r_min = f64::INFINITY;
    let mut r_max = 0.0_f64;
    let mut max_g1_a = 0.0_f64;
    let mut max_g1_b = 0.0_f64;
    let mut samples = 0usize;

    let res_index = result_body.index();

    let mut contact_pts_a = Vec::new();
    let mut contact_pts_b = Vec::new();

    for face in result_body.shells.iter().flat_map(|s| &s.faces) {
        if orig_face_ids.contains(&face.id.value())
            || split_face_ids.contains(&face.id.value())
            || support_a_ids.contains(&face.id.value())
            || support_b_ids.contains(&face.id.value())
            || face.surface.0 < orig_surface_count
        {
            continue;
        }
        let Some(surf) = result_body.surface(face.surface) else {
            continue;
        };
        match surf {
            SurfaceDef::Cylinder { radius: r, .. } => {
                r_min = r_min.min(*r);
                r_max = r_max.max(*r);
                samples += 1;
            }
            SurfaceDef::Torus { minor_radius, .. } => {
                r_min = r_min.min(*minor_radius);
                r_max = r_max.max(*minor_radius);
                samples += 1;
            }
            SurfaceDef::Nurbs(n) => {
                let ([u0, u1], [v0, v1]) = face_pcurve_uv_bounds(face, n.domain());
                for iu in 0..=8 {
                    let u = u0 + (u1 - u0) * (iu as f64 / 8.0);
                    let p0 = surf.eval(u, v0).point;
                    let p1 = surf.eval(u, v1).point;
                    for vf in [0.25, 0.5, 0.75] {
                        let pm = surf.eval(u, v0 + (v1 - v0) * vf).point;
                        if let Some(rc) = circumradius(p0, pm, p1) {
                            r_min = r_min.min(rc);
                            r_max = r_max.max(rc);
                            samples += 1;
                        }
                    }
                }
            }
            _ => {}
        }

        // Measure G1 angle along edges shared with support_a and support_b faces.
        for c in face.loops.iter().flat_map(|l| &l.coedges) {
            let adj = res_index.faces_of_edge(c.edge);
            let adj_a = adj
                .iter()
                .copied()
                .find(|id| support_a_ids.contains(&id.value()))
                .and_then(|id| find_face(result_body, id));
            let adj_b = adj
                .iter()
                .copied()
                .find(|id| support_b_ids.contains(&id.value()))
                .and_then(|id| find_face(result_body, id));
            if adj_a.is_none() && adj_b.is_none() {
                continue;
            }
            let Some(edge) = result_body.edge(c.edge) else {
                continue;
            };
            let Some(cv) = result_body.curve(edge.curve) else {
                continue;
            };
            for k in 0..=4 {
                let pt = cv.point_at(k as f64 / 4.0);
                let Some(pb) = surf.closest_point(pt, face.domain, tol.linear()) else {
                    continue;
                };
                let Some(nb) = outward_normal_at(surf, face.sense, pb.u, pb.v) else {
                    continue;
                };
                if let Some(fa) = adj_a
                    && let Some(sa) = result_body.surface(fa.surface)
                    && let Some(pa) = sa.closest_point(pt, fa.domain, tol.linear())
                    && let Some(na) = outward_normal_at(sa, fa.sense, pa.u, pa.v)
                {
                    contact_pts_a.push(pt);
                    max_g1_a = max_g1_a.max(nb.dot(na).abs().clamp(0.0, 1.0).acos().to_degrees());
                }
                if let Some(fb) = adj_b
                    && let Some(sb) = result_body.surface(fb.surface)
                    && let Some(p_b) = sb.closest_point(pt, fb.domain, tol.linear())
                    && let Some(n_b) = outward_normal_at(sb, fb.sense, p_b.u, p_b.v)
                {
                    contact_pts_b.push(pt);
                    max_g1_b = max_g1_b.max(nb.dot(n_b).abs().clamp(0.0, 1.0).acos().to_degrees());
                }
            }
        }
    }

    if !r_min.is_finite() {
        r_min = radius;
        r_max = radius;
    }
    let dev = (r_min - radius).abs().max((r_max - radius).abs());
    let strict_tol = (radius * 2e-3).max(tol.linear() * 128.0);
    let shared_set: BTreeSet<u64> = shared_edges.iter().map(|e| e.value()).collect();
    let land_a = find_face(orig_body, face_a_id).and_then(|fa| {
        let sa = orig_body.surface(fa.surface)?;
        measure_signed_contact_land(orig_body, fa, sa, &contact_pts_a, &shared_set, tol)
    });
    let land_b = find_face(orig_body, face_b_id).and_then(|fb| {
        let sb = orig_body.surface(fb.surface)?;
        measure_signed_contact_land(orig_body, fb, sb, &contact_pts_b, &shared_set, tol)
    });
    let signed_sep = match (land_a, land_b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    let contacts_ordered = signed_sep.is_none_or(|d| d >= -tol.linear() * 16.0);

    BlendIntentReport {
        requested_radius: radius,
        measured_radius_min: r_min,
        measured_radius_max: r_max,
        radius_deviation_max: dev,
        max_g1_angle_deg_a: max_g1_a,
        max_g1_angle_deg_b: max_g1_b,
        signed_contact_separation_mm: signed_sep,
        contacts_ordered,
        strict_radius_met: dev <= strict_tol,
        consumed_bridge_faces: Vec::new(),
        sample_count: samples,
    }
}
