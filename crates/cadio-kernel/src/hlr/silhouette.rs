//! Curved-surface silhouette marching (`Torus`, `Revolution`, `Extrusion`, `Offset`, `Nurbs`)
//! with exact planar bilinear shortcut, 1D extrusion extraction, and coarse-to-fine grid refinement.

use super::*;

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

fn is_planar_bilinear_nurbs(surface: &SurfaceDef) -> bool {
    let SurfaceDef::Nurbs(ns) = surface else {
        return false;
    };
    if ns.control.len() != 2 || ns.control[0].len() != 2 || ns.control[1].len() != 2 {
        return false;
    }
    let p00 = ns.control[0][0];
    let p10 = ns.control[1][0];
    let p01 = ns.control[0][1];
    let p11 = ns.control[1][1];
    let e1 = p10 - p00;
    let e2 = p01 - p00;
    let n = e1.cross(e2);
    let n_len = n.length();
    if n_len <= 1e-18 {
        return false;
    }
    let diag = e1.length().max(e2.length()).max(p11.distance(p00)).max(1.0);
    ((p11 - p00).dot(n) / n_len).abs() <= 1e-12 * diag
}

fn has_many_nurbs_spans(surface: &SurfaceDef, max_spans: usize) -> bool {
    match surface {
        SurfaceDef::Nurbs(ns) => {
            let count_spans = |knots: &[f64]| -> usize {
                knots.windows(2).filter(|w| w[1] > w[0] + 1e-12).count()
            };
            count_spans(&ns.knots_u) > max_spans || count_spans(&ns.knots_v) > max_spans
        }
        SurfaceDef::Offset { base, .. } => has_many_nurbs_spans(base, max_spans),
        _ => false,
    }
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
    tol_2d: f64,
    face_prep: &FacePrep<'_>,
    out: &mut Vec<CandidateEdge>,
) {
    if is_planar_bilinear_nurbs(surface) {
        return;
    }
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

    let mut uv_chains: Vec<Vec<(f64, f64)>> = Vec::new();
    if matches!(surface, SurfaceDef::Extrusion { .. }) {
        // Linear extrusion normals depend solely on `u`, so silhouettes are straight generators.
        let mut fu = vec![0.0_f64; nu + 1];
        let mut vu = vec![false; nu + 1];
        for i in 0..=nu {
            if wrap_u && i == nu {
                fu[i] = fu[0];
                vu[i] = vu[0];
            } else {
                let sample = surface.eval(us[i], vs[0]);
                let valid = sample.normal.dot(sample.normal) > 1e-24;
                vu[i] = valid;
                fu[i] = if valid {
                    sample.normal.dot(basis.forward)
                } else {
                    0.0
                };
            }
        }
        for i in 0..nu {
            if !(vu[i] && vu[i + 1]) {
                continue;
            }
            if fu[i].abs().max(fu[i + 1].abs()) <= 1e-9 {
                continue;
            }
            if (fu[i] >= 0.0) == (fu[i + 1] >= 0.0) {
                continue;
            }
            let (u_cross, _) = refine_silhouette_crossing(
                surface,
                basis.forward,
                (us[i], vs[0]),
                (us[i + 1], vs[0]),
                fu[i],
                fu[i + 1],
            );
            uv_chains.push(vs.iter().map(|&v| (u_cross, v)).collect());
        }
        if uv_chains.is_empty() {
            return;
        }
    } else {
        let stride_v = nv + 1;
        let total = (nu + 1) * stride_v;
        let mut f_grid = vec![0.0_f64; total];
        let mut valid_grid = vec![false; total];
        let mut eval_grid = vec![false; total];
        struct RevolutionRows {
            axis: Vector3,
            rows: Vec<(Vector3, Vector3)>,
            trig: Vec<(f64, f64)>,
        }
        // For `SurfaceDef::Revolution`, the generator point and tangent depend solely on `v`;
        // precompute them once per row (`nv + 1` curve evals instead of `(nu + 1) * (nv + 1)`).
        let rev_rows = if let SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } = surface
            && let Some(axis) = axis_dir.normalized()
        {
            let rows = vs
                .iter()
                .map(|&v| {
                    let (pt, tan) = crate::surface_eval::generator_point_and_tangent(generator, v);
                    (pt - *axis_origin, tan)
                })
                .collect();
            let trig = us.iter().map(|&u| u.sin_cos()).collect();
            Some(RevolutionRows { axis, rows, trig })
        } else {
            None
        };
        let eval_normal = |i: usize, j: usize| -> Vector3 {
            if let Some(rev) = &rev_rows {
                let (axis, rows, trig) = (rev.axis, &rev.rows, &rev.trig);
                let (offset, tangent) = rows[j];
                let (s, c) = trig[i];
                let rot = |v: Vector3| v * c + axis.cross(v) * s + axis * (axis.dot(v) * (1.0 - c));
                let turned = rot(offset);
                let du = axis.cross(turned);
                let dv = rot(tangent);
                du.cross(dv).normalized().unwrap_or(Vector3::ZERO)
            } else {
                surface.eval(us[i], vs[j]).normal
            }
        };
        let eval_at = |i: usize,
                       j: usize,
                       f_grid: &mut [f64],
                       valid_grid: &mut [bool],
                       eval_grid: &mut [bool]|
         -> Vector3 {
            let k = i * stride_v + j;
            if wrap_u && i == nu {
                let k0 = j;
                if !eval_grid[k0] {
                    let n = eval_normal(0, j);
                    let valid = n.dot(n) > 1e-24;
                    valid_grid[k0] = valid;
                    f_grid[k0] = if valid { n.dot(basis.forward) } else { 0.0 };
                    eval_grid[k0] = true;
                }
                f_grid[k] = f_grid[k0];
                valid_grid[k] = valid_grid[k0];
                eval_grid[k] = true;
                return Vector3::ZERO;
            }
            if wrap_v && j == nv {
                let k0 = i * stride_v;
                if !eval_grid[k0] {
                    let n = eval_normal(i, 0);
                    let valid = n.dot(n) > 1e-24;
                    valid_grid[k0] = valid;
                    f_grid[k0] = if valid { n.dot(basis.forward) } else { 0.0 };
                    eval_grid[k0] = true;
                }
                f_grid[k] = f_grid[k0];
                valid_grid[k] = valid_grid[k0];
                eval_grid[k] = true;
                return Vector3::ZERO;
            }
            let n = eval_normal(i, j);
            let valid = n.dot(n) > 1e-24;
            valid_grid[k] = valid;
            f_grid[k] = if valid { n.dot(basis.forward) } else { 0.0 };
            eval_grid[k] = true;
            n
        };

        const COARSE: usize = 4;
        let cu = nu / COARSE;
        let cv = nv / COARSE;
        let mut active_coarse = vec![false; cu * cv];

        if !has_many_nurbs_spans(surface, 12) {
            let mut coarse_n = vec![Vector3::ZERO; (cu + 1) * (cv + 1)];
            for ci in 0..=cu {
                let i = ci * COARSE;
                for cj in 0..=cv {
                    let j = cj * COARSE;
                    let n = eval_at(i, j, &mut f_grid, &mut valid_grid, &mut eval_grid);
                    coarse_n[ci * (cv + 1) + cj] = if wrap_u && ci == cu {
                        coarse_n[cj]
                    } else if wrap_v && cj == cv {
                        coarse_n[ci * (cv + 1)]
                    } else {
                        n
                    };
                }
            }
            let mut worklist: Vec<(usize, usize)> = Vec::new();
            for ci in 0..cu {
                for cj in 0..cv {
                    let c0 = (ci * COARSE) * stride_v + (cj * COARSE);
                    let c1 = ((ci + 1) * COARSE) * stride_v + (cj * COARSE);
                    let c2 = ((ci + 1) * COARSE) * stride_v + ((cj + 1) * COARSE);
                    let c3 = (ci * COARSE) * stride_v + ((cj + 1) * COARSE);
                    let all_valid =
                        valid_grid[c0] && valid_grid[c1] && valid_grid[c2] && valid_grid[c3];
                    let f0 = f_grid[c0];
                    let f1 = f_grid[c1];
                    let f2 = f_grid[c2];
                    let f3 = f_grid[c3];
                    let same_sign = (f0 >= 0.0) == (f1 >= 0.0)
                        && (f0 >= 0.0) == (f2 >= 0.0)
                        && (f0 >= 0.0) == (f3 >= 0.0);
                    let n0 = coarse_n[ci * (cv + 1) + cj];
                    let n1 = coarse_n[(ci + 1) * (cv + 1) + cj];
                    let n2 = coarse_n[(ci + 1) * (cv + 1) + (cj + 1)];
                    let n3 = coarse_n[ci * (cv + 1) + (cj + 1)];
                    let min_dot = n0
                        .dot(n1)
                        .min(n0.dot(n2))
                        .min(n0.dot(n3))
                        .min(n1.dot(n2))
                        .min(n1.dot(n3))
                        .min(n2.dot(n3));
                    let flat_edge_on = f0.abs().max(f1.abs()).max(f2.abs()).max(f3.abs()) <= 1e-9
                        && min_dot >= 1.0 - 1e-9;
                    let min_abs = f0.abs().min(f1.abs()).min(f2.abs()).min(f3.abs());
                    let max_sin = (1.0 - min_dot * min_dot).max(0.0).sqrt();
                    let safely_signed =
                        same_sign && min_dot >= 0.96 && min_abs >= 2.0 * max_sin + 0.12;
                    if !(all_valid && (flat_edge_on || safely_signed)) {
                        active_coarse[ci * cv + cj] = true;
                        worklist.push((ci, cj));
                    }
                }
            }
            if worklist.is_empty() {
                return;
            }
            while let Some((ci, cj)) = worklist.pop() {
                let i0 = ci * COARSE;
                let j0 = cj * COARSE;
                for i in i0..=i0 + COARSE {
                    for j in j0..=j0 + COARSE {
                        if !eval_grid[i * stride_v + j] {
                            eval_at(i, j, &mut f_grid, &mut valid_grid, &mut eval_grid);
                        }
                    }
                }
                // Propagate refinement across any coarse cell edge that changes sign or invalidates.
                let edge_flips = |pts: &[(usize, usize)]| -> bool {
                    let first_k = pts[0].0 * stride_v + pts[0].1;
                    let sign0 = f_grid[first_k] >= 0.0;
                    pts.iter().any(|&(i, j)| {
                        let k = i * stride_v + j;
                        !valid_grid[k] || (f_grid[k] >= 0.0) != sign0
                    })
                };
                let mut activate = |ni: usize, nj: usize| {
                    if !active_coarse[ni * cv + nj] {
                        active_coarse[ni * cv + nj] = true;
                        worklist.push((ni, nj));
                    }
                };
                if (ci > 0 || wrap_u)
                    && edge_flips(&[
                        (i0, j0),
                        (i0, j0 + 1),
                        (i0, j0 + 2),
                        (i0, j0 + 3),
                        (i0, j0 + 4),
                    ])
                {
                    activate(if ci > 0 { ci - 1 } else { cu - 1 }, cj);
                }
                if (ci + 1 < cu || wrap_u)
                    && edge_flips(&[
                        (i0 + 4, j0),
                        (i0 + 4, j0 + 1),
                        (i0 + 4, j0 + 2),
                        (i0 + 4, j0 + 3),
                        (i0 + 4, j0 + 4),
                    ])
                {
                    activate(if ci + 1 < cu { ci + 1 } else { 0 }, cj);
                }
                if (cj > 0 || wrap_v)
                    && edge_flips(&[
                        (i0, j0),
                        (i0 + 1, j0),
                        (i0 + 2, j0),
                        (i0 + 3, j0),
                        (i0 + 4, j0),
                    ])
                {
                    activate(ci, if cj > 0 { cj - 1 } else { cv - 1 });
                }
                if (cj + 1 < cv || wrap_v)
                    && edge_flips(&[
                        (i0, j0 + 4),
                        (i0 + 1, j0 + 4),
                        (i0 + 2, j0 + 4),
                        (i0 + 3, j0 + 4),
                        (i0 + 4, j0 + 4),
                    ])
                {
                    activate(ci, if cj + 1 < cv { cj + 1 } else { 0 });
                }
            }
        } else {
            active_coarse.fill(true);
            for i in 0..=nu {
                for j in 0..=nv {
                    eval_at(i, j, &mut f_grid, &mut valid_grid, &mut eval_grid);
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
                    f_grid[i * stride_v + j],
                    f_grid[(i + 1) * stride_v + j],
                ),
                SilhouetteGridEdge::V(i, j) => refine_silhouette_crossing(
                    surface,
                    basis.forward,
                    (us[i], vs[j]),
                    (us[i], vs[j + 1]),
                    f_grid[i * stride_v + j],
                    f_grid[i * stride_v + j + 1],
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

        for ci in 0..cu {
            for cj in 0..cv {
                if !active_coarse[ci * cv + cj] {
                    continue;
                }
                for i in ci * COARSE..(ci + 1) * COARSE {
                    for j in cj * COARSE..(cj + 1) * COARSE {
                        let k0 = i * stride_v + j;
                        let k1 = (i + 1) * stride_v + j;
                        let k2 = (i + 1) * stride_v + (j + 1);
                        let k3 = i * stride_v + (j + 1);
                        if !(valid_grid[k0] && valid_grid[k1] && valid_grid[k2] && valid_grid[k3]) {
                            continue;
                        }
                        let f0 = f_grid[k0];
                        let f1 = f_grid[k1];
                        let f2 = f_grid[k2];
                        let f3 = f_grid[k3];
                        // A flat face perpendicular to the view direction has n·v ≈ 0 across the entire cell;
                        // skip floating-point sign noise on planar patches whose edges are already extracted.
                        if f0.abs().max(f1.abs()).max(f2.abs()).max(f3.abs()) <= 1e-9 {
                            continue;
                        }
                        let b0 = f0 >= 0.0;
                        let b1 = f1 >= 0.0;
                        let b2 = f2 >= 0.0;
                        let b3 = f3 >= 0.0;
                        let mask =
                            (b0 as u8) | ((b1 as u8) << 1) | ((b2 as u8) << 2) | ((b3 as u8) << 3);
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
            }
        }

        if raw_segments.is_empty() {
            return;
        }

        let seg_key = |a: SilhouetteGridEdge, b: SilhouetteGridEdge| {
            if a <= b { (a, b) } else { (b, a) }
        };
        let mut visited: BTreeSet<(SilhouetteGridEdge, SilhouetteGridEdge)> = BTreeSet::new();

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
    }

    let has_trim = !face.loops.is_empty();
    // A trimmed face whose trim chart cannot be prepared must not lose all of its silhouettes:
    // keep the domain-bounded chains rather than silently dropping the face.
    let trim_active = has_trim && !uv_chains.is_empty() && face_prep.has_trim();
    let in_face_uv = |uv| face_prep.contains_uv(uv);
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
