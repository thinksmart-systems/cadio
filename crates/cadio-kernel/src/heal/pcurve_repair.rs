//! Structured pre/post healing diagnostics (`HealDefectCounts`) and smooth analytic/NURBS
//! PCurve reconstruction for Check -> Clean -> Check industrial healing (`K6`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cadio_model::{
    Body, BodyKind, CurveDef, Domain, EdgeId, NurbsCurve2, PCurve, Point2, Point3, Sense,
    SurfaceDef, SurfaceRef, Vector3,
};

use crate::pcurve;
use crate::surface_eval::SurfaceEval;
use crate::tessellate::{mesh_volume, tessellate};

use super::{HealOptions, SAMPLES, arc_length, edge_uses, topologically_closed, unwrap_near};

/// Structured counts of B-Rep defects measured before and after `heal_body`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct HealDefectCounts {
    /// Boundary edges used fewer than twice (unsewn open edges).
    pub open_edges: usize,
    /// Faces classified as thin slivers under `HealOptions`.
    pub sliver_faces: usize,
    /// Faces whose orientation disagrees with neighbours or whose closed shell has negative volume.
    pub inverted_faces: usize,
    /// Coedges missing a 2D `PCurve`.
    pub missing_pcurves: usize,
    /// Coedges whose stated `PCurve` diverges from the 3D edge curve beyond edge tolerance.
    pub divergent_pcurves: usize,
    /// Edges shorter than `min_edge_length` or referencing a missing curve.
    pub degenerate_edges: usize,
}

impl HealDefectCounts {
    /// Sum of all six defect categories.
    pub fn total(&self) -> usize {
        self.open_edges
            + self.sliver_faces
            + self.inverted_faces
            + self.missing_pcurves
            + self.divergent_pcurves
            + self.degenerate_edges
    }
}

/// Inspect `body` without mutating it and return a deterministic defect inventory under `options`.
pub fn diagnose_defects(body: &Body, options: HealOptions) -> HealDefectCounts {
    if body.kind == BodyKind::Wire {
        let degenerate_edges = count_degenerate_edges(body, options);
        return HealDefectCounts {
            degenerate_edges,
            ..HealDefectCounts::default()
        };
    }

    let uses = edge_uses(body);
    let open_edges = body
        .edges
        .iter()
        .filter(|edge| {
            let (f, r) = uses.get(&edge.edge_id()).copied().unwrap_or((0, 0));
            f + r <= 1
        })
        .count();

    let degenerate_edges = count_degenerate_edges(body, options);
    let sliver_faces = count_sliver_faces(body, options);
    let inverted_faces = count_inverted_faces(body);
    let (missing_pcurves, divergent_pcurves) = count_pcurve_defects(body);

    HealDefectCounts {
        open_edges,
        sliver_faces,
        inverted_faces,
        missing_pcurves,
        divergent_pcurves,
        degenerate_edges,
    }
}

fn count_degenerate_edges(body: &Body, options: HealOptions) -> usize {
    body.edges
        .iter()
        .filter(|edge| {
            let Some(curve) = body.curve(edge.curve) else {
                return true;
            };
            let arc = arc_length(curve);
            if !arc.is_finite() || arc < options.min_edge_length {
                return true;
            }
            if edge.vertices[0] != edge.vertices[1]
                && let (Some(v0), Some(v1)) =
                    (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
            {
                let sep = v0.point.distance(v1.point);
                if sep < options.min_edge_length && arc < options.min_edge_length {
                    return true;
                }
            }
            false
        })
        .count()
}

fn count_sliver_faces(body: &Body, options: HealOptions) -> usize {
    let body_extent = body.extent().max(1e-6);
    let mut slivers = 0usize;
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if face.loops.len() != 1 {
            continue;
        }
        let coedges = &face.loops[0].coedges;
        if !(2..=4).contains(&coedges.len()) {
            continue;
        }
        let mut pts = Vec::with_capacity(coedges.len() * SAMPLES);
        let mut ok = true;
        for coedge in coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                ok = false;
                break;
            };
            let Some(curve) = body.curve(edge.curve) else {
                ok = false;
                break;
            };
            for step in 0..SAMPLES {
                let u = step as f64 / SAMPLES as f64;
                let t = match coedge.sense {
                    Sense::Forward => u,
                    Sense::Reversed => 1.0 - u,
                };
                pts.push(curve.point_at(t));
            }
        }
        if !ok || pts.len() < 3 {
            continue;
        }
        let Some((length, max_width, area)) = face_sliver_metrics(&pts) else {
            continue;
        };
        let aspect_ratio = length / max_width.max(1e-15);
        let tiny_area = area < (body_extent * body_extent * 0.02).max(1e-6);
        if max_width < options.min_edge_length * 10.0
            || (aspect_ratio > options.sliver_aspect_ratio && tiny_area)
        {
            slivers += 1;
        }
    }
    slivers
}

