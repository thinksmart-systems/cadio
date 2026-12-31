use super::*;

/// Exact analytic rolling-ball cylinder `(origin, axis, radius, sense)`.
pub(super) type AnalyticCyl = (Point3, Vector3, f64, Sense);

pub(super) struct PartedRibbon<'a> {
    pub(super) edge: &'a Edge,
    pub(super) face_a: &'a Face,
    pub(super) face_b: &'a Face,
    pub(super) surf_a: SurfaceDef,
    pub(super) surf_b: SurfaceDef,
    pub(super) closed: bool,
    pub(super) n_a_mid: Vector3,
    pub(super) n_b_mid: Vector3,
    pub(super) n_u: usize,
    pub(super) ctrl_a: Vec<Point3>,
    pub(super) ctrl_b: Vec<Point3>,
    pub(super) ctrl_mid: Vec<Point3>,
    pub(super) w_mid: Vec<f64>,
    pub(super) ribbon_nurbs: NurbsSurface,
    pub(super) g2_sections: Option<Vec<[Point3; 6]>>,
    pub(super) ribbon_surf: SurfaceDef,
    pub(super) rail_a_curve: CurveDef,
    pub(super) rail_b_curve: CurveDef,
    pub(super) seam_a: bool,
    pub(super) seam_b: bool,
    pub(super) kept_a: Face,
    pub(super) kept_b: Face,
    pub(super) sheet_a: Body,
    pub(super) sheet_b: Body,
    pub(super) need_leg_a: [bool; 2],
    pub(super) need_leg_b: [bool; 2],
    pub(super) mid_face_end: [bool; 2],
    /// Exact analytic cylinder when a straight edge between a cylinder and a plane parallel to
    /// its axis is filleted at constant radius (`G1Circular`).
    pub(super) analytic_cyl: Option<AnalyticCyl>,
}

