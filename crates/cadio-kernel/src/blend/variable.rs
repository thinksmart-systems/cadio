use super::*;

// ---------------------------------------------------------------------------------------------
// Multi-ribbon variable-radius & chordal-width blending (chains, disjoint selections, corners)
// ---------------------------------------------------------------------------------------------

/// Validate `edges` are non-empty, present in `body`, and deduplicated in original order.
pub(super) fn validate_unique_edges(
    body: &Body,
    edges: &[EntityId],
) -> Result<Vec<EntityId>, KernelError> {
    if edges.is_empty() {
        return Err(KernelError::Degenerate {
            what: "a blend names no edge",
        });
    }
    let mut unique = Vec::with_capacity(edges.len());
    for &eid in edges {
        if body.edge(eid).is_none() {
            return Err(KernelError::Degenerate {
                what: "the blend names an edge this body does not have",
            });
        }
        if !unique.contains(&eid) {
            unique.push(eid);
        }
    }
    Ok(unique)
}

/// Append all changes of `src` onto `dst`.
fn compose_blend_journal(dst: &mut TopologyJournal, src: &TopologyJournal) {
    for change in src.changes() {
        match change {
            TopologyChange::Created { id } => dst.created(*id),
            TopologyChange::Split { from, into } => dst.split(*from, into.clone()),
            TopologyChange::Merged { from, into } => dst.merged(from.clone(), *into),
            TopologyChange::Deleted { id } => dst.deleted(*id),
        }
    }
}

/// Evaluate a constant chordal-width equivalent fillet radius if `edge_id` has uniform
/// dihedral angle between two analytic faces (`Plane-Plane` straight line or `Plane-Cylinder` rim).
pub(super) fn constant_chordal_radius_for_edge(
    body: &Body,
    index: &BodyIndex,
    edge_id: EntityId,
    chord_width: f64,
    tolerance: Tolerance,
) -> Option<f64> {
    use crate::surface_eval::SurfaceEval;
    let edge = body.edge(edge_id)?;
    let curve = body.curve(edge.curve)?;
    let faces = index.faces_of_edge(edge_id);
    if faces.len() != 2 || faces[0] == faces[1] {
        return None;
    }
    let fa = find_face(body, faces[0])?;
    let fb = find_face(body, faces[1])?;
    let sa = body.surface(fa.surface)?;
    let sb = body.surface(fb.surface)?;
    let compatible = match curve {
        CurveDef::Line { .. } => {
            matches!(sa, SurfaceDef::Plane { .. }) && matches!(sb, SurfaceDef::Plane { .. })
        }
        CurveDef::Circle { normal, .. } => {
            let perp = |s_p: &SurfaceDef, s_c: &SurfaceDef| -> bool {
                if let (SurfaceDef::Plane { normal: np, .. }, SurfaceDef::Cylinder { axis, .. }) =
                    (s_p, s_c)
                    && let (Some(nu), Some(au), Some(cn)) =
                        (np.normalized(), axis.normalized(), normal.normalized())
                {
                    return nu.cross(au).length() <= 1e-6 && nu.cross(cn).length() <= 1e-6;
                }
                false
            };
            perp(sa, sb) || perp(sb, sa)
        }
        _ => false,
    };
    if !compatible {
        return None;
    }
    let sample_r = |t: f64| -> Option<f64> {
        let p = curve.point_at(t);
        let pa = sa.closest_point(p, fa.domain, tolerance.linear())?;
        let pb = sb.closest_point(p, fb.domain, tolerance.linear())?;
        let na = outward_normal_at(sa, fa.sense, pa.u, pa.v)?;
        let nb = outward_normal_at(sb, fb.sense, pb.u, pb.v)?;
        let sin_half = (0.5 * (1.0 - na.dot(nb))).max(1e-6).sqrt();
        Some(chord_width / (2.0 * sin_half))
    };
    let r0 = sample_r(0.1)?;
    let r_mid = sample_r(0.5)?;
    let r1 = sample_r(0.9)?;
    let tol = tolerance.linear() * 32.0;
    if (r0 - r_mid).abs() <= tol && (r1 - r_mid).abs() <= tol {
        Some(r_mid)
    } else {
        None
    }
}

