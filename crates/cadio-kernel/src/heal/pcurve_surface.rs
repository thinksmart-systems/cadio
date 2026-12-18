//! Surface canonicalization, pcurve resynchronization, and pcurve domain clamping.

use std::collections::BTreeMap;

use cadio_model::{Body, CurveDef, NurbsCurve2, PCurve, Point2, SurfaceDef};

use crate::pcurve;
use crate::surface_eval::SurfaceEval;

use super::{Repair, unwrap_near};

impl Repair {
    pub(super) fn run_canonicalize_surfaces(&mut self, body: &mut Body) {
        let checked = body.surfaces.len();
        let before_notes = self.notes.len();
        self.canonicalize_surfaces(body);
        let fixed = usize::from(self.notes.len() > before_notes);
        self.record_rule_stats("canonicalize_surfaces", checked, fixed, 0);
    }

    pub(super) fn run_resync_pcurves(&mut self, body: &mut Body) -> f64 {
        let checked = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .flat_map(|f| &f.loops)
            .map(|l| l.coedges.len())
            .sum();
        let before = self.resynced_pcurves;
        let inflation = self.resync_pcurves(body);
        let fixed = self.resynced_pcurves - before;
        let mut remaining = 0usize;
        for shell in &body.shells {
            for face in &shell.faces {
                let Some(surface) = body.surface(face.surface) else {
                    continue;
                };
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        let Some(edge) = body.edge(coedge.edge) else {
                            continue;
                        };
                        let Some(curve) = body.curve(edge.curve) else {
                            continue;
                        };
                        if coedge.pcurve.as_ref().is_some_and(|pc| {
                            !pcurve::agrees(surface, curve, pc, edge.tolerance.linear())
                        }) {
                            remaining += 1;
                        }
                    }
                }
            }
        }
        self.record_rule_stats("resync_pcurves", checked, fixed, remaining);
        inflation
    }

    /// Check -> Clean: clamp or rebuild coedge pcurves whose `(u, v)` samples escape bounded
    /// non-periodic surface or face domain limits.
    pub(super) fn run_pcurve_domain_clamp(&mut self, body: &mut Body) -> f64 {
        let sew_tol = self.options.sew_tolerance;
        let body_reach = body.extent().max(1.0);
        let mut checked = 0usize;
        let mut candidates: Vec<(usize, usize, usize)> = Vec::new();

        for (s_idx, shell) in body.shells.iter().enumerate() {
            for (f_idx, face) in shell.faces.iter().enumerate() {
                let Some(surface) = body.surface(face.surface) else {
                    continue;
                };
                let (u_bounds, v_bounds) = non_periodic_bounds(surface, face.domain);
                if u_bounds.is_none() && v_bounds.is_none() {
                    continue;
                }
                for (l_idx, loop_) in face.loops.iter().enumerate() {
                    for (c_idx, coedge) in loop_.coedges.iter().enumerate() {
                        let Some(pc) = &coedge.pcurve else {
                            continue;
                        };
                        checked += 1;
                        if pcurve_escapes_bounds(pc, u_bounds, v_bounds) {
                            candidates.push((s_idx, f_idx, l_idx * 10_000 + c_idx));
                        }
                    }
                }
            }
        }

        let mut fixed = 0usize;
        let mut remaining = 0usize;
        let mut max_inflation = 0.0_f64;
        let mut edge_upgrades: BTreeMap<u64, f64> = BTreeMap::new();

        for (s_idx, f_idx, lc) in candidates {
            let l_idx = lc / 10_000;
            let c_idx = lc % 10_000;
            let face = &body.shells[s_idx].faces[f_idx];
            let Some(surface) = body.surface(face.surface).cloned() else {
                continue;
            };
            let coedge_edge = face.loops[l_idx].coedges[c_idx].edge;
            let Some(edge) = body.edge(coedge_edge).cloned() else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve).cloned() else {
                continue;
            };
            let (u_bounds, v_bounds) = non_periodic_bounds(&surface, face.domain);
            let effective_dom = effective_clamp_domain(face.domain, u_bounds, v_bounds);

            let mut replacement: Option<(PCurve, f64)> = None;
            if let Some(exact) = pcurve::for_coedge(body, face.surface, coedge_edge) {
                if !pcurve_escapes_bounds(&exact, u_bounds, v_bounds) {
                    replacement = Some((exact, 0.0));
                } else if let Some(clamped) = clamp_pcurve_to_bounds(&exact, u_bounds, v_bounds)
                    && pcurve::agrees(&surface, &curve, &clamped, edge.tolerance.linear())
                {
                    replacement = Some((clamped, 0.0));
                }
            }
            if replacement.is_none()
                && let Some((proj, req_tol)) = project_pcurve_on_surface(
                    &surface,
                    &curve,
                    effective_dom,
                    edge.tolerance.linear(),
                    sew_tol,
                    body_reach,
                )
            {
                if !pcurve_escapes_bounds(&proj, u_bounds, v_bounds) {
                    replacement = Some((proj, req_tol));
                } else if let Some(clamped) = clamp_pcurve_to_bounds(&proj, u_bounds, v_bounds)
                    && pcurve::agrees(
                        &surface,
                        &curve,
                        &clamped,
                        req_tol.max(edge.tolerance.linear()),
                    )
                {
                    replacement = Some((clamped, req_tol));
                }
            }
            if replacement.is_none()
                && let Some(existing) =
                    &body.shells[s_idx].faces[f_idx].loops[l_idx].coedges[c_idx].pcurve
                && let Some(clamped) = clamp_pcurve_to_bounds(existing, u_bounds, v_bounds)
            {
                if pcurve::agrees(&surface, &curve, &clamped, edge.tolerance.linear()) {
                    replacement = Some((clamped, 0.0));
                } else if sew_tol > edge.tolerance.linear()
                    && pcurve::agrees(&surface, &curve, &clamped, sew_tol)
                {
                    replacement = Some((clamped, sew_tol));
                }
            }

            if let Some((new_pc, req_tol)) = replacement {
                body.shells[s_idx].faces[f_idx].loops[l_idx].coedges[c_idx].pcurve = Some(new_pc);
                self.resynced_pcurves += 1;
                self.modified = true;
                fixed += 1;
                if req_tol > edge.tolerance.linear() {
                    edge_upgrades
                        .entry(edge.id.value())
                        .and_modify(|t| *t = t.max(req_tol))
                        .or_insert(req_tol);
                }
            } else {
                // Clear an out-of-domain pcurve rather than keeping invalid parameter coordinates.
                body.shells[s_idx].faces[f_idx].loops[l_idx].coedges[c_idx].pcurve = None;
                remaining += 1;
            }
        }

        for (eid, req_tol) in edge_upgrades {
            if let Some(edge) = body.edges.iter_mut().find(|e| e.id.value() == eid)
                && req_tol > edge.tolerance.linear()
            {
                max_inflation = max_inflation.max(req_tol - edge.tolerance.linear());
                edge.tolerance.set_linear(req_tol);
            }
        }
        if fixed > 0 {
            self.notes.push(format!(
                "pcurve_domain_clamp: clamped/rebuilt {fixed} out-of-domain pcurve(s)"
            ));
        }
        self.record_rule_stats("pcurve_domain_clamp", checked, fixed, remaining);
        max_inflation
    }

    fn canonicalize_surfaces(&mut self, body: &mut Body) {
        use crate::surface_eval::SurfaceEval;
        let tol = body
            .tolerance
            .linear()
            .max(self.options.sew_tolerance)
            .max(1e-7);
        let mut changed_surfaces: BTreeMap<usize, bool> = BTreeMap::new();
        for (idx, surface) in body.surfaces.iter_mut().enumerate() {
            let (replacement, mid_uv) = match surface {
                cadio_model::SurfaceDef::Nurbs(nurbs) => {
                    let ([u0, u1], [v0, v1]) = nurbs.domain();
                    (
                        crate::nurbs_ops::surface_to_canonic(nurbs, tol),
                        (0.5 * (u0 + u1), 0.5 * (v0 + v1)),
                    )
                }
                cadio_model::SurfaceDef::Offset { base, distance } => {
                    let simplified = crate::shell::simplify_offset(base, *distance);
                    let rep = if &simplified != surface {
                        Some(simplified)
                    } else {
                        None
                    };
                    (rep, (0.5, 0.5))
                }
                _ => (None, (0.0, 0.0)),
            };
            if let Some(canonic) = replacement {
                let old_sample = surface.eval(mid_uv.0, mid_uv.1);
                let flip = if old_sample.normal != cadio_model::Vector3::ZERO
                    && let Some(proj) = canonic.closest_point(old_sample.point, None, tol.max(1e-6))
                {
                    let new_normal = canonic.eval(proj.u, proj.v).normal;
                    new_normal != cadio_model::Vector3::ZERO
                        && old_sample.normal.dot(new_normal) < 0.0
                } else {
                    false
                };
                *surface = canonic;
                changed_surfaces.insert(idx, flip);
            }
        }
        if changed_surfaces.is_empty() {
            return;
        }
        self.modified = true;
        let mut count = 0usize;
        for face in body
            .shells
            .iter_mut()
            .flat_map(|shell| shell.faces.iter_mut())
        {
            if let Some(&flip) = changed_surfaces.get(&face.surface.0) {
                if flip {
                    face.sense = face.sense.flipped();
                    self.flipped_faces += 1;
                }
                face.domain = None;
                for loop_ in &mut face.loops {
                    for coedge in &mut loop_.coedges {
                        coedge.pcurve = None;
                    }
                }
                count += 1;
            }
        }
        self.notes.push(format!(
            "canonicalized {} surface(s) across {} face(s)",
            changed_surfaces.len(),
            count
        ));
    }

    /// State every coedge's pcurve, where the one it holds is missing or disagrees with its edge.
    ///
    /// Returns the maximum local edge/vertex tolerance inflation needed when a 3D curve lies within
    /// `sew_tolerance` of the surface but outside the edge's prior tolerance.
    fn resync_pcurves(&mut self, body: &mut Body) -> f64 {
        let mut stated: BTreeMap<(usize, u64), Option<(PCurve, f64)>> = BTreeMap::new();
        let sew_tol = self.options.sew_tolerance;
        let body_reach = body.extent().max(1.0);
        for face in body.shells.iter().flat_map(|shell| &shell.faces) {
            let Some(surface) = body.surface(face.surface) else {
                continue;
            };
            for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
                let Some(edge) = body.edge(coedge.edge) else {
                    continue;
                };
                let Some(curve) = body.curve(edge.curve) else {
                    continue;
                };
                let held = coedge.pcurve.as_ref().is_some_and(|pcurve| {
                    pcurve::agrees(surface, curve, pcurve, edge.tolerance.linear())
                });
                if !held {
                    stated
                        .entry((face.surface.0, coedge.edge.value()))
                        .or_insert_with(|| {
                            if let Some(exact) = pcurve::for_coedge(body, face.surface, coedge.edge)
                            {
                                return Some((exact, 0.0));
                            }
                            project_pcurve_on_surface(
                                surface,
                                curve,
                                face.domain,
                                edge.tolerance.linear(),
                                sew_tol,
                                body_reach,
                            )
                        });
                }
            }
        }
        if stated.is_empty() {
            return 0.0;
        }
        let mut cleared = 0;
        let mut max_inflation = 0.0_f64;
        let mut edge_upgrades: BTreeMap<u64, f64> = BTreeMap::new();
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                let surface = face.surface.0;
                for coedge in face.loops.iter_mut().flat_map(|loop_| &mut loop_.coedges) {
                    let Some(found) = stated.get(&(surface, coedge.edge.value())) else {
                        continue;
                    };
                    match found {
                        Some((found, required_tol)) => {
                            if coedge.pcurve.as_ref() != Some(found) {
                                coedge.pcurve = Some(found.clone());
                                self.resynced_pcurves += 1;
                            }
                            if *required_tol > 0.0 {
                                edge_upgrades
                                    .entry(coedge.edge.value())
                                    .and_modify(|t| *t = t.max(*required_tol))
                                    .or_insert(*required_tol);
                            }
                        }
                        // A rim this build cannot describe is stated as unstated: a known-wrong pcurve
                        // is worse than none, because it claims a run that does not exist.
                        None => {
                            if coedge.pcurve.is_some() {
                                coedge.pcurve = None;
                                cleared += 1;
                            }
                        }
                    }
                }
            }
        }
        for (eid, req_tol) in edge_upgrades {
            if let Some(edge) = body.edges.iter_mut().find(|e| e.id.value() == eid)
                && req_tol > edge.tolerance.linear()
            {
                max_inflation = max_inflation.max(req_tol - edge.tolerance.linear());
                edge.tolerance.set_linear(req_tol);
            }
        }
        if cleared > 0 {
            self.notes.push(format!(
                "{cleared} rims state no pcurve: this build cannot describe them"
            ));
        }
        max_inflation
    }
}