pub(super) fn part_ribbon<'a>(
    body: &'a Body,
    edge_id: EntityId,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<PartedRibbon<'a>, KernelError> {
    use crate::surface_eval::SurfaceEval;

    continuity.validate()?;
    let radius = law.representative();

    let index = body.index();
    let edge = body.edge(edge_id).ok_or(KernelError::Degenerate {
        what: "the blend names an edge this body does not have",
    })?;
    let curve = body
        .curve(edge.curve)
        .ok_or_else(|| refuse(format!("Edge({}) states no curve", edge_id.value())))?
        .clone();
    let faces = index.faces_of_edge(edge_id);
    if faces.len() != 2 {
        return Err(refuse(format!(
            "Edge({}) is bounded by {} faces, expected 2 for a solid blend",
            edge_id.value(),
            faces.len()
        )));
    }
    let face_a = find_face(body, faces[0]).ok_or(KernelError::Degenerate {
        what: "edge references missing face",
    })?;
    let face_b = find_face(body, faces[1]).ok_or(KernelError::Degenerate {
        what: "edge references missing face",
    })?;
    let surf_a = body
        .surface(face_a.surface)
        .ok_or(KernelError::Degenerate {
            what: "face states no surface",
        })?
        .clone();
    let surf_b = body
        .surface(face_b.surface)
        .ok_or(KernelError::Degenerate {
            what: "face states no surface",
        })?
        .clone();

    let (face_a, face_b, surf_a, surf_b) = if matches!(surf_a, SurfaceDef::Plane { .. })
        && !matches!(surf_b, SurfaceDef::Plane { .. })
    {
        (face_b, face_a, surf_b, surf_a)
    } else {
        (face_a, face_b, surf_a, surf_b)
    };

    let closed = edge.vertices[0] == edge.vertices[1]
        || curve.point_at(0.0).distance(curve.point_at(1.0)) <= tolerance.linear() * 16.0;

    // Determine convexity at t = 0.5
    let p_mid = curve.point_at(0.5);
    let t_mid = (curve.point_at(0.501) - curve.point_at(0.499))
        .normalized()
        .ok_or_else(|| {
            refuse(format!(
                "Edge({}) has degenerate tangent at midpoint",
                edge_id.value()
            ))
        })?;
    let proj_a_mid = surf_a
        .closest_point(p_mid, face_a.domain, tolerance.linear())
        .ok_or_else(|| {
            refuse(format!(
                "Edge({}) midpoint cannot be projected onto Face({})",
                edge_id.value(),
                face_a.id.value()
            ))
        })?;
    let proj_b_mid = surf_b
        .closest_point(p_mid, face_b.domain, tolerance.linear())
        .ok_or_else(|| {
            refuse(format!(
                "Edge({}) midpoint cannot be projected onto Face({})",
                edge_id.value(),
                face_b.id.value()
            ))
        })?;
    let n_a_mid =
        outward_normal_at(&surf_a, face_a.sense, proj_a_mid.u, proj_a_mid.v).ok_or_else(|| {
            refuse(format!(
                "Face({}) has degenerate normal at Edge({})",
                face_a.id.value(),
                edge_id.value()
            ))
        })?;
    let n_b_mid =
        outward_normal_at(&surf_b, face_b.sense, proj_b_mid.u, proj_b_mid.v).ok_or_else(|| {
            refuse(format!(
                "Face({}) has degenerate normal at Edge({})",
                face_b.id.value(),
                edge_id.value()
            ))
        })?;
    let perp_a = n_a_mid.cross(t_mid).normalized().ok_or_else(|| {
        refuse(format!(
            "Edge({}) tangent is parallel to Face({}) normal",
            edge_id.value(),
            face_a.id.value()
        ))
    })?;
    let step = (radius * 0.05).max(tolerance.linear() * 64.0);
    let in_pos = point_inside_face_uv(
        body,
        face_a,
        &surf_a,
        p_mid + perp_a * step,
        step,
        tolerance,
    );
    let in_neg = point_inside_face_uv(
        body,
        face_a,
        &surf_a,
        p_mid + perp_a * (-step),
        step,
        tolerance,
    );
    let inward_a = match (in_pos, in_neg) {
        (true, false) => perp_a,
        (false, true) => perp_a * -1.0,
        _ => {
            // Fallback: use signed distance check
            if perp_a.dot(n_b_mid) < 0.0 {
                perp_a
            } else {
                perp_a * -1.0
            }
        }
    };
    let convex = inward_a.dot(n_b_mid) < 0.0;
    let sign = if convex { -1.0 } else { 1.0 };

    let uv_a_in = surf_a
        .closest_point(p_mid + inward_a * step, face_a.domain, tolerance.linear())
        .map_or((proj_a_mid.u, proj_a_mid.v), |pr| (pr.u, pr.v));
    let perp_b = n_b_mid.cross(t_mid).normalized().unwrap_or(inward_a * -1.0);
    let in_b_pos = point_inside_face_uv(
        body,
        face_b,
        &surf_b,
        p_mid + perp_b * step,
        step,
        tolerance,
    );
    let in_b_neg = point_inside_face_uv(
        body,
        face_b,
        &surf_b,
        p_mid + perp_b * (-step),
        step,
        tolerance,
    );
    let inward_b = match (in_b_pos, in_b_neg) {
        (true, false) => perp_b,
        (false, true) => perp_b * -1.0,
        _ => {
            if (perp_b.dot(n_a_mid) < 0.0) == convex {
                perp_b
            } else {
                perp_b * -1.0
            }
        }
    };
    let uv_b_in = surf_b
        .closest_point(p_mid + inward_b * step, face_b.domain, tolerance.linear())
        .map_or((proj_b_mid.u, proj_b_mid.v), |pr| (pr.u, pr.v));
    let (eval_surf_a, panel_dom_a) = eval_surface_for_edge(&surf_a, uv_a_in);
    let (eval_surf_b, panel_dom_b) = eval_surface_for_edge(&surf_b, uv_b_in);

    // Sample spine t_k in [0, 1] and solve rolling-ball centre C(t_k) via damped Newton.
    // For open edges, march outward from the interior midpoint so endpoints inherit a warm hint.
    let n_samples = adaptive_spine_samples(|t| curve.point_at(t), Some(law), closed, tolerance);
    let mut centers = vec![Point3::new(0.0, 0.0, 0.0); n_samples + 1];
    let mut qa_pts = vec![Point3::new(0.0, 0.0, 0.0); n_samples + 1];
    let mut qb_pts = vec![Point3::new(0.0, 0.0, 0.0); n_samples + 1];

    let solve_k = |k: usize,
                   c_hint: Option<Point3>|
     -> Result<(Point3, Point3, Point3), KernelError> {
        let t = k as f64 / n_samples as f64;
        let pk = curve.point_at(t);
        let h = 1e-4;
        let tk = if closed {
            let tm = if t - h < 0.0 { t - h + 1.0 } else { t - h };
            let tp = if t + h > 1.0 { t + h - 1.0 } else { t + h };
            (curve.point_at(tp) - curve.point_at(tm)).normalized()
        } else {
            (curve.point_at((t + h).min(1.0)) - curve.point_at((t - h).max(0.0))).normalized()
        }
        .ok_or_else(|| {
            refuse(format!(
                "Edge({}) has degenerate tangent at t={t:.3}",
                edge_id.value()
            ))
        })?;

        let solve_station_on = |sa: &SurfaceDef,
                                sb: &SurfaceDef,
                                r_k: f64,
                                c_hint: Option<Point3>|
         -> Result<(Point3, Point3, Point3), KernelError> {
            let mut c = if let Some(pc) = c_hint {
                pc
            } else {
                let pa0 = sa
                    .closest_point(pk, None, tolerance.linear())
                    .ok_or_else(|| refuse("closest_point failed on face_a"))?;
                let pb0 = sb
                    .closest_point(pk, None, tolerance.linear())
                    .ok_or_else(|| refuse("closest_point failed on face_b"))?;
                let na0 = outward_normal_at(sa, face_a.sense, pa0.u, pa0.v).unwrap_or(n_a_mid);
                let nb0 = outward_normal_at(sb, face_b.sense, pb0.u, pb0.v).unwrap_or(n_b_mid);
                let rows = [
                    [na0.x, na0.y, na0.z, na0.dot(Vector3::from(pk)) + sign * r_k],
                    [nb0.x, nb0.y, nb0.z, nb0.dot(Vector3::from(pk)) + sign * r_k],
                    [tk.x, tk.y, tk.z, tk.dot(Vector3::from(pk))],
                ];
                solve3(rows).ok_or_else(|| {
                    refuse(format!(
                        "Edge({}) has tangent/parallel support surfaces at t={t:.3} (singular vertex)",
                        edge_id.value()
                    ))
                })?
            };

            let mut qa = pk;
            let mut qb = pk;
            let mut converged = false;
            for _iter in 0..24 {
                let pa = sa
                    .closest_point(c, None, tolerance.linear() * 0.01)
                    .ok_or_else(|| refuse("closest_point failed during Newton on face_a"))?;
                let pb = sb
                    .closest_point(c, None, tolerance.linear() * 0.01)
                    .ok_or_else(|| refuse("closest_point failed during Newton on face_b"))?;
                let na = outward_normal_at(sa, face_a.sense, pa.u, pa.v)
                    .ok_or_else(|| refuse("degenerate normal on face_a"))?;
                let nb = outward_normal_at(sb, face_b.sense, pb.u, pb.v)
                    .ok_or_else(|| refuse("degenerate normal on face_b"))?;
                qa = pa.point;
                qb = pb.point;
                let f0 = (c - qa).dot(na) - sign * r_k;
                let f1 = (c - qb).dot(nb) - sign * r_k;
                let f2 = (c - pk).dot(tk);
                let err = f0.abs().max(f1.abs()).max(f2.abs());
                if err <= tolerance.linear() * 1e-2 {
                    converged = true;
                    break;
                }
                let Some(dc) = solve3([
                    [na.x, na.y, na.z, -f0],
                    [nb.x, nb.y, nb.z, -f1],
                    [tk.x, tk.y, tk.z, -f2],
                ]) else {
                    break;
                };
                let delta = Vector3::from(dc);
                let mut alpha = 1.0;
                let mut accepted = false;
                for _ in 0..5 {
                    let cand = c + delta * alpha;
                    if let (Some(pa2), Some(pb2)) = (
                        sa.closest_point(cand, None, tolerance.linear() * 0.01),
                        sb.closest_point(cand, None, tolerance.linear() * 0.01),
                    ) {
                        let na2 = outward_normal_at(sa, face_a.sense, pa2.u, pa2.v).unwrap_or(na);
                        let nb2 = outward_normal_at(sb, face_b.sense, pb2.u, pb2.v).unwrap_or(nb);
                        let e2 = ((cand - pa2.point).dot(na2) - sign * r_k)
                            .abs()
                            .max(((cand - pb2.point).dot(nb2) - sign * r_k).abs())
                            .max((cand - pk).dot(tk).abs());
                        if e2 < err {
                            c = cand;
                            accepted = true;
                            break;
                        }
                    }
                    alpha *= 0.5;
                }
                if !accepted {
                    c = c + delta * 0.25;
                }
            }
            if !converged {
                return Err(refuse(format!(
                    "rolling-ball radius {r_k} failed to converge along Edge({}) at t={t:.3} \
                     (possible radius overflow)",
                    edge_id.value()
                )));
            }
            Ok((c, qa, qb))
        };
        let solve_station =
            |r_k: f64, c_hint: Option<Point3>| -> Result<(Point3, Point3, Point3), KernelError> {
                match solve_station_on(&eval_surf_a, &eval_surf_b, r_k, c_hint) {
                    Ok(sol) => Ok(sol),
                    Err(err) => {
                        if matches!(surf_a, SurfaceDef::Nurbs(_))
                            || matches!(surf_b, SurfaceDef::Nurbs(_))
                        {
                            solve_station_on(&surf_a, &surf_b, r_k, c_hint)
                        } else {
                            Err(err)
                        }
                    }
                }
            };

        if let Some(w) = chord_width {
            let pa0 = eval_surf_a
                .closest_point(pk, None, tolerance.linear())
                .ok_or_else(|| refuse("closest_point failed on face_a"))?;
            let pb0 = eval_surf_b
                .closest_point(pk, None, tolerance.linear())
                .ok_or_else(|| refuse("closest_point failed on face_b"))?;
            let na0 =
                outward_normal_at(&eval_surf_a, face_a.sense, pa0.u, pa0.v).unwrap_or(n_a_mid);
            let nb0 =
                outward_normal_at(&eval_surf_b, face_b.sense, pb0.u, pb0.v).unwrap_or(n_b_mid);
            let sin_half = (0.5 * (1.0 - na0.dot(nb0))).max(1e-6).sqrt();
            let mut r0 = w / (2.0 * sin_half);
            let mut sol0 = solve_station(r0, c_hint)?;
            let mut g0 = sol0.1.distance(sol0.2) - w;
            if g0.abs() > tolerance.linear() * 1e-2 {
                let mut r1 = r0 * 1.02;
                let mut sol1 = solve_station(r1, Some(sol0.0))?;
                let mut g1 = sol1.1.distance(sol1.2) - w;
                let mut converged_w = g1.abs() <= tolerance.linear() * 16.0;
                for _ in 0..16 {
                    if g1.abs() <= tolerance.linear() * 1e-2 || (g1 - g0).abs() <= 1e-14 {
                        sol0 = sol1;
                        converged_w = g1.abs() <= tolerance.linear() * 16.0;
                        break;
                    }
                    let r_next = (r1 - g1 * (r1 - r0) / (g1 - g0)).max(tolerance.linear() * 4.0);
                    r0 = r1;
                    g0 = g1;
                    sol0 = sol1;
                    r1 = r_next;
                    sol1 = solve_station(r1, Some(sol0.0))?;
                    g1 = sol1.1.distance(sol1.2) - w;
                    if g1.abs() <= tolerance.linear() * 1e-2 {
                        sol0 = sol1;
                        converged_w = true;
                        break;
                    }
                }
                if !converged_w && g1.abs() > tolerance.linear() * 16.0 {
                    return Err(refuse(format!(
                        "chordal-width fillet w={w} failed to converge on Edge({}) at t={t:.3}",
                        edge_id.value()
                    )));
                }
            }
            Ok(sol0)
        } else {
            let r_k = law.eval(t);
            solve_station(r_k, c_hint)
        }
    };

    if closed {
        let mut prev_c: Option<Point3> = None;
        for k in 0..=n_samples {
            let pk = curve.point_at(k as f64 / n_samples as f64);
            let c_hint =
                prev_c.map(|pc| pc + (pk - curve.point_at((k - 1) as f64 / n_samples as f64)));
            let (c, qa, qb) = solve_k(k, c_hint)?;
            prev_c = Some(c);
            centers[k] = c;
            qa_pts[k] = qa;
            qb_pts[k] = qb;
        }
    } else {
        let mid_k = n_samples / 2;
        let (c_m, qa_m, qb_m) = solve_k(mid_k, None)?;
        centers[mid_k] = c_m;
        qa_pts[mid_k] = qa_m;
        qb_pts[mid_k] = qb_m;
        let mut prev_c = c_m;
        for k in (mid_k + 1)..=n_samples {
            let pk = curve.point_at(k as f64 / n_samples as f64);
            let c_hint = prev_c + (pk - curve.point_at((k - 1) as f64 / n_samples as f64));
            let (c, qa, qb) = solve_k(k, Some(c_hint))?;
            prev_c = c;
            centers[k] = c;
            qa_pts[k] = qa;
            qb_pts[k] = qb;
        }
        let mut prev_c_rev = c_m;
        for k in (0..mid_k).rev() {
            let pk = curve.point_at(k as f64 / n_samples as f64);
            let c_hint = prev_c_rev + (pk - curve.point_at((k + 1) as f64 / n_samples as f64));
            let (c, qa, qb) = solve_k(k, Some(c_hint))?;
            prev_c_rev = c;
            centers[k] = c;
            qa_pts[k] = qa;
            qb_pts[k] = qb;
        }
    }

    if closed {
        centers[n_samples] = centers[0];
        qa_pts[n_samples] = qa_pts[0];
        qb_pts[n_samples] = qb_pts[0];
    }

    // Fit smooth C^2 cubic contact rails and skin rational quadratic-in-v / cubic-in-u NurbsSurface
    let contact = |t| super::ribbon::station_at(&qa_pts, t, true);
    // If `face_a` has a seam edge touching `edge.vertices[0]`, align `t = 0` of the rails with
    // the point on `qa_pts` where `rail_a` crosses that seam edge so the shortened seam stays on `surf_a`.
    let mut t_shift = 0.0;
    if closed {
        let old_v = edge.vertices[0];
        let seam_other = face_a
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
            .filter_map(|c| body.edge(c.edge))
            .find(|e| e.id != edge_id && e.vertices.contains(&old_v))
            .and_then(|e| {
                let other = if e.vertices[0] == old_v {
                    e.vertices[1]
                } else {
                    e.vertices[0]
                };
                Some((body.vertex(old_v)?.point, body.vertex(other)?.point))
            });
        if let Some((p_old, p_other)) = seam_other
            && let Some(seam_dir) = (p_other - p_old).normalized()
        {
            let line_dist = |p: Point3| -> f64 {
                let v = p - p_old;
                (v - seam_dir * v.dot(seam_dir)).length()
            };
            let mut best_t = 0.0;
            let mut best_d = f64::INFINITY;
            for i in 0..512 {
                let t = i as f64 / 512.0;
                let d = line_dist(contact(t));
                if d < best_d {
                    best_d = d;
                    best_t = t;
                }
            }
            let mut lo = best_t - 1.0 / 512.0;
            let mut hi = best_t + 1.0 / 512.0;
            for _ in 0..32 {
                let m1 = lo + (hi - lo) / 3.0;
                let m2 = hi - (hi - lo) / 3.0;
                let d1 = line_dist(contact(m1));
                let d2 = line_dist(contact(m2));
                if d1 < d2 {
                    hi = m2;
                } else {
                    lo = m1;
                }
            }
            t_shift = (0.5 * (lo + hi)).rem_euclid(1.0);
        }
    }

    let snap_dom_a = panel_dom_a.or(face_a.domain);
    let snap_dom_b = panel_dom_b.or(face_b.domain);
    let ([mut ctrl_a, mut ctrl_b, mut ctrl_c], knots_u) = super::ribbon::fit_contacts(
        [(&surf_a, panel_dom_a), (&surf_b, panel_dom_b)],
        [&qa_pts, &qb_pts, &centers],
        closed,
        t_shift,
        tolerance,
    )?;
    let n_u = ctrl_a.len();
    if !closed {
        if matches!(surf_a, SurfaceDef::Nurbs(_)) {
            ctrl_a[0] = surf_a
                .closest_point(qa_pts[0], snap_dom_a, tolerance.linear())
                .map_or(qa_pts[0], |pr| pr.point);
            ctrl_a[n_u - 1] = surf_a
                .closest_point(qa_pts[n_samples], snap_dom_a, tolerance.linear())
                .map_or(qa_pts[n_samples], |pr| pr.point);
        } else {
            ctrl_a[0] = qa_pts[0];
            ctrl_a[n_u - 1] = qa_pts[n_samples];
        }
        if matches!(surf_b, SurfaceDef::Nurbs(_)) {
            ctrl_b[0] = surf_b
                .closest_point(qb_pts[0], snap_dom_b, tolerance.linear())
                .map_or(qb_pts[0], |pr| pr.point);
            ctrl_b[n_u - 1] = surf_b
                .closest_point(qb_pts[n_samples], snap_dom_b, tolerance.linear())
                .map_or(qb_pts[n_samples], |pr| pr.point);
        } else {
            ctrl_b[0] = qb_pts[0];
            ctrl_b[n_u - 1] = qb_pts[n_samples];
        }
        ctrl_c[0] = centers[0];
        ctrl_c[n_u - 1] = centers[n_samples];
    }
    let rail_a_nurbs =
        cadio_model::NurbsCurve::new(3, ctrl_a.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "failed to construct cubic NURBS contact rail A",
            },
        )?;
    let rail_b_nurbs =
        cadio_model::NurbsCurve::new(3, ctrl_b.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "failed to construct cubic NURBS contact rail B",
            },
        )?;
    let mut ctrl_mid = Vec::with_capacity(n_u);
    let mut w_mid = Vec::with_capacity(n_u);
    for i in 0..n_u {
        let r_i = ctrl_a[i].distance(ctrl_c[i]).max(tolerance.linear());
        let d0 = (ctrl_a[i] - ctrl_c[i]).normalized().unwrap_or(n_a_mid);
        let d2 = (ctrl_b[i] - ctrl_c[i]).normalized().unwrap_or(n_b_mid);
        let cos_half = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let bisector = (d0 + d2).normalized().unwrap_or(d0);
        ctrl_mid.push(ctrl_c[i] + bisector * (r_i / cos_half));
        w_mid.push(continuity.middle_weight(cos_half));
    }
    let (ribbon_nurbs, g2_sections) = match continuity {
        BlendContinuity::G1Circular | BlendContinuity::Conic { .. } => {
            let knots_v = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
            let mut control = Vec::with_capacity(n_u);
            let mut weights = Vec::with_capacity(n_u);
            for i in 0..n_u {
                control.push(vec![ctrl_a[i], ctrl_mid[i], ctrl_b[i]]);
                weights.push(vec![1.0, w_mid[i], 1.0]);
            }
            let surf =
                NurbsSurface::new(3, 2, control, weights, knots_u, knots_v).map_err(|_| {
                    KernelError::Degenerate {
                        what: "rolling-ball NURBS ribbon surface construction failed",
                    }
                })?;
            (surf, None)
        }
        BlendContinuity::G2Curvature => {
            let (surf, secs) = build_g2_ribbon_nurbs(
                &surf_a,
                face_a.sense,
                &surf_b,
                face_b.sense,
                &ctrl_a,
                &ctrl_b,
                &ctrl_c,
                n_a_mid,
                n_b_mid,
                knots_u,
                tolerance,
            )?;
            (surf, Some(secs))
        }
    };
    let ribbon_surf = SurfaceDef::Nurbs(Box::new(ribbon_nurbs.clone()));

    // Parting: build SplitCurves on face_a and face_b and relimit via face_split::split_face
    let ctx = parting::PartingContext::default();
    let dom_a = parting::PartingContext::face_domain(body, face_a);
    let dom_b = parting::PartingContext::face_domain(body, face_b);
    let mut analytic_cyl: Option<AnalyticCyl> = None;
    let (rail_a_curve, rail_b_curve) = if !closed
        && chord_width.is_none()
        && continuity == BlendContinuity::G1Circular
        && matches!(law, RadiusLaw::Constant(_))
        && let Some((o0, axis_u, cyl_r, cyl_sense, qa0, qa1, qb0, qb1)) =
            solve_analytic_parallel_plane_cylinder(
                body,
                edge,
                &curve,
                face_a,
                &surf_a,
                face_b,
                &surf_b,
                p_mid,
                qa_pts[n_samples / 2],
                qb_pts[n_samples / 2],
                convex,
                radius,
                tolerance,
            ) {
        analytic_cyl = Some((o0, axis_u, cyl_r, cyl_sense));
        ctrl_a[0] = qa0;
        ctrl_a[n_u - 1] = qa1;
        ctrl_b[0] = qb0;
        ctrl_b[n_u - 1] = qb1;
        (line_between(qa0, qa1), line_between(qb0, qb1))
    } else {
        (CurveDef::Nurbs(rail_a_nurbs), CurveDef::Nurbs(rail_b_nurbs))
    };
    let pc_a =
        parting::PartingContext::project_curve_pcurve(&surf_a, dom_a, &rail_a_curve, tolerance)
            .ok_or_else(|| {
                refuse(format!(
                    "failed to project parting rail onto Face({})",
                    face_a.id.value()
                ))
            })?;
    let pc_b =
        parting::PartingContext::project_curve_pcurve(&surf_b, dom_b, &rail_b_curve, tolerance)
            .ok_or_else(|| {
                refuse(format!(
                    "failed to project parting rail onto Face({})",
                    face_b.id.value()
                ))
            })?;
    let is_seam_to_seam = |surf: &SurfaceDef, pc: &cadio_model::PCurve| -> bool {
        let (pu, pv) = surf.period();
        let p0 = pc.point_at(0.0);
        let p1 = pc.point_at(1.0);
        pu.is_some_and(|period| (p1.x - p0.x).abs() > 0.5 * period)
            || pv.is_some_and(|period| (p1.y - p0.y).abs() > 0.5 * period)
    };
    let seam_a = closed && is_seam_to_seam(&surf_a, &pc_a);
    let seam_b = closed && is_seam_to_seam(&surf_b, &pc_b);
    let split_a =
        crate::face_split::SplitCurve::new(rail_a_curve.clone(), pc_a.clone(), closed && !seam_a);
    let split_b =
        crate::face_split::SplitCurve::new(rail_b_curve.clone(), pc_b.clone(), closed && !seam_b);

    imported_fillet::check_hole_invasion(
        body,
        face_a,
        &surf_a,
        dom_a,
        edge_id,
        &curve,
        &rail_a_curve,
        radius,
        tolerance,
    )?;
    imported_fillet::check_hole_invasion(
        body,
        face_b,
        &surf_b,
        dom_b,
        edge_id,
        &curve,
        &rail_b_curve,
        radius,
        tolerance,
    )?;

    let mut split_body = body.clone();
    for target_id in [face_a.id, face_b.id] {
        let Some(surf) = find_face(&split_body, target_id)
            .and_then(|f| split_body.surface(f.surface))
            .cloned()
        else {
            continue;
        };
        let dom = find_face(&split_body, target_id)
            .and_then(|f| parting::PartingContext::face_domain(&split_body, f));
        let mut updates: Vec<(usize, usize, cadio_model::PCurve)> = Vec::new();
        if let Some(f) = find_face(&split_body, target_id) {
            for (li, l) in f.loops.iter().enumerate() {
                for (ci, c) in l.coedges.iter().enumerate() {
                    if c.pcurve.is_none()
                        && let Some(e) = split_body.edge(c.edge)
                        && let Some(ec) = split_body.curve(e.curve)
                        && let Some(pc) =
                            parting::PartingContext::project_curve_pcurve(&surf, dom, ec, tolerance)
                    {
                        updates.push((li, ci, pc));
                    }
                }
            }
        }
        if let Some(f) = split_body
            .shells
            .iter_mut()
            .flat_map(|s| s.faces.iter_mut())
            .find(|f| f.id == target_id)
        {
            for (li, ci, pc) in updates {
                f.loops[li].coedges[ci].pcurve = Some(pc);
            }
        }
    }

    let pick_kept_subface = |res: &crate::face_split::FaceSplitResult| -> Option<Face> {
        pick_relimit_subface(res, Some(&curve), p_mid, tolerance.linear())
    };

    // Helper for seam-to-seam periodic face relimitation (when `split_face` cannot split
    // across a periodic seam directly): shorten the seam edge and replace `edge_id` with `rail`.
    let relimit_or_seam = |face: &Face,
                           surf: &SurfaceDef,
                           dom: Option<Domain>,
                           split: &crate::face_split::SplitCurve,
                           rail_curve: &CurveDef,
                           pc: &cadio_model::PCurve,
                           is_seam: bool|
     -> Result<(Face, Option<Body>, [bool; 2]), KernelError> {
        let face_has_seam = {
            let mut seen = BTreeSet::new();
            face.loops
                .iter()
                .flat_map(|l| &l.coedges)
                .any(|c| !seen.insert(c.edge.value()))
        };
        if closed
            && !is_seam
            && !face_has_seam
            && let Some((kept, sheet)) = imported_fillet::try_relimit_internal_hole_loop(
                &split_body,
                face,
                surf,
                dom,
                edge_id,
                rail_curve,
                pc,
                tolerance,
            )
        {
            return Ok((kept, Some(sheet), [false, false]));
        }
        let mut last_relimit_err: Option<String> = None;
        if !is_seam && !face_has_seam {
            match ctx.relimit_face(&split_body, face.id, std::slice::from_ref(split), tolerance) {
                Ok(res) => {
                    if let Some(kept) = pick_kept_subface(&res) {
                        return Ok((kept, Some(res.sheet), [false, false]));
                    }
                    last_relimit_err = Some(format!(
                        "pick_kept_subface None (faces={})",
                        res.face_ids.len()
                    ));
                }
                Err(err) => {
                    last_relimit_err = Some(format!("direct:{err:?}"));
                }
            }
        }
        if !is_seam {
            let mut need_leg = [false, false];
            let mut leg_splits: Vec<crate::face_split::SplitCurve> = Vec::with_capacity(3);
            if !closed {
                let uv_ends: [Option<Point2>; 2] = {
                    let mut ends = [None, None];
                    if let Some(split_f) = find_face(&split_body, face.id) {
                        for c in split_f.loops.iter().flat_map(|l| &l.coedges) {
                            if c.edge == edge_id
                                && let Some(ref epc) = c.pcurve
                            {
                                ends = [Some(epc.point_at(0.0)), Some(epc.point_at(1.0))];
                                break;
                            }
                        }
                    }
                    ends
                };
                let dist_to_other_edges = |q: Point3| -> f64 {
                    let mut best_d = f64::INFINITY;
                    for c in face.loops.iter().flat_map(|l| &l.coedges) {
                        if c.edge == edge_id {
                            continue;
                        }
                        if let Some(e) = body.edge(c.edge)
                            && let Some(ec) = body.curve(e.curve)
                        {
                            for i in 0..=16 {
                                let d = ec.point_at(i as f64 / 16.0).distance(q);
                                best_d = best_d.min(d);
                            }
                        }
                    }
                    best_d
                };
                let point_on_face = |q: Point3| -> bool {
                    if let Some(frame) = frame_of(body, face.id) {
                        return inside_face(body, face.id, frame, q, tolerance.linear() * 32.0);
                    }
                    point_inside_face_uv(body, face, surf, q, tolerance.linear() * 32.0, tolerance)
                };
                let make_leg = |k: usize, u_rail: f64| -> Result<Option<crate::face_split::SplitCurve>, KernelError> {
                    let q_k = rail_curve.point_at(u_rail);
                    let Some(v_k) = body.vertex(edge.vertices[k]) else {
                        return Ok(None);
                    };
                    let p_vk = v_k.point;
                    let v_tol = v_k.tolerance.union(face.tolerance).union(tolerance);
                    let uv_vk = uv_ends[k].unwrap_or_else(|| {
                        use crate::surface_eval::SurfaceEval;
                        surf.closest_point(p_vk, dom, tolerance.linear())
                            .map_or(Point2::new(0.0, 0.0), |pr| Point2::new(pr.u, pr.v))
                    });
                    build_setback_leg_split(
                        surf,
                        dom,
                        p_vk,
                        q_k,
                        uv_vk,
                        pc.point_at(u_rail),
                        v_tol,
                        tolerance,
                    )
                    .map(Some)
                };
                for (k, u_rail) in [(0usize, 0.0), (1usize, 1.0)] {
                    let q_k = rail_curve.point_at(u_rail);
                    if dist_to_other_edges(q_k) > tolerance.linear() * 4.0
                        && point_on_face(q_k)
                        && let Some(leg) = make_leg(k, u_rail)?
                    {
                        need_leg[k] = true;
                        leg_splits.push(leg);
                    }
                }
                if need_leg[0] && need_leg[1] && leg_splits.len() == 2 {
                    let dist_curve_to_other_edges = |cv: &CurveDef, skip_start: bool| -> f64 {
                        let mut best = f64::INFINITY;
                        let start_i = if skip_start { 2 } else { 0 };
                        for i in start_i..=32 {
                            let pt = cv.point_at(i as f64 / 32.0);
                            best = best.min(dist_to_other_edges(pt));
                        }
                        best
                    };
                    let leg0_clear = dist_curve_to_other_edges(&leg_splits[0].curve_3d, true)
                        > tolerance.linear() * 8.0;
                    let rail_clear =
                        dist_curve_to_other_edges(rail_curve, false) > tolerance.linear() * 8.0;
                    let rail_inside = [0.1, 0.25, 0.5, 0.75, 0.9]
                        .into_iter()
                        .all(|t| point_on_face(rail_curve.point_at(t)));
                    let leg1_clear = dist_curve_to_other_edges(&leg_splits[1].curve_3d, true)
                        > tolerance.linear() * 8.0;
                    if leg0_clear && rail_clear && rail_inside && leg1_clear {
                        let mut sheet = split_body.clone();
                        let next_base = first_free_id(&sheet) + 2000;
                        let q0_pt = rail_curve.point_at(0.0);
                        let q1_pt = rail_curve.point_at(1.0);
                        let va0_s = EntityId::new(next_base);
                        let va1_s = EntityId::new(next_base + 1);
                        sheet.vertices.push(Vertex {
                            id: va0_s,
                            point: q0_pt,
                            tolerance,
                        });
                        sheet.vertices.push(Vertex {
                            id: va1_s,
                            point: q1_pt,
                            tolerance,
                        });
                        let mut push_s_edge =
                            |cv: CurveDef, vs: [EntityId; 2], idx_off: u64| -> EntityId {
                                let eid = EntityId::new(next_base + 10 + idx_off);
                                let cref = CurveRef(sheet.curves.len());
                                sheet.curves.push(cv);
                                sheet.edges.push(Edge {
                                    id: eid,
                                    curve: cref,
                                    vertices: vs,
                                    tolerance,
                                });
                                eid
                            };
                        let leg0_e = push_s_edge(
                            leg_splits[0].curve_3d.clone(),
                            [edge.vertices[0], va0_s],
                            0,
                        );
                        let rail_e = push_s_edge(rail_curve.clone(), [va0_s, va1_s], 1);
                        let leg1_e = push_s_edge(
                            leg_splits[1].curve_3d.clone(),
                            [edge.vertices[1], va1_s],
                            2,
                        );
                        let mut new_face = face.clone();
                        let mut replaced = false;
                        for l in &mut new_face.loops {
                            let mut nc = Vec::with_capacity(l.coedges.len() + 2);
                            for c in &l.coedges {
                                if c.edge == edge_id {
                                    replaced = true;
                                    match c.sense {
                                        Sense::Forward => {
                                            nc.push(Coedge {
                                                edge: leg0_e,
                                                sense: Sense::Forward,
                                                pcurve: None,
                                            });
                                            nc.push(Coedge {
                                                edge: rail_e,
                                                sense: Sense::Forward,
                                                pcurve: None,
                                            });
                                            nc.push(Coedge {
                                                edge: leg1_e,
                                                sense: Sense::Reversed,
                                                pcurve: None,
                                            });
                                        }
                                        Sense::Reversed => {
                                            nc.push(Coedge {
                                                edge: leg1_e,
                                                sense: Sense::Forward,
                                                pcurve: None,
                                            });
                                            nc.push(Coedge {
                                                edge: rail_e,
                                                sense: Sense::Reversed,
                                                pcurve: None,
                                            });
                                            nc.push(Coedge {
                                                edge: leg0_e,
                                                sense: Sense::Reversed,
                                                pcurve: None,
                                            });
                                        }
                                    }
                                } else {
                                    nc.push(c.clone());
                                }
                            }
                            l.coedges = nc;
                        }
                        if replaced {
                            return Ok((new_face, Some(sheet), need_leg));
                        }
                    }
                }
                if need_leg[0] || need_leg[1] {
                    let mut ordered_splits = Vec::with_capacity(3);
                    let mut leg_iter = leg_splits.into_iter();
                    if need_leg[0]
                        && let Some(l0) = leg_iter.next()
                    {
                        ordered_splits.push(l0);
                    }
                    ordered_splits.push(split.clone());
                    if need_leg[1]
                        && let Some(l1) = leg_iter.next()
                    {
                        ordered_splits.push(l1);
                    }
                    match ctx.relimit_face(&split_body, face.id, &ordered_splits, tolerance) {
                        Ok(res) => {
                            if let Some(kept) = pick_kept_subface(&res) {
                                return Ok((kept, Some(res.sheet), need_leg));
                            }
                            last_relimit_err = Some(format!(
                                "legs({need_leg:?}):pick_none(faces={})",
                                res.face_ids.len()
                            ));
                        }
                        Err(err) => {
                            if matches!(err, crate::face_split::FaceSplitError::NoOpSplit)
                                && !(need_leg[0] && need_leg[1])
                            {
                                let missing_k = if !need_leg[0] { 0usize } else { 1usize };
                                let missing_u = if missing_k == 0 { 0.0 } else { 1.0 };
                                let q_m = rail_curve.point_at(missing_u);
                                if point_on_face(q_m)
                                    && let Ok(Some(extra_leg)) = make_leg(missing_k, missing_u)
                                {
                                    let mut both_splits = Vec::with_capacity(3);
                                    if missing_k == 0 {
                                        both_splits.push(extra_leg);
                                        both_splits.extend(ordered_splits.iter().cloned());
                                    } else {
                                        both_splits.extend(ordered_splits.iter().cloned());
                                        both_splits.push(extra_leg);
                                    }
                                    if let Ok(res2) = ctx.relimit_face(
                                        &split_body,
                                        face.id,
                                        &both_splits,
                                        tolerance,
                                    ) && let Some(kept2) = pick_kept_subface(&res2)
                                    {
                                        return Ok((kept2, Some(res2.sheet), [true, true]));
                                    }
                                }
                            }
                            last_relimit_err = Some(format!("legs({need_leg:?}):{err:?}"));
                        }
                    }
                }
            }
            if !need_leg[0] && !need_leg[1] {
                match ctx.relimit_face(&split_body, face.id, std::slice::from_ref(split), tolerance)
                {
                    Ok(res) => {
                        if let Some(kept) = pick_kept_subface(&res) {
                            return Ok((kept, Some(res.sheet), [false, false]));
                        }
                        last_relimit_err =
                            Some(format!("noleg:pick_none(faces={})", res.face_ids.len()));
                    }
                    Err(err) => {
                        last_relimit_err = Some(format!("noleg:{err:?}"));
                    }
                }
            }
        }
        if !closed {
            let detail = last_relimit_err.unwrap_or_else(|| "seam_face".to_owned());
            return Err(refuse(format!(
                "parting relimit failed on open Face({}) along Edge({}) [{detail}]",
                face.id.value(),
                edge_id.value()
            )));
        }
        // Seam-to-seam relimit: for a periodic cylinder band with a seam edge, split into 2 closed
        // loops (`[kept_rim]` and `[rail]`) and drop the seam edge so `tessellate::band_rings`
        // stitches the exact `edge_cache` polylines cleanly.
        let mut sheet = split_body.clone();
        let rail_pt = rail_curve.point_at(0.0);
        let new_v = EntityId::new(first_free_id(&sheet) + 1000);
        sheet.vertices.push(Vertex {
            id: new_v,
            point: rail_pt,
            tolerance,
        });
        let new_rail_e = EntityId::new(first_free_id(&sheet) + 1001);
        let rail_cref = CurveRef(sheet.curves.len());
        sheet.curves.push(rail_curve.clone());
        sheet.edges.push(Edge {
            id: new_rail_e,
            curve: rail_cref,
            vertices: [new_v, new_v],
            tolerance,
        });
        let mut new_face = face.clone();
        let mut kept_coedges: Vec<Coedge> = Vec::new();
        for l in &face.loops {
            for c in &l.coedges {
                if c.edge == edge_id {
                    continue;
                }
                if let Some(e) = sheet.edge(c.edge)
                    && e.vertices[0] == e.vertices[1]
                {
                    kept_coedges.push(c.clone());
                }
            }
        }
        if !kept_coedges.is_empty() && face.loops.len() == 1 {
            new_face.loops = vec![
                Loop {
                    coedges: kept_coedges,
                    split: None,
                    internal: false,
                },
                Loop {
                    coedges: vec![Coedge {
                        edge: new_rail_e,
                        sense: Sense::Reversed,
                        pcurve: Some(pc.clone()),
                    }],
                    split: None,
                    internal: false,
                },
            ];
        } else {
            let old_v = edge.vertices[0];
            for l in &mut new_face.loops {
                for c in &mut l.coedges {
                    if c.edge == edge_id {
                        c.edge = new_rail_e;
                        c.pcurve = Some(pc.clone());
                    } else if let Some(idx) = sheet.edges.iter().position(|e| e.id == c.edge) {
                        let mut changed = false;
                        for v in &mut sheet.edges[idx].vertices {
                            if *v == old_v {
                                *v = new_v;
                                changed = true;
                            }
                        }
                        if changed {
                            let [ev0, ev1] = sheet.edges[idx].vertices;
                            let p0 = sheet.vertex(ev0).map(|v| v.point);
                            let p1 = sheet.vertex(ev1).map(|v| v.point);
                            if let (Some(p0), Some(p1)) = (p0, p1) {
                                let cref = CurveRef(sheet.curves.len());
                                sheet.curves.push(line_between(p0, p1));
                                sheet.edges[idx].curve = cref;
                            }
                        }
                    }
                }
            }
        }
        Ok((new_face, Some(sheet), [false, false]))
    };

    let (kept_a, sheet_a_opt, need_leg_a) = relimit_or_seam(
        face_a,
        &surf_a,
        dom_a,
        &split_a,
        &rail_a_curve,
        &pc_a,
        seam_a,
    )?;
    let (kept_b, sheet_b_opt, need_leg_b) = relimit_or_seam(
        face_b,
        &surf_b,
        dom_b,
        &split_b,
        &rail_b_curve,
        &pc_b,
        seam_b,
    )?;
    let (Some(sheet_a), Some(sheet_b)) = (sheet_a_opt, sheet_b_opt) else {
        return Err(KernelError::Degenerate {
            what: "rolling-ball blend missing sheet side",
        });
    };
    let has_surviving_other_edge = |vk: EntityId| -> bool {
        index.edges_of_vertex(vk).iter().any(|&eid| {
            eid != edge_id && {
                let ef = index.faces_of_edge(eid);
                !ef.contains(&face_a.id) && !ef.contains(&face_b.id)
            }
        })
    };
    let mid_face_end = [
        !closed && (need_leg_a[0] || need_leg_b[0] || has_surviving_other_edge(edge.vertices[0])),
        !closed && (need_leg_a[1] || need_leg_b[1] || has_surviving_other_edge(edge.vertices[1])),
    ];

    Ok(PartedRibbon {
        edge,
        face_a,
        face_b,
        surf_a,
        surf_b,
        closed,
        n_a_mid,
        n_b_mid,
        n_u,
        ctrl_a,
        ctrl_b,
        ctrl_mid,
        w_mid,
        ribbon_nurbs,
        g2_sections,
        ribbon_surf,
        rail_a_curve,
        rail_b_curve,
        seam_a,
        seam_b,
        kept_a,
        kept_b,
        sheet_a,
        sheet_b,
        need_leg_a,
        need_leg_b,
        mid_face_end,
        analytic_cyl,
    })
}

