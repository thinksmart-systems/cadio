//! Analytic B-Rep edge projection and curved-surface silhouette extraction for HLR.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn extract_body_edges(
    body: &Body,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    ang_tol: f64,
    out: &mut Vec<CandidateEdge>,
) {
    let adjacency = build_edge_adjacency(body);
    for edge in &body.edges {
        let refs = adjacency.get(&edge.id).map(Vec::as_slice).unwrap_or(&[]);
        if is_seam_edge(body, refs, tol) {
            continue;
        }
        let Some(curve) = body.curve(edge.curve) else {
            continue;
        };
        let mut adjacent_faces = Vec::new();
        for f in refs {
            if !adjacent_faces.contains(&f.id) {
                adjacent_faces.push(f.id);
            }
        }
        for candidate_curve in project_curve_def(curve, basis, section, tol, tol_2d, ang_tol) {
            out.push(CandidateEdge {
                body_index,
                source_body: body_id.to_owned(),
                source_edge: Some(edge.id.to_string()),
                adjacent_faces: adjacent_faces.clone(),
                base_kind: ProjectedEdgeKind::Visible,
                curve: candidate_curve,
            });
        }
    }
}

pub(super) fn project_curve_def(
    curve: &CurveDef,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    ang_tol: f64,
) -> Vec<CandidateCurve> {
    match curve {
        CurveDef::Line { .. } => {
            let mut p0 = curve.point_at(0.0);
            let mut p1 = curve.point_at(1.0);
            if let Some((sec_origin, sec_normal, plane_eps)) = section {
                let Some((c0, c1)) =
                    clip_segment_to_section(p0, p1, sec_origin, sec_normal, plane_eps)
                else {
                    return Vec::new();
                };
                p0 = c0;
                p1 = c1;
            }
            let (q0, _) = basis.project(p0);
            let (q1, _) = basis.project(p1);
            if dist_2d(q0, q1) <= tol_2d {
                return Vec::new();
            }
            vec![CandidateCurve::Polyline(vec![p0, p1])]
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            if *radius <= tol_2d || span.abs() <= 1e-12 {
                return Vec::new();
            }
            let unit_n = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            let alignment = unit_n.dot(basis.forward);
            let perp_thresh = 1.0 - ang_tol.max(1e-6);

            let sub_arcs: Vec<(f64, f64)> =
                if let Some((sec_origin, sec_normal, plane_eps)) = section {
                    clip_circle_angles_to_section(
                        *centre, unit_n, *radius, *start, *span, sec_origin, sec_normal, plane_eps,
                    )
                } else {
                    vec![(*start, *span)]
                };

            let mut results = Vec::new();
            let (cu, cv) = CurveDef::basis(unit_n);
            for (arc_start, arc_span) in sub_arcs {
                if arc_span.abs() <= 1e-12 {
                    continue;
                }
                if alignment.abs() >= perp_thresh {
                    let (c2, depth) = basis.project(*centre);
                    let p_start = *centre
                        + cu * (*radius * arc_start.cos())
                        + cv * (*radius * arc_start.sin());
                    let (s2, _) = basis.project(p_start);
                    let start_angle = (s2[1] - c2[1]).atan2(s2[0] - c2[0]);
                    let is_full = (arc_span.abs() - TAU).abs() <= 1e-7;
                    let cu2 = [cu.dot(basis.right), cu.dot(basis.up)];
                    let cv2 = [cv.dot(basis.right), cv.dot(basis.up)];
                    let det2 = cross_2d(cu2, cv2);
                    let ccw = if det2 * arc_span >= 0.0 { 1.0 } else { -1.0 };
                    let sweep = if is_full {
                        TAU * ccw
                    } else {
                        arc_span.abs() * ccw
                    };
                    results.push(CandidateCurve::CoplanarCircle {
                        center: c2,
                        radius: *radius,
                        depth,
                        start_angle,
                        sweep,
                        is_full,
                    });
                    continue;
                }

                // Foreshortened or edge-on circle: sample along its 3D arc.
                let is_full = (arc_span.abs() - TAU).abs() <= 1e-7;
                let steps = circle_steps(*radius, tol);
                let count = ((steps as f64 * arc_span.abs() / TAU).ceil() as usize).max(4);
                let pts: Vec<Point3> = if alignment.abs() <= 1e-6 && is_full {
                    let extreme_dir = unit_n.cross(basis.forward).normalized().unwrap_or(cu);
                    let extreme_angle = extreme_dir.dot(cv).atan2(extreme_dir.dot(cu));
                    let dir_sign = if arc_span >= 0.0 { 1.0 } else { -1.0 };
                    (0..=count)
                        .map(|i| {
                            let angle =
                                extreme_angle + dir_sign * TAU * (i as f64) / (count as f64);
                            *centre + cu * (*radius * angle.cos()) + cv * (*radius * angle.sin())
                        })
                        .collect()
                } else {
                    (0..=count)
                        .map(|i| {
                            let angle = arc_start + arc_span * (i as f64) / (count as f64);
                            *centre + cu * (*radius * angle.cos()) + cv * (*radius * angle.sin())
                        })
                        .collect()
                };
                results.push(CandidateCurve::Polyline(pts));
            }
            results
        }
        CurveDef::Ellipse {
            major, minor, span, ..
        } => {
            if span.abs() <= 1e-12 {
                return Vec::new();
            }
            let steps = circle_steps(major.abs().max(minor.abs()), tol);
            let count = ((steps as f64 * span.abs() / TAU).ceil() as usize).max(8);
            let pts: Vec<Point3> = (0..=count)
                .map(|i| curve.point_at(i as f64 / count as f64))
                .collect();
            clip_polyline_by_section(pts, section)
        }
        CurveDef::Nurbs(nurbs) => {
            let steps = if nurbs.degree == 1 && nurbs.control.len() == 2 {
                1
            } else if nurbs.degree <= 2 && nurbs.control.len() <= 3 {
                16
            } else {
                64
            };
            let pts: Vec<Point3> = (0..=steps)
                .map(|i| curve.point_at(i as f64 / steps as f64))
                .collect();
            clip_polyline_by_section(pts, section)
        }
        CurveDef::CylinderSeam { .. } => {
            const STEPS: usize = 64;
            let pts: Vec<Point3> = (0..=STEPS)
                .map(|i| curve.point_at(i as f64 / STEPS as f64))
                .collect();
            clip_polyline_by_section(pts, section)
        }
    }
}