/// Reconstruct a 2D pcurve by projecting sampled 3D curve points onto `surface` via
/// `SurfaceEval::closest_point`, unwrapping periodic coordinates smoothly.
fn project_pcurve_on_surface(
    surface: &SurfaceDef,
    curve: &CurveDef,
    domain: Option<cadio_model::Domain>,
    edge_tol: f64,
    sew_tol: f64,
    body_reach: f64,
) -> Option<(PCurve, f64)> {
    const N: usize = 17;
    let reach = body_reach.max(edge_tol * 10.0).max(1.0);
    let (period_u, period_v) = surface.period();
    let mut control: Vec<Point2> = Vec::with_capacity(N);
    let mut max_proj_dist = 0.0_f64;

    for step in 0..N {
        let t = step as f64 / (N - 1) as f64;
        let pt = curve.point_at(t);
        let proj = domain
            .and_then(|dom| SurfaceEval::closest_point(surface, pt, Some(dom), reach))
            .or_else(|| SurfaceEval::closest_point(surface, pt, None, reach))?;
        max_proj_dist = max_proj_dist.max(proj.distance);
        let (mut u, mut v) = (proj.u, proj.v);
        if let Some(prev) = control.last() {
            u = unwrap_near(prev.x, u, period_u);
            v = unwrap_near(prev.y, v, period_v);
        } else if let Some(dom) = domain {
            if let Some(pu) = period_u {
                let mid_u = 0.5 * (dom.u0 + dom.u1);
                u = unwrap_near(mid_u, u, Some(pu));
            }
            if let Some(pv) = period_v {
                let mid_v = 0.5 * (dom.v0 + dom.v1);
                v = unwrap_near(mid_v, v, Some(pv));
            }
        }
        control.push(Point2::new(u, v));
    }

    let mut knots = Vec::with_capacity(N + 2);
    knots.push(0.0);
    for step in 0..N {
        knots.push(step as f64 / (N - 1) as f64);
    }
    knots.push(1.0);

    let spline = NurbsCurve2::new(1, control, vec![1.0; N], knots).ok()?;
    let candidate = PCurve::Nurbs2(spline);
    if pcurve::agrees(surface, curve, &candidate, edge_tol) {
        return Some((candidate, 0.0));
    }
    let graded_tol = (max_proj_dist * 1.01).max(edge_tol);
    if graded_tol <= sew_tol && pcurve::agrees(surface, curve, &candidate, graded_tol) {
        return Some((candidate, graded_tol));
    }
    None
}