/// Closed-form rolling-ball cylinder for a straight edge between a `Cylinder` (`face_a`) and a
/// `Plane` (`face_b`) parallel to the cylinder's axis, filleted at constant `radius`.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn solve_analytic_parallel_plane_cylinder(
    body: &Body,
    edge: &Edge,
    curve: &CurveDef,
    face_a: &Face,
    surf_a: &SurfaceDef,
    face_b: &Face,
    surf_b: &SurfaceDef,
    p_mid: Point3,
    qa_mid_newton: Point3,
    qb_mid_newton: Point3,
    convex: bool,
    radius: f64,
    tolerance: Tolerance,
) -> Option<(Point3, Vector3, f64, Sense, Point3, Point3, Point3, Point3)> {
    let SurfaceDef::Cylinder {
        origin: cyl_origin,
        axis: cyl_axis,
        radius: cyl_radius,
    } = *surf_a
    else {
        return None;
    };
    let SurfaceDef::Plane {
        origin: pl_origin,
        normal: pl_normal,
    } = *surf_b
    else {
        return None;
    };
    let axis_u = cyl_axis.normalized()?;
    let pl_n = pl_normal.normalized()?;
    let ang_tol = tolerance.angular().max(1e-5);
    if pl_n.dot(axis_u).abs() > ang_tol {
        return None;
    }
    let p0 = body.vertex(edge.vertices[0])?.point;
    let p1 = body.vertex(edge.vertices[1])?.point;
    let edge_dir = (p1 - p0).normalized()?;
    if edge_dir.cross(axis_u).length() > ang_tol || !curve_is_straight(curve, tolerance) {
        return None;
    }
    let sign = if convex { -1.0 } else { 1.0 };
    let cyl_side = face_a.sense.sign();
    let pl_out = pl_n * face_b.sense.sign();
    let r_target = cyl_radius + sign * cyl_side * radius;
    if !(r_target.is_finite() && r_target > tolerance.linear()) {
        return None;
    }
    let c_cyl_mid = cyl_origin + axis_u * (p_mid - cyl_origin).dot(axis_u);
    let d_pl = (pl_origin - c_cyl_mid).dot(pl_out) + sign * radius;
    let s_sq = r_target * r_target - d_pl * d_pl;
    if !(s_sq.is_finite() && s_sq > tolerance.linear() * tolerance.linear()) {
        return None;
    }
    let t_pl = axis_u.cross(pl_out).normalized()?;
    let s_mag = s_sq.sqrt();
    let cand_pos = c_cyl_mid + pl_out * d_pl + t_pl * s_mag;
    let cand_neg = c_cyl_mid + pl_out * d_pl + t_pl * (-s_mag);
    let o_mid = if cand_pos.distance(p_mid) <= cand_neg.distance(p_mid) {
        cand_pos
    } else {
        cand_neg
    };
    let u_rad = (o_mid - c_cyl_mid).normalized()?;
    let qa_mid = c_cyl_mid + u_rad * cyl_radius;
    let qb_mid = o_mid + pl_out * (-sign * radius);
    let branch_tol = (radius * 0.05).max(1e-3);
    if qa_mid.distance(qa_mid_newton) > branch_tol || qb_mid.distance(qb_mid_newton) > branch_tol {
        return None;
    }
    let z0 = (p0 - c_cyl_mid).dot(axis_u);
    let z1 = (p1 - c_cyl_mid).dot(axis_u);
    let qa0 = qa_mid + axis_u * z0;
    let qa1 = qa_mid + axis_u * z1;
    let qb0 = qb_mid + axis_u * z0;
    let qb1 = qb_mid + axis_u * z1;
    let o0 = o_mid + axis_u * z0;
    let cyl_sense = if convex {
        Sense::Forward
    } else {
        Sense::Reversed
    };
    Some((o0, axis_u, radius, cyl_sense, qa0, qa1, qb0, qb1))
}

