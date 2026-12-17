use super::*;

/// Signed rolling-ball offset surface along `material_sign * radius` from `face`'s outward normal.
fn offset_surface_for_ball(
    surf: &SurfaceDef,
    face_sense: Sense,
    material_sign: f64,
    radius: f64,
    tolerance: Tolerance,
) -> Option<SurfaceDef> {
    let sense_sign = match face_sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    let signed_d = material_sign * sense_sign * radius;
    match surf {
        SurfaceDef::Plane { origin, normal } => {
            let n = normal.normalized()?;
            Some(SurfaceDef::Plane {
                origin: *origin + n * signed_d,
                normal: n,
            })
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius: r,
        } => {
            let r_new = *r + signed_d;
            (r_new.is_finite() && r_new > tolerance.linear() * 4.0).then_some(
                SurfaceDef::Cylinder {
                    origin: *origin,
                    axis: *axis,
                    radius: r_new,
                },
            )
        }
        SurfaceDef::Sphere { centre, radius: r } => {
            let r_new = *r + signed_d;
            (r_new.is_finite() && r_new > tolerance.linear() * 4.0).then_some(SurfaceDef::Sphere {
                centre: *centre,
                radius: r_new,
            })
        }
        other => Some(SurfaceDef::Offset {
            base: Box::new(other.clone()),
            distance: signed_d,
        }),
    }
}

/// Closest Euclidean distance from `pt` to `curve` via coarse sampling plus ternary refinement.
pub(super) fn point_distance_to_curve(curve: &CurveDef, pt: Point3) -> f64 {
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
    curve.point_at(0.5 * (lo + hi)).distance(pt)
}