type AxisBounds = Option<(f64, f64)>;

fn non_periodic_bounds(
    surface: &SurfaceDef,
    face_domain: Option<cadio_model::Domain>,
) -> (AxisBounds, AxisBounds) {
    let (period_u, period_v) = surface.period();
    let mut u_bounds: Option<(f64, f64)> = None;
    let mut v_bounds: Option<(f64, f64)> = None;
    match surface {
        SurfaceDef::Nurbs(nurbs) => {
            let ([u0, u1], [v0, v1]) = nurbs.domain();
            if period_u.is_none() {
                u_bounds = Some((u0.min(u1), u0.max(u1)));
            }
            if period_v.is_none() {
                v_bounds = Some((v0.min(v1), v0.max(v1)));
            }
        }
        SurfaceDef::Sphere { .. } => {
            v_bounds = Some((-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2));
        }
        _ => {}
    }
    if let Some(dom) = face_domain {
        if period_u.is_none() {
            let (du0, du1) = (dom.u0.min(dom.u1), dom.u0.max(dom.u1));
            u_bounds = Some(match u_bounds {
                Some((su0, su1)) => (su0.max(du0), su1.min(du1)),
                None => (du0, du1),
            });
        }
        if period_v.is_none() {
            let (dv0, dv1) = (dom.v0.min(dom.v1), dom.v0.max(dom.v1));
            v_bounds = Some(match v_bounds {
                Some((sv0, sv1)) => (sv0.max(dv0), sv1.min(dv1)),
                None => (dv0, dv1),
            });
        }
    }
    (u_bounds, v_bounds)
}

