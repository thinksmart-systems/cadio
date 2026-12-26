use super::*;

pub(super) struct RibbonSolved {
    pub(super) edge_id: EntityId,
    pub(super) face_a: Face,
    pub(super) face_b: Face,
    pub(super) surf_a: SurfaceDef,
    pub(super) surf_b: SurfaceDef,
    pub(super) n_a_mid: Vector3,
    pub(super) n_b_mid: Vector3,
    pub(super) convex: bool,
    pub(super) closed: bool,
    pub(super) p_mid: Point3,
    pub(super) centers: Vec<Point3>,
    pub(super) qa_pts: Vec<Point3>,
    pub(super) qb_pts: Vec<Point3>,
    pub(super) radii: Vec<f64>,
    pub(super) ctrl_a: Vec<Point3>,
    pub(super) ctrl_b: Vec<Point3>,
    pub(super) ctrl_mid: Vec<Point3>,
    pub(super) w_mid: Vec<f64>,
    pub(super) rail_a_curve: CurveDef,
    pub(super) rail_b_curve: CurveDef,
    pub(super) ribbon_nurbs: NurbsSurface,
    pub(super) g2_sections: Option<Vec<[Point3; 6]>>,
}

pub(super) fn solve_ribbon_data(
    body: &Body,
    edge_id: EntityId,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<RibbonSolved, KernelError> {
    solve_ribbon_data_with_continuity(
        body,
        edge_id,
        law,
        chord_width,
        BlendContinuity::G1Circular,
        tolerance,
    )
}

pub(super) fn solve_ribbon_data_with_continuity(
    body: &Body,
    edge_id: EntityId,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<RibbonSolved, KernelError> {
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
    let face_a = find_face(body, faces[0])
        .ok_or(KernelError::Degenerate {
            what: "edge references missing face",
        })?
        .clone();
    let face_b = find_face(body, faces[1])
        .ok_or(KernelError::Degenerate {
            what: "edge references missing face",
        })?
        .clone();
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
    let p_mid = curve.point_at(0.5);
    let t_mid = (curve.point_at(0.501) - curve.point_at(0.499))
        .normalized()
        .ok_or_else(|| refuse(format!("Edge({}) has degenerate tangent", edge_id.value())))?;
    let proj_a_mid = surf_a
        .closest_point(p_mid, face_a.domain, tolerance.linear())
        .ok_or_else(|| refuse("Edge midpoint projection failed on face_a"))?;
    let proj_b_mid = surf_b
        .closest_point(p_mid, face_b.domain, tolerance.linear())
        .ok_or_else(|| refuse("Edge midpoint projection failed on face_b"))?;
    let n_a_mid = outward_normal_at(&surf_a, face_a.sense, proj_a_mid.u, proj_a_mid.v)
        .ok_or_else(|| refuse("degenerate normal on face_a"))?;
    let n_b_mid = outward_normal_at(&surf_b, face_b.sense, proj_b_mid.u, proj_b_mid.v)
        .ok_or_else(|| refuse("degenerate normal on face_b"))?;
    let perp_a = n_a_mid
        .cross(t_mid)
        .normalized()
        .ok_or_else(|| refuse("edge tangent parallel to face_a normal"))?;
    let step = (radius * 0.05).max(tolerance.linear() * 64.0);
    let in_pos = point_inside_face_uv(
        body,
        &face_a,
        &surf_a,
        p_mid + perp_a * step,
        step,
        tolerance,
    );
    let in_neg = point_inside_face_uv(
        body,
        &face_a,
        &surf_a,
        p_mid + perp_a * (-step),
        step,
        tolerance,
    );
    let inward_a = match (in_pos, in_neg) {
        (true, false) => perp_a,
        (false, true) => perp_a * -1.0,
        _ => {
            if perp_a.dot(n_b_mid) < 0.0 {
                perp_a
            } else {
                perp_a * -1.0
            }
        }
    };
    let convex = inward_a.dot(n_b_mid) < 0.0;
    let sign = if convex { -1.0 } else { 1.0 };

    let n_samples = adaptive_spine_samples(|t| curve.point_at(t), Some(law), closed, tolerance);
    let mut centers = Vec::with_capacity(n_samples + 1);
    let mut qa_pts = Vec::with_capacity(n_samples + 1);
    let mut qb_pts = Vec::with_capacity(n_samples + 1);
    let mut radii = Vec::with_capacity(n_samples + 1);
    let mut prev_c: Option<Point3> = None;

    for k in 0..=n_samples {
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

        let solve_station = |r_k: f64,
                             c_hint: Option<Point3>|
         -> Result<(Point3, Point3, Point3), KernelError> {
            let mut c = if let Some(pc) = c_hint {
                pc
            } else {
                let pa0 = surf_a
                    .closest_point(pk, None, tolerance.linear())
                    .ok_or_else(|| refuse("closest_point failed on face_a"))?;
                let pb0 = surf_b
                    .closest_point(pk, None, tolerance.linear())
                    .ok_or_else(|| refuse("closest_point failed on face_b"))?;
                let na0 = outward_normal_at(&surf_a, face_a.sense, pa0.u, pa0.v).unwrap_or(n_a_mid);
                let nb0 = outward_normal_at(&surf_b, face_b.sense, pb0.u, pb0.v).unwrap_or(n_b_mid);
                solve3([
                    [na0.x, na0.y, na0.z, na0.dot(Vector3::from(pk)) + sign * r_k],
                    [nb0.x, nb0.y, nb0.z, nb0.dot(Vector3::from(pk)) + sign * r_k],
                    [tk.x, tk.y, tk.z, tk.dot(Vector3::from(pk))],
                ])
                .ok_or_else(|| refuse("singular rolling-ball station"))?
            };
            let mut qa = pk;
            let mut qb = pk;
            let mut converged = false;
            for _ in 0..24 {
                let pa = surf_a
                    .closest_point(c, None, tolerance.linear() * 0.01)
                    .ok_or_else(|| refuse("closest_point failed during Newton on face_a"))?;
                let pb = surf_b
                    .closest_point(c, None, tolerance.linear() * 0.01)
                    .ok_or_else(|| refuse("closest_point failed during Newton on face_b"))?;
                let na = outward_normal_at(&surf_a, face_a.sense, pa.u, pa.v)
                    .ok_or_else(|| refuse("degenerate normal on face_a"))?;
                let nb = outward_normal_at(&surf_b, face_b.sense, pb.u, pb.v)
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
                        surf_a.closest_point(cand, None, tolerance.linear() * 0.01),
                        surf_b.closest_point(cand, None, tolerance.linear() * 0.01),
                    ) {
                        let na2 =
                            outward_normal_at(&surf_a, face_a.sense, pa2.u, pa2.v).unwrap_or(na);
                        let nb2 =
                            outward_normal_at(&surf_b, face_b.sense, pb2.u, pb2.v).unwrap_or(nb);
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
                    "rolling-ball radius {r_k} failed to converge along Edge({}) at t={t:.3}",
                    edge_id.value()
                )));
            }
            Ok((c, qa, qb))
        };

        let c_hint = prev_c.map(|pc| pc + (pk - curve.point_at((k - 1) as f64 / n_samples as f64)));
        let (r_k, (c, qa, qb)) = if let Some(w) = chord_width {
            let pa0 = surf_a
                .closest_point(pk, None, tolerance.linear())
                .ok_or_else(|| refuse("closest_point failed on face_a"))?;
            let pb0 = surf_b
                .closest_point(pk, None, tolerance.linear())
                .ok_or_else(|| refuse("closest_point failed on face_b"))?;
            let na0 = outward_normal_at(&surf_a, face_a.sense, pa0.u, pa0.v).unwrap_or(n_a_mid);
            let nb0 = outward_normal_at(&surf_b, face_b.sense, pb0.u, pb0.v).unwrap_or(n_b_mid);
            let sin_half = (0.5 * (1.0 - na0.dot(nb0))).max(1e-6).sqrt();
            let mut r0 = w / (2.0 * sin_half);
            let mut sol0 = solve_station(r0, c_hint)?;
            let mut g0 = sol0.1.distance(sol0.2) - w;
            let mut r_final = r0;
            if g0.abs() > tolerance.linear() * 1e-2 {
                let mut r1 = r0 * 1.02;
                let mut sol1 = solve_station(r1, Some(sol0.0))?;
                let mut g1 = sol1.1.distance(sol1.2) - w;
                r_final = r1;
                for _ in 0..16 {
                    if g1.abs() <= tolerance.linear() * 1e-2 || (g1 - g0).abs() <= 1e-14 {
                        sol0 = sol1;
                        r_final = r1;
                        break;
                    }
                    let r_next = (r1 - g1 * (r1 - r0) / (g1 - g0)).max(tolerance.linear() * 4.0);
                    r0 = r1;
                    g0 = g1;
                    sol0 = sol1;
                    r1 = r_next;
                    sol1 = solve_station(r1, Some(sol0.0))?;
                    g1 = sol1.1.distance(sol1.2) - w;
                    r_final = r1;
                    if g1.abs() <= tolerance.linear() * 1e-2 {
                        sol0 = sol1;
                        break;
                    }
                }
            }
            (r_final, sol0)
        } else {
            let r_k = law.eval(t);
            (r_k, solve_station(r_k, c_hint)?)
        };
        prev_c = Some(c);
        centers.push(c);
        qa_pts.push(qa);
        qb_pts.push(qb);
        radii.push(r_k);
    }

    if closed {
        centers[n_samples] = centers[0];
        qa_pts[n_samples] = qa_pts[0];
        qb_pts[n_samples] = qb_pts[0];
        radii[n_samples] = radii[0];
    }

    build_ribbon_from_samples_with_continuity(
        edge_id, face_a, face_b, surf_a, surf_b, n_a_mid, n_b_mid, convex, closed, p_mid, centers,
        qa_pts, qb_pts, radii, continuity, tolerance,
    )
}

