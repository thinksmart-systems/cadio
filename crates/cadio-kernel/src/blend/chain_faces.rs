use super::*;

pub(super) struct ChainFaces {
    pub(super) first_new_id: u64,
    pub(super) rebuilt_faces: BTreeMap<u64, Face>,
    pub(super) extra_cyl_faces: Vec<Face>,
    pub(super) split_cyl_other_chains: Vec<(EntityId, Vec<EntityId>, bool)>,
    pub(super) rail_edge_for_rib: BTreeMap<(usize, bool), (EntityId, Sense)>,
}

pub(super) fn relimit_chain_faces(
    body: &Body,
    ordered: &[(EntityId, bool)],
    ribbons: &[RibbonSolved],
    sink: &mut Sink,
    chain_edge_ids: &BTreeSet<u64>,
    internal_verts: &BTreeSet<u64>,
    chain_closed: bool,
) -> Result<ChainFaces, KernelError> {
    let n_rib = ordered.len();
    let tolerance = sink.tolerance;
    let ctx = parting::PartingContext::default();
    // Group oriented rail segments per touched face so each shared face is relimited ONCE
    // across its full boundary-to-boundary rail chain.
    struct FaceSeg<'a> {
        rib_idx: usize,
        is_a: bool,
        surf: &'a SurfaceDef,
        rail: &'a CurveDef,
    }
    let mut per_face: BTreeMap<u64, Vec<FaceSeg<'_>>> = BTreeMap::new();
    for (r_idx, rib) in ribbons.iter().enumerate() {
        per_face
            .entry(rib.face_a.id.value())
            .or_default()
            .push(FaceSeg {
                rib_idx: r_idx,
                is_a: true,
                surf: &rib.surf_a,
                rail: &rib.rail_a_curve,
            });
        per_face
            .entry(rib.face_b.id.value())
            .or_default()
            .push(FaceSeg {
                rib_idx: r_idx,
                is_a: false,
                surf: &rib.surf_b,
                rail: &rib.rail_b_curve,
            });
    }

    let first_new_id = first_free_id(body);
    let mut rebuilt_faces: BTreeMap<u64, Face> = BTreeMap::new();
    let mut extra_cyl_faces: Vec<Face> = Vec::new();
    let mut split_cyl_other_chains: Vec<(EntityId, Vec<EntityId>, bool)> = Vec::new();
    let mut rail_edge_for_rib: BTreeMap<(usize, bool), (EntityId, Sense)> = BTreeMap::new();

    for (fid_val, segs) in &per_face {
        let fid = EntityId::new(*fid_val);
        let orig = find_face(body, fid).ok_or(KernelError::Degenerate {
            what: "missing original chain face",
        })?;
        // Orient consecutive rails on this face into one continuous sequence `(rail, reversed)`.
        let mut chain_rails: Vec<(usize, bool, CurveDef, bool)> = Vec::with_capacity(segs.len());
        let first_fwd = ordered[segs[0].rib_idx].1;
        chain_rails.push((
            segs[0].rib_idx,
            segs[0].is_a,
            segs[0].rail.clone(),
            !first_fwd,
        ));
        let mut prev_end = segs[0].rail.point_at(if first_fwd { 1.0 } else { 0.0 });
        for seg in &segs[1..] {
            let p0 = seg.rail.point_at(0.0);
            let p1 = seg.rail.point_at(1.0);
            let rev = p1.distance(prev_end) < p0.distance(prev_end);
            prev_end = if rev { p0 } else { p1 };
            chain_rails.push((seg.rib_idx, seg.is_a, seg.rail.clone(), rev));
        }

        let m = chain_rails.len();
        let closed_loop = chain_closed && (m == n_rib);
        let mut combined_curve = if m == 1 {
            chain_rails[0].2.clone()
        } else {
            let spans = m * 16;
            let eval_concat = |t: f64| -> Point3 {
                let s = (t.clamp(0.0, 1.0) * m as f64).min(m as f64);
                let idx = (s.floor() as usize).min(m - 1);
                let u_loc = (s - idx as f64).clamp(0.0, 1.0);
                let (_, _, ref cv, rev) = chain_rails[idx];
                cv.point_at(if rev { 1.0 - u_loc } else { u_loc })
            };
            let mut ctrl = fit_uniform_cubic(eval_concat, spans)?;
            let n_u = ctrl.len();
            ctrl[0] = eval_concat(0.0);
            ctrl[n_u - 1] = if closed_loop {
                ctrl[0]
            } else {
                eval_concat(1.0)
            };
            CurveDef::Nurbs(
                cadio_model::NurbsCurve::new(3, ctrl, vec![1.0; n_u], uniform_cubic_knots(spans))
                    .map_err(|_| KernelError::Degenerate {
                    what: "failed to construct concatenated chain rail curve",
                })?,
            )
        };
        if !closed_loop {
            let snap_reach = (tolerance.linear() * 1024.0).max(5e-4);
            let snap_to_boundary = |pt: Point3| -> Point3 {
                let mut best_d = snap_reach;
                let mut best_pt = pt;
                for l in &orig.loops {
                    for c in &l.coedges {
                        if chain_edge_ids.contains(&c.edge.value()) {
                            continue;
                        }
                        let Some(e) = body.edge(c.edge) else {
                            continue;
                        };
                        for &vid in &e.vertices {
                            if let Some(vp) = body.vertex(vid).map(|v| v.point) {
                                let d = vp.distance(pt);
                                if d < best_d {
                                    best_d = d;
                                    best_pt = vp;
                                }
                            }
                        }
                        if let Some(ec) = body.curve(e.curve) {
                            let mut bt = 0.0;
                            let mut bd = f64::INFINITY;
                            for i in 0..=64 {
                                let t = i as f64 / 64.0;
                                let d = ec.point_at(t).distance(pt);
                                if d < bd {
                                    bd = d;
                                    bt = t;
                                }
                            }
                            let mut lo = (bt - 1.0 / 64.0).max(0.0);
                            let mut hi = (bt + 1.0 / 64.0).min(1.0);
                            for _ in 0..32 {
                                let m1 = lo + (hi - lo) / 3.0;
                                let m2 = hi - (hi - lo) / 3.0;
                                if ec.point_at(m1).distance(pt) < ec.point_at(m2).distance(pt) {
                                    hi = m2;
                                } else {
                                    lo = m1;
                                }
                            }
                            let q = ec.point_at(0.5 * (lo + hi));
                            let d = q.distance(pt);
                            if d < best_d {
                                best_d = d;
                                best_pt = q;
                            }
                        }
                    }
                }
                best_pt
            };
            let p0 = combined_curve.point_at(0.0);
            let p1 = combined_curve.point_at(1.0);
            let q0 = snap_to_boundary(p0);
            let q1 = snap_to_boundary(p1);
            let pin_curve_ends =
                |cv: &CurveDef, s_pt: Option<Point3>, e_pt: Option<Point3>| -> CurveDef {
                    let target_s = s_pt.unwrap_or_else(|| cv.point_at(0.0));
                    let target_e = e_pt.unwrap_or_else(|| cv.point_at(1.0));
                    match cv {
                        CurveDef::Line { .. } => CurveDef::line(target_s, target_e),
                        CurveDef::Nurbs(nc) => {
                            let mut ctrl = nc.control.clone();
                            let last = ctrl.len() - 1;
                            if s_pt.is_some() {
                                ctrl[0] = target_s;
                            }
                            if e_pt.is_some() {
                                ctrl[last] = target_e;
                            }
                            CurveDef::Nurbs(
                                cadio_model::NurbsCurve::new(
                                    nc.degree,
                                    ctrl,
                                    nc.weights.clone(),
                                    nc.knots.clone(),
                                )
                                .unwrap_or_else(|_| nc.clone()),
                            )
                        }
                        other => {
                            let sp = 16usize;
                            if let Ok(mut ctrl) = fit_uniform_cubic(|t| other.point_at(t), sp) {
                                let n_u = ctrl.len();
                                if s_pt.is_some() {
                                    ctrl[0] = target_s;
                                }
                                if e_pt.is_some() {
                                    ctrl[n_u - 1] = target_e;
                                }
                                cadio_model::NurbsCurve::new(
                                    3,
                                    ctrl,
                                    vec![1.0; n_u],
                                    uniform_cubic_knots(sp),
                                )
                                .map(CurveDef::Nurbs)
                                .unwrap_or_else(|_| other.clone())
                            } else {
                                other.clone()
                            }
                        }
                    }
                };
            if q0.distance(p0) > 1e-12 {
                let first_rev = chain_rails[0].3;
                chain_rails[0].2 = pin_curve_ends(
                    &chain_rails[0].2,
                    (!first_rev).then_some(q0),
                    first_rev.then_some(q0),
                );
            }
            if q1.distance(p1) > 1e-12 {
                let last_rev = chain_rails[m - 1].3;
                chain_rails[m - 1].2 = pin_curve_ends(
                    &chain_rails[m - 1].2,
                    last_rev.then_some(q1),
                    (!last_rev).then_some(q1),
                );
            }
            if q0.distance(p0) > 1e-12 || q1.distance(p1) > 1e-12 {
                combined_curve = pin_curve_ends(
                    &combined_curve,
                    (q0.distance(p0) > 1e-12).then_some(q0),
                    (q1.distance(p1) > 1e-12).then_some(q1),
                );
            }
        }

        let surf = segs[0].surf;
        let dom = parting::PartingContext::face_domain(body, orig);
        let mut split_body = body.clone();
        let mut updates: Vec<(usize, usize, cadio_model::PCurve)> = Vec::new();
        for (li, l) in orig.loops.iter().enumerate() {
            for (ci, c) in l.coedges.iter().enumerate() {
                if c.pcurve.is_none()
                    && let Some(e) = split_body.edge(c.edge)
                    && let Some(ec) = split_body.curve(e.curve)
                    && let Some(pc) =
                        parting::PartingContext::project_curve_pcurve(surf, dom, ec, tolerance)
                {
                    updates.push((li, ci, pc));
                }
            }
        }
        if let Some(f) = split_body
            .shells
            .iter_mut()
            .flat_map(|s| s.faces.iter_mut())
            .find(|f| f.id == fid)
        {
            for (li, ci, pc) in updates {
                f.loops[li].coedges[ci].pcurve = Some(pc);
            }
        }
        let pc =
            parting::PartingContext::project_curve_pcurve(surf, dom, &combined_curve, tolerance)
                .ok_or_else(|| refuse("failed to project chain parting rail"))?;
        let (pu_cyl, pv_cyl) = crate::surface_eval::SurfaceEval::period(surf);
        let is_closed_cyl_seam = closed_loop
            && matches!(surf, SurfaceDef::Cylinder { .. })
            && (pu_cyl.is_some_and(|p| {
                let mut u_min = f64::INFINITY;
                let mut u_max = f64::NEG_INFINITY;
                for i in 0..=16 {
                    let u = pc.point_at(i as f64 / 16.0).x;
                    u_min = u_min.min(u);
                    u_max = u_max.max(u);
                }
                (u_max - u_min) > 0.5 * p
            }) || pv_cyl
                .is_some_and(|p| (pc.point_at(1.0).y - pc.point_at(0.0).y).abs() > 0.5 * p));
        let is_exact_chain_loop = closed_loop
            && orig.loops.len() > 1
            && orig.loops.iter().any(|l| {
                !l.coedges.is_empty()
                    && l.coedges
                        .iter()
                        .all(|c| chain_edge_ids.contains(&c.edge.value()))
            });
        let orig_seam_eid: Option<EntityId> = if orig.loops.len() == 1 {
            let mut dir_seen: BTreeMap<u64, (bool, bool)> = BTreeMap::new();
            for c in &orig.loops[0].coedges {
                let entry = dir_seen.entry(c.edge.value()).or_insert((false, false));
                match c.sense {
                    Sense::Forward => entry.0 = true,
                    Sense::Reversed => entry.1 = true,
                }
            }
            let seam_ids: Vec<u64> = dir_seen
                .into_iter()
                .filter_map(|(id, (f, r))| (f && r).then_some(id))
                .collect();
            if seam_ids.len() == 1 {
                Some(EntityId::new(seam_ids[0]))
            } else {
                None
            }
        } else {
            None
        };
        let is_closed_nurbs_seam =
            closed_loop && matches!(surf, SurfaceDef::Nurbs(_)) && orig_seam_eid.is_some();
        if is_closed_cyl_seam || is_exact_chain_loop || is_closed_nurbs_seam {
            let first_eid = ordered[chain_rails[0].0].0;
            let orig_sense = orig
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .find(|c| c.edge == first_eid)
                .map_or(Sense::Forward, |c| c.sense);
            if let Some(orig_cv) = body.edge(first_eid).and_then(|e| body.curve(e.curve))
                && let Some(orig_dir) =
                    (orig_cv.point_at(0.55) - orig_cv.point_at(0.45)).normalized()
            {
                let signed_orig = if orig_sense == Sense::Forward {
                    orig_dir
                } else {
                    orig_dir * -1.0
                };
                let (ref seg_cv0, seg_rev0) = (chain_rails[0].2.clone(), chain_rails[0].3);
                let seg_dir = if seg_rev0 {
                    seg_cv0.point_at(0.45) - seg_cv0.point_at(0.55)
                } else {
                    seg_cv0.point_at(0.55) - seg_cv0.point_at(0.45)
                };
                if signed_orig.dot(seg_dir) < 0.0 {
                    chain_rails.reverse();
                    for item in &mut chain_rails {
                        item.3 = !item.3;
                    }
                }
            }
            let first_start = chain_rails[0]
                .2
                .point_at(if chain_rails[0].3 { 1.0 } else { 0.0 });
            let v0 = sink.vertex_at(first_start);
            let mut sub_coedges = Vec::with_capacity(m);
            let mut cur_v = v0;
            for (k, &(rib_idx, is_a, ref seg_cv, seg_rev)) in chain_rails.iter().enumerate() {
                let next_v = if k + 1 == m {
                    v0
                } else {
                    sink.vertex_at(seg_cv.point_at(if seg_rev { 0.0 } else { 1.0 }))
                };
                let oriented_endpoints = if seg_rev {
                    [next_v, cur_v]
                } else {
                    [cur_v, next_v]
                };
                let sub_eid = sink.push_edge(seg_cv.clone(), oriented_endpoints);
                let sub_sense = if seg_rev {
                    Sense::Reversed
                } else {
                    Sense::Forward
                };
                rail_edge_for_rib.insert((rib_idx, is_a), (sub_eid, sub_sense));
                sub_coedges.push(Coedge {
                    edge: sub_eid,
                    sense: sub_sense,
                    pcurve: None,
                });
                cur_v = next_v;
            }
            let mut kept_other_coedges: Vec<Coedge> = Vec::new();
            for l in &orig.loops {
                for c in &l.coedges {
                    if chain_edge_ids.contains(&c.edge.value()) {
                        continue;
                    }
                    if orig.loops.len() == 1
                        && let Some(e) = body.edge(c.edge)
                        && e.vertices[0] != e.vertices[1]
                        && (internal_verts.contains(&e.vertices[0].value())
                            || internal_verts.contains(&e.vertices[1].value()))
                    {
                        continue;
                    }
                    kept_other_coedges.push(c.clone());
                }
            }
            let mut rebuilt = if orig.loops.len() == 1 && !kept_other_coedges.is_empty() {
                Face {
                    id: orig.id,
                    surface: orig.surface,
                    sense: orig.sense,
                    loops: vec![
                        Loop {
                            coedges: kept_other_coedges.clone(),
                            split: None,
                            internal: false,
                        },
                        Loop {
                            coedges: sub_coedges.clone(),
                            split: None,
                            internal: false,
                        },
                    ],
                    domain: orig.domain,
                    tolerance: orig.tolerance,
                }
            } else {
                let mut f_out = orig.clone();
                let loop_idx = f_out
                    .loops
                    .iter()
                    .position(|l| {
                        l.coedges
                            .iter()
                            .any(|c| chain_edge_ids.contains(&c.edge.value()))
                    })
                    .unwrap_or(0);
                if let Some(l) = f_out.loops.get_mut(loop_idx) {
                    l.coedges = sub_coedges.clone();
                }
                f_out
            };

            // If a closed `Cylinder` face has a single closed opposite loop edge (e.g. `top_rim`)
            // and `m >= 2` rail edges, split the cylinder into `m` non-periodic exact NURBS
            // sectors so every intermediate rail vertex stitches watertightly in `tessellate`.
            if let SurfaceDef::Cylinder {
                origin,
                axis,
                radius: cyl_r,
            } = *surf
                && kept_other_coedges.len() == 1
                && sub_coedges.len() >= 2
                && let Some(axis_u) = axis.normalized()
                && let Some(other_idx) = sink
                    .edges
                    .iter()
                    .position(|e| e.id == kept_other_coedges[0].edge)
                && sink.edges[other_idx].vertices[0] == sink.edges[other_idx].vertices[1]
                && let Some(other_curve) = sink.curves.get(sink.edges[other_idx].curve.0).cloned()
            {
                let other_e_id = kept_other_coedges[0].edge;
                let (right, up) = CurveDef::basis(axis_u);
                let ang_of = |p: Point3| (p - origin).dot(up).atan2((p - origin).dot(right));
                let mut sector_verts: Vec<(EntityId, Point3, f64, EntityId, Sense, f64)> =
                    Vec::with_capacity(sub_coedges.len());
                for sc in &sub_coedges {
                    let Some(e) = sink.edges.iter().find(|e| e.id == sc.edge) else {
                        break;
                    };
                    let sv = if sc.sense == Sense::Forward {
                        e.vertices[0]
                    } else {
                        e.vertices[1]
                    };
                    let sp = sink.point_of(sv).unwrap_or(origin);
                    let th = ang_of(sp);
                    let pm = sink.curves.get(e.curve.0).map_or(sp, |cv| cv.point_at(0.5));
                    sector_verts.push((sv, sp, th, sc.edge, sc.sense, ang_of(pm)));
                }
                if sector_verts.len() == sub_coedges.len() {
                    let mut total_da = 0.0;
                    let mut sectors: Vec<(f64, f64, EntityId, Sense)> =
                        Vec::with_capacity(sector_verts.len());
                    for k in 0..sector_verts.len() {
                        let (_, _, a0, eid, esense, amid) = sector_verts[k];
                        let (_, _, a1, _, _, _) = sector_verts[(k + 1) % sector_verts.len()];
                        let d_mid = (amid - a0).rem_euclid(TAU);
                        let da = if d_mid <= std::f64::consts::PI {
                            let mut d = (a1 - a0).rem_euclid(TAU);
                            if d < 1e-6 {
                                d = TAU;
                            }
                            d
                        } else {
                            let mut d = (a1 - a0).rem_euclid(TAU) - TAU;
                            if d > -1e-6 {
                                d = -TAU;
                            }
                            d
                        };
                        total_da += da;
                        sectors.push((a0, da, eid, esense));
                    }
                    if (total_da.abs() - TAU).abs() <= 1e-2 {
                        let mut other_pts_and_curves: Vec<(Point3, CurveDef)> =
                            Vec::with_capacity(sectors.len());
                        let mut z_min = f64::INFINITY;
                        let mut z_max = f64::NEG_INFINITY;
                        for (k, &(a0, da, eid, _)) in sectors.iter().enumerate() {
                            if let Some(e) = sink.edges.iter().find(|e| e.id == eid)
                                && let Some(cv) = sink.curves.get(e.curve.0)
                            {
                                for i in 0..=32 {
                                    let z = (cv.point_at(i as f64 / 32.0) - origin).dot(axis_u);
                                    z_min = z_min.min(z);
                                    z_max = z_max.max(z);
                                }
                            }
                            let next_a = sectors[(k + 1) % sectors.len()].0;
                            let c_other_pt = |ang: f64| -> Point3 {
                                match &other_curve {
                                    CurveDef::Circle {
                                        centre: c_o,
                                        radius: r_o,
                                        ..
                                    } => {
                                        let dir = right * ang.cos() + up * ang.sin();
                                        *c_o + dir * *r_o
                                    }
                                    CurveDef::Nurbs(oc) => {
                                        let [lo, hi] = oc.domain();
                                        let mut best_p = oc.point_at(lo);
                                        let mut best_d = f64::INFINITY;
                                        for i in 0..256 {
                                            let pt =
                                                oc.point_at(lo + (hi - lo) * (i as f64 / 256.0));
                                            let mut d = (ang_of(pt) - ang).rem_euclid(TAU);
                                            if d > std::f64::consts::PI {
                                                d -= TAU;
                                            }
                                            if d.abs() < best_d {
                                                best_d = d.abs();
                                                best_p = pt;
                                            }
                                        }
                                        best_p
                                    }
                                    other => other.point_at(0.0),
                                }
                            };
                            let p_o0 = c_other_pt(a0);
                            let _ = next_a;
                            let c_sec = match &other_curve {
                                CurveDef::Circle {
                                    centre: c_o,
                                    radius: r_o,
                                    ..
                                } => {
                                    let dir = if da > 0.0 { axis_u } else { axis_u * -1.0 };
                                    let (br, bu) = CurveDef::basis(dir);
                                    let rad0 = (p_o0 - *c_o) - axis_u * (p_o0 - *c_o).dot(axis_u);
                                    let s0 = rad0.dot(bu).atan2(rad0.dot(br));
                                    CurveDef::Circle {
                                        centre: *c_o,
                                        normal: dir,
                                        radius: *r_o,
                                        start: s0,
                                        span: da.abs(),
                                    }
                                }
                                CurveDef::Nurbs(oc) => {
                                    let [lo, hi] = oc.domain();
                                    let eval_ang = |ang: f64| -> Point3 {
                                        let mut best_p = oc.point_at(lo);
                                        let mut best_d = f64::INFINITY;
                                        for i in 0..256 {
                                            let pt =
                                                oc.point_at(lo + (hi - lo) * (i as f64 / 256.0));
                                            let mut d = (ang_of(pt) - ang).rem_euclid(TAU);
                                            if d > std::f64::consts::PI {
                                                d -= TAU;
                                            }
                                            if d.abs() < best_d {
                                                best_d = d.abs();
                                                best_p = pt;
                                            }
                                        }
                                        best_p
                                    };
                                    let ctrl = fit_uniform_cubic(|t| eval_ang(a0 + da * t), 16)
                                        .unwrap_or_default();
                                    let nu = ctrl.len();
                                    CurveDef::Nurbs(
                                        cadio_model::NurbsCurve::new(
                                            3,
                                            ctrl,
                                            vec![1.0; nu],
                                            uniform_cubic_knots(16),
                                        )
                                        .unwrap_or_else(|_| oc.clone()),
                                    )
                                }
                                other => other.clone(),
                            };
                            for i in 0..=16 {
                                let z = (c_sec.point_at(i as f64 / 16.0) - origin).dot(axis_u);
                                z_min = z_min.min(z);
                                z_max = z_max.max(z);
                            }
                            other_pts_and_curves.push((p_o0, c_sec));
                        }
                        let z0 = z_min - cyl_r * 0.1;
                        let z1 = z_max + cyl_r * 0.1;
                        let m_sec = sectors.len();
                        let mut ov_ids = Vec::with_capacity(m_sec);
                        let mut sw_ids = Vec::with_capacity(m_sec);
                        for k in 0..m_sec {
                            let ov = sink.vertex_at(other_pts_and_curves[k].0);
                            ov_ids.push(ov);
                            let sw = sink.push_edge(
                                CurveDef::line(sector_verts[k].1, other_pts_and_curves[k].0),
                                [sector_verts[k].0, ov],
                            );
                            sw_ids.push(sw);
                        }
                        let mut oe_ids = Vec::with_capacity(m_sec);
                        for k in 0..m_sec {
                            let oe = sink.push_edge(
                                other_pts_and_curves[k].1.clone(),
                                [ov_ids[k], ov_ids[(k + 1) % m_sec]],
                            );
                            oe_ids.push(oe);
                        }
                        let mut sector_faces: Vec<Face> = Vec::with_capacity(m_sec);
                        for k in 0..m_sec {
                            let (a0, da, eid, esense) = sectors[k];
                            let kn = (k + 1) % m_sec;
                            let n_sub =
                                ((da.abs() / std::f64::consts::FRAC_PI_3).ceil() as usize).max(1);
                            let da_sub = da / n_sub as f64;
                            let w_q = (da_sub.abs() * 0.5).cos().max(1e-4);
                            let n_ctrl_u = 2 * n_sub + 1;
                            let mut ctrl = Vec::with_capacity(n_ctrl_u);
                            let mut wts = Vec::with_capacity(n_ctrl_u);
                            for idx_u in 0..n_ctrl_u {
                                let (ang, scale, w) = if idx_u % 2 == 0 {
                                    let s = idx_u / 2;
                                    (a0 + da_sub * s as f64, cyl_r, 1.0)
                                } else {
                                    let s = idx_u / 2;
                                    (a0 + da_sub * (s as f64 + 0.5), cyl_r / w_q, w_q)
                                };
                                let radial = (right * ang.cos() + up * ang.sin()) * scale;
                                ctrl.push(vec![
                                    origin + radial + axis_u * z0,
                                    origin + radial + axis_u * z1,
                                ]);
                                wts.push(vec![w, w]);
                            }
                            let mut knots_u = Vec::with_capacity(n_ctrl_u + 3);
                            knots_u.extend_from_slice(&[0.0, 0.0, 0.0]);
                            for s in 1..n_sub {
                                let kv = s as f64 / n_sub as f64;
                                knots_u.push(kv);
                                knots_u.push(kv);
                            }
                            knots_u.extend_from_slice(&[1.0, 1.0, 1.0]);
                            if let Ok(ns) = NurbsSurface::new(
                                2,
                                1,
                                ctrl,
                                wts,
                                knots_u,
                                vec![0.0, 0.0, 1.0, 1.0],
                            ) {
                                let (du, dv) = ns.domain();
                                let dom_s = Domain::new(du[0], du[1], dv[0], dv[1]);
                                let sdef = SurfaceDef::Nurbs(Box::new(ns));
                                let mid_ang = a0 + da * 0.5;
                                let mid_rad = right * mid_ang.cos() + up * mid_ang.sin();
                                let sref = sink.push_surface(sdef);
                                let v_of_pt = |p: Point3| -> f64 {
                                    ((p - origin).dot(axis_u) - z0) / (z1 - z0)
                                };
                                let v_sk = v_of_pt(sector_verts[k].1);
                                let v_ok = v_of_pt(other_pts_and_curves[k].0);
                                let v_skn = v_of_pt(sector_verts[kn].1);
                                let v_okn = v_of_pt(other_pts_and_curves[kn].0);
                                let mut f_sec = Face {
                                    id: if k == 0 { orig.id } else { sink.builder.id() },
                                    surface: sref,
                                    sense: orig.sense,
                                    loops: vec![Loop {
                                        coedges: vec![
                                            Coedge {
                                                edge: eid,
                                                sense: esense,
                                                pcurve: None,
                                            },
                                            Coedge {
                                                edge: sw_ids[kn],
                                                sense: Sense::Forward,
                                                pcurve: Some(cadio_model::PCurve::Line2 {
                                                    from: Point2::new(1.0, v_skn),
                                                    to: Point2::new(1.0, v_okn),
                                                }),
                                            },
                                            Coedge {
                                                edge: oe_ids[k],
                                                sense: Sense::Reversed,
                                                pcurve: None,
                                            },
                                            Coedge {
                                                edge: sw_ids[k],
                                                sense: Sense::Reversed,
                                                pcurve: Some(cadio_model::PCurve::Line2 {
                                                    from: Point2::new(0.0, v_sk),
                                                    to: Point2::new(0.0, v_ok),
                                                }),
                                            },
                                        ],
                                        split: None,
                                        internal: false,
                                    }],
                                    domain: Some(dom_s),
                                    tolerance,
                                };
                                let _ = mid_rad;
                                ensure_face_pcurves(sink, &mut f_sec, tolerance);
                                sector_faces.push(f_sec);
                            }
                        }
                        if sector_faces.len() == m_sec {
                            let old_other_sense = body
                                .shells
                                .iter()
                                .flat_map(|s| &s.faces)
                                .filter(|f| f.id != orig.id)
                                .flat_map(|f| f.loops.iter())
                                .flat_map(|l| l.coedges.iter())
                                .find(|c| c.edge == other_e_id)
                                .map_or(Sense::Forward, |c| c.sense);
                            // `sector_faces` carry `oe_ids[k]` as `Sense::Reversed`, so the adjacent
                            // face needs `oe_ids` as `Sense::Forward` (`flipped` if `old_other_sense` was `Reversed`).
                            let other_flipped = old_other_sense == Sense::Reversed;
                            split_cyl_other_chains.push((other_e_id, oe_ids, other_flipped));
                            rebuilt = sector_faces.remove(0);
                            extra_cyl_faces.extend(sector_faces);
                        }
                    }
                }
            } else if is_closed_nurbs_seam
                && let SurfaceDef::Nurbs(ref ns_box) = *surf
                && kept_other_coedges.len() >= 2
                && sub_coedges.len() >= 2
            {
                use crate::surface_eval::SurfaceEval;
                let ns = (**ns_box).clone();
                let ([u0, u1], _) = ns.domain();
                let du = u1 - u0;
                let u_mid = 0.5 * (u0 + u1);
                let stitch_closed_u_shifted = |ns_low: &NurbsSurface,
                                               ns_high: &NurbsSurface|
                 -> Option<NurbsSurface> {
                    let p = ns_high.degree_u;
                    let nh = ns_high.control.len();
                    let nl = ns_low.control.len();
                    let cols = ns_high.control[0].len();
                    if nh < p + 1 || nl < p + 1 || ns_low.control[0].len() != cols {
                        return None;
                    }
                    for j in 0..cols {
                        if ns_high.control[nh - 1][j].distance(ns_low.control[0][j])
                            > tolerance.linear() * 64.0
                        {
                            return None;
                        }
                    }
                    let w_scale = ns_high.weights[nh - 1][0] / ns_low.weights[0][0];
                    if !w_scale.is_finite() || w_scale <= 0.0 {
                        return None;
                    }
                    for j in 0..cols {
                        if (ns_high.weights[nh - 1][j] - ns_low.weights[0][j] * w_scale).abs()
                            > 1e-4
                        {
                            return None;
                        }
                    }
                    let l_h = u1 - u_mid;
                    let mut ctrl = Vec::with_capacity(nh + nl - 1);
                    let mut wts = Vec::with_capacity(nh + nl - 1);
                    ctrl.extend(ns_high.control.iter().cloned());
                    wts.extend(ns_high.weights.iter().cloned());
                    for i in 1..nl {
                        ctrl.push(ns_low.control[i].clone());
                        wts.push(ns_low.weights[i].iter().map(|&w| w * w_scale).collect());
                    }
                    let mut knots_u =
                        Vec::with_capacity(ns_high.knots_u.len() + ns_low.knots_u.len() - p - 2);
                    for &k in &ns_high.knots_u[..ns_high.knots_u.len() - 1] {
                        knots_u.push(k - u_mid);
                    }
                    for &k in &ns_low.knots_u[(p + 1)..] {
                        knots_u.push(l_h + (k - u0));
                    }
                    NurbsSurface::new(
                        p,
                        ns_high.degree_v,
                        ctrl,
                        wts,
                        knots_u,
                        ns_high.knots_v.clone(),
                    )
                    .ok()
                };
                if let Ok((ns_low, ns_high)) = crate::nurbs_ops::split_surface_u(&ns, u_mid)
                    && let Some(ns_shifted) = stitch_closed_u_shifted(&ns_low, &ns_high)
                {
                    let start_v_of = |c: &Coedge| -> Option<EntityId> {
                        sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                            if c.sense == Sense::Forward {
                                e.vertices[0]
                            } else {
                                e.vertices[1]
                            }
                        })
                    };
                    let end_v_of = |c: &Coedge| -> Option<EntityId> {
                        sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                            if c.sense == Sense::Forward {
                                e.vertices[1]
                            } else {
                                e.vertices[0]
                            }
                        })
                    };
                    let mut a_verts: Vec<(usize, EntityId, Point3, f64, f64)> = Vec::new();
                    for (idx, c) in sub_coedges.iter().enumerate() {
                        if let Some(vid) = start_v_of(c)
                            && let Some(pt) = sink.point_of(vid)
                            && let Some(pr) =
                                surf.closest_point(pt, orig.domain, tolerance.linear())
                        {
                            a_verts.push((idx, vid, pt, pr.u, pr.v));
                        }
                    }
                    let mut b_verts: Vec<(usize, EntityId, Point3, f64, f64)> = Vec::new();
                    for (idx, c) in kept_other_coedges.iter().enumerate() {
                        if let Some(vid) = start_v_of(c)
                            && let Some(pt) = sink.point_of(vid)
                            && let Some(pr) =
                                surf.closest_point(pt, orig.domain, tolerance.linear())
                        {
                            b_verts.push((idx, vid, pt, pr.u, pr.v));
                        }
                    }
                    let pick_near = |list: &[(usize, EntityId, Point3, f64, f64)],
                                     lo: f64,
                                     hi: f64,
                                     target: f64| {
                        list.iter()
                            .filter(|(_, _, _, u, _)| *u >= lo && *u <= hi)
                            .min_by(|a, b| (a.3 - target).abs().total_cmp(&(b.3 - target).abs()))
                            .copied()
                    };
                    let a0_opt =
                        pick_near(&a_verts, u0 + 0.01 * du, u_mid - 0.01 * du, u0 + 0.25 * du)
                            .or_else(|| pick_near(&a_verts, u0 + 1e-4 * du, u_mid, u0 + 0.25 * du));
                    let a1_opt =
                        pick_near(&a_verts, u_mid + 0.01 * du, u1 - 0.01 * du, u0 + 0.75 * du)
                            .or_else(|| pick_near(&a_verts, u_mid, u1 - 1e-4 * du, u0 + 0.75 * du));
                    if let (Some(va0_info), Some(va1_info)) = (a0_opt, a1_opt)
                        && va0_info.1 != va1_info.1
                    {
                        let b0_opt =
                            pick_near(&b_verts, u0 + 0.01 * du, u_mid - 0.01 * du, va0_info.3)
                                .or_else(|| pick_near(&b_verts, u0, u_mid, va0_info.3));
                        let b1_opt =
                            pick_near(&b_verts, u_mid + 0.01 * du, u1 - 0.01 * du, va1_info.3)
                                .or_else(|| pick_near(&b_verts, u_mid, u1, va1_info.3));
                        if let (Some(vb0_info), Some(vb1_info)) = (b0_opt, b1_opt)
                            && vb0_info.1 != vb1_info.1
                        {
                            let walk_slice =
                                |list: &[Coedge], from_i: usize, to_i: usize| -> Vec<Coedge> {
                                    let n = list.len();
                                    let mut out = Vec::new();
                                    let mut i = from_i;
                                    while i != to_i {
                                        out.push(list[i].clone());
                                        i = (i + 1) % n;
                                    }
                                    out
                                };
                            let slice_mid_u = |slice: &[Coedge]| -> f64 {
                                let Some(mid_c) = slice.get(slice.len() / 2) else {
                                    return f64::INFINITY;
                                };
                                let Some(pm) = sink
                                    .edges
                                    .iter()
                                    .find(|e| e.id == mid_c.edge)
                                    .and_then(|e| sink.curves.get(e.curve.0))
                                    .map(|cv| cv.point_at(0.5))
                                else {
                                    return f64::INFINITY;
                                };
                                surf.closest_point(pm, orig.domain, tolerance.linear())
                                    .map_or(f64::INFINITY, |pr| (pr.u - u_mid).abs())
                            };
                            let bot_01 = walk_slice(&kept_other_coedges, vb0_info.0, vb1_info.0);
                            let bot_10 = walk_slice(&kept_other_coedges, vb1_info.0, vb0_info.0);
                            let top_01 = walk_slice(&sub_coedges, va0_info.0, va1_info.0);
                            let top_10 = walk_slice(&sub_coedges, va1_info.0, va0_info.0);
                            let bot_01_is_mid = slice_mid_u(&bot_01) <= slice_mid_u(&bot_10);
                            let (bot_mid, bot_wrap, b_start_info, b_end_info) = if bot_01_is_mid {
                                (bot_01, bot_10, vb0_info, vb1_info)
                            } else {
                                (bot_10, bot_01, vb1_info, vb0_info)
                            };
                            let (top_mid, top_wrap, a_start_info, a_end_info) =
                                if bot_mid.last().and_then(end_v_of) == Some(b_end_info.1)
                                    && top_10.first().and_then(start_v_of) == Some(va1_info.1)
                                    && bot_01_is_mid
                                {
                                    (top_10, top_01, va0_info, va1_info)
                                } else if !bot_01_is_mid
                                    && top_01.first().and_then(start_v_of) == Some(va0_info.1)
                                {
                                    (top_01, top_10, va1_info, va0_info)
                                } else {
                                    (Vec::new(), Vec::new(), va0_info, va1_info)
                                };
                            if !bot_mid.is_empty() && !top_mid.is_empty() {
                                let make_cut_edge =
                                    |sink: &mut Sink,
                                     b_info: (usize, EntityId, Point3, f64, f64),
                                     a_info: (usize, EntityId, Point3, f64, f64)|
                                     -> EntityId {
                                        let straight = CurveDef::line(b_info.2, a_info.2);
                                        let max_dev = (1..16)
                                            .map(|s| {
                                                let t = s as f64 / 16.0;
                                                let ps = surf
                                                    .eval(
                                                        b_info.3 + (a_info.3 - b_info.3) * t,
                                                        b_info.4 + (a_info.4 - b_info.4) * t,
                                                    )
                                                    .point;
                                                ps.distance(straight.point_at(t))
                                            })
                                            .fold(0.0_f64, f64::max);
                                        let cv = if max_dev <= tolerance.linear() * 0.5 {
                                            straight
                                        } else if let Ok(mut ctrl) = fit_uniform_cubic(
                                            |t| {
                                                surf.eval(
                                                    b_info.3 + (a_info.3 - b_info.3) * t,
                                                    b_info.4 + (a_info.4 - b_info.4) * t,
                                                )
                                                .point
                                            },
                                            8,
                                        ) {
                                            let nc = ctrl.len();
                                            ctrl[0] = b_info.2;
                                            ctrl[nc - 1] = a_info.2;
                                            CurveDef::Nurbs(
                                                cadio_model::NurbsCurve::new(
                                                    3,
                                                    ctrl,
                                                    vec![1.0; nc],
                                                    uniform_cubic_knots(8),
                                                )
                                                .unwrap_or_else(|_| unreachable!()),
                                            )
                                        } else {
                                            straight
                                        };
                                        sink.push_edge(cv, [b_info.1, a_info.1])
                                    };
                                let e_cut_start = make_cut_edge(sink, b_start_info, a_start_info);
                                let e_cut_end = make_cut_edge(sink, b_end_info, a_end_info);
                                let mut loop_mid =
                                    Vec::with_capacity(bot_mid.len() + top_mid.len() + 2);
                                loop_mid.extend(bot_mid);
                                loop_mid.push(Coedge {
                                    edge: e_cut_end,
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                                loop_mid.extend(top_mid);
                                loop_mid.push(Coedge {
                                    edge: e_cut_start,
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                                rebuilt = Face {
                                    id: orig.id,
                                    surface: orig.surface,
                                    sense: orig.sense,
                                    loops: vec![Loop {
                                        coedges: loop_mid,
                                        split: None,
                                        internal: false,
                                    }],
                                    domain: orig.domain,
                                    tolerance: orig.tolerance,
                                };
                                let (s_du, s_dv) = ns_shifted.domain();
                                let l_h = u1 - u_mid;
                                let map_u_to_shift = |u_val: f64, is_high: bool| -> f64 {
                                    if is_high {
                                        u_val - u_mid
                                    } else {
                                        l_h + (u_val - u0)
                                    }
                                };
                                let bot_wrap_mapped: Vec<Coedge> = bot_wrap
                                    .into_iter()
                                    .map(|mut c| {
                                        c.pcurve = match c.pcurve {
                                            Some(cadio_model::PCurve::Line2 { from, to }) => {
                                                let mid_u = 0.5 * (from.x + to.x);
                                                let is_high = mid_u >= u_mid;
                                                Some(cadio_model::PCurve::Line2 {
                                                    from: Point2::new(
                                                        map_u_to_shift(from.x, is_high),
                                                        from.y,
                                                    ),
                                                    to: Point2::new(
                                                        map_u_to_shift(to.x, is_high),
                                                        to.y,
                                                    ),
                                                })
                                            }
                                            Some(cadio_model::PCurve::Nurbs2(mut n2)) => {
                                                let mid_u = if let Some(first) = n2.control.first()
                                                    && let Some(last) = n2.control.last()
                                                {
                                                    0.5 * (first.x + last.x)
                                                } else {
                                                    u0
                                                };
                                                let is_high = mid_u >= u_mid;
                                                for pt in &mut n2.control {
                                                    pt.x = map_u_to_shift(pt.x, is_high);
                                                }
                                                Some(cadio_model::PCurve::Nurbs2(n2))
                                            }
                                            _ => None,
                                        };
                                        c
                                    })
                                    .collect();
                                let sref_shift =
                                    sink.push_surface(SurfaceDef::Nurbs(Box::new(ns_shifted)));
                                let mut loop_wrap =
                                    Vec::with_capacity(bot_wrap_mapped.len() + top_wrap.len() + 2);
                                loop_wrap.extend(bot_wrap_mapped);
                                loop_wrap.push(Coedge {
                                    edge: e_cut_start,
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                                loop_wrap.extend(top_wrap);
                                loop_wrap.push(Coedge {
                                    edge: e_cut_end,
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                                let mut half_1 = Face {
                                    id: sink.builder.id(),
                                    surface: sref_shift,
                                    sense: orig.sense,
                                    loops: vec![Loop {
                                        coedges: loop_wrap,
                                        split: None,
                                        internal: false,
                                    }],
                                    domain: Some(Domain::new(s_du[0], s_du[1], s_dv[0], s_dv[1])),
                                    tolerance: orig.tolerance,
                                };
                                ensure_face_pcurves(sink, &mut half_1, tolerance);
                                extra_cyl_faces.push(half_1);
                            }
                        }
                    }
                }
            }
            ensure_face_pcurves(sink, &mut rebuilt, tolerance);
            rebuilt_faces.insert(*fid_val, rebuilt);
            continue;
        }
        let split =
            crate::face_split::SplitCurve::new(combined_curve.clone(), pc.clone(), closed_loop);
        let res = ctx
            .relimit_face(&split_body, fid, &[split], tolerance)
            .map_err(|err| refuse(format!("chain relimit failed: {err}")))?;
        let chain_mids: Vec<Point3> = ordered
            .iter()
            .filter_map(|&(eid, _)| {
                body.edge(eid)
                    .and_then(|e| body.curve(e.curve))
                    .map(|c| c.point_at(0.5))
            })
            .collect();
        let orig_chain_mid = body
            .edge(ordered[chain_rails[0].0].0)
            .and_then(|e| body.curve(e.curve))
            .map(|c| c.point_at(0.5))
            .unwrap_or_else(|| combined_curve.point_at(0.5));
        let mut best_clean: Option<(f64, Face)> = None;
        let mut best_any: Option<(f64, Face)> = None;
        for sub_id in &res.face_ids {
            let Some(f) = find_face(&res.sheet, *sub_id) else {
                continue;
            };
            let touches_orig_chain = f.loops.iter().flat_map(|l| &l.coedges).any(|c| {
                res.sheet
                    .edge(c.edge)
                    .and_then(|e| res.sheet.curve(e.curve))
                    .is_some_and(|cv| {
                        let pm = cv.point_at(0.5);
                        chain_mids
                            .iter()
                            .any(|&om| pm.distance(om) <= tolerance.linear() * 64.0)
                    })
            });
            let mut sum = Vector3::new(0.0, 0.0, 0.0);
            let mut count = 0usize;
            for l in &f.loops {
                for c in &l.coedges {
                    if let Some(e) = res.sheet.edge(c.edge) {
                        for vid in e.vertices {
                            if let Some(v) = res.sheet.vertex(vid) {
                                sum = sum + Vector3::from(v.point);
                                count += 1;
                            }
                        }
                    }
                }
            }
            let centroid_dist = if count > 0 {
                let inv = 1.0 / count as f64;
                Point3::new(sum.x * inv, sum.y * inv, sum.z * inv).distance(orig_chain_mid)
            } else {
                0.0
            };
            if !touches_orig_chain
                && (!closed_loop || f.loops.len() == orig.loops.len())
                && best_clean.as_ref().is_none_or(|(d, _)| centroid_dist > *d)
            {
                best_clean = Some((centroid_dist, f.clone()));
            }
            if best_any.as_ref().is_none_or(|(d, _)| centroid_dist > *d) {
                best_any = Some((centroid_dist, f.clone()));
            }
        }
        let kept = best_clean
            .or(best_any)
            .map(|(_, f)| f)
            .ok_or_else(|| refuse("chain relimit kept no face region"))?;

        let mut loops = Vec::with_capacity(kept.loops.len());
        for l in &kept.loops {
            let mut coedges = Vec::with_capacity(l.coedges.len());
            for c in &l.coedges {
                let (eid, flipped) = sink.sew_edge(&res.sheet, c.edge)?;
                let pc = c
                    .pcurve
                    .as_ref()
                    .map(|p| if flipped { flip_pcurve(p) } else { p.clone() });
                coedges.push(Coedge {
                    edge: eid,
                    sense: if flipped { c.sense.flipped() } else { c.sense },
                    pcurve: pc,
                });
            }
            loops.push(Loop {
                coedges,
                split: l.split,
                internal: l.internal,
            });
        }
        let mut rebuilt = Face {
            id: orig.id,
            surface: orig.surface,
            sense: orig.sense,
            loops,
            domain: kept.domain,
            tolerance: orig.tolerance,
        };

        // Find the single long rail edge on `rebuilt` matching `combined_curve.point_at(0.5)`.
        let comb_mid = combined_curve.point_at(0.5);
        let (long_eid, long_sense) = rebuilt
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
            .filter(|c| c.edge.value() >= first_new_id)
            .filter_map(|c| {
                let e = sink.edges.iter().find(|e| e.id == c.edge)?;
                let epm = sink.curves.get(e.curve.0)?.point_at(0.5);
                Some((epm.distance(comb_mid), c.edge, c.sense))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, eid, sense)| (eid, sense))
            .ok_or(KernelError::Degenerate {
                what: "combined chain rail edge not found in sink",
            })?;

        if m == 1 {
            let (rib_idx, is_a, _, _) = chain_rails[0];
            rail_edge_for_rib.insert((rib_idx, is_a), (long_eid, long_sense));
        } else if closed_loop {
            let long_curve = sink
                .edges
                .iter()
                .find(|e| e.id == long_eid)
                .and_then(|e| sink.curves.get(e.curve.0))
                .cloned()
                .ok_or(KernelError::Degenerate {
                    what: "closed long rail curve missing",
                })?;
            let p_ref = long_curve.point_at(0.5);
            let long_dir = if long_sense == Sense::Forward {
                long_curve.point_at(0.55) - long_curve.point_at(0.45)
            } else {
                long_curve.point_at(0.45) - long_curve.point_at(0.55)
            };
            let mut best_t = 0.0;
            let mut best_d = f64::MAX;
            for i in 0..64 {
                let t = i as f64 / 64.0;
                let d = combined_curve.point_at(t).distance(p_ref);
                if d < best_d {
                    best_d = d;
                    best_t = t;
                }
            }
            let tp = (best_t + 0.01).rem_euclid(1.0);
            let tm = (best_t - 0.01).rem_euclid(1.0);
            let comb_dir = combined_curve.point_at(tp) - combined_curve.point_at(tm);
            if long_dir.dot(comb_dir) < 0.0 {
                chain_rails.reverse();
                for item in &mut chain_rails {
                    item.3 = !item.3;
                }
            }
            let first_start = chain_rails[0]
                .2
                .point_at(if chain_rails[0].3 { 1.0 } else { 0.0 });
            let v0 = sink.vertex_at(first_start);
            let mut sub_coedges = Vec::with_capacity(m);
            let mut cur_v = v0;
            for (k, &(rib_idx, is_a, ref seg_cv, seg_rev)) in chain_rails.iter().enumerate() {
                let next_v = if k + 1 == m {
                    v0
                } else {
                    sink.vertex_at(seg_cv.point_at(if seg_rev { 0.0 } else { 1.0 }))
                };
                let oriented_endpoints = if seg_rev {
                    [next_v, cur_v]
                } else {
                    [cur_v, next_v]
                };
                let sub_eid = sink.push_edge(seg_cv.clone(), oriented_endpoints);
                let sub_sense = if seg_rev {
                    Sense::Reversed
                } else {
                    Sense::Forward
                };
                rail_edge_for_rib.insert((rib_idx, is_a), (sub_eid, sub_sense));
                sub_coedges.push(Coedge {
                    edge: sub_eid,
                    sense: sub_sense,
                    pcurve: None,
                });
                cur_v = next_v;
            }
            if let Some(l) = rebuilt.loops.first_mut() {
                l.coedges = sub_coedges;
            }
        } else {
            // Walk `long_eid` in `long_sense` from `start_v` to `end_v` and thread exact vertices.
            let long_verts = sink
                .edges
                .iter()
                .find(|e| e.id == long_eid)
                .map(|e| e.vertices)
                .ok_or(KernelError::Degenerate {
                    what: "long rail edge missing in sink",
                })?;
            let (start_v, end_v) = if long_sense == Sense::Forward {
                (long_verts[0], long_verts[1])
            } else {
                (long_verts[1], long_verts[0])
            };
            let start_pt = sink
                .point_of(start_v)
                .unwrap_or_else(|| combined_curve.point_at(0.0));
            if combined_curve.point_at(1.0).distance(start_pt)
                < combined_curve.point_at(0.0).distance(start_pt)
            {
                chain_rails.reverse();
                for item in &mut chain_rails {
                    item.3 = !item.3;
                }
            }
            let mut sub_coedges = Vec::with_capacity(m);
            let mut cur_v = start_v;
            for (k, &(rib_idx, is_a, ref seg_cv, seg_rev)) in chain_rails.iter().enumerate() {
                let next_v = if k + 1 == m {
                    end_v
                } else {
                    sink.vertex_at(seg_cv.point_at(if seg_rev { 0.0 } else { 1.0 }))
                };
                let oriented_endpoints = if seg_rev {
                    [next_v, cur_v]
                } else {
                    [cur_v, next_v]
                };
                let sub_eid = sink.push_edge(seg_cv.clone(), oriented_endpoints);
                let sub_sense = if seg_rev {
                    Sense::Reversed
                } else {
                    Sense::Forward
                };
                rail_edge_for_rib.insert((rib_idx, is_a), (sub_eid, sub_sense));
                sub_coedges.push(Coedge {
                    edge: sub_eid,
                    sense: sub_sense,
                    pcurve: None,
                });
                cur_v = next_v;
            }
            for l in &mut rebuilt.loops {
                let mut new_coedges = Vec::with_capacity(l.coedges.len() + m);
                for c in &l.coedges {
                    if c.edge == long_eid {
                        new_coedges.extend(sub_coedges.iter().cloned());
                    } else {
                        new_coedges.push(c.clone());
                    }
                }
                l.coedges = new_coedges;
            }
        }
        ensure_face_pcurves(sink, &mut rebuilt, tolerance);
        rebuilt_faces.insert(*fid_val, rebuilt);
    }

    Ok(ChainFaces {
        first_new_id,
        rebuilt_faces,
        extra_cyl_faces,
        split_cyl_other_chains,
        rail_edge_for_rib,
    })
}
