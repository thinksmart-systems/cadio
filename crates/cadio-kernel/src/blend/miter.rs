use super::*;

pub(super) fn blend_two_edge_miter_variable(
    body: &Body,
    ordered: &[(EntityId, bool)],
    laws: &[RadiusLaw],
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let (e0_id, fwd0) = ordered[0];
    let (e1_id, fwd1) = ordered[1];
    let r0 = solve_ribbon_data(body, e0_id, &laws[0], chord_width, tolerance)?;
    let r1 = solve_ribbon_data(body, e1_id, &laws[1], chord_width, tolerance)?;

    let f0_ids = [r0.face_a.id, r0.face_b.id];
    let f1_ids = [r1.face_a.id, r1.face_b.id];
    let shared_face = f0_ids
        .into_iter()
        .find(|f| f1_ids.contains(f))
        .ok_or_else(|| {
            refuse("two-edge sharp variable corner needs the two edges to bound a common face")
        })?;

    let e0 = body
        .edge(e0_id)
        .ok_or(KernelError::Degenerate { what: "missing e0" })?;
    let v_corner = if fwd0 { e0.vertices[1] } else { e0.vertices[0] };
    let v_corner_pt = body
        .vertex(v_corner)
        .ok_or(KernelError::Degenerate {
            what: "missing v_corner",
        })?
        .point;

    let outer_face_0 = if r0.face_a.id == shared_face {
        r0.face_b.id
    } else {
        r0.face_a.id
    };
    let outer_face_1 = if r1.face_a.id == shared_face {
        r1.face_b.id
    } else {
        r1.face_a.id
    };
    let index = body.index();
    let e_unblended = index
        .edges_of_vertex(v_corner)
        .iter()
        .copied()
        .find(|&eid| {
            eid != e0_id && eid != e1_id && {
                let fs = index.faces_of_edge(eid);
                fs.contains(&outer_face_0) && fs.contains(&outer_face_1)
            }
        })
        .ok_or_else(|| {
            refuse("two-edge sharp variable corner needs an unblended third edge at the vertex")
        })?;

    let r_corner = if fwd0 {
        *r0.radii.last().unwrap_or(&laws[0].eval(1.0))
    } else {
        r0.radii[0]
    };

    let shared_frame = frame_of(body, shared_face)
        .ok_or_else(|| refuse("sharp 2-edge variable corner requires planar shared face"))?;
    let inner_0 = if r0.face_a.id == shared_face {
        &r0.rail_a_curve
    } else {
        &r0.rail_b_curve
    };
    let inner_1 = if r1.face_a.id == shared_face {
        &r1.rail_a_curve
    } else {
        &r1.rail_b_curve
    };
    let outer_0 = if r0.face_a.id == outer_face_0 {
        &r0.rail_a_curve
    } else {
        &r0.rail_b_curve
    };
    let outer_1 = if r1.face_a.id == outer_face_1 {
        &r1.rail_a_curve
    } else {
        &r1.rail_b_curve
    };

    let dir_0 = edge_tangent_at(body, e0_id, !fwd0).unwrap_or_else(|| Vector3::new(1.0, 0.0, 0.0));
    let dir_1 = edge_tangent_at(body, e1_id, fwd1).unwrap_or_else(|| Vector3::new(0.0, 1.0, 0.0));
    let p_in0_end = inner_0.point_at(if fwd0 { 1.0 } else { 0.0 });
    let p_in1_start = inner_1.point_at(if fwd1 { 0.0 } else { 1.0 });
    let p_shared = cross_in_frame(shared_frame, p_in0_end, dir_0, p_in1_start, dir_1)
        .ok_or_else(|| refuse("inner contact rails on shared face do not intersect cleanly"))?;

    let unblended_e = body.edge(e_unblended).ok_or(KernelError::Degenerate {
        what: "missing unblended edge",
    })?;
    let other_v = if unblended_e.vertices[0] == v_corner {
        unblended_e.vertices[1]
    } else {
        unblended_e.vertices[0]
    };
    let other_pt = body
        .vertex(other_v)
        .ok_or(KernelError::Degenerate {
            what: "missing other vertex",
        })?
        .point;
    let unblended_dir = (other_pt - v_corner_pt)
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    let p_out0_end = outer_0.point_at(if fwd0 { 1.0 } else { 0.0 });
    let p_out1_start = outer_1.point_at(if fwd1 { 0.0 } else { 1.0 });
    let proj_u = 0.5
        * ((p_out0_end - v_corner_pt).dot(unblended_dir)
            + (p_out1_start - v_corner_pt).dot(unblended_dir));
    let p_outer = v_corner_pt + unblended_dir * proj_u.max(r_corner * 0.25);

    let shared_out = find_face(body, shared_face)
        .and_then(|f| body.surface(f.surface).map(|s| (f.sense, s)))
        .and_then(|(sense, s)| match s {
            SurfaceDef::Plane { normal, .. } => {
                let n = if sense == Sense::Forward {
                    *normal
                } else {
                    *normal * -1.0
                };
                n.normalized()
            }
            _ => None,
        })
        .unwrap_or(shared_frame.normal);
    let sign = if r0.convex { -1.0 } else { 1.0 };
    let c_corner = p_shared + shared_out * (sign * r_corner);
    let miter_curve = {
        let d0 = (p_shared - c_corner).normalized().unwrap_or(shared_out);
        let d2 = (p_outer - c_corner).normalized().unwrap_or(shared_out);
        let w = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let bis = (d0 + d2).normalized().unwrap_or(d0);
        let mid_ctrl = c_corner + bis * (r_corner / w);
        CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                2,
                vec![p_shared, mid_ctrl, p_outer],
                vec![1.0, w, 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .map_err(|_| KernelError::Degenerate {
                what: "failed to construct 2-edge variable miter curve",
            })?,
        )
    };

    let clip_ribbon_end = |rib: &RibbonSolved,
                           is_end: bool,
                           p_in: Point3,
                           p_out: Point3|
     -> Result<RibbonSolved, KernelError> {
        let mut qa = rib.qa_pts.clone();
        let mut qb = rib.qb_pts.clone();
        let mut ctr = rib.centers.clone();
        let last = qa.len() - 1;
        let idx = if is_end { last } else { 0 };
        let clip_one = |pts: &mut [Point3], target: Point3, from_end: bool| {
            let far_idx = if from_end { 0 } else { last };
            let dir = (pts[idx] - pts[far_idx])
                .normalized()
                .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
            let s_cut = (target - pts[far_idx])
                .dot(dir)
                .max(tolerance.linear() * 4.0);
            let k_cut = if from_end {
                let mut k_last = 0usize;
                for k in 0..last {
                    if (pts[k] - pts[far_idx]).dot(dir) <= s_cut {
                        k_last = k;
                    }
                }
                k_last.min(last.saturating_sub(1))
            } else {
                let mut k_last = last;
                for k in (1..=last).rev() {
                    if (pts[k] - pts[far_idx]).dot(dir) <= s_cut {
                        k_last = k;
                    }
                }
                k_last.max(1)
            };
            let anchor = pts[k_cut];
            if from_end {
                let denom = (last - k_cut).max(1) as f64;
                for (offset, pt) in pts[k_cut..=last].iter_mut().enumerate() {
                    let u = offset as f64 / denom;
                    *pt = anchor + (target - anchor) * u;
                }
            } else {
                let denom = k_cut.max(1) as f64;
                for (k, pt) in pts[..=k_cut].iter_mut().enumerate() {
                    let u = k as f64 / denom;
                    *pt = target + (anchor - target) * u;
                }
            }
            pts[idx] = target;
        };
        if rib.face_a.id == shared_face {
            clip_one(&mut qa, p_in, is_end);
            clip_one(&mut qb, p_out, is_end);
        } else {
            clip_one(&mut qa, p_out, is_end);
            clip_one(&mut qb, p_in, is_end);
        }
        ctr[idx] = c_corner;
        build_ribbon_from_samples_with_continuity(
            rib.edge_id,
            rib.face_a.clone(),
            rib.face_b.clone(),
            rib.surf_a.clone(),
            rib.surf_b.clone(),
            rib.n_a_mid,
            rib.n_b_mid,
            rib.convex,
            rib.closed,
            rib.p_mid,
            ctr,
            qa,
            qb,
            rib.radii.clone(),
            BlendContinuity::G1Circular,
            tolerance,
        )
    };

    let r0_clipped = clip_ribbon_end(&r0, fwd0, p_shared, p_outer)?;
    let r1_clipped = clip_ribbon_end(&r1, !fwd1, p_shared, p_outer)?;

    assemble_variable_miter_pair(
        body,
        e0_id,
        e1_id,
        fwd0,
        fwd1,
        v_corner,
        e_unblended,
        shared_face,
        outer_face_0,
        outer_face_1,
        p_shared,
        p_outer,
        miter_curve,
        r0_clipped,
        r1_clipped,
        tolerance,
    )
}