/// If all selected edges evaluate to one uniform constant radius within `tolerance`, return `Some(r)`.
fn uniform_constant_radius(
    body: &Body,
    edges: &[EntityId],
    law: &RadiusLaw,
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Option<f64> {
    if let Some(w) = chord_width {
        let index = body.index();
        let mut first_r: Option<f64> = None;
        for &eid in edges {
            let r = constant_chordal_radius_for_edge(body, &index, eid, w, tolerance)?;
            if let Some(r0) = first_r {
                if (r - r0).abs() > tolerance.linear() * 32.0 {
                    return None;
                }
            } else {
                first_r = Some(r);
            }
        }
        return first_r;
    }
    if let RadiusLaw::Constant(r) = *law {
        return Some(r);
    }
    None
}

/// Partition `edges` into vertex-connected components, preserving deterministic input order.
pub(super) fn edge_connected_components(body: &Body, edges: &[EntityId]) -> Vec<Vec<EntityId>> {
    let n = edges.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut by_vertex: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (idx, &eid) in edges.iter().enumerate() {
        if let Some(edge) = body.edge(eid) {
            for v in edge.vertices {
                by_vertex.entry(v.value()).or_default().push(idx);
            }
        }
    }
    for group in by_vertex.into_values() {
        for &a in &group {
            for &b in &group {
                if a != b && !adj[a].contains(&b) {
                    adj[a].push(b);
                }
            }
        }
    }
    let mut visited = vec![false; n];
    let mut components = Vec::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut queue = vec![start];
        let mut head = 0usize;
        let mut comp_indices = Vec::new();
        while head < queue.len() {
            let cur = queue[head];
            head += 1;
            comp_indices.push(cur);
            for &nxt in &adj[cur] {
                if !visited[nxt] {
                    visited[nxt] = true;
                    queue.push(nxt);
                }
            }
        }
        comp_indices.sort_unstable();
        components.push(comp_indices.into_iter().map(|i| edges[i]).collect());
    }
    components
}

#[derive(Clone, Copy)]
pub(super) struct EdgeGeomKey {
    p0: Point3,
    pm: Point3,
    p1: Point3,
    closed: bool,
    circle: Option<(Point3, Vector3, f64)>,
}

pub(super) fn edge_geom_key(body: &Body, eid: EntityId) -> Option<EdgeGeomKey> {
    let e = body.edge(eid)?;
    let c = body.curve(e.curve)?;
    let p0 = body
        .vertex(e.vertices[0])
        .map_or_else(|| c.point_at(0.0), |v| v.point);
    let p1 = body
        .vertex(e.vertices[1])
        .map_or_else(|| c.point_at(1.0), |v| v.point);
    let pm = c.point_at(0.5);
    let circle = match c {
        CurveDef::Circle {
            centre,
            normal,
            radius,
            ..
        } => normal.normalized().map(|n| (*centre, n, *radius)),
        _ => None,
    };
    Some(EdgeGeomKey {
        p0,
        pm,
        p1,
        closed: e.vertices[0] == e.vertices[1],
        circle,
    })
}