fn face_sliver_metrics(pts: &[Point3]) -> Option<(f64, f64, f64)> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut cz = 0.0;
    for p in pts {
        cx += p.x;
        cy += p.y;
        cz += p.z;
    }
    let inv = 1.0 / n as f64;
    let c = Point3::new(cx * inv, cy * inv, cz * inv);

    let mut farthest = c;
    let mut max_d2 = 0.0;
    for &p in pts {
        let d2 = (p - c).dot(p - c);
        if d2 > max_d2 {
            max_d2 = d2;
            farthest = p;
        }
    }
    let axis = (farthest - c).normalized()?;

    let mut min_t = f64::INFINITY;
    let mut max_t = f64::NEG_INFINITY;
    let mut max_perp = 0.0_f64;
    for &p in pts {
        let rel = p - c;
        let t = rel.dot(axis);
        min_t = min_t.min(t);
        max_t = max_t.max(t);
        let perp = (rel - axis * t).length();
        max_perp = max_perp.max(perp);
    }
    let length = (max_t - min_t).max(0.0);
    let width = max_perp * 2.0;

    let mut area_vec = Vector3::ZERO;
    for i in 0..n {
        let a = pts[i] - c;
        let b = pts[(i + 1) % n] - c;
        area_vec = area_vec + a.cross(b);
    }
    let area = 0.5 * area_vec.length();
    Some((length, width, area))
}

fn count_inverted_faces(body: &Body) -> usize {
    let mut places: Vec<(usize, usize)> = Vec::new();
    for (s_idx, shell) in body.shells.iter().enumerate() {
        for (f_idx, _) in shell.faces.iter().enumerate() {
            places.push((s_idx, f_idx));
        }
    }
    let count = places.len();
    if count == 0 {
        return 0;
    }
    let mut uses_map: BTreeMap<EdgeId, Vec<(usize, Sense)>> = BTreeMap::new();
    let mut face_edges: Vec<Vec<(EdgeId, Sense)>> = vec![Vec::new(); count];
    for (idx, &(s_idx, f_idx)) in places.iter().enumerate() {
        for coedge in body.shells[s_idx].faces[f_idx]
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
        {
            uses_map
                .entry(coedge.edge_id())
                .or_default()
                .push((idx, coedge.sense));
            face_edges[idx].push((coedge.edge_id(), coedge.sense));
        }
    }

    let mut flipped = vec![false; count];
    let mut seen = vec![false; count];
    let mut local_disagreements = 0usize;
    for start in 0..count {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut comp = vec![start];
        let mut queue = VecDeque::from([start]);
        while let Some(cur) = queue.pop_front() {
            for &(eid, sense) in &face_edges[cur] {
                let Some(uses) = uses_map.get(&eid) else {
                    continue;
                };
                if uses.len() != 2 {
                    continue;
                }
                let other = if uses[0].0 == cur {
                    uses[1]
                } else if uses[1].0 == cur {
                    uses[0]
                } else {
                    continue;
                };
                if other.0 == cur {
                    continue;
                }
                let wanted = flipped[cur] ^ (sense == other.1);
                if !seen[other.0] {
                    seen[other.0] = true;
                    flipped[other.0] = wanted;
                    comp.push(other.0);
                    queue.push_back(other.0);
                }
            }
        }
        let n_flipped = comp.iter().filter(|&&i| flipped[i]).count();
        local_disagreements += n_flipped.min(comp.len() - n_flipped);
    }

    let sense_mismatches = count_shell_sense_mismatches(body);

    if local_disagreements == 0
        && sense_mismatches == 0
        && matches!(body.kind, BodyKind::Solid | BodyKind::Sheet)
        && topologically_closed(body)
        && let Ok(triangles) = tessellate(body, body.tolerance)
    {
        let floor = body.extent().powi(3) * 1e-12;
        if mesh_volume(&triangles) < -floor {
            return count;
        }
    }
    local_disagreements.max(sense_mismatches)
}