#[allow(clippy::too_many_arguments)]
fn assemble_variable_miter_pair(
    body: &Body,
    e0_id: EntityId,
    e1_id: EntityId,
    fwd0: bool,
    fwd1: bool,
    v_corner: EntityId,
    e_unblended: EntityId,
    shared_face: EntityId,
    outer_face_0: EntityId,
    outer_face_1: EntityId,
    p_shared: Point3,
    p_outer: Point3,
    miter_curve: CurveDef,
    r0: RibbonSolved,
    r1: RibbonSolved,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let e0 = body
        .edge(e0_id)
        .ok_or(KernelError::Degenerate { what: "missing e0" })?;
    let e1 = body
        .edge(e1_id)
        .ok_or(KernelError::Degenerate { what: "missing e1" })?;
    let v0_far = if fwd0 { e0.vertices[0] } else { e0.vertices[1] };
    let v1_far = if fwd1 { e1.vertices[1] } else { e1.vertices[0] };

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|v| v.id != v_corner && v.id != v0_far && v.id != v1_far)
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| e.id != e0_id && e.id != e1_id)
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    let v_shared = sink.vertex_at(p_shared);
    let v_outer = sink.vertex_at(p_outer);
    let e_miter = sink.push_edge(miter_curve, [v_shared, v_outer]);

    if let Some(eu) = sink.edges.iter_mut().find(|e| e.id == e_unblended) {
        if eu.vertices[0] == v_corner {
            eu.vertices[0] = v_outer;
        } else if eu.vertices[1] == v_corner {
            eu.vertices[1] = v_outer;
        }
        if let (Some(pa), Some(pb)) = (
            sink.vertices
                .iter()
                .find(|v| v.id == eu.vertices[0])
                .map(|v| v.point),
            sink.vertices
                .iter()
                .find(|v| v.id == eu.vertices[1])
                .map(|v| v.point),
        ) {
            let cref = CurveRef(sink.curves.len());
            sink.curves.push(line_between(pa, pb));
            eu.curve = cref;
        }
    }

    let shared_far_to_near = |old_eid: EntityId, old_far_v: EntityId| -> bool {
        let Some(old_e) = body.edge(old_eid) else {
            return false;
        };
        let Some(sf) = find_face(body, shared_face) else {
            return false;
        };
        let Some(c) = sf
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
            .find(|c| c.edge == old_eid)
        else {
            return false;
        };
        let (s, _) = directed(old_e, c.sense);
        s == old_far_v
    };
    let s0_far_to_near = shared_far_to_near(e0_id, v0_far);
    let s1_far_to_near = shared_far_to_near(e1_id, v1_far);

    let push_rib_rails_and_face =
        |sink: &mut Sink,
         rib: &RibbonSolved,
         at_end_is_corner: bool,
         shared_ftn: bool|
         -> Result<(Face, EntityId, EntityId, EntityId, Point3, Point3), KernelError> {
            let n_u = rib.ctrl_a.len();
            let va0 = sink.vertex_at(rib.ctrl_a[0]);
            let va1 = sink.vertex_at(rib.ctrl_a[n_u - 1]);
            let vb0 = sink.vertex_at(rib.ctrl_b[0]);
            let vb1 = sink.vertex_at(rib.ctrl_b[n_u - 1]);
            let e_ra = sink.push_edge(rib.rail_a_curve.clone(), [va0, va1]);
            let e_rb = sink.push_edge(rib.rail_b_curve.clone(), [vb0, vb1]);
            let far_u = if at_end_is_corner { 0 } else { n_u - 1 };
            let (vf_a, vf_b) = if at_end_is_corner {
                (va0, vb0)
            } else {
                (va1, vb1)
            };
            let far_curve = CurveDef::Nurbs(
                cadio_model::NurbsCurve::new(
                    2,
                    vec![rib.ctrl_a[far_u], rib.ctrl_mid[far_u], rib.ctrl_b[far_u]],
                    vec![1.0, rib.w_mid[far_u], 1.0],
                    vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                )
                .map_err(|_| KernelError::Degenerate {
                    what: "failed to construct far cross arc",
                })?,
            );
            let e_far = sink.push_edge(far_curve, [vf_a, vf_b]);

            let mut rib_nurbs_ext = rib.ribbon_nurbs.clone();
            for side in [
                crate::nurbs_ops::SurfaceSide::LowU,
                crate::nurbs_ops::SurfaceSide::HighU,
                crate::nurbs_ops::SurfaceSide::LowV,
                crate::nurbs_ops::SurfaceSide::HighV,
            ] {
                extrapolate_surface_if_low_span(&mut rib_nurbs_ext, side, 0.05);
            }
            let (r_du, r_dv) = rib_nurbs_ext.domain();
            let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
            let rib_surf_ext = SurfaceDef::Nurbs(Box::new(rib_nurbs_ext));
            use crate::surface_eval::SurfaceEval;
            let rib_n_mid = rib_surf_ext
                .eval(0.5 * (r_du[0] + r_du[1]), 0.5 * (r_dv[0] + r_dv[1]))
                .normal;
            let rib_sense = if rib_n_mid.dot(rib.n_a_mid) >= 0.0 {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            let sref = sink.push_surface(rib_surf_ext);

            let a_is_shared = rib.face_a.id == shared_face;
            let (e_shared, e_outer) = if a_is_shared {
                (e_ra, e_rb)
            } else {
                (e_rb, e_ra)
            };
            let far_to_corner_sense = if at_end_is_corner {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            let corner_to_far_sense = far_to_corner_sense.flipped();
            let coedges = if shared_ftn {
                // shared_face walks shared_rail far->corner, so rib_face walks it corner->far.
                vec![
                    Coedge {
                        edge: e_shared,
                        sense: corner_to_far_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_far,
                        sense: if a_is_shared {
                            Sense::Forward
                        } else {
                            Sense::Reversed
                        },
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_outer,
                        sense: far_to_corner_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_miter,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ]
            } else {
                // shared_face walks shared_rail corner->far, so rib_face walks it far->corner.
                vec![
                    Coedge {
                        edge: e_shared,
                        sense: far_to_corner_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_miter,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_outer,
                        sense: corner_to_far_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_far,
                        sense: if a_is_shared {
                            Sense::Reversed
                        } else {
                            Sense::Forward
                        },
                        pcurve: None,
                    },
                ]
            };
            let rib_face = Face {
                id: sink.builder.id(),
                surface: sref,
                sense: rib_sense,
                loops: vec![Loop {
                    coedges,
                    split: None,
                    internal: false,
                }],
                domain: Some(rib_dom),
                tolerance,
            };
            Ok((
                rib_face,
                e_ra,
                e_rb,
                e_far,
                rib.ctrl_a[far_u],
                rib.ctrl_b[far_u],
            ))
        };

    let (rib_face_0, ra0, rb0, e_far_0, pa_far_0, pb_far_0) =
        push_rib_rails_and_face(&mut sink, &r0, fwd0, s0_far_to_near)?;
    let (rib_face_1, ra1, rb1, e_far_1, pa_far_1, pb_far_1) =
        push_rib_rails_and_face(&mut sink, &r1, !fwd1, s1_far_to_near)?;

    let replace_chain_coedges = |sink: &mut Sink,
                                 face: &mut Face,
                                 old_e: EntityId,
                                 new_e: EntityId,
                                 old_far_v: EntityId,
                                 far_pt: Point3,
                                 near_pt: Point3| {
        let new_verts = sink
            .edges
            .iter()
            .find(|e| e.id == new_e)
            .map(|e| e.vertices)
            .unwrap_or([v_shared, v_shared]);
        for l in &mut face.loops {
            let mut out_c = Vec::with_capacity(l.coedges.len());
            for c in &l.coedges {
                if c.edge == old_e
                    && let Some(old_edge) = body.edge(old_e)
                {
                    let (old_s, _) = directed(old_edge, c.sense);
                    let starts_at_far = old_s == old_far_v;
                    let target_start_pt = if starts_at_far { far_pt } else { near_pt };
                    let p0 = sink.point_of(new_verts[0]).unwrap_or(far_pt);
                    let p1 = sink.point_of(new_verts[1]).unwrap_or(near_pt);
                    let sense = if p0.distance(target_start_pt) <= p1.distance(target_start_pt) {
                        Sense::Forward
                    } else {
                        Sense::Reversed
                    };
                    out_c.push(Coedge {
                        edge: new_e,
                        sense,
                        pcurve: None,
                    });
                } else {
                    out_c.push(c.clone());
                }
            }
            l.coedges = out_c;
        }
        let v_far_new = sink.vertex_at(far_pt);
        for l in &mut face.loops {
            for c in &l.coedges {
                if let Some(ei) = sink.edges.iter().position(|e| e.id == c.edge) {
                    let mut upd = false;
                    for v in &mut sink.edges[ei].vertices {
                        if *v == old_far_v {
                            *v = v_far_new;
                            upd = true;
                        }
                    }
                    if upd {
                        let [ev0, ev1] = sink.edges[ei].vertices;
                        if let (Some(p0), Some(p1)) = (sink.point_of(ev0), sink.point_of(ev1)) {
                            let cref = CurveRef(sink.curves.len());
                            sink.curves.push(line_between(p0, p1));
                            sink.edges[ei].curve = cref;
                        }
                    }
                }
            }
        }
    };

    let (e0_shared_rail, e0_outer_rail) = if r0.face_a.id == shared_face {
        (ra0, rb0)
    } else {
        (rb0, ra0)
    };
    let (e1_shared_rail, e1_outer_rail) = if r1.face_a.id == shared_face {
        (ra1, rb1)
    } else {
        (rb1, ra1)
    };
    let (pa_far0_shared, pa_far0_outer) = if r0.face_a.id == shared_face {
        (pa_far_0, pb_far_0)
    } else {
        (pb_far_0, pa_far_0)
    };
    let (pa_far1_shared, pa_far1_outer) = if r1.face_a.id == shared_face {
        (pa_far_1, pb_far_1)
    } else {
        (pb_far_1, pa_far_1)
    };

    let mut occupants = Vec::with_capacity(body.shells.len());
    let mut rib_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut out_faces = shell.faces.clone();
        // Pass 1: update shared and outer faces first so `sink.edges` has the shortened far-end edges.
        for fc in &mut out_faces {
            if fc.id == shared_face {
                rib_shell = s_idx;
                replace_chain_coedges(
                    &mut sink,
                    fc,
                    e0_id,
                    e0_shared_rail,
                    v0_far,
                    pa_far0_shared,
                    p_shared,
                );
                replace_chain_coedges(
                    &mut sink,
                    fc,
                    e1_id,
                    e1_shared_rail,
                    v1_far,
                    pa_far1_shared,
                    p_shared,
                );
            } else if fc.id == outer_face_0 {
                replace_chain_coedges(
                    &mut sink,
                    fc,
                    e0_id,
                    e0_outer_rail,
                    v0_far,
                    pa_far0_outer,
                    p_outer,
                );
            } else if fc.id == outer_face_1 {
                replace_chain_coedges(
                    &mut sink,
                    fc,
                    e1_id,
                    e1_outer_rail,
                    v1_far,
                    pa_far1_outer,
                    p_outer,
                );
            }
        }
        // Pass 2: patch open gaps on remaining end-cap faces now that `sink.edges` reflects Pass 1.
        for fc in &mut out_faces {
            if fc.id == shared_face || fc.id == outer_face_0 || fc.id == outer_face_1 {
                continue;
            }
            for (arc_edge, pa, pb) in [(e_far_0, pa_far_0, pb_far_0), (e_far_1, pa_far_1, pb_far_1)]
            {
                for l in &mut fc.loops {
                    let n_c = l.coedges.len();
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
                        let next_start = sink.edges.iter().find(|e| e.id == next_c.edge).map(|e| {
                            if next_c.sense == Sense::Forward {
                                e.vertices[0]
                            } else {
                                e.vertices[1]
                            }
                        });
                        if let (Some(ce), Some(ns)) = (c_end, next_start)
                            && ce != ns
                            && let (Some(p0), Some(p1)) = (sink.point_of(ce), sink.point_of(ns))
                        {
                            if p0.distance(pa) <= tolerance.linear() * 32.0
                                && p1.distance(pb) <= tolerance.linear() * 32.0
                            {
                                patched.push(Coedge {
                                    edge: arc_edge,
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                            } else if p0.distance(pb) <= tolerance.linear() * 32.0
                                && p1.distance(pa) <= tolerance.linear() * 32.0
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
        occupants.push(out_faces);
    }
    if let Some(shell) = occupants.get_mut(rib_shell) {
        shell.push(rib_face_0);
        shell.push(rib_face_1);
    }
    for shell in &mut occupants {
        for f in shell.iter_mut() {
            if matches!(
                sink.surfaces.get(f.surface.0),
                Some(SurfaceDef::Plane { .. })
            ) {
                for l in &mut f.loops {
                    for c in &mut l.coedges {
                        c.pcurve = None;
                    }
                }
            }
        }
    }
    finalize_blend_body(sink, occupants, &[e0_id, e1_id], tolerance)
}

pub(super) fn blend_variable_corner_component(
    body: &Body,
    comp_edges: &[EntityId],
    v_edges: &BTreeMap<u64, Vec<EntityId>>,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut corner_r: BTreeMap<u64, f64> = BTreeMap::new();
    let index = body.index();
    for (&vid, inc) in v_edges {
        if inc.len() < 3 {
            continue;
        }
        let mut radii = Vec::with_capacity(inc.len());
        for &eid in inc {
            let e = body.edge(eid).ok_or(KernelError::Degenerate {
                what: "missing corner edge",
            })?;
            let r_edge = if let Some(w) = chord_width {
                constant_chordal_radius_for_edge(body, &index, eid, w, tolerance)
                    .unwrap_or_else(|| law.representative())
            } else {
                let s = if e.vertices[0].value() == vid {
                    0.0
                } else {
                    1.0
                };
                law.eval(s)
            };
            radii.push(r_edge);
        }
        let r0 = radii[0];
        if !radii
            .iter()
            .all(|&r| (r - r0).abs() <= tolerance.linear() * 64.0)
        {
            return Err(refuse(
                "incident edges meeting at an N >= 3 corner must evaluate to a matching corner radius",
            ));
        }
        corner_r.insert(vid, r0);
    }

    let (&_first_corner_vid, &r_corner) = corner_r
        .iter()
        .next()
        .ok_or_else(|| refuse("variable corner component has no shared corner vertex"))?;
    let mut plans = Vec::with_capacity(comp_edges.len());
    for &eid in comp_edges {
        plans.push(plan_of(
            body,
            &index,
            eid,
            Shape::Fillet(r_corner),
            tolerance,
        )?);
    }
    let mut base = ruled(body, &index, &plans, Shape::Fillet(r_corner), tolerance)?;
    if matches!(law, RadiusLaw::Constant(_)) || chord_width.is_some() {
        return Ok(base);
    }

    for &eid in comp_edges {
        let Some(orig_edge) = body.edge(eid) else {
            continue;
        };
        let v0 = orig_edge.vertices[0];
        let v1 = orig_edge.vertices[1];
        let r_start = corner_r
            .get(&v0.value())
            .copied()
            .unwrap_or_else(|| law.eval(0.0));
        let r_end = corner_r
            .get(&v1.value())
            .copied()
            .unwrap_or_else(|| law.eval(1.0));
        if (r_start - r_end).abs() <= tolerance.linear() * 32.0 {
            continue;
        }
        let free_at_0 = v_edges.get(&v0.value()).map_or(0, Vec::len) == 1;
        let free_at_1 = v_edges.get(&v1.value()).map_or(0, Vec::len) == 1;
        if !(free_at_0 ^ free_at_1) {
            continue;
        }
        let p0 = body.vertex(v0).map(|v| v.point);
        let p1 = body.vertex(v1).map(|v| v.point);
        if let (Some(p0), Some(p1)) = (p0, p1) {
            let free_pt = if free_at_0 { p0 } else { p1 };
            let r_free = if free_at_0 { r_start } else { r_end };
            let dir = (p1 - p0)
                .normalized()
                .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            let faces = index.faces_of_edge(eid);
            if faces.len() == 2
                && let (Some(fa), Some(fb)) = (find_face(body, faces[0]), find_face(body, faces[1]))
                && let (
                    Some(SurfaceDef::Plane { normal: na, .. }),
                    Some(SurfaceDef::Plane { normal: nb, .. }),
                ) = (body.surface(fa.surface), body.surface(fb.surface))
            {
                let na_u = (if fa.sense == Sense::Forward {
                    *na
                } else {
                    *na * -1.0
                })
                .normalized();
                let nb_u = (if fb.sense == Sense::Forward {
                    *nb
                } else {
                    *nb * -1.0
                })
                .normalized();
                if let (Some(na_u), Some(nb_u)) = (na_u, nb_u) {
                    let in_a = inward_of(body, fa, na_u, dir, p0, p1);
                    let in_b = inward_of(body, fb, nb_u, dir, p0, p1);
                    if let (Some(in_a), Some(in_b)) = (in_a, in_b) {
                        let old_c = free_pt + (in_a + in_b) * r_corner;
                        let old_qa = free_pt + in_a * r_corner;
                        let old_qb = free_pt + in_b * r_corner;
                        let new_c = free_pt + (in_a + in_b) * r_free;
                        let new_qa = free_pt + in_a * r_free;
                        let new_qb = free_pt + in_b * r_free;
                        if let Ok(updated) = morph_corner_strip_far_end(
                            &base.body, old_c, old_qa, old_qb, new_c, new_qa, new_qb, r_free,
                            r_corner, tolerance,
                        ) {
                            base.body = updated;
                        }
                    }
                }
            }
        }
    }
    Ok(base)
}

#[allow(clippy::too_many_arguments)]
fn morph_corner_strip_far_end(
    body: &Body,
    old_c: Point3,
    old_qa: Point3,
    old_qb: Point3,
    new_c: Point3,
    new_qa: Point3,
    new_qb: Point3,
    r_free: f64,
    r_corner: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let mut out = body.clone();
    let reach = tolerance.linear() * 32.0;
    let va_id = out
        .vertices
        .iter()
        .find(|v| v.point.distance(old_qa) <= reach)
        .map(|v| v.id)
        .ok_or(KernelError::Degenerate {
            what: "missing far vertex a",
        })?;
    let vb_id = out
        .vertices
        .iter()
        .find(|v| v.point.distance(old_qb) <= reach)
        .map(|v| v.id)
        .ok_or(KernelError::Degenerate {
            what: "missing far vertex b",
        })?;
    for v in &mut out.vertices {
        if v.id == va_id {
            v.point = new_qa;
        } else if v.id == vb_id {
            v.point = new_qb;
        }
    }
    let strip_idx = out
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .position(|f| {
            matches!(out.surface(f.surface), Some(SurfaceDef::Cylinder { .. }))
                && f.loops.iter().flat_map(|l| &l.coedges).any(|c| {
                    out.edge(c.edge)
                        .is_some_and(|e| e.vertices.contains(&va_id) && e.vertices.contains(&vb_id))
                })
        })
        .ok_or(KernelError::Degenerate {
            what: "strip cylinder not found",
        })?;
    let strip_face = out.shells[0].faces[strip_idx].clone();
    let far_arc_eid = strip_face
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .find(|&eid| {
            out.edge(eid)
                .is_some_and(|e| e.vertices.contains(&va_id) && e.vertices.contains(&vb_id))
        })
        .ok_or(KernelError::Degenerate {
            what: "far cross arc missing",
        })?;
    let cyl_axis = match out.surface(strip_face.surface) {
        Some(SurfaceDef::Cylinder { axis, .. }) => *axis,
        _ => Vector3::new(0.0, 0.0, 1.0),
    };
    if let Some(arc_c) = arc_between(new_c, cyl_axis, r_free, new_qa, new_qb)
        && let Some(edge_slot) = out.edges.iter_mut().find(|e| e.id == far_arc_eid)
    {
        let swapped = edge_slot.vertices[0] != va_id;
        let final_c = if swapped {
            arc_between(new_c, cyl_axis, r_free, new_qb, new_qa).unwrap_or(arc_c)
        } else {
            arc_c
        };
        let cref = edge_slot.curve;
        out.curves[cref.0] = final_c;
    }
    let mut corner_arc_eid = None;
    for c in &strip_face.loops[0].coedges {
        let Some(e) = out.edge(c.edge).cloned() else {
            continue;
        };
        if e.id != far_arc_eid && !e.vertices.contains(&va_id) && !e.vertices.contains(&vb_id) {
            corner_arc_eid = Some(e.id);
        }
    }
    for e_idx in 0..out.edges.len() {
        let eid = out.edges[e_idx].id;
        if eid == far_arc_eid {
            continue;
        }
        let vs = out.edges[e_idx].vertices;
        if (vs.contains(&va_id) || vs.contains(&vb_id))
            && let (Some(pa), Some(pb)) = (
                out.vertex(vs[0]).map(|v| v.point),
                out.vertex(vs[1]).map(|v| v.point),
            )
            && matches!(
                out.curve(out.edges[e_idx].curve),
                Some(CurveDef::Line { .. })
            )
        {
            let cref = out.edges[e_idx].curve;
            out.curves[cref.0] = line_between(pa, pb);
        }
    }
    let err = |what| KernelError::Degenerate { what };
    let corner_e = corner_arc_eid
        .and_then(|id| out.edge(id).cloned())
        .ok_or_else(|| err("corner arc missing"))?;
    let ca_pt = out
        .vertex(corner_e.vertices[0])
        .ok_or_else(|| err("corner arc vertex missing"))?
        .point;
    let cb_pt = out
        .vertex(corner_e.vertices[1])
        .ok_or_else(|| err("corner arc vertex missing"))?
        .point;
    let (ca, cb) = if ca_pt.distance(new_qa) <= ca_pt.distance(new_qb) {
        (ca_pt, cb_pt)
    } else {
        (cb_pt, ca_pt)
    };
    let c_corner_proj = ca + (old_c - old_qa);
    let corner_mid = {
        let d0 = (ca - c_corner_proj)
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let d2 = (cb - c_corner_proj)
            .normalized()
            .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
        let w = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let bis = (d0 + d2).normalized().unwrap_or(d0);
        (c_corner_proj + bis * (r_corner / w), w)
    };
    let far_mid = {
        let d0 = (new_qa - new_c)
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let d2 = (new_qb - new_c)
            .normalized()
            .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
        let w = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let bis = (d0 + d2).normalized().unwrap_or(d0);
        (new_c + bis * (r_free / w), w)
    };
    let mut canal = NurbsSurface::new(
        1,
        2,
        vec![vec![new_qa, far_mid.0, new_qb], vec![ca, corner_mid.0, cb]],
        vec![vec![1.0, far_mid.1, 1.0], vec![1.0, corner_mid.1, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .map_err(|_| KernelError::Degenerate {
        what: "canal NURBS strip failed",
    })?;
    for side in [
        crate::nurbs_ops::SurfaceSide::LowU,
        crate::nurbs_ops::SurfaceSide::HighU,
        crate::nurbs_ops::SurfaceSide::LowV,
        crate::nurbs_ops::SurfaceSide::HighV,
    ] {
        extrapolate_surface_if_low_span(&mut canal, side, 0.02);
    }
    use crate::surface_eval::SurfaceEval;
    let (du, dv) = canal.domain();
    let sref = SurfaceRef(out.surfaces.len());
    let sdef = SurfaceDef::Nurbs(Box::new(canal));
    let n_eval = sdef
        .eval(0.5 * (du[0] + du[1]), 0.5 * (dv[0] + dv[1]))
        .normal;
    let n_orig = (far_mid.0 - new_c).normalized().unwrap_or(n_eval);
    let sense = if n_eval.dot(n_orig) >= 0.0 {
        strip_face.sense
    } else {
        strip_face.sense.flipped()
    };
    out.surfaces.push(sdef);
    out.shells[0].faces[strip_idx].surface = sref;
    out.shells[0].faces[strip_idx].sense = sense;
    out.shells[0].faces[strip_idx].domain = Some(Domain::new(du[0], du[1], dv[0], dv[1]));
    for c in &mut out.shells[0].faces[strip_idx].loops[0].coedges {
        c.pcurve = None;
    }
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(out)
}