// Use four consecutive stations for cubic Lagrange interpolation.
// Projecting linear chords back to a support introduces artificial speed
// changes, even for a constant-speed circular walk.
pub(super) fn station_at(pts: &[Point3], t: f64, closed: bool) -> Point3 {
    let count = pts.len() - 1;
    let (u, [a, b, c, d]) = if closed {
        let x = t.rem_euclid(1.) * count as f64;
        let i = x.floor() as usize;
        (
            x - i as f64,
            [count - 1, 0, 1, 2].map(|k| pts[(i + k) % count]),
        )
    } else {
        let x = t * count as f64;
        let i = (x.floor() as usize).clamp(1, count - 2);
        (x - i as f64, [pts[i - 1], pts[i], pts[i + 1], pts[i + 2]])
    };
    b + (a - b) * (-u * (u - 1.) * (u - 2.) / 6.)
        + (c - b) * (-(u + 1.) * u * (u - 2.) / 2.)
        + (d - b) * ((u + 1.) * u * (u - 1.) / 6.)
}

// The two rails and the spine are the three rows of the same ribbon.
// Interpolation at isolated stations does not bound the error between them.
pub(super) fn fit_contacts(
    supports: [(&SurfaceDef, Option<Domain>); 2],
    samples: [&[Point3]; 3],
    closed: bool,
    shift: f64,
    tolerance: Tolerance,
) -> Result<([Vec<Point3>; 3], Vec<f64>), KernelError> {
    use crate::surface_eval::SurfaceEval;
    if samples.iter().any(|points| points.len() < 4) {
        return Err(refuse("a cubic ribbon needs four rolling-ball stations"));
    }
    let spans = if closed {
        48
    } else {
        (samples[0].len() - 1).clamp(8, 32)
    };
    let tol = tolerance.linear();
    crate::nurbs::fit::cubic(
        spans,
        |t| {
            // Keep the original piecewise walk where the chord is already
            // on the support. A miter can trim its last interval to a tiny
            // fraction of the preceding one. Extrapolating across the new
            // endpoint would reverse the direction of the walk.
            let sample = |pts: &[Point3]| {
                if closed {
                    return station_at(pts, t + shift, true);
                }
                let x = t * (pts.len() - 1) as f64;
                let i = (x.floor() as usize).min(pts.len() - 2);
                pts[i] + (pts[i + 1] - pts[i]) * (x - i as f64)
            };
            let [mut a, mut b, c] = samples.map(sample);
            for ((p, (surface, domain)), pts) in
                [&mut a, &mut b].into_iter().zip(supports).zip(samples)
            {
                let hit = surface.closest_point(*p, domain, tol)?;
                *p = if closed || hit.point.distance(*p) <= tol {
                    hit.point
                } else {
                    surface
                        .closest_point(station_at(pts, t, false), domain, tol)?
                        .point
                };
            }
            Some([a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z])
        },
        |points, knots| {
            let controls = [0, 3, 6].map(|i| {
                points
                    .iter()
                    .map(|p| Point3::new(p[i], p[i + 1], p[i + 2]))
                    .collect::<Vec<_>>()
            });
            let make = |pts: &[Point3]| {
                cadio_model::NurbsCurve::new(3, pts.to_vec(), vec![1.; pts.len()], knots.clone())
                    .ok()
            };
            Some(([make(&controls[0])?, make(&controls[1])?], controls, knots))
        },
        |(curves, _, _), t| {
            curves.iter().zip(supports).all(|(c, (surface, domain))| {
                let p = c.point_at(t);
                surface
                    .closest_point(p, domain, tol)
                    .is_some_and(|hit| p.distance(hit.point) <= tol)
            })
        },
    )
    .map(|(_, points, knots)| (points, knots))
    .ok_or_else(|| refuse("contact rail misses its support between rolling-ball stations"))
}
#[allow(clippy::too_many_arguments)]
pub(super) fn build_ribbon_from_samples_with_continuity(
    edge_id: EntityId,
    face_a: Face,
    face_b: Face,
    surf_a: SurfaceDef,
    surf_b: SurfaceDef,
    n_a_mid: Vector3,
    n_b_mid: Vector3,
    convex: bool,
    closed: bool,
    p_mid: Point3,
    centers: Vec<Point3>,
    qa_pts: Vec<Point3>,
    qb_pts: Vec<Point3>,
    radii: Vec<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<RibbonSolved, KernelError> {
    let n_samples = qa_pts.len() - 1;
    let ([mut ctrl_a, mut ctrl_b, mut ctrl_c], knots_u) = fit_contacts(
        [(&surf_a, None), (&surf_b, None)],
        [&qa_pts, &qb_pts, &centers],
        closed,
        0.,
        tolerance,
    )?;
    let n_u = ctrl_a.len();
    if !closed {
        ctrl_a[0] = qa_pts[0];
        ctrl_a[n_u - 1] = qa_pts[n_samples];
        ctrl_b[0] = qb_pts[0];
        ctrl_b[n_u - 1] = qb_pts[n_samples];
        ctrl_c[0] = centers[0];
        ctrl_c[n_u - 1] = centers[n_samples];
    }
    let rail_a_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(3, ctrl_a.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "failed to construct cubic NURBS contact rail A",
            },
        )?,
    );
    let rail_b_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(3, ctrl_b.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "failed to construct cubic NURBS contact rail B",
            },
        )?,
    );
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
    Ok(RibbonSolved {
        edge_id,
        face_a,
        face_b,
        surf_a,
        surf_b,
        n_a_mid,
        n_b_mid,
        convex,
        closed,
        p_mid,
        centers,
        qa_pts,
        qb_pts,
        radii,
        ctrl_a,
        ctrl_b,
        ctrl_mid,
        w_mid,
        rail_a_curve,
        rail_b_curve,
        ribbon_nurbs,
        g2_sections,
    })
}