/// True when every edge used in `shell` has exactly two coedge uses (no open boundary rims).
pub(super) fn is_closed_shell(shell: &cadio_model::Shell) -> bool {
    let mut uses: BTreeMap<EdgeId, (usize, usize)> = BTreeMap::new();
    for face in &shell.faces {
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                let entry = uses.entry(coedge.edge_id()).or_default();
                match coedge.sense {
                    Sense::Forward => entry.0 += 1,
                    Sense::Reversed => entry.1 += 1,
                }
            }
        }
    }
    !uses.is_empty() && uses.values().all(|&(f, r)| f + r == 2)
}

/// Compute a closed shell's signed loop-winding parity (`+1.0` if loops wind CCW around true outward
/// normals, `-1.0` if CW as in `extrude`), using the translation-invariant divergence flux
/// `sum_f (centroid_f - mean_c) . loop_area_vec_f` (independent of `face.sense`).
///
/// Returns `None` for void shells, shells with fewer than three faces, or open shells/sheets
/// (which have no volume-defined outward direction).
pub(super) fn shell_loop_winding_sign(body: &Body, shell: &cadio_model::Shell) -> Option<f64> {
    if matches!(shell.boundary, Some(cadio_model::SolidBoundary::Void(_)))
        || shell.faces.len() < 3
        || !is_closed_shell(shell)
    {
        return None;
    }
    let mut terms: Vec<(Point3, Vector3)> = Vec::with_capacity(shell.faces.len());
    let mut sx = 0.0;
    let mut sy = 0.0;
    let mut sz = 0.0;
    for face in &shell.faces {
        if let Some((centroid, area2)) = face_outer_loop_area(body, face) {
            sx += centroid.x;
            sy += centroid.y;
            sz += centroid.z;
            terms.push((centroid, area2));
        }
    }
    if terms.len() < 2 {
        return None;
    }
    let inv = 1.0 / terms.len() as f64;
    let mean = Point3::new(sx * inv, sy * inv, sz * inv);
    let mut flux = 0.0;
    for (c, area2) in terms {
        flux += (c - mean).dot(area2);
    }
    let floor = body.extent().max(1e-3).powi(3) * 1e-9;
    (flux.abs() > floor).then(|| flux.signum())
}

fn face_outer_loop_area(body: &Body, face: &cadio_model::Face) -> Option<(Point3, Vector3)> {
    let outer = face
        .loops
        .iter()
        .find(|l| !l.internal)
        .or_else(|| face.loops.first())?;
    let mut pts = Vec::new();
    for coedge in &outer.coedges {
        let edge = body.edge(coedge.edge)?;
        let curve = body.curve(edge.curve)?;
        let forward = coedge.sense == body.edge_curve_sense(edge);
        let n = if matches!(curve, CurveDef::Line { .. }) {
            2
        } else {
            SAMPLES
        };
        for step in 0..n {
            let u = step as f64 / n as f64;
            let t = if forward { u } else { 1.0 - u };
            pts.push(curve.point_at(t));
        }
    }
    if pts.len() < 3 {
        return None;
    }
    let origin = pts[0];
    let mut area2 = Vector3::ZERO;
    for i in 1..(pts.len() - 1) {
        area2 = area2 + (pts[i] - origin).cross(pts[i + 1] - origin);
    }
    let inv = 1.0 / pts.len() as f64;
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut cz = 0.0;
    for p in &pts {
        cx += p.x;
        cy += p.y;
        cz += p.z;
    }
    let centroid = Point3::new(cx * inv, cy * inv, cz * inv);
    let tol = body.tolerance.linear().max(1e-6);
    (area2.length() > tol * tol * 16.0).then_some((centroid, area2))
}

