use super::*;

/// Build a surface-lying setback split leg connecting boundary point `p_vk` to interior rail
/// endpoint `q_k` on `face`, snapping its pcurve endpoints cleanly to `(uv_vk, uv_qk)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_setback_leg_split(
    surf: &SurfaceDef,
    dom: Option<Domain>,
    p_vk: Point3,
    q_k: Point3,
    uv_vk: Point2,
    uv_qk: Point2,
    v_tol: Tolerance,
    tolerance: Tolerance,
) -> Result<crate::face_split::SplitCurve, KernelError> {
    use crate::surface_eval::SurfaceEval;

    // Ensure `uv_vk` accurately maps to `p_vk` and unwrap periodic coordinates to the same
    // branch as `uv_qk` so linear UV interpolation takes the short geodesic instead of wrapping
    // a full period around a cylinder/torus.
    let mut uv_vk = uv_vk;
    if surf.eval(uv_vk.x, uv_vk.y).point.distance(p_vk) > tolerance.linear()
        && let Some(pr) = surf.closest_point(p_vk, dom, tolerance.linear())
    {
        uv_vk = Point2::new(pr.u, pr.v);
    }
    let (pu, pv) = surf.period();
    if let Some(p) = pu {
        while uv_vk.x - uv_qk.x > 0.5 * p {
            uv_vk.x -= p;
        }
        while uv_qk.x - uv_vk.x > 0.5 * p {
            uv_vk.x += p;
        }
    }
    if let Some(p) = pv {
        while uv_vk.y - uv_qk.y > 0.5 * p {
            uv_vk.y -= p;
        }
        while uv_qk.y - uv_vk.y > 0.5 * p {
            uv_vk.y += p;
        }
    }

    // Keep endpoints strictly on `surf` when an imported vertex carries a coarser tolerance than
    // `tolerance` so the split leg satisfies `pcurve::agrees` at `tolerance` while remaining within
    // the vertex's stated tolerance `v_tol`.
    let end_admit = v_tol.linear().max(tolerance.linear() * 16.0);
    let eval_start = surf.eval(uv_vk.x, uv_vk.y).point;
    let p_start = if eval_start.distance(p_vk) <= tolerance.linear() * 0.5 {
        p_vk
    } else if eval_start.distance(p_vk) <= end_admit {
        eval_start
    } else {
        p_vk
    };
    let eval_end = surf.eval(uv_qk.x, uv_qk.y).point;
    let p_end = if eval_end.distance(q_k) <= tolerance.linear() * 0.5 {
        q_k
    } else if eval_end.distance(q_k) <= end_admit {
        eval_end
    } else {
        q_k
    };

    let mut uv_chord_ok = false;
    let curve_3d = if matches!(surf, SurfaceDef::Plane { .. }) {
        line_between(p_start, p_end)
    } else {
        let chord_len = p_start.distance(p_end);
        let mid_eval = surf
            .eval(0.5 * (uv_vk.x + uv_qk.x), 0.5 * (uv_vk.y + uv_qk.y))
            .point;
        let uv_ends_fit = eval_start.distance(p_start) <= tolerance.linear()
            && eval_end.distance(p_end) <= tolerance.linear()
            && mid_eval.distance(p_start.midpoint(p_end))
                <= chord_len * 1.5 + tolerance.linear() * 16.0;
        let line_pc = cadio_model::PCurve::Line2 {
            from: uv_vk,
            to: uv_qk,
        };
        uv_chord_ok = uv_ends_fit;
        let eval_path = |u: f64| -> Point3 {
            let s = u.clamp(0.0, 1.0);
            if s <= 1e-12 {
                p_start
            } else if s >= 1.0 - 1e-12 {
                p_end
            } else if uv_ends_fit {
                let uu = uv_vk.x + (uv_qk.x - uv_vk.x) * s;
                let vv = uv_vk.y + (uv_qk.y - uv_vk.y) * s;
                surf.eval(uu, vv).point
            } else {
                let raw = Point3::new(
                    p_start.x + (p_end.x - p_start.x) * s,
                    p_start.y + (p_end.y - p_start.y) * s,
                    p_start.z + (p_end.z - p_start.z) * s,
                );
                surf.closest_point(raw, dom, tolerance.linear())
                    .map_or(raw, |pr| pr.point)
            }
        };
        let mut nurbs = None;
        for fit_spans in [1usize, 4, 12, 24] {
            let mut ctrl = fit_uniform_cubic(eval_path, fit_spans)?;
            ctrl[0] = p_start;
            if let Some(last) = ctrl.last_mut() {
                *last = p_end;
            }
            let cand = cadio_model::NurbsCurve::new(
                3,
                ctrl,
                vec![1.0; fit_spans + 3],
                uniform_cubic_knots(fit_spans),
            )
            .map_err(|_| KernelError::Degenerate {
                what: "failed to construct setback leg NURBS curve",
            })?;
            let cand_def = CurveDef::Nurbs(cand.clone());
            let ok = if uv_ends_fit {
                crate::pcurve::agrees(surf, &cand_def, &line_pc, tolerance.linear() * 0.5)
            } else {
                (1..24).all(|i| {
                    let p = cand.point_at(i as f64 / 24.0);
                    surf.closest_point(p, dom, tolerance.linear())
                        .is_some_and(|pr| pr.point.distance(p) <= tolerance.linear() * 0.5)
                })
            };
            nurbs = Some(cand);
            if ok {
                break;
            }
        }
        CurveDef::Nurbs(nurbs.ok_or(KernelError::Degenerate {
            what: "failed to construct setback leg NURBS curve",
        })?)
    };
    let mut pc = if uv_chord_ok {
        let cand = cadio_model::PCurve::Line2 {
            from: uv_vk,
            to: uv_qk,
        };
        if crate::pcurve::agrees(surf, &curve_3d, &cand, tolerance.linear()) {
            cand
        } else {
            parting::PartingContext::project_curve_pcurve(surf, dom, &curve_3d, tolerance)
                .ok_or_else(|| refuse("failed to project setback leg onto face surface"))?
        }
    } else {
        parting::PartingContext::project_curve_pcurve(surf, dom, &curve_3d, tolerance)
            .ok_or_else(|| refuse("failed to project setback leg onto face surface"))?
    };
    // Only snap pcurve endpoints when the snapped pcurve preserves exact `pcurve::agrees`.
    let snap_tol = tolerance.linear() * 64.0 + 1e-4;
    let mut snapped = pc.clone();
    if let cadio_model::PCurve::Line2 { from, to } = &mut snapped {
        if from.distance(uv_vk) <= snap_tol {
            *from = uv_vk;
        }
        if to.distance(uv_qk) <= snap_tol {
            *to = uv_qk;
        }
    } else if let cadio_model::PCurve::Nurbs2(spline) = &mut snapped
        && spline.control.len() >= 2
    {
        if spline.control[0].distance(uv_vk) <= snap_tol {
            spline.control[0] = uv_vk;
        }
        let last = spline.control.len() - 1;
        if spline.control[last].distance(uv_qk) <= snap_tol {
            spline.control[last] = uv_qk;
        }
    }
    if crate::pcurve::agrees(surf, &curve_3d, &snapped, tolerance.linear()) {
        pc = snapped;
    }
    Ok(crate::face_split::SplitCurve::new(curve_3d, pc, false))
}

