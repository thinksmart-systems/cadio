use super::*;

pub(super) fn rolling_ball_nurbs_blend_law_with_continuity(
    body: &Body,
    edge_id: EntityId,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    use crate::surface_eval::SurfaceEval;

    let PartedRibbon {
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
    } = part_ribbon(body, edge_id, law, chord_width, continuity, tolerance)?;
    // Assemble & sew the kept subfaces + ribbon into a new closed Body
    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|v| {
                (v.id != edge.vertices[0] || mid_face_end[0])
                    && (v.id != edge.vertices[1] || mid_face_end[1])
            })
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| e.id != edge_id)
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    let rebuild_subface = |sink: &mut Sink,
                           sheet: &Body,
                           sub: &Face,
                           orig_id: EntityId|
     -> Result<Face, KernelError> {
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
        let orig = find_face(body, orig_id).ok_or(KernelError::Degenerate {
            what: "missing original face",
        })?;
        for l in &mut loops {
            let needs_flip = l.coedges.iter().find_map(|c| {
                orig.loops
                    .iter()
                    .flat_map(|ol| &ol.coedges)
                    .find(|oc| oc.edge == c.edge)
                    .map(|oc| oc.sense != c.sense)
            });
            if needs_flip == Some(true) {
                l.coedges.reverse();
                for c in &mut l.coedges {
                    c.sense = c.sense.flipped();
                }
            }
        }
        Ok(Face {
            id: orig_id,
            surface: orig.surface,
            sense: orig.sense,
            loops,
            domain: sub.domain,
            tolerance: orig.tolerance,
        })
    };

    let mut new_face_a = rebuild_subface(&mut sink, &sheet_a, &kept_a, face_a.id)?;
    let mut new_face_b = rebuild_subface(&mut sink, &sheet_b, &kept_b, face_b.id)?;
    ensure_face_pcurves(&sink, &mut new_face_a, tolerance);
    ensure_face_pcurves(&sink, &mut new_face_b, tolerance);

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
                what: "minted rail edge not found in sink",
            })
    };
    let rail_edge_a = find_rail_edge(&new_face_a, &rail_a_curve)?;
    let rail_edge_b = find_rail_edge(&new_face_b, &rail_b_curve)?;

    // A closed rail can become a loop of its own, with no surviving coedge
    // for rebuild_subface to match. The rolling ball follows the source curve
    // in increasing parameter order, even when its seam is shifted.
    if closed {
        for (orig, kept, rail) in [
            (face_a, &mut new_face_a, rail_edge_a),
            (face_b, &mut new_face_b, rail_edge_b),
        ] {
            for ring in &mut kept.loops {
                if let [c] = ring.coedges.as_mut_slice()
                    && c.edge == rail
                    && let Some(source) = orig
                        .loops
                        .iter()
                        .flat_map(|l| &l.coedges)
                        .find(|c| c.edge == edge_id)
                {
                    c.sense = source.sense;
                }
            }
        }
    }

    // Determine ribbon sense against face_a's rail midpoint
    let rib_n_mid = ribbon_surf
        .eval(0.5, 0.0)
        .normal
        .normalized()
        .unwrap_or(n_a_mid);
    let rib_sense = if rib_n_mid.dot(n_a_mid) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };

    // Match senses opposite to kept_a and kept_b
    let sense_in_face = |face: &Face, eid: EntityId| -> Sense {
        face.loops
            .iter()
            .flat_map(|l| &l.coedges)
            .find(|c| c.edge == eid)
            .map_or(Sense::Forward, |c| c.sense.flipped())
    };
    let rail_b_coedges: Vec<Coedge> = if !closed {
        vec![Coedge {
            edge: rail_edge_b,
            sense: sense_in_face(&new_face_b, rail_edge_b),
            pcurve: Some(cadio_model::PCurve::Line2 {
                from: Point2::new(0.0, 1.0),
                to: Point2::new(1.0, 1.0),
            }),
        }]
    } else {
        let mut list: Vec<Coedge> = new_face_b
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
            .filter(|c| c.edge.value() >= first_new_id)
            .rev()
            .map(|c| {
                let mut pc = None;
                if let Some(e) = sink.edges.iter().find(|e| e.id == c.edge)
                    && let Some(cv) = sink.curves.get(e.curve.0)
                {
                    let p25 = cv.point_at(0.25);
                    let d_fwd = p25.distance(ribbon_surf.eval(0.25, 1.0).point);
                    let d_rev = p25.distance(ribbon_surf.eval(0.75, 1.0).point);
                    let max_err = if e.vertices[0] == e.vertices[1] {
                        let rev = d_rev < d_fwd;
                        let mut err = 0.0f64;
                        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                            let u = if rev { 1.0 - t } else { t };
                            err = err.max(cv.point_at(t).distance(ribbon_surf.eval(u, 1.0).point));
                        }
                        if err <= tolerance.linear() {
                            pc = Some(if rev {
                                cadio_model::PCurve::Line2 {
                                    from: Point2::new(1.0, 1.0),
                                    to: Point2::new(0.0, 1.0),
                                }
                            } else {
                                cadio_model::PCurve::Line2 {
                                    from: Point2::new(0.0, 1.0),
                                    to: Point2::new(1.0, 1.0),
                                }
                            });
                        }
                        err
                    } else {
                        f64::INFINITY
                    };
                    if pc.is_none() || max_err > tolerance.linear() {
                        pc = parting::PartingContext::project_curve_pcurve(
                            &ribbon_surf,
                            Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
                            cv,
                            tolerance,
                        );
                    }
                }
                Coedge {
                    edge: c.edge,
                    sense: c.sense.flipped(),
                    pcurve: pc,
                }
            })
            .collect();
        if list.is_empty() {
            list.push(Coedge {
                edge: rail_edge_b,
                sense: sense_in_face(&new_face_b, rail_edge_b),
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(0.0, 1.0),
                    to: Point2::new(1.0, 1.0),
                }),
            });
        }
        list
    };
    let rib_seam_curve = make_cross_section_curve(
        ctrl_a[0],
        ctrl_b[0],
        ctrl_mid[0],
        w_mid[0],
        g2_sections.as_ref().map(|s| &s[0]),
    )?;
    let low_span_u = ribbon_nurbs
        .knots_u
        .len()
        .saturating_sub(2 * (ribbon_nurbs.degree_u + 1))
        <= ribbon_nurbs.degree_u;
    let mut rib_nurbs_ext = ribbon_nurbs.clone();
    if !closed && low_span_u {
        for side in [
            crate::nurbs_ops::SurfaceSide::LowU,
            crate::nurbs_ops::SurfaceSide::HighU,
        ] {
            extrapolate_surface_if_low_span(&mut rib_nurbs_ext, side, 0.05);
        }
    }
    if closed || low_span_u {
        for side in [
            crate::nurbs_ops::SurfaceSide::LowV,
            crate::nurbs_ops::SurfaceSide::HighV,
        ] {
            extrapolate_surface_if_low_span(&mut rib_nurbs_ext, side, 0.05);
        }
    }
    let (r_du, r_dv) = rib_nurbs_ext.domain();
    let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
    let rib_surf_ext = SurfaceDef::Nurbs(Box::new(rib_nurbs_ext));
    let v_low = rib_surf_ext
        .closest_point(
            rail_a_curve.point_at(0.5),
            Some(rib_dom),
            tolerance.linear(),
        )
        .map_or(r_dv[0], |p| p.v);
    let v_high = rib_surf_ext
        .closest_point(
            rail_b_curve.point_at(0.5),
            Some(rib_dom),
            tolerance.linear(),
        )
        .map_or(r_dv[1], |p| p.v);

    let rib_surf_ref = sink.push_surface(rib_surf_ext);
    let mut ribbon_coedges: Vec<Coedge> = Vec::new();
    let mut ra_sense = sense_in_face(&new_face_a, rail_edge_a);
    if closed && matches!(surf_b, SurfaceDef::Plane { .. }) {
        // Align `ra_sense` with the outward winding of `new_face_b` (CCW for outer loops,
        // CW for internal hole loops) so `wind_outward` keeps `new_face_b` and the ribbon halves
        // with opposite coedge senses on `eb0`/`eb1`.
        let p0 = rail_b_curve.point_at(0.0);
        let p1 = rail_b_curve.point_at(0.25);
        let p2 = rail_b_curve.point_at(0.5);
        let area_n = (p1 - p0).cross(p2 - p0);
        let ccw_b = area_n.dot(n_b_mid) >= 0.0;
        let is_internal_b = new_face_b.loops.iter().any(|l| {
            l.internal
                && l.coedges
                    .iter()
                    .any(|c| c.edge == rail_edge_b || c.edge.value() >= first_new_id)
        });
        ra_sense = if ccw_b ^ is_internal_b {
            Sense::Forward
        } else {
            Sense::Reversed
        };
    }
    ribbon_coedges.push(Coedge {
        edge: rail_edge_a,
        sense: ra_sense,
        pcurve: if closed {
            Some(cadio_model::PCurve::Line2 {
                from: Point2::new(r_du[0], v_low),
                to: Point2::new(r_du[1], v_low),
            })
        } else {
            None
        },
    });
    struct OpenEndArc {
        old_vertex: EntityId,
        arc_edge: EntityId,
        pa: Point3,
        pb: Point3,
    }
    type SetbackEndCapInfo = (
        EntityId,
        Point3,
        EntityId,
        Point3,
        EntityId,
        CurveDef,
        Sense,
    );
    let mut use_analytic_cyl: Option<AnalyticCyl> = None;
    let mut open_end_arcs: Vec<OpenEndArc> = Vec::new();
    let mut open_end_info: Option<[SetbackEndCapInfo; 2]> = None;
    if !closed {
        let ra_verts_0 = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_a)
            .map(|e| e.vertices)
            .unwrap_or([EntityId::new(0), EntityId::new(0)]);
        let ra_starts_at_0 = sink
            .point_of(ra_verts_0[0])
            .unwrap_or(ctrl_a[0])
            .distance(ctrl_a[0])
            <= sink
                .point_of(ra_verts_0[1])
                .unwrap_or(ctrl_a[n_u - 1])
                .distance(ctrl_a[0]);
        let (ra_u0, ra_u1) = if ra_starts_at_0 {
            (r_du[0], r_du[1])
        } else {
            (r_du[1], r_du[0])
        };
        if let Some(first) = ribbon_coedges.first_mut() {
            first.pcurve = Some(cadio_model::PCurve::Line2 {
                from: Point2::new(ra_u0, v_low),
                to: Point2::new(ra_u1, v_low),
            });
        }
    }
    if closed {
        let va = sink.vertex_at(rail_a_curve.point_at(0.0));
        let vb = sink.vertex_at(rail_b_curve.point_at(0.0));
        let rib_seam_edge = sink.push_edge(rib_seam_curve, [va, vb]);
        ribbon_coedges.push(Coedge {
            edge: rib_seam_edge,
            sense: Sense::Forward,
            pcurve: Some(cadio_model::PCurve::Line2 {
                from: Point2::new(r_du[1], v_low),
                to: Point2::new(r_du[1], v_high),
            }),
        });
        for c in &rail_b_coedges {
            let mut c = c.clone();
            if let Some(cadio_model::PCurve::Line2 { from, to }) = c.pcurve {
                c.pcurve = Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(from.x, v_high),
                    to: Point2::new(to.x, v_high),
                });
            }
            ribbon_coedges.push(c);
        }
        ribbon_coedges.push(Coedge {
            edge: rib_seam_edge,
            sense: Sense::Reversed,
            pcurve: Some(cadio_model::PCurve::Line2 {
                from: Point2::new(r_du[0], v_low),
                to: Point2::new(r_du[0], v_high),
            }),
        });
    } else {
        let ra_verts = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_a)
            .map(|e| e.vertices)
            .ok_or(KernelError::Degenerate {
                what: "rail_edge_a missing in sink",
            })?;
        let (va0, va1) = {
            let p0 = sink.point_of(ra_verts[0]).unwrap_or(ctrl_a[0]);
            let p1 = sink.point_of(ra_verts[1]).unwrap_or(ctrl_a[n_u - 1]);
            if p0.distance(ctrl_a[0]) <= p1.distance(ctrl_a[0]) {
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
                what: "rail_edge_b missing in sink",
            })?;
        let (vb0, vb1) = {
            let p0 = sink.point_of(rb_verts[0]).unwrap_or(ctrl_b[0]);
            let p1 = sink.point_of(rb_verts[1]).unwrap_or(ctrl_b[n_u - 1]);
            if p0.distance(ctrl_b[0]) <= p1.distance(ctrl_b[0]) {
                (rb_verts[0], rb_verts[1])
            } else {
                (rb_verts[1], rb_verts[0])
            }
        };
        let pa0_snap = sink.point_of(va0).unwrap_or(ctrl_a[0]);
        let pb0_snap = sink.point_of(vb0).unwrap_or(ctrl_b[0]);
        let pa1_snap = sink.point_of(va1).unwrap_or(ctrl_a[n_u - 1]);
        let pb1_snap = sink.point_of(vb1).unwrap_or(ctrl_b[n_u - 1]);
        let (end_arc_0_curve, end_arc_1_curve) = if let Some((cyl_info, a0, a1)) =
            try_analytic_cyl_end_arcs(
                analytic_cyl,
                pa0_snap,
                pb0_snap,
                pa1_snap,
                pb1_snap,
                tolerance,
            ) {
            use_analytic_cyl = Some(cyl_info);
            (a0, a1)
        } else {
            (
                make_cross_section_curve(
                    pa0_snap,
                    pb0_snap,
                    ctrl_mid[0],
                    w_mid[0],
                    g2_sections.as_ref().map(|s| &s[0]),
                )?,
                make_cross_section_curve(
                    pa1_snap,
                    pb1_snap,
                    ctrl_mid[n_u - 1],
                    w_mid[n_u - 1],
                    g2_sections.as_ref().map(|s| &s[n_u - 1]),
                )?,
            )
        };
        let end_arc_0 = sink.push_edge(end_arc_0_curve.clone(), [va0, vb0]);
        let end_arc_1 = sink.push_edge(end_arc_1_curve.clone(), [va1, vb1]);
        let ra_end = if ra_sense == Sense::Forward {
            ra_verts[1]
        } else {
            ra_verts[0]
        };
        let end_at_1 = ra_end == va1;
        let (u_end_1, u_end_0) = if end_at_1 {
            (r_du[1], r_du[0])
        } else {
            (r_du[0], r_du[1])
        };
        let (end_1_e, vb_end, end_0_e, vb_start) = if end_at_1 {
            (end_arc_1, vb1, end_arc_0, vb0)
        } else {
            (end_arc_0, vb0, end_arc_1, vb1)
        };
        ribbon_coedges.push(Coedge {
            edge: end_1_e,
            sense: Sense::Forward,
            pcurve: Some(cadio_model::PCurve::Line2 {
                from: Point2::new(u_end_1, v_low),
                to: Point2::new(u_end_1, v_high),
            }),
        });
        let rb_dir = if rb_verts[0] == vb_end {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let (rb_u0, rb_u1) = if rb_verts[0] == vb0 {
            (r_du[0], r_du[1])
        } else {
            (r_du[1], r_du[0])
        };
        for c in &rail_b_coedges {
            let mut c = c.clone();
            if c.edge == rail_edge_b {
                c.sense = rb_dir;
                c.pcurve = Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(rb_u0, v_high),
                    to: Point2::new(rb_u1, v_high),
                });
            } else {
                c.pcurve = None;
            }
            ribbon_coedges.push(c);
        }
        let _ = vb_start;
        ribbon_coedges.push(Coedge {
            edge: end_0_e,
            sense: Sense::Reversed,
            pcurve: Some(cadio_model::PCurve::Line2 {
                from: Point2::new(u_end_0, v_low),
                to: Point2::new(u_end_0, v_high),
            }),
        });
        for (k, ((_va_k, pa_k), (_vb_k, pb_k), end_arc_k)) in [
            ((va0, pa0_snap), (vb0, pb0_snap), end_arc_0),
            ((va1, pa1_snap), (vb1, pb1_snap), end_arc_1),
        ]
        .into_iter()
        .enumerate()
        {
            if !mid_face_end[k] {
                open_end_arcs.push(OpenEndArc {
                    old_vertex: edge.vertices[k],
                    arc_edge: end_arc_k,
                    pa: pa_k,
                    pb: pb_k,
                });
            }
        }
        let cap_arc_sense_0 = if end_at_1 {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let cap_arc_sense_1 = if end_at_1 {
            Sense::Reversed
        } else {
            Sense::Forward
        };
        open_end_info = Some([
            (
                va0,
                pa0_snap,
                vb0,
                pb0_snap,
                end_arc_0,
                end_arc_0_curve,
                cap_arc_sense_0,
            ),
            (
                va1,
                pa1_snap,
                vb1,
                pb1_snap,
                end_arc_1,
                end_arc_1_curve,
                cap_arc_sense_1,
            ),
        ]);
    }
    let mut split_bot_pairs: Vec<(EntityId, [EntityId; 2], bool)> = Vec::new();
    let mut split_trans_pairs: Vec<(EntityId, Coedge, Coedge)> = Vec::new();
    let mut extra_faces: Vec<Face> = Vec::new();
    if let Some(end_info) = open_end_info {
        let mut resolve_leg = |sink: &mut Sink,
                               kept_face: &Face,
                               sheet: &Body,
                               orig_face: &Face,
                               need_leg: bool,
                               v_k: EntityId,
                               vx_k: EntityId,
                               px_k: Point3|
         -> Result<(EntityId, bool, CurveDef), KernelError> {
            let reach = tolerance.linear() * 64.0;
            let p_vk = sink
                .point_of(v_k)
                .or_else(|| body.vertex(v_k).map(|v| v.point))
                .ok_or(KernelError::Degenerate {
                    what: "setback cap vertex missing",
                })?;
            if need_leg {
                for l in &kept_face.loops {
                    for c in &l.coedges {
                        if let Some(e) = sink.edges.iter().find(|e| e.id == c.edge)
                            && let Some(curve) = sink.curves.get(e.curve.0).cloned()
                        {
                            let p0 = sink.point_of(e.vertices[0]);
                            let p1 = sink.point_of(e.vertices[1]);
                            if let (Some(p0), Some(p1)) = (p0, p1) {
                                if p0.distance(p_vk) <= reach && p1.distance(px_k) <= reach {
                                    return Ok((e.id, true, curve));
                                }
                                if p0.distance(px_k) <= reach && p1.distance(p_vk) <= reach {
                                    return Ok((e.id, false, curve));
                                }
                            }
                        }
                    }
                }
                return Err(refuse("setback leg missing from relimited face"));
            }
            // Otherwise `px_k` fell on a transverse edge `e_trans` touching `v_k` in `orig_face`.
            let e_trans = orig_face
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter_map(|c| body.edge(c.edge))
                .find(|e| e.id != edge_id && e.vertices.contains(&v_k))
                .ok_or_else(|| refuse("transverse edge at setback vertex missing"))?;
            let v_far = if e_trans.vertices[0] == v_k {
                e_trans.vertices[1]
            } else {
                e_trans.vertices[0]
            };
            let p_vfar = body
                .vertex(v_far)
                .map(|v| v.point)
                .ok_or(KernelError::Degenerate {
                    what: "transverse edge far vertex missing",
                })?;
            let seg_keep = kept_face
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter_map(|c| sink.edges.iter().find(|e| e.id == c.edge))
                .find(|e| {
                    let p0 = sink.point_of(e.vertices[0]);
                    let p1 = sink.point_of(e.vertices[1]);
                    matches!((p0, p1), (Some(a), Some(b))
                        if (a.distance(px_k) <= reach && b.distance(p_vfar) <= reach)
                            || (a.distance(p_vfar) <= reach && b.distance(px_k) <= reach))
                })
                .cloned()
                .ok_or_else(|| refuse("split transverse keep segment missing"))?;
            let orig_ec = body.curve(e_trans.curve).ok_or(KernelError::Degenerate {
                what: "transverse edge missing curve",
            })?;
            let mut best_cap: Option<(f64, EntityId)> = None;
            for se in &sheet.edges {
                let (Some(p0), Some(p1), Some(sc)) = (
                    sheet.vertex(se.vertices[0]).map(|v| v.point),
                    sheet.vertex(se.vertices[1]).map(|v| v.point),
                    sheet.curve(se.curve),
                ) else {
                    continue;
                };
                if (p0.distance(p_vk) <= reach && p1.distance(px_k) <= reach)
                    || (p0.distance(px_k) <= reach && p1.distance(p_vk) <= reach)
                {
                    let mid = sc.point_at(0.5);
                    let d = (0..=16)
                        .map(|i| orig_ec.point_at(i as f64 / 16.0).distance(mid))
                        .fold(f64::INFINITY, f64::min);
                    if best_cap.is_none_or(|(bd, _)| d < bd) {
                        best_cap = Some((d, se.id));
                    }
                }
            }
            let (_, seg_cap_sid) =
                best_cap.ok_or_else(|| refuse("split transverse cap segment missing"))?;
            let (seg_cap_id, _) = sink.sew_edge(sheet, seg_cap_sid)?;
            let seg_cap_e = sink
                .edges
                .iter()
                .find(|e| e.id == seg_cap_id)
                .cloned()
                .ok_or(KernelError::Degenerate {
                    what: "sewn setback cap segment missing",
                })?;
            let seg_cap_curve =
                sink.curves
                    .get(seg_cap_e.curve.0)
                    .cloned()
                    .ok_or(KernelError::Degenerate {
                        what: "setback cap segment curve missing",
                    })?;
            let cap_vk_to_vx = sink
                .point_of(seg_cap_e.vertices[0])
                .is_some_and(|p| p.distance(p_vk) <= reach);
            let keep_vx_to_far = sink
                .point_of(seg_keep.vertices[0])
                .is_some_and(|p| p.distance(px_k) <= reach);
            let c_vk_vx = Coedge {
                edge: seg_cap_e.id,
                sense: if cap_vk_to_vx {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                pcurve: None,
            };
            let c_vx_far = Coedge {
                edge: seg_keep.id,
                sense: if keep_vx_to_far {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                pcurve: None,
            };
            if e_trans.vertices[0] == v_k {
                split_trans_pairs.push((e_trans.id, c_vk_vx, c_vx_far));
            } else {
                let mut c_far_vx = c_vx_far;
                c_far_vx.sense = c_far_vx.sense.flipped();
                let mut c_vx_vk = c_vk_vx;
                c_vx_vk.sense = c_vx_vk.sense.flipped();
                split_trans_pairs.push((e_trans.id, c_far_vx, c_vx_vk));
            }
            let _ = vx_k;
            Ok((seg_cap_e.id, cap_vk_to_vx, seg_cap_curve))
        };

        for (k, (va_k, pa_k, vb_k, pb_k, end_arc_k, end_arc_k_curve, cap_arc_sense)) in
            end_info.into_iter().enumerate()
        {
            if !mid_face_end[k] {
                continue;
            }
            let v_k = edge.vertices[k];
            let p_vk = sink
                .point_of(v_k)
                .or_else(|| body.vertex(v_k).map(|v| v.point))
                .ok_or(KernelError::Degenerate {
                    what: "mid-face setback cap vertex missing",
                })?;
            let (leg_a_id, leg_a_vk_to_va, leg_a_curve) = resolve_leg(
                &mut sink,
                &new_face_a,
                &sheet_a,
                face_a,
                need_leg_a[k],
                v_k,
                va_k,
                pa_k,
            )?;
            let (leg_b_id, leg_b_vk_to_vb, leg_b_curve) = resolve_leg(
                &mut sink,
                &new_face_b,
                &sheet_b,
                face_b,
                need_leg_b[k],
                v_k,
                vb_k,
                pb_k,
            )?;
            let leg_b_vb_to_vk = !leg_b_vk_to_vb;
            let cap_face = build_triangular_setback_cap_face(
                &mut sink,
                p_vk,
                pa_k,
                pb_k,
                (
                    &leg_a_curve,
                    Coedge {
                        edge: leg_a_id,
                        sense: if leg_a_vk_to_va {
                            Sense::Forward
                        } else {
                            Sense::Reversed
                        },
                        pcurve: None,
                    },
                    leg_a_vk_to_va,
                ),
                (
                    &end_arc_k_curve,
                    Coedge {
                        edge: end_arc_k,
                        sense: cap_arc_sense,
                        pcurve: None,
                    },
                ),
                (
                    &leg_b_curve,
                    Coedge {
                        edge: leg_b_id,
                        sense: if leg_b_vb_to_vk {
                            Sense::Forward
                        } else {
                            Sense::Reversed
                        },
                        pcurve: None,
                    },
                    leg_b_vb_to_vk,
                ),
            )?;
            extra_faces.push(cap_face);
        }
    }
    if closed
        && let Ok((rib_0, rib_1)) = crate::nurbs_ops::split_surface_u(&ribbon_nurbs, 0.5)
        && let Some(ra_idx) = sink.edges.iter().position(|e| e.id == rail_edge_a)
        && let Some(CurveDef::Nurbs(ra_nurbs)) =
            sink.curves.get(sink.edges[ra_idx].curve.0).cloned()
        && let Ok((ra_0, ra_1)) = crate::nurbs_ops::split_curve(&ra_nurbs, 0.5)
        && let CurveDef::Nurbs(ref rb_nurbs) = rail_b_curve
        && let Ok((rb_0, rb_1)) = crate::nurbs_ops::split_curve(rb_nurbs, 0.5)
    {
        let va0 = sink.vertex_at(ra_0.point_at(0.0));
        let va1 = sink.vertex_at(ra_0.point_at(1.0));
        let vb0 = sink.vertex_at(rb_0.point_at(0.0));
        let vb1 = sink.vertex_at(rb_0.point_at(1.0));
        let ea0 = sink.push_edge(CurveDef::Nurbs(ra_0.clone()), [va0, va1]);
        let ea1 = sink.push_edge(CurveDef::Nurbs(ra_1.clone()), [va1, va0]);
        let eb0 = sink.push_edge(CurveDef::Nurbs(rb_0.clone()), [vb0, vb1]);
        let eb1 = sink.push_edge(CurveDef::Nurbs(rb_1.clone()), [vb1, vb0]);

        // Replace `rail_edge_a` in `new_face_a` with `[ea0, ea1]`
        let replace_edge_in_face = |face: &mut Face, old_e: EntityId, pair: [EntityId; 2]| {
            for l in &mut face.loops {
                let mut new_coedges = Vec::with_capacity(l.coedges.len() + 1);
                for c in &l.coedges {
                    if c.edge == old_e {
                        match c.sense {
                            Sense::Forward => {
                                new_coedges.push(Coedge {
                                    edge: pair[0],
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                                new_coedges.push(Coedge {
                                    edge: pair[1],
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                            }
                            Sense::Reversed => {
                                new_coedges.push(Coedge {
                                    edge: pair[1],
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                                new_coedges.push(Coedge {
                                    edge: pair[0],
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                            }
                        }
                    } else {
                        new_coedges.push(c.clone());
                    }
                }
                l.coedges = new_coedges;
            }
        };
        let old_b_sense = rail_b_coedges
            .first()
            .map_or(Sense::Forward, |c| c.sense.flipped());
        if rail_b_coedges.len() == 1 {
            replace_edge_in_face(&mut new_face_b, rail_b_coedges[0].edge, [eb0, eb1]);
        } else if let Some(l) = {
            let idx = new_face_b
                .loops
                .iter()
                .position(|l| l.coedges.iter().any(|c| c.edge == rail_edge_b))
                .unwrap_or(0);
            new_face_b.loops.get_mut(idx)
        } {
            l.coedges = match old_b_sense {
                Sense::Forward => vec![
                    Coedge {
                        edge: eb0,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: eb1,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                ],
                Sense::Reversed => vec![
                    Coedge {
                        edge: eb1,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                    Coedge {
                        edge: eb0,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
            };
        }
        let mut f_b_has_eb0_sense = None;
        for l in &new_face_b.loops {
            for c in &l.coedges {
                if c.edge == eb0 {
                    f_b_has_eb0_sense = Some(c.sense);
                }
            }
        }
        if f_b_has_eb0_sense == Some(ra_sense.flipped()) {
            for l in &mut new_face_b.loops {
                if l.coedges.iter().any(|c| c.edge == eb0) {
                    l.coedges.reverse();
                    for c in &mut l.coedges {
                        c.sense = c.sense.flipped();
                    }
                }
            }
        }

        if seam_a
            && let Some((w1, pair_info)) = split_periodic_face(
                body,
                &mut sink,
                &mut new_face_a,
                &surf_a,
                &[rail_edge_a],
                &ra_0,
                &ra_1,
                ea0,
                ea1,
                va0,
                va1,
                ra_sense,
            )
        {
            extra_faces.push(w1);
            split_bot_pairs.push(pair_info);
        } else {
            let rail_a_count = new_face_a
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter(|c| c.edge.value() >= first_new_id)
                .count();
            if rail_a_count <= 1 {
                replace_edge_in_face(&mut new_face_a, rail_edge_a, [ea0, ea1]);
            } else if let Some(l) = {
                let idx = new_face_a
                    .loops
                    .iter()
                    .position(|l| l.coedges.iter().any(|c| c.edge == rail_edge_a))
                    .unwrap_or(0);
                new_face_a.loops.get_mut(idx)
            } {
                let sense_a = ra_sense.flipped();
                l.coedges = match sense_a {
                    Sense::Forward => vec![
                        Coedge {
                            edge: ea0,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: ea1,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                    ],
                    Sense::Reversed => vec![
                        Coedge {
                            edge: ea1,
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                        Coedge {
                            edge: ea0,
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                };
            }
        }

        if seam_b
            && let Some((w1, pair_info)) = split_periodic_face(
                body,
                &mut sink,
                &mut new_face_b,
                &surf_b,
                &[eb0, eb1],
                &rb_0,
                &rb_1,
                eb0,
                eb1,
                vb0,
                vb1,
                ra_sense.flipped(),
            )
        {
            extra_faces.push(w1);
            split_bot_pairs.push(pair_info);
        }

        let seam_0_curve = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                rib_0.degree_v,
                rib_0.control[0].clone(),
                rib_0.weights[0].clone(),
                rib_0.knots_v.clone(),
            )
            .map_err(|_| KernelError::Degenerate {
                what: "invalid seam_0 NURBS curve",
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
                what: "invalid seam_1 NURBS curve",
            })?,
        );
        let es0 = sink.push_edge(seam_0_curve, [va0, vb0]);
        let es1 = sink.push_edge(seam_1_curve, [va1, vb1]);

        let make_half = |sink: &mut Sink,
                         mut half_surf: NurbsSurface,
                         ea: EntityId,
                         eb: EntityId,
                         s_start: EntityId,
                         s_end: EntityId|
         -> Face {
            let ([u0, u1], [v0, v1]) = half_surf.domain();
            for side in [
                crate::nurbs_ops::SurfaceSide::LowU,
                crate::nurbs_ops::SurfaceSide::HighU,
                crate::nurbs_ops::SurfaceSide::LowV,
                crate::nurbs_ops::SurfaceSide::HighV,
            ] {
                extrapolate_surface_if_low_span(&mut half_surf, side, 0.02);
            }
            let (du, dv) = half_surf.domain();
            let dom = Domain::new(du[0], du[1], dv[0], dv[1]);
            let sdef = SurfaceDef::Nurbs(Box::new(half_surf));
            let s_end_e = if ra_sense == Sense::Forward {
                s_end
            } else {
                s_start
            };
            let s_start_e = if ra_sense == Sense::Forward {
                s_start
            } else {
                s_end
            };
            let (u_start, u_end) = if ra_sense == Sense::Forward {
                (u0, u1)
            } else {
                (u1, u0)
            };
            let eb_sense = ra_sense.flipped();
            let sref = sink.push_surface(sdef);
            let loop_ = Loop {
                coedges: vec![
                    Coedge {
                        edge: ea,
                        sense: ra_sense,
                        pcurve: Some(cadio_model::PCurve::Line2 {
                            from: Point2::new(u0, v0),
                            to: Point2::new(u1, v0),
                        }),
                    },
                    Coedge {
                        edge: s_end_e,
                        sense: Sense::Forward,
                        pcurve: Some(cadio_model::PCurve::Line2 {
                            from: Point2::new(u_end, v0),
                            to: Point2::new(u_end, v1),
                        }),
                    },
                    Coedge {
                        edge: eb,
                        sense: eb_sense,
                        pcurve: Some(cadio_model::PCurve::Line2 {
                            from: Point2::new(u0, v1),
                            to: Point2::new(u1, v1),
                        }),
                    },
                    Coedge {
                        edge: s_start_e,
                        sense: Sense::Reversed,
                        pcurve: Some(cadio_model::PCurve::Line2 {
                            from: Point2::new(u_start, v0),
                            to: Point2::new(u_start, v1),
                        }),
                    },
                ],
                split: None,
                internal: false,
            };
            Face {
                id: sink.builder.id(),
                surface: sref,
                sense: rib_sense,
                loops: vec![loop_],
                domain: Some(dom),
                tolerance,
            }
        };
        let f0 = make_half(&mut sink, rib_0, ea0, eb0, es0, es1);
        let f1 = make_half(&mut sink, rib_1, ea1, eb1, es1, es0);
        if let Some(f0_eb_sense) = f0
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
            .find(|c| c.edge == eb0)
            .map(|c| c.sense)
        {
            let fb_eb_sense = new_face_b
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .find(|c| c.edge == eb0)
                .map(|c| c.sense);
            if fb_eb_sense == Some(f0_eb_sense) {
                for l in &mut new_face_b.loops {
                    if l.coedges.iter().any(|c| c.edge == eb0) {
                        l.coedges.reverse();
                        for c in &mut l.coedges {
                            c.sense = c.sense.flipped();
                        }
                    }
                }
            }
        }
        extra_faces.push(f0);
        extra_faces.push(f1);
    } else if let Some((o0, axis_u, cyl_r, cyl_sense)) = use_analytic_cyl {
        for c in &mut ribbon_coedges {
            c.pcurve = None;
        }
        let cyl_ref = sink.push_surface(SurfaceDef::cylinder(o0, axis_u, cyl_r));
        let ribbon_face = Face {
            id: sink.builder.id(),
            surface: cyl_ref,
            sense: cyl_sense,
            loops: vec![Loop {
                coedges: ribbon_coedges,
                split: None,
                internal: false,
            }],
            domain: None,
            tolerance,
        };
        extra_faces.push(ribbon_face);
    } else {
        let ribbon_face = Face {
            id: sink.builder.id(),
            surface: rib_surf_ref,
            sense: rib_sense,
            loops: vec![Loop {
                coedges: ribbon_coedges,
                split: None,
                internal: false,
            }],
            domain: Some(rib_dom),
            tolerance,
        };
        extra_faces.push(ribbon_face);
    }

    let mut occupants: Vec<Vec<Face>> = Vec::with_capacity(body.shells.len());
    let mut ribbon_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut faces_out = Vec::with_capacity(shell.faces.len() + 1);
        for f in &shell.faces {
            if f.id == face_a.id {
                ribbon_shell = s_idx;
                let mut fa_out = new_face_a.clone();
                let fa_extra = unseam_nurbs_face(&mut sink, &mut fa_out, tolerance);
                faces_out.push(fa_out);
                faces_out.extend(fa_extra);
            } else if f.id == face_b.id {
                let mut fb_out = new_face_b.clone();
                let fb_extra = unseam_nurbs_face(&mut sink, &mut fb_out, tolerance);
                faces_out.push(fb_out);
                faces_out.extend(fb_extra);
            } else {
                let mut f_cloned = f.clone();
                if !open_end_arcs.is_empty() {
                    let end_arcs = &open_end_arcs;
                    // Replace old unsplit transverse boundary edges (from face_a / face_b) that
                    // were shortened by `relimit_face` so end-cap loops terminate at `arc.pa`/`arc.pb`.
                    let rebuilt_edge_map: BTreeMap<u64, (EntityId, bool)> = {
                        let mut map = BTreeMap::new();
                        for orig_e in &body.edges {
                            if orig_e.id == edge_id {
                                continue;
                            }
                            let touches_end = end_arcs
                                .iter()
                                .map(|a| a.old_vertex)
                                .find(|ev| orig_e.vertices.contains(ev));
                            let Some(retired_v) = touches_end else {
                                continue;
                            };
                            let kept_v = if orig_e.vertices[0] == retired_v {
                                orig_e.vertices[1]
                            } else {
                                orig_e.vertices[0]
                            };
                            let Some(orig_curve) = body.curve(orig_e.curve) else {
                                continue;
                            };
                            let orig_mid = orig_curve.point_at(0.5);
                            let mut best_cand: Option<(f64, EntityId, bool)> = None;
                            for candidate in new_face_a
                                .loops
                                .iter()
                                .chain(new_face_b.loops.iter())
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
                                    && end_arcs.iter().any(|a| {
                                        new_other.distance(a.pa) <= tolerance.linear() * 32.0
                                            || new_other.distance(a.pb) <= tolerance.linear() * 32.0
                                    })
                                    && let Some(cc) = sink.curves.get(ce.curve.0)
                                {
                                    let score = point_distance_to_curve(orig_curve, new_other)
                                        + cc.point_at(0.5).distance(orig_mid);
                                    let same_dir = (orig_e.vertices[0] == kept_v
                                        && ce.vertices[0] == kept_v)
                                        || (orig_e.vertices[1] == kept_v
                                            && ce.vertices[1] == kept_v);
                                    if best_cand.is_none_or(|(bd, _, _)| score < bd) {
                                        best_cand = Some((score, ce.id, !same_dir));
                                    }
                                }
                            }
                            if let Some((_, cid, flipped)) = best_cand {
                                map.insert(orig_e.id.value(), (cid, flipped));
                            }
                        }
                        map
                    };
                    if !rebuilt_edge_map.is_empty() {
                        for l in &mut f_cloned.loops {
                            for c in &mut l.coedges {
                                if let Some(&(new_id, flipped)) =
                                    rebuilt_edge_map.get(&c.edge.value())
                                {
                                    c.edge = new_id;
                                    if flipped {
                                        c.sense = c.sense.flipped();
                                    }
                                    c.pcurve = None;
                                }
                            }
                        }
                    }
                    for arc in end_arcs {
                        let Some(old_pt) = body.vertex(arc.old_vertex).map(|v| v.point) else {
                            continue;
                        };
                        let _ = old_pt;
                        for l in &mut f_cloned.loops {
                            let mut patched = Vec::with_capacity(l.coedges.len() + 1);
                            let n_c = l.coedges.len();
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
                                {
                                    let p_ce =
                                        sink.vertices.iter().find(|v| v.id == ce).map(|v| v.point);
                                    let p_ns =
                                        sink.vertices.iter().find(|v| v.id == ns).map(|v| v.point);
                                    if let (Some(p0), Some(p1)) = (p_ce, p_ns) {
                                        if p0.distance(arc.pa) <= tolerance.linear() * 16.0
                                            && p1.distance(arc.pb) <= tolerance.linear() * 16.0
                                        {
                                            patched.push(Coedge {
                                                edge: arc.arc_edge,
                                                sense: Sense::Forward,
                                                pcurve: None,
                                            });
                                        } else if p0.distance(arc.pb) <= tolerance.linear() * 16.0
                                            && p1.distance(arc.pa) <= tolerance.linear() * 16.0
                                        {
                                            patched.push(Coedge {
                                                edge: arc.arc_edge,
                                                sense: Sense::Reversed,
                                                pcurve: None,
                                            });
                                        }
                                    }
                                }
                            }
                            l.coedges = patched;
                        }
                    }
                }
                for &(old_e, pair, bot_flipped) in &split_bot_pairs {
                    for l in &mut f_cloned.loops {
                        let mut nc = Vec::with_capacity(l.coedges.len() + 1);
                        for c in &l.coedges {
                            if c.edge == old_e {
                                let eff_sense = if bot_flipped {
                                    c.sense.flipped()
                                } else {
                                    c.sense
                                };
                                match eff_sense {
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
                }
                for (old_e, c0, c1) in &split_trans_pairs {
                    for l in &mut f_cloned.loops {
                        let mut nc = Vec::with_capacity(l.coedges.len() + 1);
                        for c in &l.coedges {
                            if c.edge == *old_e {
                                match c.sense {
                                    Sense::Forward => {
                                        nc.push(c0.clone());
                                        nc.push(c1.clone());
                                    }
                                    Sense::Reversed => {
                                        let mut r1 = c1.clone();
                                        r1.sense = r1.sense.flipped();
                                        let mut r0 = c0.clone();
                                        r0.sense = r0.sense.flipped();
                                        nc.push(r1);
                                        nc.push(r0);
                                    }
                                }
                            } else {
                                nc.push(c.clone());
                            }
                        }
                        l.coedges = nc;
                    }
                }
                ensure_face_pcurves(&sink, &mut f_cloned, tolerance);
                faces_out.push(f_cloned);
            }
        }
        occupants.push(faces_out);
    }
    if let Some(shell) = occupants.get_mut(ribbon_shell) {
        shell.extend(extra_faces);
    }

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
    journal.deleted(edge_id);
    for &(old_e, pair, _) in &split_bot_pairs {
        journal.split(old_e, vec![pair[0], pair[1]]);
    }
    for (old_e, c0, c1) in &split_trans_pairs {
        journal.split(*old_e, vec![c0.edge, c1.edge]);
    }
    for e in gone {
        if split_bot_pairs.iter().any(|&(old_e, _, _)| e == old_e)
            || split_trans_pairs.iter().any(|(old_e, _, _)| e == *old_e)
        {
            continue;
        }
        journal.deleted(e);
    }
    clearance::require_retained_cavities_for_ribbon(
        body,
        face_a.id,
        body.curve(edge.curve),
        &ribbon_nurbs,
        &rail_a_curve,
        &rail_b_curve,
        law,
        tolerance.linear(),
    )?;
    let body_id = sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: shells_after_clearance(body, occupants)?,
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance,
    };
    wind_outward(&mut out);
    imported_fillet::sync_blend_pcurves(&mut out);
    grade_blend_tolerance_order(&mut out, &journal);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}
