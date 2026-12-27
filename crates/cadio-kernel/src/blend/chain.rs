use super::*;

pub(super) fn blend_tangent_variable_chain_with_continuity(
    body: &Body,
    ordered: &[(EntityId, bool)],
    laws: &[RadiusLaw],
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut ribbons = Vec::with_capacity(ordered.len());
    for (&(eid, _), law) in ordered.iter().zip(laws) {
        ribbons.push(solve_ribbon_data_with_continuity(
            body,
            eid,
            law,
            chord_width,
            continuity,
            tolerance,
        )?);
    }

    let n_rib = ordered.len();
    let chain_closed = {
        let (e_first, fwd_first) = ordered[0];
        let (e_last, fwd_last) = ordered[n_rib - 1];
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
        v_start.is_some() && v_start == v_end
    };

    let chain_edge_ids: BTreeSet<u64> = ordered.iter().map(|&(e, _)| e.value()).collect();
    let mut internal_verts: BTreeSet<u64> = BTreeSet::new();
    let mut terminal_verts: Vec<EntityId> = Vec::new();
    for (idx, &(eid, fwd)) in ordered.iter().enumerate() {
        let e = body.edge(eid).ok_or(KernelError::Degenerate {
            what: "missing chain edge",
        })?;
        let v_s = if fwd { e.vertices[0] } else { e.vertices[1] };
        let v_e = if fwd { e.vertices[1] } else { e.vertices[0] };
        if idx > 0 || chain_closed {
            internal_verts.insert(v_s.value());
        } else {
            terminal_verts.push(v_s);
        }
        if idx + 1 < n_rib || chain_closed {
            internal_verts.insert(v_e.value());
        } else {
            terminal_verts.push(v_e);
        }
    }

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|v| !internal_verts.contains(&v.id.value()) && !terminal_verts.contains(&v.id))
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| !chain_edge_ids.contains(&e.id.value()))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    let n_junctions = if chain_closed { n_rib } else { n_rib - 1 };
    for j in 0..n_junctions {
        let i_curr = j;
        let i_next = (j + 1) % n_rib;
        let (_, fwd_c) = ordered[i_curr];
        let (_, fwd_n) = ordered[i_next];
        let end_idx_c = if fwd_c {
            ribbons[i_curr].qa_pts.len() - 1
        } else {
            0
        };
        let start_idx_n = if fwd_n {
            0
        } else {
            ribbons[i_next].qa_pts.len() - 1
        };
        let qa_c = ribbons[i_curr].qa_pts[end_idx_c];
        let qb_c = ribbons[i_curr].qb_pts[end_idx_c];
        let qa_n = ribbons[i_next].qa_pts[start_idx_n];
        let qb_n = ribbons[i_next].qb_pts[start_idx_n];
        let swap_next =
            qa_c.distance(qb_n) + qb_c.distance(qa_n) < qa_c.distance(qa_n) + qb_c.distance(qb_n);
        let (mid_a, mid_b) = if !swap_next {
            (qa_c.midpoint(qa_n), qb_c.midpoint(qb_n))
        } else {
            (qa_c.midpoint(qb_n), qb_c.midpoint(qa_n))
        };
        let mid_c =
            ribbons[i_curr].centers[end_idx_c].midpoint(ribbons[i_next].centers[start_idx_n]);
        ribbons[i_curr].qa_pts[end_idx_c] = mid_a;
        ribbons[i_curr].qb_pts[end_idx_c] = mid_b;
        ribbons[i_curr].centers[end_idx_c] = mid_c;
        if !swap_next {
            ribbons[i_next].qa_pts[start_idx_n] = mid_a;
            ribbons[i_next].qb_pts[start_idx_n] = mid_b;
        } else {
            ribbons[i_next].qb_pts[start_idx_n] = mid_a;
            ribbons[i_next].qa_pts[start_idx_n] = mid_b;
        }
        ribbons[i_next].centers[start_idx_n] = mid_c;
    }

    for rib in &mut ribbons {
        *rib = build_ribbon_from_samples_with_continuity(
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
            rib.centers.clone(),
            rib.qa_pts.clone(),
            rib.qb_pts.clone(),
            rib.radii.clone(),
            continuity,
            tolerance,
        )?;
    }

    let ChainFaces {
        first_new_id,
        rebuilt_faces,
        extra_cyl_faces,
        split_cyl_other_chains,
        rail_edge_for_rib,
    } = relimit_chain_faces(
        body,
        ordered,
        &ribbons,
        &mut sink,
        &chain_edge_ids,
        &internal_verts,
        chain_closed,
    )?;
    let mut ribbon_faces: Vec<Face> = Vec::with_capacity(n_rib);
    let mut end_arcs_to_patch: Vec<(EntityId, EntityId, Point3, Point3)> = Vec::new();
    for (r_idx, rib) in ribbons.iter().enumerate() {
        let n_u = rib.ctrl_a.len();
        let (rail_edge_a, sense_a) =
            *rail_edge_for_rib
                .get(&(r_idx, true))
                .ok_or(KernelError::Degenerate {
                    what: "chain rail edge a not found",
                })?;
        let (rail_edge_b, sense_b) =
            *rail_edge_for_rib
                .get(&(r_idx, false))
                .ok_or(KernelError::Degenerate {
                    what: "chain rail edge b not found",
                })?;

        let ra_verts = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_a)
            .map(|e| e.vertices)
            .ok_or(KernelError::Degenerate {
                what: "missing rail_edge_a",
            })?;
        let (va0, va1) = if sink
            .point_of(ra_verts[0])
            .unwrap_or(rib.ctrl_a[0])
            .distance(rib.ctrl_a[0])
            <= sink
                .point_of(ra_verts[1])
                .unwrap_or(rib.ctrl_a[n_u - 1])
                .distance(rib.ctrl_a[0])
        {
            (ra_verts[0], ra_verts[1])
        } else {
            (ra_verts[1], ra_verts[0])
        };
        let rb_verts = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_b)
            .map(|e| e.vertices)
            .ok_or(KernelError::Degenerate {
                what: "missing rail_edge_b",
            })?;
        let (vb0, vb1) = if sink
            .point_of(rb_verts[0])
            .unwrap_or(rib.ctrl_b[0])
            .distance(rib.ctrl_b[0])
            <= sink
                .point_of(rb_verts[1])
                .unwrap_or(rib.ctrl_b[n_u - 1])
                .distance(rib.ctrl_b[0])
        {
            (rb_verts[0], rb_verts[1])
        } else {
            (rb_verts[1], rb_verts[0])
        };
        let pa0_snap = sink.point_of(va0).unwrap_or(rib.ctrl_a[0]);
        let pb0_snap = sink.point_of(vb0).unwrap_or(rib.ctrl_b[0]);
        let pa1_snap = sink.point_of(va1).unwrap_or(rib.ctrl_a[n_u - 1]);
        let pb1_snap = sink.point_of(vb1).unwrap_or(rib.ctrl_b[n_u - 1]);

        let mut rib_nurbs_ext = rib.ribbon_nurbs.clone();
        let last_u_rib = rib_nurbs_ext.control.len() - 1;
        let last_v_rib = rib_nurbs_ext.control[0].len() - 1;
        let da0 = pa0_snap - rib_nurbs_ext.control[0][0];
        let db0 = pb0_snap - rib_nurbs_ext.control[0][last_v_rib];
        let da1 = pa1_snap - rib_nurbs_ext.control[last_u_rib][0];
        let db1 = pb1_snap - rib_nurbs_ext.control[last_u_rib][last_v_rib];
        for j in 0..=last_v_rib {
            let frac = j as f64 / last_v_rib as f64;
            rib_nurbs_ext.control[0][j] =
                rib_nurbs_ext.control[0][j] + da0 * (1.0 - frac) + db0 * frac;
            rib_nurbs_ext.control[last_u_rib][j] =
                rib_nurbs_ext.control[last_u_rib][j] + da1 * (1.0 - frac) + db1 * frac;
        }
        let ctrl_mid_0 = rib.ctrl_mid[0] + (da0 + db0) * 0.5;
        let ctrl_mid_1 = rib.ctrl_mid[n_u - 1] + (da1 + db1) * 0.5;
        let end_0_curve = make_cross_section_curve(
            pa0_snap,
            pb0_snap,
            ctrl_mid_0,
            rib.w_mid[0],
            rib.g2_sections.as_ref().map(|s| &s[0]),
        )?;
        let end_1_curve = make_cross_section_curve(
            pa1_snap,
            pb1_snap,
            ctrl_mid_1,
            rib.w_mid[n_u - 1],
            rib.g2_sections.as_ref().map(|s| &s[n_u - 1]),
        )?;

        for side in [
            crate::nurbs_ops::SurfaceSide::LowV,
            crate::nurbs_ops::SurfaceSide::HighV,
        ] {
            extrapolate_surface_if_low_span(&mut rib_nurbs_ext, side, 0.05);
        }
        let (r_du, r_dv) = rib_nurbs_ext.domain();
        let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
        let rib_surf_ext = SurfaceDef::Nurbs(Box::new(rib_nurbs_ext));
        use crate::surface_eval::SurfaceEval;
        let v_low = rib_surf_ext
            .closest_point(
                rib.rail_a_curve.point_at(0.5),
                Some(rib_dom),
                tolerance.linear(),
            )
            .map_or(r_dv[0], |p| p.v);
        let v_high = rib_surf_ext
            .closest_point(
                rib.rail_b_curve.point_at(0.5),
                Some(rib_dom),
                tolerance.linear(),
            )
            .map_or(r_dv[1], |p| p.v);

        let mut get_or_push_cross = |va: EntityId, vb: EntityId, curve: CurveDef| -> EntityId {
            for existing in &sink.edges {
                if existing.vertices == [va, vb] || existing.vertices == [vb, va] {
                    return existing.id;
                }
            }
            sink.push_edge(curve, [va, vb])
        };

        let e_cross_0 = get_or_push_cross(va0, vb0, end_0_curve);
        let e_cross_1 = get_or_push_cross(va1, vb1, end_1_curve);
        if let Some(edge_orig) = body.edge(rib.edge_id) {
            if terminal_verts.contains(&edge_orig.vertices[0]) {
                end_arcs_to_patch.push((edge_orig.vertices[0], e_cross_0, pa0_snap, pb0_snap));
            }
            if terminal_verts.contains(&edge_orig.vertices[1]) {
                end_arcs_to_patch.push((edge_orig.vertices[1], e_cross_1, pa1_snap, pb1_snap));
            }
        }

        let ra_sense = sense_a.flipped();
        let rib_n_mid = rib_surf_ext
            .eval(0.5 * (r_du[0] + r_du[1]), v_low)
            .normal
            .normalized()
            .unwrap_or(rib.n_a_mid);
        let rib_sense = if rib_n_mid.dot(rib.n_a_mid) >= 0.0 {
            Sense::Forward
        } else {
            Sense::Reversed
        };

        let ra_end = if ra_sense == Sense::Forward {
            ra_verts[1]
        } else {
            ra_verts[0]
        };
        let (c_end, vb_end, c_start, vb_start) = if ra_end == va1 {
            (e_cross_1, vb1, e_cross_0, vb0)
        } else {
            (e_cross_0, vb0, e_cross_1, vb1)
        };
        let cross_sense = |eid: EntityId, start_v: EntityId| -> Sense {
            sink.edges
                .iter()
                .find(|e| e.id == eid)
                .map_or(Sense::Forward, |e| {
                    if e.vertices[0] == start_v {
                        Sense::Forward
                    } else {
                        Sense::Reversed
                    }
                })
        };
        let c_end_sense = cross_sense(c_end, ra_end);
        let rb_sense = if rb_verts[0] == vb_end {
            Sense::Forward
        } else {
            let _ = sense_b;
            Sense::Reversed
        };
        let c_start_sense = cross_sense(c_start, vb_start);
        let sref = sink.push_surface(rib_surf_ext);
        let u_p = |v_id: EntityId| -> f64 {
            if v_id == va0 || v_id == vb0 {
                r_du[0]
            } else {
                r_du[1]
            }
        };
        let v_p = |v_id: EntityId| -> f64 {
            if v_id == va0 || v_id == va1 {
                v_low
            } else {
                v_high
            }
        };
        let line_pc = |eid: EntityId| -> Option<cadio_model::PCurve> {
            let e = sink.edges.iter().find(|e| e.id == eid)?;
            Some(cadio_model::PCurve::Line2 {
                from: Point2::new(u_p(e.vertices[0]), v_p(e.vertices[0])),
                to: Point2::new(u_p(e.vertices[1]), v_p(e.vertices[1])),
            })
        };
        let coedges = vec![
            Coedge {
                edge: rail_edge_a,
                sense: ra_sense,
                pcurve: line_pc(rail_edge_a),
            },
            Coedge {
                edge: c_end,
                sense: c_end_sense,
                pcurve: line_pc(c_end),
            },
            Coedge {
                edge: rail_edge_b,
                sense: rb_sense,
                pcurve: line_pc(rail_edge_b),
            },
            Coedge {
                edge: c_start,
                sense: c_start_sense,
                pcurve: line_pc(c_start),
            },
        ];
        ribbon_faces.push(Face {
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
        });
    }

    let rebuilt_edge_map: BTreeMap<u64, (EntityId, bool)> = {
        let mut map = BTreeMap::new();
        for orig_e in &body.edges {
            if chain_edge_ids.contains(&orig_e.id.value()) {
                continue;
            }
            let Some(retired_v) = terminal_verts
                .iter()
                .find(|tv| orig_e.vertices.contains(tv))
                .copied()
            else {
                continue;
            };
            let kept_v = if orig_e.vertices[0] == retired_v {
                orig_e.vertices[1]
            } else {
                orig_e.vertices[0]
            };
            for f in rebuilt_faces.values() {
                for c in f.loops.iter().flat_map(|l| &l.coedges) {
                    if c.edge.value() < first_new_id {
                        continue;
                    }
                    if let Some(ce) = sink.edges.iter().find(|e| e.id == c.edge)
                        && ce.vertices.contains(&kept_v)
                        && let Some(new_other) = ce
                            .vertices
                            .iter()
                            .find(|&&v| v != kept_v)
                            .and_then(|&v| sink.point_of(v))
                        && end_arcs_to_patch.iter().any(|&(_, _, pa, pb)| {
                            new_other.distance(pa) <= tolerance.linear() * 32.0
                                || new_other.distance(pb) <= tolerance.linear() * 32.0
                        })
                    {
                        let same_dir = (orig_e.vertices[0] == kept_v && ce.vertices[0] == kept_v)
                            || (orig_e.vertices[1] == kept_v && ce.vertices[1] == kept_v);
                        map.insert(orig_e.id.value(), (ce.id, !same_dir));
                    }
                }
            }
        }
        map
    };

    let mut occupants = Vec::with_capacity(body.shells.len());
    let mut ribbon_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut faces_out = Vec::with_capacity(shell.faces.len() + n_rib);
        for f in &shell.faces {
            if let Some(rebuilt) = rebuilt_faces.get(&f.id.value()) {
                ribbon_shell = s_idx;
                let mut rb = rebuilt.clone();
                let extra_rb = unseam_nurbs_face(&mut sink, &mut rb, tolerance);
                faces_out.push(rb);
                faces_out.extend(extra_rb);
                continue;
            }
            let mut f_cloned = f.clone();
            for (old_e, new_es, other_flipped) in &split_cyl_other_chains {
                for l in &mut f_cloned.loops {
                    let mut nc = Vec::with_capacity(l.coedges.len() + new_es.len());
                    for c in &l.coedges {
                        if c.edge == *old_e {
                            let eff = if *other_flipped {
                                c.sense.flipped()
                            } else {
                                c.sense
                            };
                            match eff {
                                Sense::Forward => {
                                    for &ne in new_es {
                                        nc.push(Coedge {
                                            edge: ne,
                                            sense: Sense::Forward,
                                            pcurve: None,
                                        });
                                    }
                                }
                                Sense::Reversed => {
                                    for &ne in new_es.iter().rev() {
                                        nc.push(Coedge {
                                            edge: ne,
                                            sense: Sense::Reversed,
                                            pcurve: None,
                                        });
                                    }
                                }
                            }
                        } else {
                            nc.push(c.clone());
                        }
                    }
                    l.coedges = nc;
                }
            }
            if !rebuilt_edge_map.is_empty() {
                for l in &mut f_cloned.loops {
                    for c in &mut l.coedges {
                        if let Some(&(new_id, flipped)) = rebuilt_edge_map.get(&c.edge.value()) {
                            c.edge = new_id;
                            if flipped {
                                c.sense = c.sense.flipped();
                            }
                            c.pcurve = None;
                        }
                    }
                }
            }
            for &(_, arc_edge, pa, pb) in &end_arcs_to_patch {
                for l in &mut f_cloned.loops {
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
            ensure_face_pcurves(&sink, &mut f_cloned, tolerance);
            let extra_f = unseam_nurbs_face(&mut sink, &mut f_cloned, tolerance);
            faces_out.push(f_cloned);
            faces_out.extend(extra_f);
        }
        occupants.push(faces_out);
    }
    if let Some(shell) = occupants.get_mut(ribbon_shell) {
        shell.extend(ribbon_faces);
        shell.extend(extra_cyl_faces);
    }

    finalize_blend_body(
        sink,
        rebuilt_shells(body, occupants)?,
        &ordered.iter().map(|&(e, _)| e).collect::<Vec<_>>(),
        tolerance,
    )
}