pub(super) fn circle_steps(radius: f64, tol: Tolerance) -> usize {
    let sag = tol.linear().max(1e-9);
    let r = radius.abs().max(1e-9);
    let ratio = (1.0 - sag / r).clamp(-1.0, 1.0);
    let angle = 2.0 * ratio.acos();
    if angle <= 1e-6 {
        return 512;
    }
    (TAU / angle).ceil().clamp(16.0, 512.0) as usize
}

#[allow(clippy::too_many_arguments)]
pub(super) fn extract_body_silhouettes(
    body: &Body,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    ang_tol: f64,
    out: &mut Vec<CandidateEdge>,
) {
    let mut processed_spheres: Vec<usize> = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(surface) = body.surface(face.surface) else {
                continue;
            };
            match surface {
                SurfaceDef::Cylinder {
                    origin,
                    axis,
                    radius,
                } => {
                    extract_cylinder_silhouettes(
                        body, face, *origin, *axis, *radius, body_index, body_id, basis, section,
                        tol, tol_2d, out,
                    );
                }
                SurfaceDef::Cone { apex, axis, slope } => {
                    extract_cone_silhouettes(
                        body, face, *apex, *axis, *slope, body_index, body_id, basis, section, tol,
                        tol_2d, out,
                    );
                }
                SurfaceDef::Sphere { centre, radius } => {
                    // Collect all faces sharing this Sphere surface ref so two hemispheres
                    // of one sphere produce one unified silhouette and mutually exclude self-occlusion.
                    let mut sphere_faces = Vec::new();
                    if !processed_spheres.contains(&face.surface.0) {
                        processed_spheres.push(face.surface.0);
                        for sh in &body.shells {
                            for f in &sh.faces {
                                if f.surface == face.surface {
                                    sphere_faces.push(f);
                                }
                            }
                        }
                        extract_sphere_silhouettes(
                            body,
                            &sphere_faces,
                            *centre,
                            *radius,
                            body_index,
                            body_id,
                            basis,
                            section,
                            tol,
                            tol_2d,
                            ang_tol,
                            out,
                        );
                    }
                }
                SurfaceDef::Torus { .. }
                | SurfaceDef::Revolution { .. }
                | SurfaceDef::Extrusion { .. }
                | SurfaceDef::Offset { .. }
                | SurfaceDef::Nurbs(_) => {
                    extract_curved_surface_silhouettes(
                        body, face, surface, body_index, body_id, basis, section, tol, tol_2d, out,
                    );
                }
                _ => {}
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SilhouetteGridEdge {
    H(usize, usize),
    V(usize, usize),
}

pub(super) fn curved_face_domain(body: &Body, face: &Face, surface: &SurfaceDef) -> Option<Domain> {
    if let Some(d) = face.domain
        && d.u0.is_finite()
        && d.u1.is_finite()
        && d.v0.is_finite()
        && d.v1.is_finite()
        && d.u1 > d.u0
        && d.v1 > d.v0
    {
        return Some(d);
    }
    match surface {
        SurfaceDef::Torus { .. } => Some(Domain::new(0.0, TAU, 0.0, TAU)),
        SurfaceDef::Revolution { .. } => Some(Domain::new(0.0, TAU, 0.0, 1.0)),
        SurfaceDef::Nurbs(nurbs) => {
            let ([u0, u1], [v0, v1]) = nurbs.domain();
            (u0.is_finite()
                && u1.is_finite()
                && v0.is_finite()
                && v1.is_finite()
                && u1 > u0
                && v1 > v0)
                .then_some(Domain::new(u0, u1, v0, v1))
        }
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            let unit_dir = direction.normalized()?;
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if let Some(edge) = body.edge(coedge.edge) {
                        for vertex in edge.vertices {
                            if let Some(pt) = body.vertex(vertex).map(|v| v.point) {
                                let along = unit_dir.dot(Vector3::from(pt));
                                low = low.min(along);
                                high = high.max(along);
                            }
                        }
                    }
                }
            }
            if !low.is_finite() || !high.is_finite() || (high - low).abs() <= 1e-12 {
                return Some(Domain::new(0.0, 1.0, 0.0, 1.0));
            }
            let mut g_min = f64::INFINITY;
            let mut g_max = f64::NEG_INFINITY;
            for k in 0..=4 {
                let u = (k as f64) * 0.25;
                let along = unit_dir.dot(Vector3::from(generator.point_at(u)));
                g_min = g_min.min(along);
                g_max = g_max.max(along);
            }
            let v0 = low - g_max;
            let v1 = high - g_min;
            if v1 > v0 + 1e-12 {
                Some(Domain::new(0.0, 1.0, v0, v1))
            } else {
                Some(Domain::new(0.0, 1.0, 0.0, 1.0))
            }
        }
        SurfaceDef::Offset { base, .. } => curved_face_domain(body, face, base),
        _ => None,
    }
}