/// Construct a planar or non-degenerate rational cubic Bézier triangle surface closing a 3-edge
/// setback cap around `(v_k, va_k, vb_k)`, oriented opposite to `ribbon` along `end_arc`.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_triangular_setback_cap_face(
    sink: &mut Sink,
    p_vk: Point3,
    pa_k: Point3,
    pb_k: Point3,
    leg_a: (&CurveDef, Coedge, bool),
    end_arc: (&CurveDef, Coedge),
    leg_b: (&CurveDef, Coedge, bool),
) -> Result<Face, KernelError> {
    let flip_cap = end_arc.1.sense == Sense::Reversed;
    let cap_n = if !flip_cap {
        (pa_k - p_vk).cross(pb_k - p_vk)
    } else {
        (pb_k - p_vk).cross(pa_k - p_vk)
    }
    .normalized()
    .ok_or(KernelError::Degenerate {
        what: "triangular setback cap vertices are collinear",
    })?;
    let mut max_plane_dev = 0.0_f64;
    for curve in [leg_a.0, end_arc.0, leg_b.0] {
        for s in [0.25, 0.5, 0.75] {
            let dev = ((curve.point_at(s) - p_vk).dot(cap_n)).abs();
            max_plane_dev = max_plane_dev.max(dev);
        }
    }
    let mut coedges = if !flip_cap {
        vec![leg_a.1, end_arc.1, leg_b.1]
    } else {
        let mut lb = leg_b.1;
        lb.sense = lb.sense.flipped();
        let mut la = leg_a.1;
        la.sense = la.sense.flipped();
        vec![lb, end_arc.1, la]
    };
    if max_plane_dev <= sink.tolerance.linear() * 0.5 {
        let frame = Frame::of(p_vk, cap_n).ok_or(KernelError::Degenerate {
            what: "triangular setback cap has degenerate frame",
        })?;
        for c in &mut coedges {
            c.pcurve = None;
        }
        let loop_ = Loop {
            coedges,
            split: None,
            internal: false,
        };
        let domain = loop_domain(frame, std::slice::from_ref(&loop_), sink);
        let surface = sink.push_surface(SurfaceDef::plane(p_vk, cap_n));
        let id = sink.builder.id();
        return Ok(Face {
            id,
            surface,
            sense: Sense::Forward,
            loops: vec![loop_],
            domain,
            tolerance: sink.tolerance,
        });
    }

    let to_cubic_h = |curve: &CurveDef, forward: bool| -> [[f64; 4]; 4] {
        let eval_h = |u: f64| -> [f64; 4] {
            let p = curve.point_at(if forward { u } else { 1.0 - u });
            [p.x, p.y, p.z, 1.0]
        };
        if let CurveDef::Nurbs(n) = curve {
            if n.degree == 2 && n.control.len() == 3 {
                let h = |i: usize| -> [f64; 4] {
                    let w = n.weights.get(i).copied().unwrap_or(1.0);
                    let p = n.control[i];
                    [p.x * w, p.y * w, p.z * w, w]
                };
                let (h0, h1, h2) = if forward {
                    (h(0), h(1), h(2))
                } else {
                    (h(2), h(1), h(0))
                };
                let mut c1 = [0.0; 4];
                let mut c2 = [0.0; 4];
                for d in 0..4 {
                    c1[d] = (h0[d] + 2.0 * h1[d]) / 3.0;
                    c2[d] = (2.0 * h1[d] + h2[d]) / 3.0;
                }
                return [h0, c1, c2, h2];
            }
            if n.degree == 3 && n.control.len() == 4 {
                let mut out = [[0.0; 4]; 4];
                for (slot, src) in out.iter_mut().enumerate() {
                    let idx = if forward { slot } else { 3 - slot };
                    let w = n.weights.get(idx).copied().unwrap_or(1.0);
                    let p = n.control[idx];
                    *src = [p.x * w, p.y * w, p.z * w, w];
                }
                return out;
            }
        }
        let f0 = eval_h(0.0);
        let f1 = eval_h(1.0 / 3.0);
        let f2 = eval_h(2.0 / 3.0);
        let f3 = eval_h(1.0);
        let mut p1 = [0.0; 4];
        let mut p2 = [0.0; 4];
        for d in 0..4 {
            p1[d] = (-5.0 * f0[d] + 18.0 * f1[d] - 9.0 * f2[d] + 2.0 * f3[d]) / 6.0;
            p2[d] = (2.0 * f0[d] - 9.0 * f1[d] + 18.0 * f2[d] - 5.0 * f3[d]) / 6.0;
        }
        [f0, p1, p2, f3]
    };

    // Parameterize triangle `(u, v, w = 1 - u - v)`:
    // `(0,0) = v_k`, `(1,0) = va_k`, `(0,1) = vb_k`
    let a_fwd = leg_a.0.point_at(0.0).distance(p_vk) <= leg_a.0.point_at(1.0).distance(p_vk);
    let b_fwd = leg_b.0.point_at(0.0).distance(p_vk) <= leg_b.0.point_at(1.0).distance(p_vk);
    let c_fwd = end_arc.0.point_at(0.0).distance(pa_k) <= end_arc.0.point_at(1.0).distance(pa_k);
    let a = to_cubic_h(leg_a.0, a_fwd); // v_k -> va_k
    let c = to_cubic_h(end_arc.0, c_fwd); // va_k -> vb_k
    let b = to_cubic_h(leg_b.0, b_fwd); // v_k -> vb_k
    let mut t111 = [0.0; 4];
    for d in 0..4 {
        t111[d] = 0.25 * (a[1][d] + a[2][d] + b[1][d] + b[2][d] + c[1][d] + c[2][d])
            - (a[0][d] + a[3][d] + c[3][d]) / 6.0;
    }
    let eval_tri = |u: f64, v: f64| -> [f64; 4] {
        let w = 1.0 - u - v;
        let terms: [(f64, [f64; 4]); 10] = [
            (w * w * w, a[0]),
            (3.0 * u * w * w, a[1]),
            (3.0 * u * u * w, a[2]),
            (u * u * u, a[3]),
            (3.0 * v * w * w, b[1]),
            (3.0 * v * v * w, b[2]),
            (v * v * v, b[3]),
            (3.0 * u * u * v, c[1]),
            (3.0 * u * v * v, c[2]),
            (6.0 * u * v * w, t111),
        ];
        let mut acc = [0.0; 4];
        for (coeff, pt) in terms {
            for d in 0..4 {
                acc[d] += coeff * pt[d];
            }
        }
        acc
    };
    let invert_1d = |f: [[f64; 4]; 4]| -> [[f64; 4]; 4] {
        let mut p1 = [0.0; 4];
        let mut p2 = [0.0; 4];
        for d in 0..4 {
            p1[d] = (-5.0 * f[0][d] + 18.0 * f[1][d] - 9.0 * f[2][d] + 2.0 * f[3][d]) / 6.0;
            p2[d] = (2.0 * f[0][d] - 9.0 * f[1][d] + 18.0 * f[2][d] - 5.0 * f[3][d]) / 6.0;
        }
        [f[0], p1, p2, f[3]]
    };
    let mut row_bez = [[[0.0; 4]; 4]; 4];
    for (j, slot) in row_bez.iter_mut().enumerate() {
        let v = j as f64 / 3.0;
        let samples = [
            eval_tri(0.0, v),
            eval_tri(1.0 / 3.0, v),
            eval_tri(2.0 / 3.0, v),
            eval_tri(1.0, v),
        ];
        *slot = invert_1d(samples);
    }
    let mut control = vec![vec![Point3::new(0.0, 0.0, 0.0); 4]; 4];
    let mut weights = vec![vec![1.0; 4]; 4];
    for i in 0..4 {
        let col = invert_1d([row_bez[0][i], row_bez[1][i], row_bez[2][i], row_bez[3][i]]);
        for j in 0..4 {
            let w = col[j][3];
            if !(w.is_finite() && w > 1e-4) {
                return Err(KernelError::Degenerate {
                    what: "triangular setback cap NURBS weight became non-positive",
                });
            }
            control[i][j] = Point3::new(col[j][0] / w, col[j][1] / w, col[j][2] / w);
            weights[i][j] = w;
        }
    }
    let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let nurbs = NurbsSurface::new(3, 3, control, weights, knots.clone(), knots).map_err(|_| {
        KernelError::Degenerate {
            what: "triangular setback cap NURBS surface construction failed",
        }
    })?;
    let surf_def = SurfaceDef::Nurbs(Box::new(nurbs));
    let build_coons_surface = |spans: usize| -> Result<SurfaceDef, KernelError> {
        let eval_a = |u: f64| -> Point3 { leg_a.0.point_at(if a_fwd { u } else { 1.0 - u }) };
        let eval_b = |v: f64| -> Point3 { leg_b.0.point_at(if b_fwd { v } else { 1.0 - v }) };
        let eval_c = |t: f64| -> Point3 { end_arc.0.point_at(if c_fwd { t } else { 1.0 - t }) };
        let p0 = eval_a(0.0).midpoint(eval_b(0.0));
        let pa = eval_a(1.0).midpoint(eval_c(0.0));
        let pb = eval_b(1.0).midpoint(eval_c(1.0));
        let lerp = |p: Point3, q: Point3, s: f64| -> Point3 {
            Point3::new(
                p.x + (q.x - p.x) * s,
                p.y + (q.y - p.y) * s,
                p.z + (q.z - p.z) * s,
            )
        };
        let delta_a = |u: f64| -> Vector3 { eval_a(u) - lerp(p0, pa, u) };
        let delta_b = |v: f64| -> Vector3 { eval_b(v) - lerp(p0, pb, v) };
        let delta_c = |t: f64| -> Vector3 { eval_c(t) - lerp(pa, pb, t) };
        let delta_tri = |u: f64, v: f64| -> Vector3 {
            let w = (1.0 - u - v).max(0.0);
            let wa = if 1.0 - u > 1e-9 {
                (w / (1.0 - u)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let wb = if 1.0 - v > 1e-9 {
                (w / (1.0 - v)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let uv_sum = u + v;
            let tc = if uv_sum > 1e-9 {
                (v / uv_sum).clamp(0.0, 1.0)
            } else {
                0.0
            };
            delta_a(u) * wa + delta_b(v) * wb + delta_c(tc) * uv_sum.clamp(0.0, 1.0)
        };
        let eval_coons = |u: f64, v: f64| -> Point3 {
            let u = u.clamp(0.0, 1.0);
            let v = v.clamp(0.0, 1.0);
            let base = Point3::new(
                p0.x + (pa.x - p0.x) * u + (pb.x - p0.x) * v,
                p0.y + (pa.y - p0.y) * u + (pb.y - p0.y) * v,
                p0.z + (pa.z - p0.z) * u + (pb.z - p0.z) * v,
            );
            let disp = if u + v <= 1.0 + 1e-12 {
                delta_tri(u, v)
            } else {
                let tc = (0.5 * (1.0 - u + v)).clamp(0.0, 1.0);
                delta_c(tc) * 2.0 - delta_tri(1.0 - v, 1.0 - u)
            };
            base + disp
        };
        let n_ctrl = spans + 3;
        let knots = uniform_cubic_knots(spans);
        let greville: Vec<f64> = (0..n_ctrl)
            .map(|k| (knots[k + 1] + knots[k + 2] + knots[k + 3]) / 3.0)
            .collect();
        // Exact tensor-product Greville interpolation: fit each `u`-row at `v = greville[j]`,
        // then fit each `v`-column through `row_ctrls[j][i]` at `v = greville[j]`.
        let mut row_ctrls: Vec<Vec<Point3>> = Vec::with_capacity(n_ctrl);
        for &vj in &greville {
            let row = fit_uniform_cubic(|u| eval_coons(u, vj), spans)?;
            row_ctrls.push(row);
        }
        let mut control = vec![vec![Point3::new(0.0, 0.0, 0.0); n_ctrl]; n_ctrl];
        for i in 0..n_ctrl {
            let col = fit_uniform_cubic(
                |t| {
                    let j = greville
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| (*a - t).abs().total_cmp(&(*b - t).abs()))
                        .map_or(0, |(idx, _)| idx);
                    row_ctrls[j][i]
                },
                spans,
            )?;
            control[i][..n_ctrl].copy_from_slice(&col[..n_ctrl]);
        }
        let weights = vec![vec![1.0; n_ctrl]; n_ctrl];
        let nurbs =
            NurbsSurface::new(3, 3, control, weights, knots.clone(), knots).map_err(|_| {
                KernelError::Degenerate {
                    what: "triangular setback cap Coons NURBS construction failed",
                }
            })?;
        Ok(SurfaceDef::Nurbs(Box::new(nurbs)))
    };

    let uv_runs = if !flip_cap {
        [
            (Point2::new(0.0, 0.0), Point2::new(1.0, 0.0), leg_a.0),
            (Point2::new(1.0, 0.0), Point2::new(0.0, 1.0), end_arc.0),
            (Point2::new(0.0, 1.0), Point2::new(0.0, 0.0), leg_b.0),
        ]
    } else {
        [
            (Point2::new(0.0, 0.0), Point2::new(0.0, 1.0), leg_b.0),
            (Point2::new(0.0, 1.0), Point2::new(1.0, 0.0), end_arc.0),
            (Point2::new(1.0, 0.0), Point2::new(0.0, 0.0), leg_a.0),
        ]
    };
    let tri_dom = Domain::new(0.0, 1.0, 0.0, 1.0);
    type AttachError = (usize, f64, f64, f64);
    let attach_pcurves = |surf_cand: &SurfaceDef,
                          coedges_cand: &mut [Coedge]|
     -> Result<Vec<(EntityId, f64)>, AttachError> {
        let mut edge_tol_bumps: Vec<(EntityId, f64)> = Vec::new();
        for (idx, (c, (uv0, uv1, curve_3d))) in coedges_cand.iter_mut().zip(uv_runs).enumerate() {
            let (edge_tol, v_tol) = sink.edges.iter().find(|e| e.id == c.edge).map_or(
                (sink.tolerance.linear(), sink.tolerance.linear()),
                |e| {
                    let vt = e
                        .vertices
                        .iter()
                        .filter_map(|&vid| sink.vertices.iter().find(|v| v.id == vid))
                        .map(|v| v.tolerance.linear())
                        .fold(e.tolerance.linear(), f64::max);
                    (
                        e.tolerance.linear().max(sink.tolerance.linear()),
                        vt.max(sink.tolerance.linear()),
                    )
                },
            );
            let (from, to) = match c.sense {
                Sense::Forward => (uv0, uv1),
                Sense::Reversed => (uv1, uv0),
            };
            let cand = cadio_model::PCurve::Line2 { from, to };
            if crate::pcurve::agrees(surf_cand, curve_3d, &cand, edge_tol) {
                c.pcurve = Some(cand);
            } else if let Some(proj) = parting::PartingContext::project_curve_pcurve(
                surf_cand,
                Some(tri_dom),
                curve_3d,
                sink.tolerance,
            ) && crate::pcurve::agrees(surf_cand, curve_3d, &proj, edge_tol)
            {
                c.pcurve = Some(proj);
            } else {
                use crate::surface_eval::SurfaceEval;
                let (max_d, worst_t) = (0..=4)
                    .map(|k| {
                        let t = k as f64 / 4.0;
                        let uv = cand.point_at(t);
                        (
                            surf_cand
                                .eval(uv.x, uv.y)
                                .point
                                .distance(curve_3d.point_at(t)),
                            t,
                        )
                    })
                    .fold(
                        (0.0_f64, 0.0_f64),
                        |acc, item| {
                            if item.0 > acc.0 { item } else { acc }
                        },
                    );
                let needed = max_d * 1.05;
                if max_d.is_finite()
                    && needed <= v_tol
                    && crate::pcurve::agrees(surf_cand, curve_3d, &cand, needed)
                {
                    c.pcurve = Some(cand);
                    edge_tol_bumps.push((c.edge, needed));
                } else {
                    return Err((idx, max_d, v_tol, worst_t));
                }
            }
        }
        Ok(edge_tol_bumps)
    };

    let mut chosen_surf: Option<SurfaceDef> = None;
    let mut chosen_bumps: Vec<(EntityId, f64)> = Vec::new();
    let mut last_err: Option<(usize, f64, f64, f64)> = None;
    let mut cand_surfs: Vec<SurfaceDef> = vec![surf_def];
    for spans in [4usize, 8] {
        if let Ok(s) = build_coons_surface(spans) {
            cand_surfs.push(s);
        }
    }
    for s in cand_surfs {
        let mut try_coedges = coedges.clone();
        match attach_pcurves(&s, &mut try_coedges) {
            Ok(bumps) => {
                coedges = try_coedges;
                chosen_surf = Some(s);
                chosen_bumps = bumps;
                break;
            }
            Err(e) => {
                last_err = Some(e);
            }
        }
    }
    let Some(surf_def) = chosen_surf else {
        let (idx, err_d, vt, wt) = last_err.unwrap_or((0, f64::INFINITY, 0.0, 0.0));
        let ea0 = leg_a.0.point_at(if a_fwd { 0.0 } else { 1.0 });
        let ea1 = leg_a.0.point_at(if a_fwd { 1.0 } else { 0.0 });
        let eb0 = leg_b.0.point_at(if b_fwd { 0.0 } else { 1.0 });
        let eb1 = leg_b.0.point_at(if b_fwd { 1.0 } else { 0.0 });
        let ec0 = end_arc.0.point_at(if c_fwd { 0.0 } else { 1.0 });
        let ec1 = end_arc.0.point_at(if c_fwd { 1.0 } else { 0.0 });
        let d0 = ea0.distance(eb0);
        let da = ea1.distance(ec0);
        let db = eb1.distance(ec1);
        return Err(refuse(format!(
            "triangular setback cap boundary curve #{idx} leaves the fitted cap patch (err={err_d:.3e}@{wt:.2}, vtol={vt:.3e}, gaps=({d0:.2e},{da:.2e},{db:.2e}))"
        )));
    };
    for (eid, needed) in chosen_bumps {
        if let Some(edge) = sink.edges.iter_mut().find(|e| e.id == eid)
            && needed > edge.tolerance.linear()
            && let Some(t) = edge.tolerance.with_linear(needed)
        {
            edge.tolerance = t;
        }
    }
    let cap_sense = if crate::surface_eval::SurfaceEval::eval(&surf_def, 1.0 / 3.0, 1.0 / 3.0)
        .normal
        .dot(cap_n)
        >= 0.0
    {
        Sense::Forward
    } else {
        Sense::Reversed
    };
    let surface = sink.push_surface(surf_def);
    let id = sink.builder.id();
    Ok(Face {
        id,
        surface,
        sense: cap_sense,
        loops: vec![Loop {
            coedges,
            split: None,
            internal: false,
        }],
        domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance: sink.tolerance,
    })
}