/// Select the kept subface from a parting split by rejecting pieces that still border `old_curve`.
pub(super) fn pick_relimit_subface(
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

pub(super) fn face_to_face_rolling_ball(
    body: &Body,
    face_a_id: EntityId,
    face_b_id: EntityId,
    radius: f64,
    tolerance: Tolerance,
) -> Result<EdgeBlendResult, KernelError> {
    use crate::surface_eval::SurfaceEval;

    let tol = stated(body, tolerance);
    let fa = find_face(body, face_a_id).ok_or(KernelError::Degenerate {
        what: "face_a missing in face_to_face_rolling_ball",
    })?;
    let fb = find_face(body, face_b_id).ok_or(KernelError::Degenerate {
        what: "face_b missing in face_to_face_rolling_ball",
    })?;
    let surf_a = body
        .surface(fa.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_a states no surface",
        })?
        .clone();
    let surf_b = body
        .surface(fb.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_b states no surface",
        })?
        .clone();

    let index = body.index();
    let bridge_faces: Vec<&Face> = body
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
    let fc = if bridge_faces.len() == 1 {
        bridge_faces[0]
    } else if bridge_faces.len() <= 3 {
        let mut chosen: Option<&Face> = None;
        for &cand in &bridge_faces {
            let cand_edges: BTreeSet<u64> = cand
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .map(|c| c.edge.value())
                .collect();
            let touches_all_others = bridge_faces.iter().all(|&other| {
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
                if bridge_faces.len() == 3 {
                    break;
                }
            }
        }
        chosen.ok_or_else(|| {
            refuse(
                "the two faces do not share an edge or a single rolling-ball bridge face to blend",
            )
        })?
    } else {
        return Err(refuse(
            "the two faces do not share an edge or a single rolling-ball bridge face to blend",
        ));
    };
    let fc_edges_a: Vec<EntityId> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .filter(|&eid| index.faces_of_edge(eid).contains(&face_a_id))
        .collect();
    let fc_edges_b: Vec<EntityId> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .filter(|&eid| index.faces_of_edge(eid).contains(&face_b_id))
        .collect();
    if fc_edges_a.len() != 1 || fc_edges_b.len() != 1 {
        return Err(refuse(
            "face-to-face rolling-ball blend requires one bridge edge per support face",
        ));
    }
    let e_ac_id = fc_edges_a[0];
    let e_bc_id = fc_edges_b[0];

    let ssi_domain = |face: &Face, surf: &SurfaceDef| -> Option<Domain> {
        let mut dom = parting::PartingContext::face_domain(body, face).or(face.domain)?;
        if matches!(surf, SurfaceDef::Plane { .. }) {
            dom = Domain::new(
                dom.u0 - radius,
                dom.u1 + radius,
                dom.v0 - radius,
                dom.v1 + radius,
            );
        }
        Some(dom)
    };
    let Some(dom_a) = ssi_domain(fa, &surf_a) else {
        return Err(refuse(
            "face_a lacks a bounded domain for rolling-ball intersection",
        ));
    };
    let Some(dom_b) = ssi_domain(fb, &surf_b) else {
        return Err(refuse(
            "face_b lacks a bounded domain for rolling-ball intersection",
        ));
    };

    let point_on_face = |face: &Face, surf: &SurfaceDef, pt: Point3, slack: f64| -> bool {
        if let Some(frame) = frame_of(body, face.id) {
            return inside_face(body, face.id, frame, pt, slack);
        }
        point_inside_face_uv(body, face, surf, pt, slack, tol)
    };

    struct SolvedSpine {
        sign: f64,
        closed: bool,
        centers: Vec<Point3>,
        qa_pts: Vec<Point3>,
        qb_pts: Vec<Point3>,
        n_a_mid: Vector3,
        n_b_mid: Vector3,
    }
    let mut solved: Option<SolvedSpine> = None;

    for sign in [-1.0_f64, 1.0_f64] {
        let (Some(off_a), Some(off_b)) = (
            offset_surface_for_ball(&surf_a, fa.sense, sign, radius, tol),
            offset_surface_for_ball(&surf_b, fb.sense, sign, radius, tol),
        ) else {
            continue;
        };
        let Ok(crate::ssi::SsiOutcome::Transverse { branches }) =
            crate::ssi::intersect_surfaces(&off_a, dom_a, &off_b, dom_b, tol)
        else {
            continue;
        };
        for branch in branches {
            let n_samples =
                adaptive_spine_samples(|t| branch.curve_3d.point_at(t), None, branch.closed, tol)
                    .max(16);
            let refine_station = |t: f64| -> Option<(Point3, Point3, Point3, Vector3, Vector3)> {
                let mut c = branch.curve_3d.point_at(t);
                let h = 1e-4;
                let tk = if branch.closed {
                    let tm = (t - h).rem_euclid(1.0);
                    let tp = (t + h).rem_euclid(1.0);
                    (branch.curve_3d.point_at(tp) - branch.curve_3d.point_at(tm)).normalized()
                } else {
                    (branch.curve_3d.point_at((t + h).min(1.0))
                        - branch.curve_3d.point_at((t - h).max(0.0)))
                    .normalized()
                }?;
                let c0 = c;
                for _ in 0..16 {
                    let pa = surf_a.closest_point(c, None, tol.linear() * 0.01)?;
                    let pb = surf_b.closest_point(c, None, tol.linear() * 0.01)?;
                    let na = outward_normal_at(&surf_a, fa.sense, pa.u, pa.v)?;
                    let nb = outward_normal_at(&surf_b, fb.sense, pb.u, pb.v)?;
                    let qa = pa.point;
                    let qb = pb.point;
                    let f0 = (c - qa).dot(na) - sign * radius;
                    let f1 = (c - qb).dot(nb) - sign * radius;
                    let f2 = (c - c0).dot(tk);
                    if f0.abs().max(f1.abs()).max(f2.abs()) <= tol.linear() * 1e-2 {
                        return Some((c, qa, qb, na, nb));
                    }
                    let dc = solve3([
                        [na.x, na.y, na.z, -f0],
                        [nb.x, nb.y, nb.z, -f1],
                        [tk.x, tk.y, tk.z, -f2],
                    ])?;
                    c = c + Vector3::from(dc);
                }
                None
            };

            let mut t_start = 0.0;
            let mut t_end = 1.0;
            if !branch.closed {
                let probe_cnt = 64usize;
                let mut inside_flags = Vec::with_capacity(probe_cnt + 1);
                for i in 0..=probe_cnt {
                    let t = i as f64 / probe_cnt as f64;
                    let ok = if let Some((_, qa, qb, na, nb)) = refine_station(t) {
                        na.dot(nb).abs() < 1.0 - 1e-4
                            && point_on_face(fa, &surf_a, qa, tol.linear() * 32.0)
                            && point_on_face(fb, &surf_b, qb, tol.linear() * 32.0)
                    } else {
                        false
                    };
                    inside_flags.push(ok);
                }
                let Some(first_ok) = inside_flags.iter().position(|&b| b) else {
                    continue;
                };
                let last_ok = inside_flags.iter().rposition(|&b| b).unwrap_or(first_ok);
                if last_ok <= first_ok + 1 {
                    continue;
                }
                let refine_bound = |mut t_in: f64, mut t_out: f64| -> f64 {
                    for _ in 0..24 {
                        let tm = 0.5 * (t_in + t_out);
                        let ok = if let Some((_, qa, qb, _, _)) = refine_station(tm) {
                            point_on_face(fa, &surf_a, qa, tol.linear() * 0.1)
                                && point_on_face(fb, &surf_b, qb, tol.linear() * 0.1)
                        } else {
                            false
                        };
                        if ok {
                            t_in = tm;
                        } else {
                            t_out = tm;
                        }
                    }
                    t_in
                };
                t_start = if first_ok > 0 {
                    refine_bound(
                        first_ok as f64 / probe_cnt as f64,
                        (first_ok - 1) as f64 / probe_cnt as f64,
                    )
                } else {
                    0.0
                };
                t_end = if last_ok < probe_cnt {
                    refine_bound(
                        last_ok as f64 / probe_cnt as f64,
                        (last_ok + 1) as f64 / probe_cnt as f64,
                    )
                } else {
                    1.0
                };
                if t_end - t_start <= 1e-4 {
                    continue;
                }
            }

            let mut centers = Vec::with_capacity(n_samples + 1);
            let mut qa_pts = Vec::with_capacity(n_samples + 1);
            let mut qb_pts = Vec::with_capacity(n_samples + 1);
            let mut na_mid = Vector3::new(0.0, 0.0, 1.0);
            let mut nb_mid = Vector3::new(0.0, 0.0, 1.0);
            let mut ok_all = true;
            for k in 0..=n_samples {
                let u = k as f64 / n_samples as f64;
                let t = t_start + (t_end - t_start) * u;
                let Some((c, qa, qb, na, nb)) = refine_station(t) else {
                    ok_all = false;
                    break;
                };
                if na.dot(nb).abs() >= 1.0 - 1e-4 {
                    ok_all = false;
                    break;
                }
                if k == n_samples / 2 {
                    na_mid = na;
                    nb_mid = nb;
                }
                centers.push(c);
                qa_pts.push(qa);
                qb_pts.push(qb);
            }
            if !ok_all {
                continue;
            }
            let mid_idx = n_samples / 2;
            if !point_on_face(fa, &surf_a, qa_pts[mid_idx], tolerance.linear() * 32.0)
                || !point_on_face(fb, &surf_b, qb_pts[mid_idx], tolerance.linear() * 32.0)
            {
                continue;
            }
            if branch.closed {
                centers[n_samples] = centers[0];
                qa_pts[n_samples] = qa_pts[0];
                qb_pts[n_samples] = qb_pts[0];
            }
            solved = Some(SolvedSpine {
                sign,
                closed: branch.closed,
                centers,
                qa_pts,
                qb_pts,
                n_a_mid: na_mid,
                n_b_mid: nb_mid,
            });
            break;
        }
        if solved.is_some() {
            break;
        }
    }

    let sol = solved.ok_or_else(|| {
        refuse("no valid rolling-ball contact rail exists between the two faces at this radius")
    })?;
    let convex = sol.sign < 0.0;
    let closed = sol.closed;
    let mid_p = sol.qa_pts[sol.qa_pts.len() / 2].midpoint(sol.qb_pts[sol.qb_pts.len() / 2]);
    let radii = vec![radius; sol.centers.len()];
    let rib = build_ribbon_from_samples_with_continuity(
        e_ac_id,
        fa.clone(),
        fb.clone(),
        surf_a.clone(),
        surf_b.clone(),
        sol.n_a_mid,
        sol.n_b_mid,
        convex,
        closed,
        mid_p,
        sol.centers,
        sol.qa_pts,
        sol.qb_pts,
        radii,
        BlendContinuity::G1Circular,
        tol,
    )?;

    // Parting on `fa` and `fb`: relimit along contact rails, keeping the subface furthest from the
    // absorbed bridge edges (`e_ac_id` / `e_bc_id`).
    let ctx = parting::PartingContext::default();
    let f_dom_a = parting::PartingContext::face_domain(body, fa);
    let f_dom_b = parting::PartingContext::face_domain(body, fb);
    let pc_a =
        parting::PartingContext::project_curve_pcurve(&surf_a, f_dom_a, &rib.rail_a_curve, tol)
            .ok_or_else(|| refuse("failed to project face-to-face rail onto face_a"))?;
    let pc_b =
        parting::PartingContext::project_curve_pcurve(&surf_b, f_dom_b, &rib.rail_b_curve, tol)
            .ok_or_else(|| refuse("failed to project face-to-face rail onto face_b"))?;

    let mut split_body = body.clone();
    for target_id in [fa.id, fb.id] {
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
                            parting::PartingContext::project_curve_pcurve(&surf, dom, ec, tol)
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

    let relimit_away_from = |face: &Face,
                             surf: &SurfaceDef,
                             rail: &CurveDef,
                             pc: &cadio_model::PCurve,
                             bridge_edge_id: EntityId|
     -> Result<(Face, Body), KernelError> {
        let (pu, pv) = surf.period();
        let is_seam = closed
            && (pu.is_some_and(|p| (pc.point_at(1.0).x - pc.point_at(0.0).x).abs() > 0.5 * p)
                || pv.is_some_and(|p| (pc.point_at(1.0).y - pc.point_at(0.0).y).abs() > 0.5 * p));
        let bridge_curve = body.edge(bridge_edge_id).and_then(|e| body.curve(e.curve));
        let bridge_mid = bridge_curve.map_or(mid_p, |c| c.point_at(0.5));
        if !is_seam {
            let split = crate::face_split::SplitCurve::new(rail.clone(), pc.clone(), closed);
            if let Ok(res) = ctx.relimit_face(&split_body, face.id, &[split], tol)
                && let Some(kept) =
                    pick_relimit_subface(&res, bridge_curve, bridge_mid, tol.linear())
            {
                return Ok((kept, res.sheet));
            }
        }
        Err(refuse(format!(
            "face-to-face parting relimit failed on Face({})",
            face.id.value()
        )))
    };

    let (kept_a, sheet_a) = relimit_away_from(fa, &surf_a, &rib.rail_a_curve, &pc_a, e_ac_id)?;
    let (kept_b, sheet_b) = relimit_away_from(fb, &surf_b, &rib.rail_b_curve, &pc_b, e_bc_id)?;

    let fc_edges: BTreeSet<u64> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge.value())
        .collect();
    let fc_verts: BTreeSet<u64> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .filter_map(|c| body.edge(c.edge))
        .flat_map(|e| e.vertices)
        .map(|v| v.value())
        .collect();

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance: tol,
        vertices: body
            .vertices
            .iter()
            .filter(|v| !fc_verts.contains(&v.id.value()))
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| !fc_edges.contains(&e.id.value()))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    let rebuild_subface =
        |sink: &mut Sink, sheet: &Body, sub: &Face, orig: &Face| -> Result<Face, KernelError> {
            let mut loops = Vec::with_capacity(sub.loops.len());
            for l in &sub.loops {
                let mut coedges = Vec::with_capacity(l.coedges.len());
                for c in &l.coedges {
                    let (eid, flipped) = sink.sew_edge(sheet, c.edge)?;
                    let sense = if flipped { c.sense.flipped() } else { c.sense };
                    let pc = c
                        .pcurve
                        .as_ref()
                        .map(|p| if flipped { flip_pcurve(p) } else { p.clone() });
                    coedges.push(Coedge {
                        edge: eid,
                        sense,
                        pcurve: pc,
                    });
                }
                loops.push(Loop {
                    coedges,
                    split: l.split,
                    internal: l.internal,
                });
            }
            Ok(Face {
                id: orig.id,
                surface: orig.surface,
                sense: orig.sense,
                loops,
                domain: sub.domain,
                tolerance: orig.tolerance,
            })
        };

    let mut new_fa = rebuild_subface(&mut sink, &sheet_a, &kept_a, fa)?;
    let mut new_fb = rebuild_subface(&mut sink, &sheet_b, &kept_b, fb)?;
    ensure_face_pcurves(&sink, &mut new_fa, tol);
    ensure_face_pcurves(&sink, &mut new_fb, tol);

    let first_new_id = first_free_id(body);
    let find_rail_edge = |face: &Face, rail_curve: &CurveDef| -> Result<EntityId, KernelError> {
        let pm = rail_curve.point_at(0.5);
        face.loops
            .iter()
            .flat_map(|l| &l.coedges)
            .map(|c| c.edge)
            .filter(|eid| eid.value() >= first_new_id)
            .filter_map(|eid| {
                let e = sink.edges.iter().find(|e| e.id == eid)?;
                let epm = sink.curves.get(e.curve.0)?.point_at(0.5);
                Some((epm.distance(pm), eid))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, eid)| eid)
            .ok_or(KernelError::Degenerate {
                what: "face-to-face rail edge missing in sink",
            })
    };
    let rail_edge_a = find_rail_edge(&new_fa, &rib.rail_a_curve)?;
    let rail_edge_b = find_rail_edge(&new_fb, &rib.rail_b_curve)?;

    let mut rib_nurbs = rib.ribbon_nurbs.clone();
    for side in [
        crate::nurbs_ops::SurfaceSide::LowV,
        crate::nurbs_ops::SurfaceSide::HighV,
    ] {
        extrapolate_surface_if_low_span(&mut rib_nurbs, side, 0.05);
    }
    let (r_du, r_dv) = rib_nurbs.domain();
    let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
    let rib_surf = SurfaceDef::Nurbs(Box::new(rib_nurbs.clone()));
    let v_low = rib_surf
        .closest_point(rib.rail_a_curve.point_at(0.5), Some(rib_dom), tol.linear())
        .map_or(r_dv[0], |p| p.v);
    let _v_high = rib_surf
        .closest_point(rib.rail_b_curve.point_at(0.5), Some(rib_dom), tol.linear())
        .map_or(r_dv[1], |p| p.v);

    let ra_sense = new_fa
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find(|c| c.edge == rail_edge_a)
        .map_or(Sense::Forward, |c| c.sense.flipped());
    let rib_n_mid = rib_surf
        .eval(0.5 * (r_du[0] + r_du[1]), v_low)
        .normal
        .normalized()
        .unwrap_or(rib.n_a_mid);
    let rib_sense = if rib_n_mid.dot(rib.n_a_mid) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };

    let n_u = rib.ctrl_a.len();
    let mut end_arcs: Vec<(EntityId, Point3, Point3)> = Vec::new();
    let mut extra_faces: Vec<Face> = Vec::new();

    if closed {
        let Ok((rib_0, rib_1)) = crate::nurbs_ops::split_surface_u(&rib_nurbs, 0.5) else {
            return Err(refuse("failed to split closed face-to-face ribbon"));
        };
        let ra_idx =
            sink.edges
                .iter()
                .position(|e| e.id == rail_edge_a)
                .ok_or(KernelError::Degenerate {
                    what: "missing rail_edge_a",
                })?;
        let CurveDef::Nurbs(ra_nurbs) = sink.curves[sink.edges[ra_idx].curve.0].clone() else {
            return Err(refuse("closed face-to-face rail is not NURBS"));
        };
        let rb_idx =
            sink.edges
                .iter()
                .position(|e| e.id == rail_edge_b)
                .ok_or(KernelError::Degenerate {
                    what: "missing rail_edge_b",
                })?;
        let CurveDef::Nurbs(rb_nurbs) = sink.curves[sink.edges[rb_idx].curve.0].clone() else {
            return Err(refuse("closed face-to-face rail B is not NURBS"));
        };
        let (ra_0, ra_1) = crate::nurbs_ops::split_curve(&ra_nurbs, 0.5)?;
        let (rb_0, rb_1) = crate::nurbs_ops::split_curve(&rb_nurbs, 0.5)?;
        let va0 = sink.vertex_at(ra_0.point_at(0.0));
        let va1 = sink.vertex_at(ra_0.point_at(1.0));
        let vb0 = sink.vertex_at(rb_0.point_at(0.0));
        let vb1 = sink.vertex_at(rb_0.point_at(1.0));
        let ea0 = sink.push_edge(CurveDef::Nurbs(ra_0.clone()), [va0, va1]);
        let ea1 = sink.push_edge(CurveDef::Nurbs(ra_1.clone()), [va1, va0]);
        let eb0 = sink.push_edge(CurveDef::Nurbs(rb_0.clone()), [vb0, vb1]);
        let eb1 = sink.push_edge(CurveDef::Nurbs(rb_1.clone()), [vb1, vb0]);

        let replace_pair = |f: &mut Face, old_e: EntityId, pair: [EntityId; 2]| {
            for l in &mut f.loops {
                let mut nc = Vec::with_capacity(l.coedges.len() + 1);
                for c in &l.coedges {
                    if c.edge == old_e {
                        match c.sense {
                            Sense::Forward => {
                                nc.push(Coedge {
                                    edge: pair[0],
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                                nc.push(Coedge {
                                    edge: pair[1],
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                            }
                            Sense::Reversed => {
                                nc.push(Coedge {
                                    edge: pair[1],
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                                nc.push(Coedge {
                                    edge: pair[0],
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
        };
        replace_pair(&mut new_fa, rail_edge_a, [ea0, ea1]);
        replace_pair(&mut new_fb, rail_edge_b, [eb0, eb1]);
        if rb_0.point_at(0.5).distance(rib.rail_b_curve.point_at(0.25))
            > rb_0.point_at(0.5).distance(rib.rail_b_curve.point_at(0.75))
        {
            // Keep `eb0` aligned with `rib_0` (first half of `rib_nurbs`).
        }
        let seam_0_curve = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                rib_0.degree_v,
                rib_0.control[0].clone(),
                rib_0.weights[0].clone(),
                rib_0.knots_v.clone(),
            )
            .map_err(|_| KernelError::Degenerate {
                what: "closed ribbon seam 0 failed",
            })?,
        );
        let last_u = rib_0.control.len() - 1;
        let seam_1_curve = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                rib_0.degree_v,
                rib_0.control[last_u].clone(),
                rib_0.weights[last_u].clone(),
                rib_0.knots_v.clone(),
            )
            .map_err(|_| KernelError::Degenerate {
                what: "closed ribbon seam 1 failed",
            })?,
        );
        let es0 = sink.push_edge(seam_0_curve, [va0, vb0]);
        let es1 = sink.push_edge(seam_1_curve, [va1, vb1]);
        let make_half = |sink: &mut Sink,
                         mut hs: NurbsSurface,
                         ea: EntityId,
                         eb: EntityId,
                         s_start: EntityId,
                         s_end: EntityId| {
            for side in [
                crate::nurbs_ops::SurfaceSide::LowU,
                crate::nurbs_ops::SurfaceSide::HighU,
                crate::nurbs_ops::SurfaceSide::LowV,
                crate::nurbs_ops::SurfaceSide::HighV,
            ] {
                extrapolate_surface_if_low_span(&mut hs, side, 0.02);
            }
            let (du, dv) = hs.domain();
            let dom = Domain::new(du[0], du[1], dv[0], dv[1]);
            let sdef = SurfaceDef::Nurbs(Box::new(hs));
            let sref = sink.push_surface(sdef);
            let ea_verts = sink
                .edges
                .iter()
                .find(|e| e.id == ea)
                .map(|e| e.vertices)
                .unwrap_or([va0, va1]);
            let end_v = if ra_sense == Sense::Forward {
                ea_verts[1]
            } else {
                ea_verts[0]
            };
            let s_end_e = if end_v == va1 { s_end } else { s_start };
            let s_start_e = if end_v == va1 { s_start } else { s_end };
            let eb_verts = sink
                .edges
                .iter()
                .find(|e| e.id == eb)
                .map(|e| e.vertices)
                .unwrap_or([vb0, vb1]);
            let vb_at_end = if end_v == va1 { vb1 } else { vb0 };
            let eb_sense = if eb_verts[0] == vb_at_end {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            Face {
                id: sink.builder.id(),
                surface: sref,
                sense: rib_sense,
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: ea,
                            sense: ra_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: s_end_e,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: eb,
                            sense: eb_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: s_start_e,
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: Some(dom),
                tolerance: tol,
            }
        };
        let f0 = make_half(&mut sink, rib_0, ea0, eb0, es0, es1);
        let f1 = make_half(&mut sink, rib_1, ea1, eb1, es1, es0);
        extra_faces.push(f0);
        extra_faces.push(f1);
    } else {
        let ra_verts = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_a)
            .map(|e| e.vertices)
            .ok_or(KernelError::Degenerate {
                what: "rail_edge_a missing",
            })?;
        let (va0, va1) = {
            let p0 = sink.point_of(ra_verts[0]).unwrap_or(rib.ctrl_a[0]);
            let p1 = sink.point_of(ra_verts[1]).unwrap_or(rib.ctrl_a[n_u - 1]);
            if p0.distance(rib.ctrl_a[0]) <= p1.distance(rib.ctrl_a[0]) {
                (ra_verts[0], ra_verts[1])
            } else {
                (ra_verts[1], ra_verts[0])
            }
        };
        let rb_verts = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_b)
            .map(|e| e.vertices)
            .ok_or(KernelError::Degenerate {
                what: "rail_edge_b missing",
            })?;
        let (vb0, vb1) = {
            let p0 = sink.point_of(rb_verts[0]).unwrap_or(rib.ctrl_b[0]);
            let p1 = sink.point_of(rb_verts[1]).unwrap_or(rib.ctrl_b[n_u - 1]);
            if p0.distance(rib.ctrl_b[0]) <= p1.distance(rib.ctrl_b[0]) {
                (rb_verts[0], rb_verts[1])
            } else {
                (rb_verts[1], rb_verts[0])
            }
        };
        let pa0_snap = sink.point_of(va0).unwrap_or(rib.ctrl_a[0]);
        let pb0_snap = sink.point_of(vb0).unwrap_or(rib.ctrl_b[0]);
        let pa1_snap = sink.point_of(va1).unwrap_or(rib.ctrl_a[n_u - 1]);
        let pb1_snap = sink.point_of(vb1).unwrap_or(rib.ctrl_b[n_u - 1]);
        let end_arc_0_curve =
            make_cross_section_curve(pa0_snap, pb0_snap, rib.ctrl_mid[0], rib.w_mid[0], None)?;
        let end_arc_1_curve = make_cross_section_curve(
            pa1_snap,
            pb1_snap,
            rib.ctrl_mid[n_u - 1],
            rib.w_mid[n_u - 1],
            None,
        )?;
        let end_arc_0 = sink.push_edge(end_arc_0_curve, [va0, vb0]);
        let end_arc_1 = sink.push_edge(end_arc_1_curve, [va1, vb1]);
        let ra_end = if ra_sense == Sense::Forward {
            ra_verts[1]
        } else {
            ra_verts[0]
        };
        let end_at_1 = ra_end == va1;
        let (end_1_e, vb_end, end_0_e) = if end_at_1 {
            (end_arc_1, vb1, end_arc_0)
        } else {
            (end_arc_0, vb0, end_arc_1)
        };
        let rb_sense = if rb_verts[0] == vb_end {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let rib_sref = sink.push_surface(rib_surf);
        let ribbon_face = Face {
            id: sink.builder.id(),
            surface: rib_sref,
            sense: rib_sense,
            loops: vec![Loop {
                coedges: vec![
                    Coedge {
                        edge: rail_edge_a,
                        sense: ra_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: end_1_e,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: rail_edge_b,
                        sense: rb_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: end_0_e,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
                split: None,
                internal: false,
            }],
            domain: Some(rib_dom),
            tolerance: tol,
        };
        extra_faces.push(ribbon_face);
        end_arcs.push((end_arc_0, pa0_snap, pb0_snap));
        end_arcs.push((end_arc_1, pa1_snap, pb1_snap));
    }

    // Build replacement map for shortened boundary edges touching `fc_verts`
    let rebuilt_edge_map: BTreeMap<u64, (EntityId, bool)> = {
        let mut map = BTreeMap::new();
        for orig_e in &body.edges {
            if fc_edges.contains(&orig_e.id.value()) {
                continue;
            }
            let Some(retired_v) = orig_e
                .vertices
                .iter()
                .find(|v| fc_verts.contains(&v.value()))
                .copied()
            else {
                continue;
            };
            let kept_v = if orig_e.vertices[0] == retired_v {
                orig_e.vertices[1]
            } else {
                orig_e.vertices[0]
            };
            for candidate in new_fa
                .loops
                .iter()
                .chain(new_fb.loops.iter())
                .flat_map(|l| &l.coedges)
                .map(|c| c.edge)
            {
                if candidate.value() < first_new_id {
                    continue;
                }
                if let Some(ce) = sink.edges.iter().find(|e| e.id == candidate)
                    && ce.vertices.contains(&kept_v)
                    && let Some(new_other) = ce
                        .vertices
                        .iter()
                        .find(|&&v| v != kept_v)
                        .and_then(|&v| sink.point_of(v))
                    && end_arcs.iter().any(|&(_, pa, pb)| {
                        new_other.distance(pa) <= tol.linear() * 32.0
                            || new_other.distance(pb) <= tol.linear() * 32.0
                    })
                {
                    let same_dir = (orig_e.vertices[0] == kept_v && ce.vertices[0] == kept_v)
                        || (orig_e.vertices[1] == kept_v && ce.vertices[1] == kept_v);
                    map.insert(orig_e.id.value(), (ce.id, !same_dir));
                }
            }
        }
        map
    };

    let fc_bridge_ends: BTreeSet<u64> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge.value())
        .filter(|eid| *eid != e_ac_id.value() && *eid != e_bc_id.value())
        .collect();

    let mut occupants: Vec<Vec<Face>> = Vec::with_capacity(body.shells.len());
    let mut ribbon_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut faces_out = Vec::with_capacity(shell.faces.len() + 2);
        for f in &shell.faces {
            if f.id == fc.id {
                continue;
            }
            if f.id == fa.id {
                ribbon_shell = s_idx;
                faces_out.push(new_fa.clone());
            } else if f.id == fb.id {
                faces_out.push(new_fb.clone());
            } else {
                let mut f_cloned = f.clone();
                if !end_arcs.is_empty() {
                    for l in &mut f_cloned.loops {
                        let mut nc = Vec::with_capacity(l.coedges.len());
                        for c in &l.coedges {
                            if fc_bridge_ends.contains(&c.edge.value()) {
                                continue;
                            }
                            if let Some(&(new_id, flipped)) = rebuilt_edge_map.get(&c.edge.value())
                            {
                                let mut c2 = c.clone();
                                c2.edge = new_id;
                                if flipped {
                                    c2.sense = c2.sense.flipped();
                                }
                                c2.pcurve = None;
                                nc.push(c2);
                            } else {
                                nc.push(c.clone());
                            }
                        }
                        l.coedges = nc;
                    }
                    for &(arc_edge, pa, pb) in &end_arcs {
                        for l in &mut f_cloned.loops {
                            let n_c = l.coedges.len();
                            if n_c == 0 {
                                continue;
                            }
                            let mut patched = Vec::with_capacity(n_c + 1);
                            for ci in 0..n_c {
                                let c = &l.coedges[ci];
                                patched.push(c.clone());
                                let next_c = &l.coedges[(ci + 1) % n_c];
                                let c_end = sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                                    if c.sense == Sense::Forward {
                                        e.vertices[1]
                                    } else {
                                        e.vertices[0]
                                    }
                                });
                                let next_start =
                                    sink.edges.iter().find(|e| e.id == next_c.edge).map(|e| {
                                        if next_c.sense == Sense::Forward {
                                            e.vertices[0]
                                        } else {
                                            e.vertices[1]
                                        }
                                    });
                                if let (Some(ce), Some(ns)) = (c_end, next_start)
                                    && ce != ns
                                    && let (Some(p0), Some(p1)) =
                                        (sink.point_of(ce), sink.point_of(ns))
                                {
                                    if p0.distance(pa) <= tol.linear() * 32.0
                                        && p1.distance(pb) <= tol.linear() * 32.0
                                    {
                                        patched.push(Coedge {
                                            edge: arc_edge,
                                            sense: Sense::Forward,
                                            pcurve: None,
                                        });
                                    } else if p0.distance(pb) <= tol.linear() * 32.0
                                        && p1.distance(pa) <= tol.linear() * 32.0
                                    {
                                        patched.push(Coedge {
                                            edge: arc_edge,
                                            sense: Sense::Reversed,
                                            pcurve: None,
                                        });
                                    }
                                }
                            }
                            l.coedges = patched;
                        }
                    }
                }
                ensure_face_pcurves(&sink, &mut f_cloned, tol);
                faces_out.push(f_cloned);
            }
        }
        occupants.push(faces_out);
    }
    if let Some(shell) = occupants.get_mut(ribbon_shell) {
        shell.extend(extra_faces);
    }

    let mut deleted: Vec<EntityId> = fc_edges.into_iter().map(EntityId::new).collect();
    deleted.push(fc.id);
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|f| f.loops.iter())
        .flat_map(|l| l.coedges.iter())
        .map(|c| c.edge.value())
        .collect();
    sink.edges.retain(|e| {
        if live.contains(&e.id.value()) {
            true
        } else {
            deleted.push(e.id);
            false
        }
    });
    let live_v: BTreeSet<u64> = sink
        .edges
        .iter()
        .flat_map(|e| e.vertices.into_iter())
        .map(|v| v.value())
        .collect();
    sink.vertices.retain(|v| live_v.contains(&v.id.value()));
    let mut journal = sink.builder.take_journal().unwrap_or_default();
    for e in deleted {
        journal.deleted(e);
    }
    let body_id = sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: occupants.into_iter().map(Shell::new).collect(),
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance: tol,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}