/// Dispatch a connected component of 2+ selected edges with varying radii.
pub(super) fn blend_connected_variable_component_with_continuity(
    body: &Body,
    comp_edges: &[EntityId],
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut v_edges: BTreeMap<u64, Vec<EntityId>> = BTreeMap::new();
    for &eid in comp_edges {
        if let Some(edge) = body.edge(eid) {
            for v in edge.vertices {
                let list = v_edges.entry(v.value()).or_default();
                if !list.contains(&eid) {
                    list.push(eid);
                }
            }
        }
    }
    let max_deg = v_edges.values().map(Vec::len).max().unwrap_or(0);
    if max_deg >= 3 {
        return blend_variable_corner_component(
            body,
            comp_edges,
            &v_edges,
            law,
            chord_width,
            tolerance,
        );
    }

    let ordered = order_chain_edges(body, comp_edges, &v_edges)?;
    let lengths: Vec<f64> = ordered
        .iter()
        .map(|&(eid, _)| edge_length(body, eid))
        .collect();
    let total_len: f64 = lengths.iter().sum::<f64>().max(1e-6);
    let mut acc = 0.0;
    let mut laws: Vec<RadiusLaw> = Vec::with_capacity(ordered.len());
    for (i, &(_, fwd)) in ordered.iter().enumerate() {
        let s0 = acc / total_len;
        acc += lengths[i];
        let s1 = acc / total_len;
        laws.push(
            SegmentedLaw {
                base: law,
                s0,
                s1,
                forward: fwd,
            }
            .to_radius_law(),
        );
    }

    if is_chain_tangent(body, &ordered) {
        return blend_tangent_variable_chain_with_continuity(
            body,
            &ordered,
            &laws,
            chord_width,
            continuity,
            tolerance,
        );
    }
    if ordered.len() == 2 {
        // The analytic miter joins two ruled circular rolls. Check the
        // original law before subdivision can hide a narrow radius peak.
        let linear = match law {
            RadiusLaw::Constant(_) | RadiusLaw::Linear { .. } => true,
            RadiusLaw::Smooth { start, end } => start == end,
            RadiusLaw::Table(samples) => {
                let joint = lengths[0] / total_len;
                samples.iter().all(|&(s, r)| {
                    let (lo, hi) = if s < joint { (0., joint) } else { (joint, 1.) };
                    (r - (law.eval(lo) + (s - lo) / (hi - lo) * (law.eval(hi) - law.eval(lo))))
                        .abs()
                        <= tolerance.linear()
                })
            }
        };
        if !linear || continuity != BlendContinuity::G1Circular {
            return Err(refuse(
                "sharp miter requires a circular profile and linear radius on each edge",
            ));
        }
        return blend_two_edge_miter_variable(body, &ordered, &laws, chord_width, tolerance);
    }
    Err(refuse(
        "variable-radius multi-edge chain has a sharp internal vertex across >2 edges; blend \
         each tangent branch or corner group explicitly",
    ))
}