fn point_on_segment(p: Point3, a: Point3, b: Point3, slack: f64) -> bool {
    let ab = b - a;
    let len2 = ab.dot(ab);
    if len2 <= slack * slack {
        return p.distance(a) <= slack;
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    let proj = a + ab * t;
    p.distance(proj) <= slack
}

pub(super) fn score_edge_match(
    body: &Body,
    cand: EntityId,
    key: EdgeGeomKey,
    slack: f64,
) -> Option<f64> {
    let ck = edge_geom_key(body, cand)?;
    if ck.closed != key.closed {
        return None;
    }
    if key.closed {
        let d = ck.pm.distance(key.pm) + ck.p0.distance(key.p0);
        if d <= slack * 4.0 { Some(d) } else { None }
    } else {
        let direct = ck.p0.distance(key.p0) + ck.p1.distance(key.p1) + ck.pm.distance(key.pm);
        let reversed = ck.p0.distance(key.p1) + ck.p1.distance(key.p0) + ck.pm.distance(key.pm);
        let best_end = direct.min(reversed);
        if best_end <= slack {
            return Some(best_end);
        }
        if point_on_segment(ck.p0, key.p0, key.p1, slack)
            && point_on_segment(ck.p1, key.p0, key.p1, slack)
            && point_on_segment(ck.pm, key.p0, key.p1, slack)
        {
            return Some(ck.pm.distance(key.pm));
        }
        None
    }
}

fn is_circle_subarc(body: &Body, cand: EntityId, key: EdgeGeomKey, slack: f64) -> bool {
    let Some((c_orig, n_orig, r_orig)) = key.circle else {
        return false;
    };
    let Some(ck) = edge_geom_key(body, cand) else {
        return false;
    };
    if ck.closed {
        return false;
    }
    if let Some((c_cand, n_cand, r_cand)) = ck.circle {
        return c_cand.distance(c_orig) <= slack
            && (r_cand - r_orig).abs() <= slack
            && n_cand.cross(n_orig).length() <= 1e-3;
    }
    [ck.p0, ck.pm, ck.p1].iter().all(|p| {
        let d = *p - c_orig;
        (d.length() - r_orig).abs() <= slack && d.dot(n_orig).abs() <= slack
    })
}

pub(super) fn relocate_edges(
    tracker: &crate::cell_tracker::CellTracker,
    body: &Body,
    orig_id: EntityId,
    key: EdgeGeomKey,
    tolerance: Tolerance,
) -> Vec<EntityId> {
    let slack = (tolerance.linear() * 128.0).max(1e-5);
    if key.closed {
        let tracked_arcs: Vec<EntityId> = tracker
            .equivalent_cells(orig_id)
            .into_iter()
            .filter(|&cid| body.edge(cid).is_some() && is_circle_subarc(body, cid, key, slack))
            .collect();
        if tracked_arcs.len() >= 2 {
            return tracked_arcs;
        }
    }
    let tracked: Vec<(f64, EntityId)> = tracker
        .equivalent_cells(orig_id)
        .into_iter()
        .filter_map(|cid| score_edge_match(body, cid, key, slack).map(|s| (s, cid)))
        .collect();
    if let Some((_, best)) = tracked.iter().min_by(|a, b| a.0.total_cmp(&b.0)) {
        return vec![*best];
    }
    if let Some((_, best)) = body
        .edges
        .iter()
        .filter_map(|e| score_edge_match(body, e.id, key, slack).map(|s| (s, e.id)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
    {
        return vec![best];
    }
    if key.closed {
        let arcs: Vec<EntityId> = body
            .edges
            .iter()
            .filter(|e| is_circle_subarc(body, e.id, key, slack))
            .map(|e| e.id)
            .collect();
        if arcs.len() >= 2 {
            return arcs;
        }
    }
    Vec::new()
}

/// Multi-edge variable-radius and chordal-width fillet dispatcher.
pub(super) fn multi_ribbon_blend(
    body: &Body,
    edges: &[EntityId],
    law: &RadiusLaw,
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    multi_ribbon_blend_with_continuity(
        body,
        edges,
        law,
        chord_width,
        BlendContinuity::G1Circular,
        tolerance,
    )
}

pub(super) fn multi_ribbon_blend_with_continuity(
    body: &Body,
    edges: &[EntityId],
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if continuity == BlendContinuity::G1Circular
        && let Some(const_r) = uniform_constant_radius(body, edges, law, chord_width, tolerance)
    {
        let index = body.index();
        let all_analytic = edges.iter().all(|&id| {
            let faces = index.faces_of_edge(id);
            let is_line = body
                .edge(id)
                .and_then(|e| body.curve(e.curve))
                .is_some_and(|c| matches!(c, CurveDef::Line { .. }));
            let is_circ = body
                .edge(id)
                .and_then(|e| body.curve(e.curve))
                .is_some_and(|c| matches!(c, CurveDef::Circle { .. } | CurveDef::Ellipse { .. }));
            faces.len() == 2 && {
                let s0 = find_face(body, faces[0]).and_then(|f| body.surface(f.surface));
                let s1 = find_face(body, faces[1]).and_then(|f| body.surface(f.surface));
                (is_line
                    && matches!(
                        (s0, s1),
                        (
                            Some(SurfaceDef::Plane { .. }),
                            Some(SurfaceDef::Plane { .. })
                        )
                    ))
                    || (is_circ
                        && matches!(
                            (s0, s1),
                            (
                                Some(SurfaceDef::Plane { .. }),
                                Some(SurfaceDef::Cylinder { .. } | SurfaceDef::Sphere { .. })
                            ) | (
                                Some(SurfaceDef::Cylinder { .. } | SurfaceDef::Sphere { .. }),
                                Some(SurfaceDef::Plane { .. })
                            )
                        ))
            }
        });
        if all_analytic && let Ok(res) = blend(body, edges, Shape::Fillet(const_r), tolerance) {
            return Ok(res);
        }
    }

    multi_ribbon_components_with_continuity(body, edges, law, chord_width, continuity, tolerance)
}

pub(super) fn multi_ribbon_components_with_continuity(
    body: &Body,
    edges: &[EntityId],
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let components = edge_connected_components(body, edges);
    let mut comp_keys: Vec<Vec<(EntityId, EdgeGeomKey)>> = Vec::with_capacity(components.len());
    for comp in &components {
        let mut keys = Vec::with_capacity(comp.len());
        for &eid in comp {
            let key = edge_geom_key(body, eid).ok_or(KernelError::Degenerate {
                what: "the blend names an edge this body does not have",
            })?;
            keys.push((eid, key));
        }
        comp_keys.push(keys);
    }

    let mut current = body.clone();
    let mut tracker = crate::cell_tracker::CellTracker::new();
    let mut total_journal = TopologyJournal::default();

    for group in &comp_keys {
        let mut target_edges = Vec::with_capacity(group.len());
        for &(orig_eid, geom_key) in group {
            let live_ids = relocate_edges(&tracker, &current, orig_eid, geom_key, tolerance);
            if live_ids.is_empty() {
                return Err(refuse(format!(
                    "previously blended geometry absorbed or consumed Edge({})",
                    orig_eid.value()
                )));
            }
            for lid in live_ids {
                if !target_edges.contains(&lid) {
                    target_edges.push(lid);
                }
            }
        }
        let step = if target_edges.len() == 1 {
            blend_single_variable_edge_with_continuity(
                &current,
                target_edges[0],
                law,
                chord_width,
                continuity,
                tolerance,
            )?
        } else {
            blend_connected_variable_component_with_continuity(
                &current,
                &target_edges,
                law,
                chord_width,
                continuity,
                tolerance,
            )?
        };
        tracker.push_journal_with_bodies(&step.journal, &current, &step.body);
        compose_blend_journal(&mut total_journal, &step.journal);
        current = step.body;
    }

    Ok(BlendResult {
        body: current,
        journal: total_journal,
    })
}

fn blend_single_variable_edge_with_continuity(
    body: &Body,
    edge_id: EntityId,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    match rolling_ball_nurbs_blend_law_with_continuity(
        body,
        edge_id,
        law,
        chord_width,
        continuity,
        tolerance,
    ) {
        Ok(res) => Ok(res),
        Err(err) => {
            if continuity == BlendContinuity::G1Circular
                && chord_width.is_none()
                && let RadiusLaw::Linear { start, end } = *law
                && let Some(edge) = body.edge(edge_id)
                && matches!(body.curve(edge.curve), Some(CurveDef::Line { .. }))
            {
                let res = crate::fillet_variable::fillet_edge_variable(
                    body, edge_id, start, end, tolerance,
                )?;
                return Ok(BlendResult {
                    body: res.body,
                    journal: res.journal,
                });
            }
            Err(err)
        }
    }
}

#[derive(Clone)]
pub(super) struct SegmentedLaw<'a> {
    pub(super) base: &'a RadiusLaw,
    pub(super) s0: f64,
    pub(super) s1: f64,
    pub(super) forward: bool,
}

impl<'a> SegmentedLaw<'a> {
    pub(super) fn to_radius_law(&self) -> RadiusLaw {
        let mut samples = Vec::with_capacity(17);
        for i in 0..=16 {
            let t = i as f64 / 16.0;
            let u = if self.forward { t } else { 1.0 - t };
            let s = self.s0 + (self.s1 - self.s0) * u;
            samples.push((t, self.base.eval(s)));
        }
        RadiusLaw::Table(samples)
    }
}

pub(super) fn edge_length(body: &Body, edge_id: EntityId) -> f64 {
    let Some(e) = body.edge(edge_id) else {
        return 0.0;
    };
    let Some(c) = body.curve(e.curve) else {
        return 0.0;
    };
    let mut len = 0.0;
    let mut prev = c.point_at(0.0);
    for i in 1..=16 {
        let pt = c.point_at(i as f64 / 16.0);
        len += prev.distance(pt);
        prev = pt;
    }
    len.max(1e-6)
}

pub(super) fn edge_tangent_at(body: &Body, edge_id: EntityId, at_start: bool) -> Option<Vector3> {
    let e = body.edge(edge_id)?;
    if e.vertices[0] != e.vertices[1] {
        let v = if at_start {
            e.vertices[0]
        } else {
            e.vertices[1]
        };
        let t = tangent_away(body, edge_id, v)?;
        return Some(if at_start { t } else { t * -1.0 });
    }
    let c = body.curve(e.curve)?;
    if at_start {
        (c.point_at(1e-3) - c.point_at(0.0)).normalized()
    } else {
        (c.point_at(1.0) - c.point_at(1.0 - 1e-3)).normalized()
    }
}