/// Signed parity (`+1.0` CCW, `-1.0` CW) of an analytic face's boundary loop(s) relative to its
/// stored `face.sense` outward normal.
pub(super) fn face_sense_loop_parity(body: &Body, face: &cadio_model::Face) -> Option<f64> {
    let surface = body.surface(face.surface)?;
    match surface {
        SurfaceDef::Plane { normal, .. } => {
            let unit_n = normal.normalized()?;
            let outward = match face.sense {
                Sense::Forward => unit_n,
                Sense::Reversed => unit_n * -1.0,
            };
            let (_, area2) = face_outer_loop_area(body, face)?;
            let mag = area2.length();
            let dot = area2.dot(outward);
            (dot.abs() > 1e-6 * mag).then(|| dot.signum())
        }
        SurfaceDef::Cylinder { origin, axis, .. } => {
            let axis_u = axis.normalized()?;
            let mut z_min = f64::INFINITY;
            let mut z_max = f64::NEG_INFINITY;
            let mut rim_samples: Vec<(f64, f64)> = Vec::new();
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let Some(edge) = body.edge(coedge.edge) else {
                        continue;
                    };
                    let Some(curve) = body.curve(edge.curve) else {
                        continue;
                    };
                    let forward = coedge.sense == body.edge_curve_sense(edge);
                    for step in 0..4 {
                        let t = (step as f64 + 0.5) / 4.0;
                        let p0 = curve.point_at((t - 0.02).clamp(0.0, 1.0));
                        let p1 = curve.point_at((t + 0.02).clamp(0.0, 1.0));
                        let mut tang = p1 - p0;
                        if !forward {
                            tang = tang * -1.0;
                        }
                        let Some(tang_u) = tang.normalized() else {
                            continue;
                        };
                        let pm = curve.point_at(t);
                        let rel = pm - *origin;
                        let z = rel.dot(axis_u);
                        z_min = z_min.min(z);
                        z_max = z_max.max(z);
                        if tang_u.dot(axis_u).abs() > 0.25 {
                            continue;
                        }
                        let radial = rel - axis_u * z;
                        let Some(rad_u) = radial.normalized() else {
                            continue;
                        };
                        let ccw_dir = axis_u.cross(rad_u);
                        rim_samples.push((z, tang_u.dot(ccw_dir)));
                    }
                }
            }
            if !z_min.is_finite() || z_max - z_min <= 1e-6 || rim_samples.is_empty() {
                return None;
            }
            let z_mid = 0.5 * (z_min + z_max);
            let sense_sign = match face.sense {
                Sense::Forward => 1.0,
                Sense::Reversed => -1.0,
            };
            let mut score = 0.0;
            let mut weight = 0.0;
            for (z, azim) in rim_samples {
                let dz = z - z_mid;
                if dz.abs() > 0.1 * (z_max - z_min) {
                    score += (-dz) * azim * sense_sign;
                    weight += dz.abs();
                }
            }
            (weight > 0.0 && score.abs() > 0.25 * weight).then(|| score.signum())
        }
        _ => None,
    }
}

fn count_shell_sense_mismatches(body: &Body) -> usize {
    let mut mismatches = 0usize;
    for shell in &body.shells {
        let Some(s_loop) = shell_loop_winding_sign(body, shell) else {
            continue;
        };
        for face in &shell.faces {
            if let Some(parity) = face_sense_loop_parity(body, face)
                && parity * s_loop < 0.0
            {
                mismatches += 1;
            }
        }
    }
    mismatches
}