fn order_chain_edges(
    body: &Body,
    edges: &[EntityId],
    v_edges: &BTreeMap<u64, Vec<EntityId>>,
) -> Result<Vec<(EntityId, bool)>, KernelError> {
    let mut start_vertex = None;
    for (&vid, inc) in v_edges {
        if inc.len() == 1 {
            start_vertex = Some(EntityId::new(vid));
            break;
        }
    }
    let mut used: BTreeSet<u64> = BTreeSet::new();
    let mut ordered = Vec::with_capacity(edges.len());
    let first_edge = if let Some(sv) = start_vertex {
        v_edges[&sv.value()][0]
    } else {
        edges[0]
    };
    let e0 = body.edge(first_edge).ok_or(KernelError::Degenerate {
        what: "chain edge missing",
    })?;
    let mut cur_v = if let Some(sv) = start_vertex {
        sv
    } else {
        e0.vertices[0]
    };
    let mut cur_e = first_edge;
    while used.insert(cur_e.value()) {
        let e = body.edge(cur_e).ok_or(KernelError::Degenerate {
            what: "chain edge missing",
        })?;
        let fwd = e.vertices[0] == cur_v;
        let next_v = if fwd { e.vertices[1] } else { e.vertices[0] };
        ordered.push((cur_e, fwd));
        cur_v = next_v;
        let Some(inc) = v_edges.get(&cur_v.value()) else {
            break;
        };
        let next_e = inc.iter().copied().find(|eid| !used.contains(&eid.value()));
        let Some(ne) = next_e else {
            break;
        };
        cur_e = ne;
    }
    if ordered.len() != edges.len() {
        return Err(refuse("selected chain edges are disconnected or branched"));
    }
    Ok(ordered)
}

