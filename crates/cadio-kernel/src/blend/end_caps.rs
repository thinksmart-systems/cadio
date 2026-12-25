use super::*;

/// Build a surface-lying setback split leg connecting boundary point `p_vk` to interior rail
/// endpoint `q_k` on `face`, snapping its pcurve endpoints cleanly to `(uv_vk, uv_qk)`.
pub(super) fn build_setback_leg_split(
    surf: &SurfaceDef,
    dom: Option<Domain>,
    p_vk: Point3,
    q_k: Point3,
    uv_vk: Point2,
    uv_qk: Point2,
    tolerance: Tolerance,
) -> Result<crate::face_split::SplitCurve, KernelError> {
    use crate::surface_eval::SurfaceEval;

    let curve_3d = if matches!(surf, SurfaceDef::Plane { .. }) {
        line_between(p_vk, q_k)
    } else {
        let samples = 16usize;
        let pts: Vec<Point3> = (0..=samples)
            .map(|i| {
                if i == 0 {
                    p_vk
                } else if i == samples {
                    q_k
                } else {
                    let s = i as f64 / samples as f64;
                    let raw = Point3::new(
                        p_vk.x + (q_k.x - p_vk.x) * s,
                        p_vk.y + (q_k.y - p_vk.y) * s,
                        p_vk.z + (q_k.z - p_vk.z) * s,
                    );
                    surf.closest_point(raw, dom, tolerance.linear())
                        .map_or(raw, |pr| pr.point)
                }
            })
            .collect();
        let eval_pts = |u: f64| -> Point3 {
            let scaled = (u.clamp(0.0, 1.0) * samples as f64).min(samples as f64);
            let idx = (scaled.floor() as usize).min(samples - 1);
            let frac = scaled - idx as f64;
            Point3::new(
                pts[idx].x + (pts[idx + 1].x - pts[idx].x) * frac,
                pts[idx].y + (pts[idx + 1].y - pts[idx].y) * frac,
                pts[idx].z + (pts[idx + 1].z - pts[idx].z) * frac,
            )
        };
        let mut fit_spans = 1usize;
        let mut ctrl = fit_uniform_cubic(eval_pts, fit_spans)?;
        ctrl[0] = p_vk;
        if let Some(last) = ctrl.last_mut() {
            *last = q_k;
        }
        let mut nurbs = cadio_model::NurbsCurve::new(
            3,
            ctrl,
            vec![1.0; fit_spans + 3],
            uniform_cubic_knots(fit_spans),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to construct setback leg NURBS curve",
        })?;
        let mut max_err = 0.0_f64;
        for i in 1..samples {
            let p = nurbs.point_at(i as f64 / samples as f64);
            let d = surf
                .closest_point(p, dom, tolerance.linear())
                .map_or(0.0, |pr| pr.point.distance(p));
            max_err = max_err.max(d);
        }
        if max_err > tolerance.linear() * 0.5 {
            fit_spans = 4;
            let mut ctrl4 = fit_uniform_cubic(eval_pts, fit_spans)?;
            ctrl4[0] = p_vk;
            if let Some(last) = ctrl4.last_mut() {
                *last = q_k;
            }
            nurbs = cadio_model::NurbsCurve::new(
                3,
                ctrl4,
                vec![1.0; fit_spans + 3],
                uniform_cubic_knots(fit_spans),
            )
            .map_err(|_| KernelError::Degenerate {
                what: "failed to refine setback leg NURBS curve",
            })?;
        }
        CurveDef::Nurbs(nurbs)
    };
    let mut pc = parting::PartingContext::project_curve_pcurve(surf, dom, &curve_3d, tolerance)
        .ok_or_else(|| refuse("failed to project setback leg onto face surface"))?;
    if let cadio_model::PCurve::Line2 { from, to } = &mut pc {
        *from = uv_vk;
        *to = uv_qk;
    } else if let cadio_model::PCurve::Nurbs2(spline) = &mut pc
        && spline.control.len() >= 2
    {
        if spline.control[0].distance(uv_vk) <= tolerance.linear() * 64.0 + 1e-4 {
            spline.control[0] = uv_vk;
        }
        let last = spline.control.len() - 1;
        if spline.control[last].distance(uv_qk) <= tolerance.linear() * 64.0 + 1e-4 {
            spline.control[last] = uv_qk;
        }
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
    for (c, (uv0, uv1, curve_3d)) in coedges.iter_mut().zip(uv_runs) {
        let (from, to) = match c.sense {
            Sense::Forward => (uv0, uv1),
            Sense::Reversed => (uv1, uv0),
        };
        let cand = cadio_model::PCurve::Line2 { from, to };
        if crate::pcurve::agrees(&surf_def, curve_3d, &cand, sink.tolerance.linear()) {
            c.pcurve = Some(cand);
        } else {
            c.pcurve = None;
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