fn effective_clamp_domain(
    face_domain: Option<cadio_model::Domain>,
    u_bounds: Option<(f64, f64)>,
    v_bounds: Option<(f64, f64)>,
) -> Option<cadio_model::Domain> {
    if let Some(mut dom) = face_domain {
        if let Some((u0, u1)) = u_bounds {
            dom.u0 = dom.u0.clamp(u0, u1);
            dom.u1 = dom.u1.clamp(u0, u1);
        }
        if let Some((v0, v1)) = v_bounds {
            dom.v0 = dom.v0.clamp(v0, v1);
            dom.v1 = dom.v1.clamp(v0, v1);
        }
        return Some(dom);
    }
    if let (Some((u0, u1)), Some((v0, v1))) = (u_bounds, v_bounds) {
        return Some(cadio_model::Domain::new(u0, u1, v0, v1));
    }
    None
}

fn pcurve_escapes_bounds(
    pcurve: &PCurve,
    u_bounds: Option<(f64, f64)>,
    v_bounds: Option<(f64, f64)>,
) -> bool {
    const N: usize = 8;
    let eps_u = u_bounds
        .map(|(u0, u1)| ((u1 - u0).abs() * 1e-4).max(1e-6))
        .unwrap_or(0.0);
    let eps_v = v_bounds
        .map(|(v0, v1)| ((v1 - v0).abs() * 1e-4).max(1e-6))
        .unwrap_or(0.0);
    let mut prev: Option<Point2> = None;
    for k in 0..=N {
        let pt = pcurve.point_at(k as f64 / N as f64);
        if !pt.x.is_finite() || !pt.y.is_finite() {
            return true;
        }
        if let Some((u0, u1)) = u_bounds
            && (pt.x < u0 - eps_u || pt.x > u1 + eps_u)
        {
            return true;
        }
        if let Some((v0, v1)) = v_bounds
            && (pt.y < v0 - eps_v || pt.y > v1 + eps_v)
        {
            return true;
        }
        if let Some(p) = prev {
            if let Some((u0, u1)) = u_bounds
                && (pt.x - p.x).abs() > (u1 - u0).abs().max(1.0) * 0.65
            {
                return true;
            }
            if let Some((v0, v1)) = v_bounds
                && (pt.y - p.y).abs() > (v1 - v0).abs().max(1.0) * 0.65
            {
                return true;
            }
        }
        prev = Some(pt);
    }
    false
}