fn is_chain_tangent(body: &Body, ordered: &[(EntityId, bool)]) -> bool {
    let pair_tangent = |(e0, fwd0): (EntityId, bool), (e1, fwd1): (EntityId, bool)| -> bool {
        let Some(t0) = edge_tangent_at(body, e0, !fwd0).map(|t| if fwd0 { t } else { t * -1.0 })
        else {
            return false;
        };
        let Some(t1) = edge_tangent_at(body, e1, fwd1).map(|t| if fwd1 { t } else { t * -1.0 })
        else {
            return false;
        };
        t0.dot(t1) >= 0.99
    };
    for w in ordered.windows(2) {
        if !pair_tangent(w[0], w[1]) {
            return false;
        }
    }
    if ordered.len() >= 2 {
        let (e_first, fwd_first) = ordered[0];
        let (e_last, fwd_last) = ordered[ordered.len() - 1];
        let v_start = body.edge(e_first).map(|e| {
            if fwd_first {
                e.vertices[0]
            } else {
                e.vertices[1]
            }
        });
        let v_end = body.edge(e_last).map(|e| {
            if fwd_last {
                e.vertices[1]
            } else {
                e.vertices[0]
            }
        });
        if v_start.is_some()
            && v_start == v_end
            && !pair_tangent(ordered[ordered.len() - 1], ordered[0])
        {
            return false;
        }
    }
    true
}