/// Build exact circular end arcs for an analytic cylinder ribbon when both snapped rail endpoints
/// stay within tolerance of the cylinder axis and radius.
pub(super) fn try_analytic_cyl_end_arcs(
    analytic_cyl: Option<AnalyticCyl>,
    pa0_snap: Point3,
    pb0_snap: Point3,
    pa1_snap: Point3,
    pb1_snap: Point3,
    tolerance: Tolerance,
) -> Option<(AnalyticCyl, CurveDef, CurveDef)> {
    let (o0, axis_u, cyl_r, cyl_sense) = analytic_cyl?;
    let c0 = o0 + axis_u * (pa0_snap - o0).dot(axis_u);
    let c1 = o0 + axis_u * (pa1_snap - o0).dot(axis_u);
    let slack = tolerance.linear() * 16.0;
    let ends_ok = (pa0_snap - pb0_snap).dot(axis_u).abs() <= slack
        && (pa1_snap - pb1_snap).dot(axis_u).abs() <= slack
        && (pa0_snap.distance(c0) - cyl_r).abs() <= slack
        && (pb0_snap.distance(c0) - cyl_r).abs() <= slack
        && (pa1_snap.distance(c1) - cyl_r).abs() <= slack
        && (pb1_snap.distance(c1) - cyl_r).abs() <= slack;
    if !ends_ok {
        return None;
    }
    let a0 = arc_between(c0, axis_u, cyl_r, pa0_snap, pb0_snap)?;
    let a1 = arc_between(c1, axis_u, cyl_r, pa1_snap, pb1_snap)?;
    Some(((o0, axis_u, cyl_r, cyl_sense), a0, a1))
}