fn count_pcurve_defects(body: &Body) -> (usize, usize) {
    let mut missing = 0usize;
    let mut divergent = 0usize;
    let mut checked_pairs: BTreeSet<(usize, usize, usize, usize)> = BTreeSet::new();
    for (s_idx, shell) in body.shells.iter().enumerate() {
        for (f_idx, face) in shell.faces.iter().enumerate() {
            let Some(surface) = body.surface(face.surface) else {
                continue;
            };
            for (l_idx, loop_) in face.loops.iter().enumerate() {
                for (c_idx, coedge) in loop_.coedges.iter().enumerate() {
                    if !checked_pairs.insert((s_idx, f_idx, l_idx, c_idx)) {
                        continue;
                    }
                    let Some(edge) = body.edge(coedge.edge) else {
                        continue;
                    };
                    let Some(curve) = body.curve(edge.curve) else {
                        continue;
                    };
                    match &coedge.pcurve {
                        None => missing += 1,
                        Some(pc) => {
                            if !pcurve::agrees(surface, curve, pc, edge.tolerance.linear()) {
                                divergent += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    (missing, divergent)
}

/// Maximum 3D discrepancy between `surface(pc(t))` and `curve(t)` over 33 dense stations plus
/// every NURBS curve knot-span midpoint (matching `mass::regular::pcurve_densely_agrees`).
pub(crate) fn dense_pcurve_error(
    surface: &SurfaceDef,
    curve: &CurveDef,
    pc: &PCurve,
) -> Option<f64> {
    if let PCurve::Nurbs2(spline) = pc
        && spline.validate().is_err()
    {
        return None;
    }
    let mut max_err = 0.0_f64;
    let mut check = |t: f64| -> Option<()> {
        let uv = pc.point_at(t);
        let on_surf = pcurve::point_at(surface, (uv.x, uv.y))?;
        let d = on_surf.distance(curve.point_at(t));
        if !d.is_finite() {
            return None;
        }
        max_err = max_err.max(d);
        Some(())
    };
    for step in 0..=32 {
        check(step as f64 / 32.0)?;
    }
    if let CurveDef::Nurbs(spline) = curve {
        let [lo, hi] = spline.domain();
        let len = hi - lo;
        if len > 0.0 {
            for k in spline.knots.windows(2) {
                if lo <= k[0] && k[0] < k[1] && k[1] <= hi {
                    let mid = (0.5 * (k[0] + k[1]) - lo) / len;
                    check(mid)?;
                }
            }
        }
    }
    Some(max_err)
}

/// Reconstruct a smooth 2D `PCurve` for a 3D `curve` on `surface`, progressing from exact
/// analytic projections to UV `Line2`, smooth cubic 2D NURBS fit, and finally adaptive degree-1
/// NURBS with graded tolerance bounded by `sew_tol`.
pub(crate) fn reconstruct_pcurve(
    surface: &SurfaceDef,
    curve: &CurveDef,
    domain: Option<Domain>,
    edge_tol: f64,
    sew_tol: f64,
    body_reach: f64,
) -> Option<(PCurve, f64)> {
    const N: usize = 17;
    let proj_tol = 1e-11;
    let (period_u, period_v) = surface.period();
    let mut samples: Vec<Point2> = Vec::with_capacity(N);

    // Helper: warm-start NURBS surface projection from a nearby `(ref_u, ref_v)` hint before
    // falling back to a full coarse grid search.
    let project_hinted = |pt: Point3, hint: Option<(f64, f64)>| -> Option<(f64, f64)> {
        if let (SurfaceDef::Nurbs(ns), Some((hu, hv))) = (surface, hint) {
            let ([ku0, ku1], [kv0, kv1]) = ns.domain();
            let (u_range, v_range) = match domain {
                Some(d) if d.u1 > d.u0 && d.v1 > d.v0 => ((d.u0, d.u1), (d.v0, d.v1)),
                _ => ((ku0, ku1), (kv0, kv1)),
            };
            let seed = (
                hu.clamp(u_range.0, u_range.1),
                hv.clamp(v_range.0, v_range.1),
            );
            let target = Vector3::from(pt);
            let accept_tol = (edge_tol * 0.05).max(1e-10 * (1.0 + target.length()));
            if let Some((dist, u, v)) =
                crate::surface_eval::refine_spline(ns, target, seed, u_range, v_range)
                && dist <= accept_tol
            {
                return Some((u, v));
            }
        }
        domain
            .and_then(|dom| SurfaceEval::closest_point(surface, pt, Some(dom), proj_tol))
            .or_else(|| SurfaceEval::closest_point(surface, pt, None, proj_tol))
            .map(|pr| (pr.u, pr.v))
    };

    for step in 0..N {
        let t = step as f64 / (N - 1) as f64;
        let pt = curve.point_at(t);
        let hint = samples.last().map(|p| (p.x, p.y));
        let (mut u, mut v) = project_hinted(pt, hint)?;
        if let Some(prev) = samples.last() {
            u = unwrap_near(prev.x, u, period_u);
            v = unwrap_near(prev.y, v, period_v);
        } else if let Some(dom) = domain {
            if let Some(pu) = period_u {
                u = unwrap_near(0.5 * (dom.u0 + dom.u1), u, Some(pu));
            }
            if let Some(pv) = period_v {
                v = unwrap_near(0.5 * (dom.v0 + dom.v1), v, Some(pv));
            }
        }
        samples.push(Point2::new(u, v));
    }

    // Tier 1: exact UV Line2 when all projected samples are collinear and uniformly paced.
    let mut best_graded: Option<(PCurve, f64)> = None;
    if let (Some(&first), Some(&last)) = (samples.first(), samples.last()) {
        let line_cand = PCurve::Line2 {
            from: first,
            to: last,
        };
        if let Some(err) = dense_pcurve_error(surface, curve, &line_cand) {
            if err <= edge_tol && pcurve::agrees(surface, curve, &line_cand, edge_tol) {
                return Some((line_cand, 0.0));
            }
            let graded_tol = (err * 1.05).max(edge_tol);
            if graded_tol <= sew_tol && pcurve::agrees(surface, curve, &line_cand, graded_tol) {
                best_graded = Some((line_cand, graded_tol));
            }
        }
    }

    // Tier 2: smooth cubic 2D NURBS fit using smoothly unwrapped closest-point evaluation.
    let anchor = samples[0];
    let eval_uv_3d = |t: f64| -> Point3 {
        let t_clamped = t.clamp(0.0, 1.0);
        let pt = curve.point_at(t_clamped);
        let idx_f = t_clamped * (N - 1) as f64;
        let idx0 = (idx_f.floor() as usize).min(N - 1);
        let idx1 = (idx0 + 1).min(N - 1);
        let frac = idx_f - idx0 as f64;
        let ref_u = samples[idx0].x * (1.0 - frac) + samples[idx1].x * frac;
        let ref_v = samples[idx0].y * (1.0 - frac) + samples[idx1].y * frac;
        if let Some((raw_u, raw_v)) = project_hinted(pt, Some((ref_u, ref_v))) {
            let u = unwrap_near(ref_u, raw_u, period_u);
            let v = unwrap_near(ref_v, raw_v, period_v);
            Point3::new(u, v, 0.0)
        } else {
            Point3::new(anchor.x, anchor.y, 0.0)
        }
    };
    let uv_tol = (edge_tol * 0.1 / body_reach.max(1.0)).clamp(1e-8, 1e-5);
    let fit_res = crate::nurbs_ops::fit_cubic_curve(eval_uv_3d, uv_tol, 64)
        .or_else(|_| crate::nurbs_ops::fit_cubic_curve(eval_uv_3d, uv_tol * 10.0, 64));
    if let Ok(fitted_3d) = fit_res {
        let ctrl_2d: Vec<Point2> = fitted_3d
            .control
            .into_iter()
            .map(|p| Point2::new(p.x, p.y))
            .collect();
        if let Ok(spline) = NurbsCurve2::new(
            fitted_3d.degree,
            ctrl_2d,
            fitted_3d.weights,
            fitted_3d.knots,
        ) {
            let cand = PCurve::Nurbs2(spline);
            if let Some(err) = dense_pcurve_error(surface, curve, &cand) {
                if err <= edge_tol && pcurve::agrees(surface, curve, &cand, edge_tol) {
                    return Some((cand, 0.0));
                }
                let graded_tol = (err * 1.05).max(edge_tol);
                if graded_tol <= sew_tol
                    && pcurve::agrees(surface, curve, &cand, graded_tol)
                    && best_graded
                        .as_ref()
                        .is_none_or(|(_, cur)| graded_tol < *cur)
                {
                    best_graded = Some((cand, graded_tol));
                }
            }
        }
    }

    if let Some(graded) = best_graded {
        return Some(graded);
    }

    // Tier 3: degree-1 polyline fallback (17 -> 33 samples) with honest tolerance bound.
    for &count in &[17usize, 33usize] {
        let mut ctrl: Vec<Point2> = Vec::with_capacity(count);
        let mut ok = true;
        for step in 0..count {
            let t = step as f64 / (count - 1) as f64;
            let pt = curve.point_at(t);
            let hint = ctrl.last().map(|p| (p.x, p.y));
            let Some((mut u, mut v)) = project_hinted(pt, hint) else {
                ok = false;
                break;
            };
            if let Some(prev) = ctrl.last() {
                u = unwrap_near(prev.x, u, period_u);
                v = unwrap_near(prev.y, v, period_v);
            } else if let Some(dom) = domain {
                if let Some(pu) = period_u {
                    u = unwrap_near(0.5 * (dom.u0 + dom.u1), u, Some(pu));
                }
                if let Some(pv) = period_v {
                    v = unwrap_near(0.5 * (dom.v0 + dom.v1), v, Some(pv));
                }
            }
            ctrl.push(Point2::new(u, v));
        }
        if !ok {
            continue;
        }
        let mut knots = Vec::with_capacity(count + 2);
        knots.push(0.0);
        for step in 0..count {
            knots.push(step as f64 / (count - 1) as f64);
        }
        knots.push(1.0);
        if let Ok(spline) = NurbsCurve2::new(1, ctrl, vec![1.0; count], knots) {
            let cand = PCurve::Nurbs2(spline);
            if let Some(err) = dense_pcurve_error(surface, curve, &cand) {
                if err <= edge_tol && pcurve::agrees(surface, curve, &cand, edge_tol) {
                    return Some((cand, 0.0));
                }
                let graded_tol = (err * 1.05).max(edge_tol);
                if graded_tol <= sew_tol && pcurve::agrees(surface, curve, &cand, graded_tol) {
                    return Some((cand, graded_tol));
                }
            }
        }
    }
    None
}

/// Synchronize missing or divergent `PCurve`s on a single face's loops using analytic + smooth
/// NURBS reconstruction without widening tolerances past `sew_tol`.
pub fn repair_face_pcurves(
    body: &Body,
    face_surface: SurfaceRef,
    face_domain: Option<Domain>,
    loops: &mut [cadio_model::Loop],
    sew_tol: f64,
) -> usize {
    let Some(surface) = body.surface(face_surface) else {
        return 0;
    };
    let reach = body.extent().max(1.0);
    let mut repaired = 0usize;
    for loop_ in loops {
        for coedge in &mut loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let ok = coedge
                .pcurve
                .as_ref()
                .is_some_and(|pc| pcurve::agrees(surface, curve, pc, edge.tolerance.linear()));
            if ok {
                continue;
            }
            if let Some(exact) = pcurve::for_coedge(body, face_surface, coedge.edge)
                && pcurve::agrees(surface, curve, &exact, edge.tolerance.linear())
            {
                coedge.pcurve = Some(exact);
                repaired += 1;
            } else if let Some((proj, req_tol)) = reconstruct_pcurve(
                surface,
                curve,
                face_domain,
                edge.tolerance.linear(),
                sew_tol,
                reach,
            ) && req_tol <= edge.tolerance.linear()
            {
                coedge.pcurve = Some(proj);
                repaired += 1;
            } else if coedge.pcurve.is_some() {
                coedge.pcurve = None;
            }
        }
    }
    repaired
}