fn clamp_pcurve_to_bounds(
    pcurve: &PCurve,
    u_bounds: Option<(f64, f64)>,
    v_bounds: Option<(f64, f64)>,
) -> Option<PCurve> {
    let clamp_pt = |pt: Point2| {
        let x = match u_bounds {
            Some((u0, u1)) if u0 <= u1 => pt.x.clamp(u0, u1),
            _ => pt.x,
        };
        let y = match v_bounds {
            Some((v0, v1)) if v0 <= v1 => pt.y.clamp(v0, v1),
            _ => pt.y,
        };
        Point2::new(x, y)
    };
    match pcurve {
        PCurve::Line2 { from, to } => Some(PCurve::Line2 {
            from: clamp_pt(*from),
            to: clamp_pt(*to),
        }),
        PCurve::Nurbs2(spline) => {
            let control: Vec<Point2> = spline.control.iter().map(|&p| clamp_pt(p)).collect();
            NurbsCurve2::new(
                spline.degree,
                control,
                spline.weights.clone(),
                spline.knots.clone(),
            )
            .ok()
            .map(PCurve::Nurbs2)
        }
        PCurve::Circle2 { .. } | PCurve::Ellipse2 { .. } => {
            const N: usize = 17;
            let control: Vec<Point2> = (0..N)
                .map(|k| clamp_pt(pcurve.point_at(k as f64 / (N - 1) as f64)))
                .collect();
            let mut knots = Vec::with_capacity(N + 2);
            knots.push(0.0);
            for k in 0..N {
                knots.push(k as f64 / (N - 1) as f64);
            }
            knots.push(1.0);
            NurbsCurve2::new(1, control, vec![1.0; N], knots)
                .ok()
                .map(PCurve::Nurbs2)
        }
    }
}
