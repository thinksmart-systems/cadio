use super::*;

pub(super) fn finalize_blend_body(
    mut sink: Sink,
    occupants: Vec<Vec<Face>>,
    deleted_edges: &[EntityId],
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut gone: Vec<EntityId> = Vec::new();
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
            gone.push(e.id);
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
    for &eid in deleted_edges {
        journal.deleted(eid);
    }
    for e in gone {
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
        tolerance,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}

pub(super) fn vertex_setback_blend(
    body: &Body,
    vertex: EntityId,
    radius: f64,
    setback: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    use crate::surface_eval::SurfaceEval;
    let index = body.index();
    let v_pt = body
        .vertex(vertex)
        .ok_or(KernelError::Degenerate {
            what: "vertex setback blend names a vertex this body does not have",
        })?
        .point;
    let inc = index.edges_of_vertex(vertex);
    let n = inc.len();
    if n < 3 {
        return Err(refuse(
            "vertex setback blend requires at least 3 incident edges at the vertex",
        ));
    }

    // Order the N incident edges cyclically around `vertex` so `face_i` lies between `edge_i` and `edge_{(i+1)%N}`.
    let mut ordered_edges: Vec<EntityId> = Vec::with_capacity(n);
    let mut ordered_faces: Vec<EntityId> = Vec::with_capacity(n);
    let mut used_edges: BTreeSet<u64> = BTreeSet::new();
    let e0 = inc[0];
    let f0_list = index.faces_of_edge(e0);
    if f0_list.len() != 2 {
        return Err(refuse("vertex setback incident edge must bound 2 faces"));
    }
    let mut cur_e = e0;
    let mut cur_f = f0_list[0];
    for _ in 0..n {
        used_edges.insert(cur_e.value());
        ordered_edges.push(cur_e);
        ordered_faces.push(cur_f);
        let next_e = inc.iter().copied().find(|&eid| {
            !used_edges.contains(&eid.value()) && index.faces_of_edge(eid).contains(&cur_f)
        });
        let Some(ne) = next_e else {
            break;
        };
        let nf_list = index.faces_of_edge(ne);
        let Some(&nf) = nf_list.iter().find(|&&fid| fid != cur_f) else {
            return Err(refuse("vertex setback face walk is non-manifold"));
        };
        cur_e = ne;
        cur_f = nf;
    }
    if ordered_edges.len() != n {
        return Err(refuse(
            "incident edges at vertex do not form a single cycle",
        ));
    }

    struct ArmData {
        far_v: EntityId,
        dir_away: Vector3,
        q_left: Point3,
        q_right: Point3,
        c_stop: Point3,
        w_stop: f64,
        b_left: Point3,
        b_right: Point3,
        mid_far: Point3,
        w_far: f64,
        n_left: Vector3,
    }

    let mut arms: Vec<ArmData> = Vec::with_capacity(n);
    for i in 0..n {
        let eid = ordered_edges[i];
        let f_left_id = ordered_faces[(i + n - 1) % n];
        let f_right_id = ordered_faces[i];
        let edge = body.edge(eid).ok_or(KernelError::Degenerate {
            what: "missing incident edge",
        })?;
        let far_v = if edge.vertices[0] == vertex {
            edge.vertices[1]
        } else {
            edge.vertices[0]
        };
        let far_pt = body
            .vertex(far_v)
            .ok_or(KernelError::Degenerate {
                what: "missing far vertex",
            })?
            .point;
        let len = v_pt.distance(far_pt);
        if setback >= len - tolerance.linear() * 4.0 {
            return Err(refuse(format!(
                "vertex setback {setback} exceeds Edge({}) length {len}",
                eid.value()
            )));
        }
        let dir_away = (far_pt - v_pt)
            .normalized()
            .ok_or(KernelError::Degenerate {
                what: "degenerate incident edge",
            })?;
        let p_stop = v_pt + dir_away * setback;

        let f_left = find_face(body, f_left_id).ok_or(KernelError::Degenerate {
            what: "missing left face",
        })?;
        let f_right = find_face(body, f_right_id).ok_or(KernelError::Degenerate {
            what: "missing right face",
        })?;
        let s_left = body
            .surface(f_left.surface)
            .ok_or(KernelError::Degenerate {
                what: "missing left surface",
            })?;
        let s_right = body
            .surface(f_right.surface)
            .ok_or(KernelError::Degenerate {
                what: "missing right surface",
            })?;

        let n_left = s_left
            .closest_point(p_stop, f_left.domain, tolerance.linear())
            .and_then(|pr| outward_normal_at(s_left, f_left.sense, pr.u, pr.v))
            .ok_or_else(|| refuse("degenerate normal on left face"))?;
        let n_right = s_right
            .closest_point(p_stop, f_right.domain, tolerance.linear())
            .and_then(|pr| outward_normal_at(s_right, f_right.sense, pr.u, pr.v))
            .ok_or_else(|| refuse("degenerate normal on right face"))?;
        let in_left = inward_of(body, f_left, n_left, dir_away, v_pt, far_pt)
            .ok_or_else(|| refuse("inward direction failed on left face"))?;
        let convex = in_left.dot(n_right) < 0.0;
        let sign = if convex { -1.0 } else { 1.0 };

        let solve_at = |pk: Point3| -> Result<(Point3, Point3, Point3), KernelError> {
            let mut c = solve3([
                [
                    n_left.x,
                    n_left.y,
                    n_left.z,
                    n_left.dot(Vector3::from(pk)) + sign * radius,
                ],
                [
                    n_right.x,
                    n_right.y,
                    n_right.z,
                    n_right.dot(Vector3::from(pk)) + sign * radius,
                ],
                [
                    dir_away.x,
                    dir_away.y,
                    dir_away.z,
                    dir_away.dot(Vector3::from(pk)),
                ],
            ])
            .ok_or_else(|| refuse("singular rolling-ball station in vertex setback"))?;
            let mut ql = pk;
            let mut qr = pk;
            for _ in 0..16 {
                let pl = s_left
                    .closest_point(c, None, tolerance.linear() * 0.01)
                    .ok_or_else(|| refuse("closest_point failed on left face"))?;
                let pr = s_right
                    .closest_point(c, None, tolerance.linear() * 0.01)
                    .ok_or_else(|| refuse("closest_point failed on right face"))?;
                let nl = outward_normal_at(s_left, f_left.sense, pl.u, pl.v).unwrap_or(n_left);
                let nr = outward_normal_at(s_right, f_right.sense, pr.u, pr.v).unwrap_or(n_right);
                ql = pl.point;
                qr = pr.point;
                let f0 = (c - ql).dot(nl) - sign * radius;
                let f1 = (c - qr).dot(nr) - sign * radius;
                let f2 = (c - pk).dot(dir_away);
                if f0.abs().max(f1.abs()).max(f2.abs()) <= tolerance.linear() * 1e-2 {
                    break;
                }
                if let Some(dc) = solve3([
                    [nl.x, nl.y, nl.z, -f0],
                    [nr.x, nr.y, nr.z, -f1],
                    [dir_away.x, dir_away.y, dir_away.z, -f2],
                ]) {
                    c = c + Vector3::from(dc);
                } else {
                    break;
                }
            }
            Ok((c, ql, qr))
        };

        let (c_stop, q_left, q_right) = solve_at(p_stop)?;
        let (_c_far, q_far_left, q_far_right) = solve_at(far_pt)?;

        // Intersect the rail directions at `far_v` with the non-blended edges bounding `f_left` and `f_right` at `far_v`.
        let intersect_far_edge = |f_id: EntityId, q_stop: Point3, q_far: Point3| -> Point3 {
            let far_other_edge = index
                .edges_of_vertex(far_v)
                .iter()
                .copied()
                .find(|&other_eid| {
                    other_eid != eid && index.faces_of_edge(other_eid).contains(&f_id)
                });
            if let Some(oe_id) = far_other_edge
                && let Some(oe) = body.edge(oe_id)
                && let Some(frame) = frame_of(body, f_id)
            {
                let ov = if oe.vertices[0] == far_v {
                    oe.vertices[1]
                } else {
                    oe.vertices[0]
                };
                if let Some(ov_pt) = body.vertex(ov).map(|v| v.point)
                    && let Some(oe_dir) = (ov_pt - far_pt).normalized()
                    && let Some(rail_dir) = (q_far - q_stop).normalized()
                    && let Some(hit) = cross_in_frame(frame, q_far, rail_dir, far_pt, oe_dir)
                {
                    return hit;
                }
            }
            q_far
        };
        let b_left = intersect_far_edge(f_left_id, q_left, q_far_left);
        let b_right = intersect_far_edge(f_right_id, q_right, q_far_right);

        let d0 = (q_left - c_stop).normalized().unwrap_or(n_left);
        let d2 = (q_right - c_stop).normalized().unwrap_or(n_right);
        let w_stop = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        // `b_left` and `b_right` lie on the base/far face, whose two edges at `far_v` are tangent
        // to the far-end conic at `b_left` and `b_right` and intersect at `far_pt`.
        let mid_far = far_pt;
        let w_far = w_stop;

        arms.push(ArmData {
            far_v,
            dir_away,
            q_left,
            q_right,
            c_stop,
            w_stop,
            b_left,
            b_right,
            mid_far,
            w_far,
            n_left,
        });
    }

    // Build the 2N-edge closed setback loop + 2N inward tangents and call `fill_n_sided_patch`.
    let mut loop_curves: Vec<cadio_model::NurbsCurve> = Vec::with_capacity(2 * n);
    let mut loop_tangents: Vec<Vector3> = Vec::with_capacity(2 * n);
    for i in 0..n {
        let arm = &arms[i];
        let next_arm = &arms[(i + 1) % n];
        let d0 = (arm.q_left - arm.c_stop).normalized().unwrap_or(arm.n_left);
        let d2 = (arm.q_right - arm.c_stop)
            .normalized()
            .unwrap_or(arm.n_left);
        let bis = (d0 + d2).normalized().unwrap_or(d0);
        let r_stop = arm.q_left.distance(arm.c_stop).max(tolerance.linear());
        let mid_ctrl = arm.c_stop + bis * (r_stop / arm.w_stop);
        let k_stop = (2.0 * arm.w_stop) / 3.0;
        let p1_stop = arm.q_left + (mid_ctrl - arm.q_left) * k_stop;
        let p2_stop = arm.q_right + (mid_ctrl - arm.q_right) * k_stop;
        let arc_stop = cadio_model::NurbsCurve::new(
            3,
            vec![arm.q_left, p1_stop, p2_stop, arm.q_right],
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to build setback end arc",
        })?;
        loop_curves.push(arc_stop);
        loop_tangents.push(arm.dir_away * -1.0);

        // Trim curve on `face_i` from `arm.q_right` to `next_arm.q_left`.
        let trim_mid = arm.q_right.midpoint(next_arm.q_left);
        let trim_line = cadio_model::NurbsCurve::new(
            1,
            vec![arm.q_right, next_arm.q_left],
            vec![1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to build setback face trim curve",
        })?;
        let f_i = find_face(body, ordered_faces[i]).ok_or(KernelError::Degenerate {
            what: "missing face_i",
        })?;
        let s_i = body.surface(f_i.surface).ok_or(KernelError::Degenerate {
            what: "missing surface_i",
        })?;
        let n_fi = s_i
            .closest_point(trim_mid, f_i.domain, tolerance.linear())
            .and_then(|pr| outward_normal_at(s_i, f_i.sense, pr.u, pr.v))
            .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        let raw_in = v_pt - trim_mid;
        let tan_in = (raw_in - n_fi * raw_in.dot(n_fi))
            .normalized()
            .unwrap_or(arm.dir_away * -1.0);
        loop_curves.push(trim_line);
        loop_tangents.push(tan_in);
    }

    let corner_patches = crate::nurbs_ops::fill_n_sided_patch(
        &loop_curves,
        &loop_tangents,
        tolerance.linear() * 16.0,
    )?;
    let m_loop = loop_curves.len();
    if corner_patches.len() != m_loop {
        return Err(refuse("fill_n_sided_patch returned unexpected patch count"));
    }

    let incident_set: BTreeSet<u64> = ordered_edges.iter().map(|e| e.value()).collect();
    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|v| v.id != vertex)
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| !incident_set.contains(&e.id.value()))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    // Create 2N boundary vertices V_j, 2N midpoint vertices M_j, and center P_c.
    let pc_pt = corner_patches[0].control[0][0];
    let pc_vid = sink.vertex_at(pc_pt);
    let mut v_ring: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut m_ring: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut e_left: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut e_right: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut e_spoke: Vec<EntityId> = Vec::with_capacity(m_loop);

    for curve in loop_curves.iter().take(m_loop) {
        let [low, _high] = curve.domain();
        let v_pt_j = curve.point_at(low);
        v_ring.push(sink.vertex_at(v_pt_j));
    }
    for j in 0..m_loop {
        let [low, high] = loop_curves[j].domain();
        let mid_u = 0.5 * (low + high);
        let (lh, rh) = crate::nurbs_ops::split_curve(&loop_curves[j], mid_u)?;
        let m_pt_j = lh.point_at(lh.domain()[1]);
        let mv = sink.vertex_at(m_pt_j);
        m_ring.push(mv);
        e_left.push(sink.push_edge(CurveDef::Nurbs(lh), [v_ring[j], mv]));
        e_right.push(sink.push_edge(CurveDef::Nurbs(rh), [mv, v_ring[(j + 1) % m_loop]]));

        let spoke_ctrl = corner_patches[j].control[0].clone();
        let spoke_curve = cadio_model::NurbsCurve::new(
            4,
            spoke_ctrl,
            vec![1.0; 5],
            vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to extract corner spoke curve",
        })?;
        e_spoke.push(sink.push_edge(CurveDef::Nurbs(spoke_curve), [pc_vid, mv]));
    }

    // Build the 2N corner patch faces.
    let n_c_approx = arms
        .iter()
        .fold(Vector3::new(0.0, 0.0, 0.0), |acc, a| {
            acc + a.dir_away * -1.0
        })
        .normalized()
        .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let mut new_faces: Vec<Face> = Vec::with_capacity(m_loop + n);
    for j in 0..m_loop {
        let prev = (j + m_loop - 1) % m_loop;
        let mut patch_nurbs = corner_patches[j].clone();
        for side in [
            crate::nurbs_ops::SurfaceSide::LowU,
            crate::nurbs_ops::SurfaceSide::HighU,
            crate::nurbs_ops::SurfaceSide::LowV,
            crate::nurbs_ops::SurfaceSide::HighV,
        ] {
            if let Ok(ext) = crate::nurbs_ops::extrapolate_surface(&patch_nurbs, side, 0.05) {
                patch_nurbs = ext;
            }
        }
        let (pdu, pdv) = patch_nurbs.domain();
        let surf_def = SurfaceDef::Nurbs(Box::new(patch_nurbs));
        let patch_normal = surf_def
            .eval(0.5 * (pdu[0] + pdu[1]), 0.5 * (pdv[0] + pdv[1]))
            .normal;
        let patch_sense = if patch_normal.dot(n_c_approx) >= 0.0 {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let sref = sink.push_surface(surf_def);
        let coedges = vec![
            Coedge {
                edge: e_spoke[prev],
                sense: Sense::Forward,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(0.0, 0.0),
                    to: Point2::new(1.0, 0.0),
                }),
            },
            Coedge {
                edge: e_right[prev],
                sense: Sense::Forward,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(1.0, 0.0),
                    to: Point2::new(1.0, 1.0),
                }),
            },
            Coedge {
                edge: e_left[j],
                sense: Sense::Forward,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(1.0, 1.0),
                    to: Point2::new(0.0, 1.0),
                }),
            },
            Coedge {
                edge: e_spoke[j],
                sense: Sense::Reversed,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(0.0, 0.0),
                    to: Point2::new(0.0, 1.0),
                }),
            },
        ];
        new_faces.push(Face {
            id: sink.builder.id(),
            surface: sref,
            sense: patch_sense,
            loops: vec![Loop {
                coedges,
                split: None,
                internal: false,
            }],
            domain: Some(Domain::new(pdu[0], pdu[1], pdv[0], pdv[1])),
            tolerance,
        });
    }

    // Build the N ribbon faces and rail / far-arc edges.
    let mut rail_left_edges: Vec<EntityId> = Vec::with_capacity(n);
    let mut rail_right_edges: Vec<EntityId> = Vec::with_capacity(n);
    let mut arc_far_edges: Vec<EntityId> = Vec::with_capacity(n);
    let mut b_left_vids: Vec<EntityId> = Vec::with_capacity(n);
    let mut b_right_vids: Vec<EntityId> = Vec::with_capacity(n);

    for i in 0..n {
        let arm = &arms[i];
        let vl_far = sink.vertex_at(arm.b_left);
        let vr_far = sink.vertex_at(arm.b_right);
        b_left_vids.push(vl_far);
        b_right_vids.push(vr_far);
        let vl_stop = v_ring[2 * i];
        let vr_stop = v_ring[2 * i + 1];

        let e_rl = sink.push_edge(line_between(arm.b_left, arm.q_left), [vl_far, vl_stop]);
        let e_rr = sink.push_edge(line_between(arm.b_right, arm.q_right), [vr_far, vr_stop]);
        rail_left_edges.push(e_rl);
        rail_right_edges.push(e_rr);

        let d0 = (arm.q_left - arm.c_stop).normalized().unwrap_or(arm.n_left);
        let d2 = (arm.q_right - arm.c_stop)
            .normalized()
            .unwrap_or(arm.n_left);
        let bis_stop = (d0 + d2).normalized().unwrap_or(d0);
        let r_stop = arm.q_left.distance(arm.c_stop).max(tolerance.linear());
        let mid_stop = arm.c_stop + bis_stop * (r_stop / arm.w_stop);
        let k_stop = (2.0 * arm.w_stop) / 3.0;
        let p1_stop = arm.q_left + (mid_stop - arm.q_left) * k_stop;
        let p2_stop = arm.q_right + (mid_stop - arm.q_right) * k_stop;

        let mid_far = arm.mid_far;
        let k_far = (2.0 * arm.w_far) / 3.0;
        let p1_far = arm.b_left + (mid_far - arm.b_left) * k_far;
        let p2_far = arm.b_right + (mid_far - arm.b_right) * k_far;

        let arc_far_curve = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                3,
                vec![arm.b_left, p1_far, p2_far, arm.b_right],
                vec![1.0; 4],
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .map_err(|_| KernelError::Degenerate {
                what: "failed to build ribbon far arc",
            })?,
        );
        let e_af = sink.push_edge(arc_far_curve, [vl_far, vr_far]);
        arc_far_edges.push(e_af);

        let mut rib_nurbs = NurbsSurface::new(
            1,
            3,
            vec![
                vec![arm.q_left, p1_stop, p2_stop, arm.q_right],
                vec![arm.b_left, p1_far, p2_far, arm.b_right],
            ],
            vec![vec![1.0; 4], vec![1.0; 4]],
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to build setback ribbon surface",
        })?;
        rib_nurbs = crate::nurbs_ops::elevate_surface_degree_u(&rib_nurbs, 2)?;
        for side in [
            crate::nurbs_ops::SurfaceSide::LowU,
            crate::nurbs_ops::SurfaceSide::HighU,
            crate::nurbs_ops::SurfaceSide::LowV,
            crate::nurbs_ops::SurfaceSide::HighV,
        ] {
            if let Ok(ext) = crate::nurbs_ops::extrapolate_surface(&rib_nurbs, side, 0.05) {
                rib_nurbs = ext;
            }
        }
        let (rdu, rdv) = rib_nurbs.domain();
        let rib_surf = SurfaceDef::Nurbs(Box::new(rib_nurbs));
        let rib_n_mid = rib_surf.eval(0.5, 0.5).normal;
        let rib_sense = if rib_n_mid.dot(arm.n_left) >= 0.0 {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let sref = sink.push_surface(rib_surf);
        let rib_coedges = vec![
            Coedge {
                edge: e_af,
                sense: Sense::Forward,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(1.0, 0.0),
                    to: Point2::new(1.0, 1.0),
                }),
            },
            Coedge {
                edge: e_rr,
                sense: Sense::Forward,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(1.0, 1.0),
                    to: Point2::new(0.0, 1.0),
                }),
            },
            Coedge {
                edge: e_right[2 * i],
                sense: Sense::Reversed,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(0.0, 0.5),
                    to: Point2::new(0.0, 1.0),
                }),
            },
            Coedge {
                edge: e_left[2 * i],
                sense: Sense::Reversed,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(0.0, 0.0),
                    to: Point2::new(0.0, 0.5),
                }),
            },
            Coedge {
                edge: e_rl,
                sense: Sense::Reversed,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(1.0, 0.0),
                    to: Point2::new(0.0, 0.0),
                }),
            },
        ];
        new_faces.push(Face {
            id: sink.builder.id(),
            surface: sref,
            sense: rib_sense,
            loops: vec![Loop {
                coedges: rib_coedges,
                split: None,
                internal: false,
            }],
            domain: Some(Domain::new(rdu[0], rdu[1], rdv[0], rdv[1])),
            tolerance,
        });
    }

    // Shorten far edges touching `arm.far_v` on each face `f_i` so they start/end at `b_right[i]` / `b_left[(i+1)%N]`.
    let mut far_edge_updates: BTreeMap<u64, (EntityId, EntityId)> = BTreeMap::new();
    for i in 0..n {
        let next = (i + 1) % n;
        let f_id = ordered_faces[i];
        let v_a = arms[i].far_v;
        let v_b = arms[next].far_v;
        let b_a = b_right_vids[i];
        let b_b = b_left_vids[next];
        if let Some(base_eid) = body
            .edges
            .iter()
            .find(|e| {
                !incident_set.contains(&e.id.value())
                    && index.faces_of_edge(e.id).contains(&f_id)
                    && ((e.vertices[0] == v_a && e.vertices[1] == v_b)
                        || (e.vertices[0] == v_b && e.vertices[1] == v_a))
            })
            .map(|e| e.id)
        {
            let Some(e_orig) = body.edge(base_eid) else {
                continue;
            };
            let (new_v0, new_v1) = if e_orig.vertices[0] == v_a {
                (b_a, b_b)
            } else {
                (b_b, b_a)
            };
            let p0 = sink.point_of(new_v0).unwrap_or(arms[i].b_right);
            let p1 = sink.point_of(new_v1).unwrap_or(arms[next].b_left);
            if let Some(se) = sink.edges.iter_mut().find(|e| e.id == base_eid) {
                se.vertices = [new_v0, new_v1];
                let cref = CurveRef(sink.curves.len());
                sink.curves.push(line_between(p0, p1));
                se.curve = cref;
            }
            far_edge_updates.insert(base_eid.value(), (new_v0, new_v1));
        }
    }

    // Rebuild faces in the body:
    // - `ordered_faces[i]` replaces `edge_i` + `edge_{next}` with `rail_right[i]`, `e_left[2*i+1]`, `e_right[2*i+1]`, `rail_left[next]`
    // - Other faces touching `far_v` splice `arc_far[i]` between `b_left[i]` and `b_right[i]`.
    let face_to_idx: BTreeMap<u64, usize> = ordered_faces
        .iter()
        .enumerate()
        .map(|(i, fid)| (fid.value(), i))
        .collect();
    let mut occupants = Vec::with_capacity(body.shells.len());
    let mut corner_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut faces_out = Vec::with_capacity(shell.faces.len());
        for f in &shell.faces {
            if let Some(&i) = face_to_idx.get(&f.id.value()) {
                corner_shell = s_idx;
                let next = (i + 1) % n;
                let e_curr = ordered_edges[i];
                let e_next = ordered_edges[next];
                let mut f_new = f.clone();
                for l in &mut f_new.loops {
                    let pos_curr = l.coedges.iter().position(|c| c.edge == e_curr);
                    let pos_next = l.coedges.iter().position(|c| c.edge == e_next);
                    let curr_first = match (pos_curr, pos_next) {
                        (Some(pc), Some(pn)) => {
                            let n_c = l.coedges.len();
                            (pc + 1) % n_c == pn
                        }
                        _ => true,
                    };
                    let mut coedges = Vec::new();
                    let mut inserted = false;
                    for c in &l.coedges {
                        if c.edge == e_curr || c.edge == e_next {
                            if !inserted {
                                inserted = true;
                                if curr_first {
                                    coedges.push(Coedge {
                                        edge: rail_right_edges[i],
                                        sense: Sense::Forward,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: e_left[2 * i + 1],
                                        sense: Sense::Forward,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: e_right[2 * i + 1],
                                        sense: Sense::Forward,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: rail_left_edges[next],
                                        sense: Sense::Reversed,
                                        pcurve: None,
                                    });
                                } else {
                                    coedges.push(Coedge {
                                        edge: rail_left_edges[next],
                                        sense: Sense::Forward,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: e_right[2 * i + 1],
                                        sense: Sense::Reversed,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: e_left[2 * i + 1],
                                        sense: Sense::Reversed,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: rail_right_edges[i],
                                        sense: Sense::Reversed,
                                        pcurve: None,
                                    });
                                }
                            }
                        } else {
                            let mut cc = c.clone();
                            cc.pcurve = None;
                            coedges.push(cc);
                        }
                    }
                    l.coedges = coedges;
                }
                ensure_face_pcurves(&sink, &mut f_new, tolerance);
                faces_out.push(f_new);
            } else {
                let mut f_new = f.clone();
                for l in &mut f_new.loops {
                    let m = l.coedges.len();
                    let mut patched = Vec::with_capacity(m + n);
                    for ci in 0..m {
                        let c = &l.coedges[ci];
                        let mut cc = c.clone();
                        cc.pcurve = None;
                        patched.push(cc);
                        let next_c = &l.coedges[(ci + 1) % m];
                        let c_end = sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                            if c.sense == Sense::Forward {
                                e.vertices[1]
                            } else {
                                e.vertices[0]
                            }
                        });
                        let ns = sink.edges.iter().find(|e| e.id == next_c.edge).map(|e| {
                            if next_c.sense == Sense::Forward {
                                e.vertices[0]
                            } else {
                                e.vertices[1]
                            }
                        });
                        if let (Some(ce), Some(ns)) = (c_end, ns)
                            && ce != ns
                        {
                            for i in 0..n {
                                if ce == b_left_vids[i] && ns == b_right_vids[i] {
                                    patched.push(Coedge {
                                        edge: arc_far_edges[i],
                                        sense: Sense::Forward,
                                        pcurve: None,
                                    });
                                    break;
                                } else if ce == b_right_vids[i] && ns == b_left_vids[i] {
                                    patched.push(Coedge {
                                        edge: arc_far_edges[i],
                                        sense: Sense::Reversed,
                                        pcurve: None,
                                    });
                                    break;
                                }
                            }
                        }
                    }
                    l.coedges = patched;
                }
                ensure_face_pcurves(&sink, &mut f_new, tolerance);
                faces_out.push(f_new);
            }
        }
        occupants.push(faces_out);
    }
    if let Some(shell) = occupants.get_mut(corner_shell) {
        shell.extend(new_faces);
    }

    finalize_blend_body(sink, occupants, &ordered_edges, tolerance)
}