pub(super) fn refine_silhouette_crossing(
    surface: &SurfaceDef,
    view_forward: Vector3,
    a: (f64, f64),
    b: (f64, f64),
    fa: f64,
    fb: f64,
) -> (f64, f64) {
    if fa == 0.0 {
        return a;
    }
    if fb == 0.0 {
        return b;
    }
    let at = |t: f64| -> (f64, f64) { (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t) };
    let eval = |t: f64| -> f64 {
        let (u, v) = at(t);
        surface.eval(u, v).normal.dot(view_forward)
    };
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut flo = fa;
    let mut fhi = fb;
    let mut best_t = (fa.abs() / (fa.abs() + fb.abs())).clamp(0.0, 1.0);
    let mut best_f = eval(best_t);
    for _ in 0..24 {
        if best_f.abs() <= 1e-12 || hi - lo <= 1e-12 {
            break;
        }
        // Safeguarded Newton on f(t) = n(u(t), v(t)) · view_forward along the grid segment.
        const STEP: f64 = 1e-5;
        let t_lo = (best_t - STEP).max(0.0);
        let t_hi = (best_t + STEP).min(1.0);
        let deriv = if t_hi > t_lo {
            (eval(t_hi) - eval(t_lo)) / (t_hi - t_lo)
        } else {
            0.0
        };
        let newton = if deriv.is_finite() && deriv.abs() > 1e-12 {
            best_t - best_f / deriv
        } else {
            f64::NAN
        };
        let mut cand = newton;
        let mut fm = if cand > lo && cand < hi {
            eval(cand)
        } else {
            f64::NAN
        };
        if !fm.is_finite() || fm.abs() >= best_f.abs() {
            // Damped Newton did not improve: fall back to secant or bisection inside the bracket.
            let secant = if (fhi - flo).abs() > 1e-18 {
                lo - flo * (hi - lo) / (fhi - flo)
            } else {
                f64::NAN
            };
            let margin = 0.05 * (hi - lo);
            cand = if secant.is_finite() && secant > lo + margin && secant < hi - margin {
                secant
            } else {
                0.5 * (lo + hi)
            };
            fm = eval(cand);
        }
        if fm.abs() < best_f.abs() {
            best_t = cand;
            best_f = fm;
        }
        if fm.abs() <= 1e-12 {
            break;
        }
        if (fm >= 0.0) == (flo >= 0.0) {
            lo = cand;
            flo = fm;
        } else {
            hi = cand;
            fhi = fm;
        }
    }
    let (u, v) = at(best_t);
    (u, v)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn extract_curved_surface_silhouettes(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    out: &mut Vec<CandidateEdge>,
) {
    let Some(domain) = curved_face_domain(body, face, surface) else {
        return;
    };
    let (nu, nv): (usize, usize) = match surface {
        SurfaceDef::Torus { .. } => (64, 64),
        SurfaceDef::Revolution { .. } => (64, 48),
        SurfaceDef::Extrusion { .. } => (64, 24),
        SurfaceDef::Offset { .. } | SurfaceDef::Nurbs(_) => (48, 48),
        _ => return,
    };

    let (period_u, period_v) = surface.period();
    let closes_period = |period: Option<f64>, low: f64, high: f64| -> bool {
        period.is_some_and(|p| p > 0.0 && (high - low - p).abs() <= 1e-6 * p.abs().max(1.0))
    };
    let wrap_u = closes_period(period_u, domain.u0, domain.u1);
    let wrap_v = closes_period(period_v, domain.v0, domain.v1);

    let us: Vec<f64> = (0..=nu)
        .map(|i| domain.u0 + (domain.u1 - domain.u0) * (i as f64) / (nu as f64))
        .collect();
    let vs: Vec<f64> = (0..=nv)
        .map(|j| domain.v0 + (domain.v1 - domain.v0) * (j as f64) / (nv as f64))
        .collect();

    let mut f_grid = vec![vec![0.0_f64; nv + 1]; nu + 1];
    let mut valid_grid = vec![vec![false; nv + 1]; nu + 1];
    for i in 0..=nu {
        for j in 0..=nv {
            if wrap_u && i == nu {
                f_grid[i][j] = f_grid[0][j];
                valid_grid[i][j] = valid_grid[0][j];
            } else if wrap_v && j == nv {
                f_grid[i][j] = f_grid[i][0];
                valid_grid[i][j] = valid_grid[i][0];
            } else {
                let sample = surface.eval(us[i], vs[j]);
                let valid = sample.normal.dot(sample.normal) > 1e-24;
                valid_grid[i][j] = valid;
                f_grid[i][j] = if valid {
                    sample.normal.dot(basis.forward)
                } else {
                    0.0
                };
            }
        }
    }

    let canon_h = |i: usize, j: usize| -> SilhouetteGridEdge {
        SilhouetteGridEdge::H(i, if wrap_v && j == nv { 0 } else { j })
    };
    let canon_v = |i: usize, j: usize| -> SilhouetteGridEdge {
        SilhouetteGridEdge::V(if wrap_u && i == nu { 0 } else { i }, j)
    };

    let mut crossings: BTreeMap<SilhouetteGridEdge, (f64, f64)> = BTreeMap::new();
    let mut resolve_edge = |edge: SilhouetteGridEdge| -> (f64, f64) {
        if let Some(&uv) = crossings.get(&edge) {
            return uv;
        }
        let uv = match edge {
            SilhouetteGridEdge::H(i, j) => refine_silhouette_crossing(
                surface,
                basis.forward,
                (us[i], vs[j]),
                (us[i + 1], vs[j]),
                f_grid[i][j],
                f_grid[i + 1][j],
            ),
            SilhouetteGridEdge::V(i, j) => refine_silhouette_crossing(
                surface,
                basis.forward,
                (us[i], vs[j]),
                (us[i], vs[j + 1]),
                f_grid[i][j],
                f_grid[i][j + 1],
            ),
        };
        crossings.insert(edge, uv);
        uv
    };

    let mut adj: BTreeMap<SilhouetteGridEdge, Vec<SilhouetteGridEdge>> = BTreeMap::new();
    let mut raw_segments: Vec<(SilhouetteGridEdge, SilhouetteGridEdge)> = Vec::new();
    let mut add_seg = |a: SilhouetteGridEdge, b: SilhouetteGridEdge| {
        if a == b {
            return;
        }
        resolve_edge(a);
        resolve_edge(b);
        adj.entry(a).or_default().push(b);
        adj.entry(b).or_default().push(a);
        raw_segments.push((a, b));
    };

    for i in 0..nu {
        for j in 0..nv {
            if !(valid_grid[i][j]
                && valid_grid[i + 1][j]
                && valid_grid[i + 1][j + 1]
                && valid_grid[i][j + 1])
            {
                continue;
            }
            let f0 = f_grid[i][j];
            let f1 = f_grid[i + 1][j];
            let f2 = f_grid[i + 1][j + 1];
            let f3 = f_grid[i][j + 1];
            // A flat face perpendicular to the view direction has n·v ≈ 0 across the entire cell;
            // skip floating-point sign noise on planar patches whose edges are already extracted.
            if f0.abs().max(f1.abs()).max(f2.abs()).max(f3.abs()) <= 1e-9 {
                continue;
            }
            let b0 = f0 >= 0.0;
            let b1 = f1 >= 0.0;
            let b2 = f2 >= 0.0;
            let b3 = f3 >= 0.0;
            let mask = (b0 as u8) | ((b1 as u8) << 1) | ((b2 as u8) << 2) | ((b3 as u8) << 3);
            if mask == 0 || mask == 15 {
                continue;
            }
            let e0 = canon_h(i, j);
            let e1 = canon_v(i + 1, j);
            let e2 = canon_h(i, j + 1);
            let e3 = canon_v(i, j);
            match mask {
                1 | 14 => add_seg(e3, e0),
                2 | 13 => add_seg(e0, e1),
                3 | 12 => add_seg(e3, e1),
                4 | 11 => add_seg(e1, e2),
                6 | 9 => add_seg(e0, e2),
                7 | 8 => add_seg(e3, e2),
                5 | 10 => {
                    let u_mid = 0.5 * (us[i] + us[i + 1]);
                    let v_mid = 0.5 * (vs[j] + vs[j + 1]);
                    let f_mid = surface.eval(u_mid, v_mid).normal.dot(basis.forward);
                    let center_pos = f_mid >= 0.0;
                    if (mask == 5 && center_pos) || (mask == 10 && !center_pos) {
                        add_seg(e3, e2);
                        add_seg(e0, e1);
                    } else {
                        add_seg(e3, e0);
                        add_seg(e1, e2);
                    }
                }
                _ => {}
            }
        }
    }

    if raw_segments.is_empty() {
        return;
    }

    let seg_key = |a: SilhouetteGridEdge, b: SilhouetteGridEdge| {
        if a <= b { (a, b) } else { (b, a) }
    };
    let mut visited: BTreeSet<(SilhouetteGridEdge, SilhouetteGridEdge)> = BTreeSet::new();
    let mut uv_chains: Vec<Vec<(f64, f64)>> = Vec::new();

    // Walk open chains (degree != 2) first, then closed loops.
    for pass in 0..2 {
        let keys: Vec<SilhouetteGridEdge> = adj.keys().copied().collect();
        for start in keys {
            let deg = adj.get(&start).map_or(0, Vec::len);
            if pass == 0 && deg == 2 {
                continue;
            }
            let neighbors = adj.get(&start).cloned().unwrap_or_default();
            for first_next in neighbors {
                let k = seg_key(start, first_next);
                if visited.contains(&k) {
                    continue;
                }
                visited.insert(k);
                let mut chain = vec![crossings[&start], crossings[&first_next]];
                let mut prev = start;
                let mut curr = first_next;
                while curr != start {
                    let Some(cands) = adj.get(&curr) else {
                        break;
                    };
                    let mut next_opt = None;
                    for &cand in cands {
                        if cand == prev {
                            continue;
                        }
                        let ck = seg_key(curr, cand);
                        if !visited.contains(&ck) {
                            visited.insert(ck);
                            next_opt = Some(cand);
                            break;
                        }
                    }
                    let Some(next) = next_opt else {
                        break;
                    };
                    chain.push(crossings[&next]);
                    prev = curr;
                    curr = next;
                }
                if chain.len() >= 2 {
                    uv_chains.push(chain);
                }
            }
        }
    }

    let has_trim = !face.loops.is_empty();
    let prepared_trim = (has_trim && !uv_chains.is_empty())
        .then(|| PreparedFaceTrim::new(body, face, tol))
        .flatten();
    // A trimmed face whose trim chart cannot be prepared must not lose all of its silhouettes:
    // keep the domain-bounded chains rather than silently dropping the face.
    let trim_active = prepared_trim.is_some();
    let in_face_uv = |uv| {
        prepared_trim
            .as_ref()
            .is_some_and(|trim| trim.contains_uv(uv))
    };
    let mut polylines_3d: Vec<Vec<Point3>> = Vec::new();
    let eval_pt = |uv: (f64, f64)| -> Point3 { surface.eval(uv.0, uv.1).point };
    let unwrap_periodic = |base: f64, target: f64, period: Option<f64>, wrap: bool| -> f64 {
        if wrap
            && let Some(p) = period
            && p > 0.0
        {
            let mut shifted = target;
            while shifted - base > 0.5 * p {
                shifted -= p;
            }
            while shifted - base < -0.5 * p {
                shifted += p;
            }
            shifted
        } else {
            target
        }
    };
    let wrap_into_domain = |val: f64, low: f64, period: Option<f64>, wrap: bool| -> f64 {
        if wrap
            && let Some(p) = period
            && p > 0.0
        {
            low + (val - low).rem_euclid(p)
        } else {
            val
        }
    };

    for chain in uv_chains {
        if !has_trim || !trim_active {
            polylines_3d.push(chain.into_iter().map(eval_pt).collect());
            continue;
        }
        let mut current: Vec<Point3> = Vec::new();
        for pair in chain.windows(2) {
            let uv0 = pair[0];
            let uv1_raw = pair[1];
            let uv1 = (
                unwrap_periodic(uv0.0, uv1_raw.0, period_u, wrap_u),
                unwrap_periodic(uv0.1, uv1_raw.1, period_v, wrap_v),
            );
            let in0 = in_face_uv(uv0);
            let in1 = in_face_uv(uv1_raw);
            if in0 && in1 {
                let uv_mid = (
                    wrap_into_domain(0.5 * (uv0.0 + uv1.0), domain.u0, period_u, wrap_u),
                    wrap_into_domain(0.5 * (uv0.1 + uv1.1), domain.v0, period_v, wrap_v),
                );
                if in_face_uv(uv_mid) {
                    let p0 = eval_pt(uv0);
                    let p1 = eval_pt(uv1_raw);
                    if current.is_empty() {
                        current.push(p0);
                    }
                    current.push(p1);
                } else if current.len() >= 2 {
                    polylines_3d.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
            } else if !in0 && !in1 {
                if current.len() >= 2 {
                    polylines_3d.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
            } else {
                // Binary search the trim boundary crossing along the unwrapped (uv0, uv1).
                let mut t_in = if in0 { 0.0 } else { 1.0 };
                let mut t_out = if in0 { 1.0 } else { 0.0 };
                for _ in 0..12 {
                    let tm = 0.5 * (t_in + t_out);
                    let uvm = (
                        wrap_into_domain(uv0.0 + (uv1.0 - uv0.0) * tm, domain.u0, period_u, wrap_u),
                        wrap_into_domain(uv0.1 + (uv1.1 - uv0.1) * tm, domain.v0, period_v, wrap_v),
                    );
                    if in_face_uv(uvm) {
                        t_in = tm;
                    } else {
                        t_out = tm;
                    }
                }
                let uv_cross = (
                    wrap_into_domain(uv0.0 + (uv1.0 - uv0.0) * t_in, domain.u0, period_u, wrap_u),
                    wrap_into_domain(uv0.1 + (uv1.1 - uv0.1) * t_in, domain.v0, period_v, wrap_v),
                );
                let p_cross = eval_pt(uv_cross);
                if in0 {
                    if current.is_empty() {
                        current.push(eval_pt(uv0));
                    }
                    current.push(p_cross);
                    if current.len() >= 2 {
                        polylines_3d.push(std::mem::take(&mut current));
                    } else {
                        current.clear();
                    }
                } else {
                    if current.len() >= 2 {
                        polylines_3d.push(std::mem::take(&mut current));
                    } else {
                        current.clear();
                    }
                    current.push(p_cross);
                    current.push(eval_pt(uv1_raw));
                }
            }
        }
        if current.len() >= 2 {
            polylines_3d.push(current);
        }
    }

    for pts in polylines_3d {
        let mut cleaned: Vec<Point3> = Vec::with_capacity(pts.len());
        for p in pts {
            if cleaned.last().is_none_or(|last| last.distance(p) > 1e-9) {
                cleaned.push(p);
            }
        }
        if cleaned.len() < 2 {
            continue;
        }
        for curve in clip_polyline_by_section(cleaned, section) {
            if let CandidateCurve::Polyline(ref seg_pts) = curve {
                let has_visible_len = seg_pts.windows(2).any(|w| {
                    let (q0, _) = basis.project(w[0]);
                    let (q1, _) = basis.project(w[1]);
                    dist_2d(q0, q1) > tol_2d
                });
                if !has_visible_len {
                    continue;
                }
            }
            out.push(CandidateEdge {
                body_index,
                source_body: body_id.to_owned(),
                source_edge: None,
                adjacent_faces: vec![face.id],
                base_kind: ProjectedEdgeKind::Silhouette,
                curve,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn extract_cylinder_silhouettes(
    body: &Body,
    face: &Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    out: &mut Vec<CandidateEdge>,
) {
    let Some(unit_axis) = axis.normalized() else {
        return;
    };
    let Some(side) = unit_axis.cross(basis.forward).normalized() else {
        // Viewing straight along the cylinder axis: silhouette coincides with rim circles.
        return;
    };
    let (rc, uc) = CurveDef::basis(unit_axis);
    for sign in [1.0, -1.0] {
        let radial = side * sign;
        let theta_sil = radial.dot(uc).atan2(radial.dot(rc));
        let intervals = slice_face_loops_at_angle(body, face, origin, unit_axis, theta_sil, tol);
        for (t0, t1) in intervals {
            if (t1 - t0).abs() <= tol.linear().max(1e-9) {
                continue;
            }
            let mut p0 = origin + radial * radius + unit_axis * t0;
            let mut p1 = origin + radial * radius + unit_axis * t1;
            if let Some((sec_origin, sec_normal, plane_eps)) = section {
                let Some((c0, c1)) =
                    clip_segment_to_section(p0, p1, sec_origin, sec_normal, plane_eps)
                else {
                    continue;
                };
                p0 = c0;
                p1 = c1;
            }
            let (q0, _) = basis.project(p0);
            let (q1, _) = basis.project(p1);
            if dist_2d(q0, q1) <= tol_2d {
                continue;
            }
            out.push(CandidateEdge {
                body_index,
                source_body: body_id.to_owned(),
                source_edge: None,
                adjacent_faces: vec![face.id],
                base_kind: ProjectedEdgeKind::Silhouette,
                curve: CandidateCurve::Polyline(vec![p0, p1]),
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn extract_cone_silhouettes(
    body: &Body,
    face: &Face,
    apex: Point3,
    axis: Vector3,
    slope: f64,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    out: &mut Vec<CandidateEdge>,
) {
    let Some(unit_axis) = axis.normalized() else {
        return;
    };
    let v_par = unit_axis.dot(basis.forward);
    let v_perp = basis.forward - unit_axis * v_par;
    let d = v_perp.length();
    if d <= 1e-9 {
        return;
    }
    let cos_alpha = (slope * v_par) / d;
    if cos_alpha.abs() >= 1.0 - 1e-9 {
        return;
    }
    let e1 = v_perp * (1.0 / d);
    let e2 = unit_axis.cross(e1);
    let alpha = cos_alpha.acos();
    let (sin_a, cos_a) = alpha.sin_cos();
    let (rc, uc) = CurveDef::basis(unit_axis);

    for sign in [1.0, -1.0] {
        let radial = e1 * cos_a + e2 * (sin_a * sign);
        // For positive nappe (slope * v > 0), radial point has angle atan2(radial·uc, radial·rc).
        // For negative nappe (slope * v < 0), point is at angle + PI.
        let theta_pos = radial.dot(uc).atan2(radial.dot(rc));
        for (theta_query, positive_nappe) in [(theta_pos, true), (theta_pos + PI, false)] {
            let intervals =
                slice_face_loops_at_angle(body, face, apex, unit_axis, theta_query, tol);
            for (v0, v1) in intervals {
                let mid = 0.5 * (v0 + v1);
                let matches_nappe = if positive_nappe {
                    slope * mid > 0.0
                } else {
                    slope * mid < 0.0
                };
                if !matches_nappe || (v1 - v0).abs() <= tol.linear().max(1e-9) {
                    continue;
                }
                let mut p0 = apex + (unit_axis + radial * slope) * v0;
                let mut p1 = apex + (unit_axis + radial * slope) * v1;
                if let Some((sec_origin, sec_normal, plane_eps)) = section {
                    let Some((c0, c1)) =
                        clip_segment_to_section(p0, p1, sec_origin, sec_normal, plane_eps)
                    else {
                        continue;
                    };
                    p0 = c0;
                    p1 = c1;
                }
                let (q0, _) = basis.project(p0);
                let (q1, _) = basis.project(p1);
                if dist_2d(q0, q1) <= tol_2d {
                    continue;
                }
                out.push(CandidateEdge {
                    body_index,
                    source_body: body_id.to_owned(),
                    source_edge: None,
                    adjacent_faces: vec![face.id],
                    base_kind: ProjectedEdgeKind::Silhouette,
                    curve: CandidateCurve::Polyline(vec![p0, p1]),
                });
            }
        }
    }
}

/// Sample a single coedge into a 3D polyline with both endpoints included in coedge traversal order.
pub(super) fn sample_coedge_points(
    body: &Body,
    coedge: &cadio_model::Coedge,
    tol: Tolerance,
) -> Vec<Point3> {
    let Some(edge) = body.edge(coedge.edge) else {
        return Vec::new();
    };
    let Some(curve) = body.curve(edge.curve) else {
        return Vec::new();
    };
    let steps = match curve {
        CurveDef::Line { .. } => 1,
        CurveDef::Circle { radius, span, .. } => {
            ((circle_steps(*radius, tol) as f64 * span.abs() / TAU).ceil() as usize).max(4)
        }
        CurveDef::Ellipse {
            major, minor, span, ..
        } => ((circle_steps(major.abs().max(minor.abs()), tol) as f64 * span.abs() / TAU).ceil()
            as usize)
            .max(8),
        CurveDef::Nurbs(nurbs) => {
            if nurbs.degree == 1 && nurbs.control.len() == 2 {
                1
            } else if nurbs.degree <= 2 && nurbs.control.len() <= 3 {
                16
            } else {
                64
            }
        }
        CurveDef::CylinderSeam { .. } => 64,
    };
    let mut pts: Vec<Point3> = (0..=steps)
        .map(|i| curve.point_at(i as f64 / steps as f64))
        .collect();
    if coedge.sense == Sense::Reversed {
        pts.reverse();
    }
    pts
}

/// Slice a revolved/cylindrical face's boundary loops in `(angle, axial)` coordinates at `theta_target`.
pub(super) fn slice_face_loops_at_angle(
    body: &Body,
    face: &Face,
    origin: Point3,
    unit_axis: Vector3,
    theta_target: f64,
    tol: Tolerance,
) -> Vec<(f64, f64)> {
    let (rc, uc) = CurveDef::basis(unit_axis);
    let mut loops_unwrapped: Vec<Vec<(f64, f64)>> = Vec::new();

    for loop_ in &face.loops {
        let mut pts: Vec<Point3> = Vec::new();
        for coedge in &loop_.coedges {
            let coedge_pts = sample_coedge_points(body, coedge, tol);
            for (idx, p) in coedge_pts.into_iter().enumerate() {
                if idx == 0 && pts.last().is_some_and(|last| last.distance(p) <= 1e-9) {
                    continue;
                }
                pts.push(p);
            }
        }
        if pts.len() < 2 {
            continue;
        }
        let mut unwrapped: Vec<(f64, f64)> = Vec::with_capacity(pts.len() + 1);
        for p in &pts {
            let offset = *p - origin;
            let axial = offset.dot(unit_axis);
            let raw = offset.dot(uc).atan2(offset.dot(rc));
            let theta = if let Some(&(prev, _)) = unwrapped.last() {
                let mut delta = (raw - prev).rem_euclid(TAU);
                if delta > PI {
                    delta -= TAU;
                }
                prev + delta
            } else {
                raw
            };
            unwrapped.push((theta, axial));
        }
        if pts
            .first()
            .zip(pts.last())
            .is_some_and(|(a, b)| a.distance(*b) > 1e-9)
        {
            let first_offset = pts[0] - origin;
            let first_axial = first_offset.dot(unit_axis);
            let first_raw = first_offset.dot(uc).atan2(first_offset.dot(rc));
            let Some(prev_entry) = unwrapped.last() else {
                continue;
            };
            let prev = prev_entry.0;
            let mut delta = (first_raw - prev).rem_euclid(TAU);
            if delta > PI {
                delta -= TAU;
            }
            unwrapped.push((prev + delta, first_axial));
        }
        loops_unwrapped.push(unwrapped);
    }

    let min_len = tol.linear().max(1e-9);
    let slice_with_offset = |eps_ang: f64| -> Vec<(f64, f64)> {
        let mut crossings = Vec::new();
        for unwrapped in &loops_unwrapped {
            let min_t = unwrapped
                .iter()
                .map(|(th, _)| *th)
                .fold(f64::INFINITY, f64::min);
            let max_t = unwrapped
                .iter()
                .map(|(th, _)| *th)
                .fold(f64::NEG_INFINITY, f64::max);
            let k_min = ((min_t - theta_target) / TAU).floor() as i64 - 1;
            let k_max = ((max_t - theta_target) / TAU).ceil() as i64 + 1;
            for k in k_min..=k_max {
                let target = theta_target + (k as f64) * TAU;
                let probe = target + eps_ang;
                if probe < min_t - 1e-9 || probe > max_t + 1e-9 {
                    continue;
                }
                for pair in unwrapped.windows(2) {
                    let (ta, va) = pair[0];
                    let (tb, vb) = pair[1];
                    if (tb - ta).abs() <= 1e-12 {
                        continue;
                    }
                    let lo = ta.min(tb);
                    let hi = ta.max(tb);
                    if probe >= lo && probe < hi {
                        let frac = ((target - ta) / (tb - ta)).clamp(0.0, 1.0);
                        crossings.push(va + (vb - va) * frac);
                    }
                }
            }
        }
        crossings.sort_by(f64::total_cmp);
        let mut out = Vec::new();
        for &[a, b] in crossings.as_chunks::<2>().0 {
            if (b - a).abs() > min_len {
                out.push((a, b));
            }
        }
        out
    };

    // Querying both sides of `theta_target` avoids floating-point seam misses at `0 / 2π`
    // while filtering out boundary edges of partial angular sweeps (which are B-Rep edges).
    const PROBE_EPS: f64 = 1e-7;
    let pos = slice_with_offset(PROBE_EPS);
    let neg = slice_with_offset(-PROBE_EPS);
    let mut intervals = Vec::new();
    for &(a0, a1) in &pos {
        for &(b0, b1) in &neg {
            let lo = a0.max(b0);
            let hi = a1.min(b1);
            if hi - lo > min_len {
                intervals.push((lo, hi));
            }
        }
    }
    intervals
}

#[allow(clippy::too_many_arguments)]
pub(super) fn extract_sphere_silhouettes(
    body: &Body,
    sphere_faces: &[&Face],
    centre: Point3,
    radius: f64,
    body_index: usize,
    body_id: &str,
    basis: &CameraBasis,
    section: Option<(Point3, Vector3, f64)>,
    tol: Tolerance,
    tol_2d: f64,
    ang_tol: f64,
    out: &mut Vec<CandidateEdge>,
) {
    if radius <= tol_2d || sphere_faces.is_empty() {
        return;
    }
    let (c2, depth) = basis.project(centre);
    let adjacent_faces: Vec<EntityId> = sphere_faces.iter().map(|f| f.id).collect();
    let steps = circle_steps(radius, tol).max(64);
    let mut active = vec![false; steps];

    for (i, flag) in active.iter_mut().enumerate() {
        let angle = (i as f64 + 0.5) * TAU / (steps as f64);
        let dir = basis.right * angle.cos() + basis.up * angle.sin();
        let p = centre + dir * radius;
        let in_section = match section {
            Some((sec_origin, sec_normal, plane_eps)) => {
                (p - sec_origin).dot(sec_normal) <= plane_eps
            }
            None => true,
        };
        *flag = in_section
            && sphere_faces
                .iter()
                .any(|face| point_on_sphere_face(body, face, centre, radius, p, tol, ang_tol));
    }

    if active.iter().all(|a| *a) {
        out.push(CandidateEdge {
            body_index,
            source_body: body_id.to_owned(),
            source_edge: None,
            adjacent_faces,
            base_kind: ProjectedEdgeKind::Silhouette,
            curve: CandidateCurve::CoplanarCircle {
                center: c2,
                radius,
                depth,
                start_angle: 0.0,
                sweep: TAU,
                is_full: true,
            },
        });
        return;
    }

    // Collect contiguous active runs on the circle.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut idx = 0;
    while idx < steps {
        if !active[idx] {
            idx += 1;
            continue;
        }
        let start = idx;
        while idx < steps && active[idx] {
            idx += 1;
        }
        runs.push((start, idx));
    }
    if runs.len() > 1
        && let (Some(first), Some(last)) = (runs.first().copied(), runs.last().copied())
        && first.0 == 0
        && last.1 == steps
    {
        runs[0] = (last.0, first.1 + steps);
        runs.pop();
    }

    for (s_idx, e_idx) in runs {
        let start_angle = (s_idx as f64) * TAU / (steps as f64);
        let sweep = ((e_idx - s_idx) as f64) * TAU / (steps as f64);
        if sweep <= 1e-9 {
            continue;
        }
        out.push(CandidateEdge {
            body_index,
            source_body: body_id.to_owned(),
            source_edge: None,
            adjacent_faces: adjacent_faces.clone(),
            base_kind: ProjectedEdgeKind::Silhouette,
            curve: CandidateCurve::CoplanarCircle {
                center: c2,
                radius,
                depth,
                start_angle,
                sweep,
                is_full: false,
            },
        });
    }
}

pub(super) fn point_on_sphere_face(
    body: &Body,
    face: &Face,
    centre: Point3,
    radius: f64,
    point: Point3,
    tol: Tolerance,
    ang_tol: f64,
) -> bool {
    let _ = ang_tol;
    let Some(unit_p) = (point - centre).normalized() else {
        return false;
    };
    let rings = rings_of(body, face, tol);
    if rings.is_empty() {
        return true;
    }
    if rings.len() == 1 {
        let trim = &rings[0];
        let middle = trim
            .iter()
            .fold(Vector3::ZERO, |acc, p| acc + Vector3::from(*p))
            * (1.0 / trim.len() as f64);
        let from_centre = middle - Vector3::from(centre);
        let axis = match from_centre.normalized() {
            Some(ax) if from_centre.length() > tol.linear() => ax,
            _ => {
                let mut sum = Vector3::ZERO;
                for i in 0..trim.len() {
                    let a = Vector3::from(trim[i]);
                    let b = Vector3::from(trim[(i + 1) % trim.len()]);
                    sum = sum + a.cross(b);
                }
                let Some(n) = sum.normalized() else {
                    return false;
                };
                if face.sense == Sense::Forward {
                    n
                } else {
                    n * -1.0
                }
            }
        };
        let cos_limit = if from_centre.length() <= tol.linear() {
            0.0
        } else {
            trim.iter()
                .filter_map(|q| (*q - centre).normalized().map(|u| u.dot(axis)))
                .fold(1.0_f64, f64::min)
        };
        let _ = radius;
        return unit_p.dot(axis) >= cos_limit - 1e-5;
    }
    if rings.len() == 2 {
        let mean = |ring: &[Point3]| -> Vector3 {
            ring.iter()
                .fold(Vector3::ZERO, |acc, p| acc + Vector3::from(*p))
                * (1.0 / ring.len() as f64)
        };
        let Some(axis) = (mean(&rings[0]) - mean(&rings[1])).normalized() else {
            return false;
        };
        let band_range = |ring: &[Point3]| -> (f64, f64) {
            let mut lo = 1.0_f64;
            let mut hi = -1.0_f64;
            for q in ring {
                if let Some(u) = (*q - centre).normalized() {
                    let d = u.dot(axis);
                    lo = lo.min(d);
                    hi = hi.max(d);
                }
            }
            (lo, hi)
        };
        let (lo0, hi0) = band_range(&rings[0]);
        let (lo1, hi1) = band_range(&rings[1]);
        let min_d = hi0.min(hi1);
        let max_d = lo0.max(lo1);
        let d = unit_p.dot(axis);
        return d >= min_d.min(max_d) - 1e-5 && d <= min_d.max(max_d) + 1e-5;
    }
    false
}
