//! Mixed-valence (`N >= 3`) vertex setback corner blends supporting uniform or per-edge
//! radii/setbacks and all-convex, all-concave, or mixed convex/concave edge combinations.

mod corner_patch;
mod mixed_valence;

pub use mixed_valence::VertexEdgeSetback;

use super::*;
use crate::surface_eval::SurfaceEval;
use corner_patch::{BoundaryConstraint, BoundarySegment, build_g1_corner_closure};
use mixed_valence::{
    build_face_trim_halves, cubic_arc_bezier, extract_vertex_cycle, solve_mixed_valence_arms,
};

pub(in crate::blend) fn finalize_blend_body(
    mut sink: Sink,
    shells: Vec<Shell>,
    deleted_edges: &[EntityId],
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut gone: Vec<EntityId> = Vec::new();
    let live: BTreeSet<u64> = shells
        .iter()
        .flat_map(|s| &s.faces)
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
        shells,
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    grade_blend_tolerance_order(&mut out, &journal);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}

/// Uniform-radius / uniform-setback `N >= 3` vertex setback blend.
pub(in crate::blend) fn vertex_setback_blend(
    body: &Body,
    vertex: EntityId,
    radius: f64,
    setback: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let index = body.index();
    let inc = index.edges_of_vertex(vertex);
    let specs: Vec<VertexEdgeSetback> = inc
        .iter()
        .copied()
        .map(|edge| VertexEdgeSetback {
            edge,
            radius,
            setback,
        })
        .collect();
    vertex_setback_blend_per_edge(body, vertex, &specs, tolerance)
}

/// Per-edge radius/setback `N >= 3` mixed-valence vertex setback blend.
pub(in crate::blend) fn vertex_setback_blend_per_edge(
    body: &Body,
    vertex: EntityId,
    specs: &[VertexEdgeSetback],
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let index = body.index();
    let v_pt = body
        .vertex(vertex)
        .ok_or(KernelError::Degenerate {
            what: "vertex setback blend names a vertex this body does not have",
        })?
        .point;

    let cycle = extract_vertex_cycle(body, &index, vertex)?;
    let n = cycle.ordered_edges.len();

    let mut spec_map: BTreeMap<u64, (f64, f64)> = BTreeMap::new();
    for spec in specs {
        if spec_map
            .insert(spec.edge.value(), (spec.radius, spec.setback))
            .is_some()
        {
            return Err(KernelError::Degenerate {
                what: "duplicate edge entry in per-edge vertex setback specification",
            });
        }
    }
    if spec_map.len() != n {
        return Err(refuse(format!(
            "vertex setback at Vertex({}) expects {} per-edge specs (got {})",
            vertex.value(),
            n,
            spec_map.len()
        )));
    }

    let arms = solve_mixed_valence_arms(body, &index, vertex, v_pt, &cycle, &spec_map, tolerance)?;

    // Build the 2N-segment closed setback loop with exact G1 cross-boundary constraints.
    let mut segments: Vec<BoundarySegment> = Vec::with_capacity(2 * n);
    let mut arm_stop_beziers: Vec<[Point3; 4]> = Vec::with_capacity(n);

    for i in 0..n {
        let arm = &arms[i];
        let next_arm = &arms[(i + 1) % n];

        let d0 = (arm.q_left - arm.c_stop).normalized().unwrap_or(arm.n_left);
        let d2 = (arm.q_right - arm.c_stop)
            .normalized()
            .unwrap_or(arm.n_right);
        let bis = (d0 + d2).normalized().unwrap_or(d0);
        let r_stop = arm.q_left.distance(arm.c_stop).max(tolerance.linear());
        let mid_ctrl = arm.c_stop + bis * (r_stop / arm.w_stop);
        let stop_bez = cubic_arc_bezier(arm.q_left, mid_ctrl, arm.q_right, arm.w_stop);
        arm_stop_beziers.push(stop_bez);

        let arc_curve = cadio_model::NurbsCurve::new(
            3,
            stop_bez.to_vec(),
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to build setback end arc",
        })?;
        let (lh_arc, rh_arc) = crate::nurbs_ops::split_curve(&arc_curve, 0.5)?;
        let lh_pts: [Point3; 4] =
            lh_arc
                .control
                .clone()
                .try_into()
                .map_err(|_| KernelError::Degenerate {
                    what: "split arc left half did not yield 4 control points",
                })?;
        let rh_pts: [Point3; 4] =
            rh_arc
                .control
                .clone()
                .try_into()
                .map_err(|_| KernelError::Degenerate {
                    what: "split arc right half did not yield 4 control points",
                })?;
        let arc_mid = lh_pts[3];
        let outward_mid = (arm.n_left + arm.n_right)
            .normalized()
            .unwrap_or(arm.n_left);

        segments.push(BoundarySegment {
            left_half: lh_pts,
            right_half: rh_pts,
            midpoint: arc_mid,
            constraint: BoundaryConstraint::RibbonArc {
                inward_dir: arm.dir_away * -1.0,
                outward_mid,
            },
        });

        let (trim_lh, trim_rh, trim_mid, trim_in, n_fi) = build_face_trim_halves(
            body,
            vertex,
            cycle.ordered_faces[i],
            arm,
            next_arm,
            tolerance,
        )?;
        segments.push(BoundarySegment {
            left_half: trim_lh,
            right_half: trim_rh,
            midpoint: trim_mid,
            constraint: BoundaryConstraint::SupportFace {
                inward_dir: trim_in,
                face_normal: n_fi,
            },
        });
    }

    let closure = build_g1_corner_closure(&segments, tolerance)?;
    let m_loop = segments.len();

    let incident_set: BTreeSet<u64> = cycle.ordered_edges.iter().map(|e| e.value()).collect();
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

    // Mint 2N boundary vertices V_j, 2N midpoint vertices M_j, center vertex P_c, and 2N spokes.
    let pc_vid = sink.vertex_at(closure.center);
    let mut v_ring: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut m_ring: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut e_left: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut e_right: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut e_spoke: Vec<EntityId> = Vec::with_capacity(m_loop);

    let cubic_knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    for seg in &segments {
        v_ring.push(sink.vertex_at(seg.left_half[0]));
    }
    for j in 0..m_loop {
        let mv = sink.vertex_at(segments[j].midpoint);
        m_ring.push(mv);
        let lh = cadio_model::NurbsCurve::new(
            3,
            segments[j].left_half.to_vec(),
            vec![1.0; 4],
            cubic_knots.clone(),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to construct corner boundary left half",
        })?;
        let rh = cadio_model::NurbsCurve::new(
            3,
            segments[j].right_half.to_vec(),
            vec![1.0; 4],
            cubic_knots.clone(),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to construct corner boundary right half",
        })?;
        e_left.push(sink.push_edge(CurveDef::Nurbs(lh), [v_ring[j], mv]));
        e_right.push(sink.push_edge(CurveDef::Nurbs(rh), [mv, v_ring[(j + 1) % m_loop]]));
        e_spoke.push(sink.push_edge(
            CurveDef::Nurbs(closure.spoke_curves[j].clone()),
            [pc_vid, mv],
        ));
    }

    // Build the 2N biquartic corner patch faces.
    let mut new_faces: Vec<Face> = Vec::with_capacity(m_loop + n);
    for j in 0..m_loop {
        let prev = (j + m_loop - 1) % m_loop;
        let mut patch_nurbs = closure.patches[j].clone();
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
            sense: closure.senses[j],
            loops: vec![Loop {
                coedges,
                split: None,
                internal: false,
            }],
            domain: Some(Domain::new(pdu[0], pdu[1], pdv[0], pdv[1])),
            tolerance,
        });
    }

    // Build the N ribbon faces, rails, and far-end arcs.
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

        let stop_bez = arm_stop_beziers[i];
        let far_bez = cubic_arc_bezier(arm.b_left, arm.mid_far, arm.b_right, arm.w_far);

        let arc_far_curve = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(3, far_bez.to_vec(), vec![1.0; 4], cubic_knots.clone())
                .map_err(|_| KernelError::Degenerate {
                    what: "failed to build ribbon far arc",
                })?,
        );
        let e_af = sink.push_edge(arc_far_curve, [vl_far, vr_far]);
        arc_far_edges.push(e_af);

        let mut rib_nurbs = NurbsSurface::new(
            1,
            3,
            vec![stop_bez.to_vec(), far_bez.to_vec()],
            vec![vec![1.0; 4], vec![1.0; 4]],
            vec![0.0, 0.0, 1.0, 1.0],
            cubic_knots.clone(),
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
        let desired_n = (arm.n_left + arm.n_right)
            .normalized()
            .unwrap_or(arm.n_left);
        let rib_sense = if rib_n_mid.dot(desired_n) >= 0.0 {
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

    // Shorten far-end boundary edges touching any `arm.far_v` across ALL incident faces
    // (works uniformly for triangular pyramid faces, 4-edge box faces, and L-shaped reflex faces!).
    let mut far_vertex_moves: BTreeMap<u64, [Option<EntityId>; 2]> = BTreeMap::new();
    let mut register_move = |eid: EntityId, old_v: EntityId, new_v: EntityId| {
        if let Some(orig) = body.edge(eid) {
            let entry = far_vertex_moves.entry(eid.value()).or_insert([None, None]);
            if orig.vertices[0] == old_v {
                entry[0] = Some(new_v);
            }
            if orig.vertices[1] == old_v {
                entry[1] = Some(new_v);
            }
        }
    };
    for i in 0..n {
        if let Some(eid) = arms[i].far_edge_left {
            register_move(eid, arms[i].far_v, b_left_vids[i]);
        }
        if let Some(eid) = arms[i].far_edge_right {
            register_move(eid, arms[i].far_v, b_right_vids[i]);
        }
    }
    for (&eid_u64, &[mv0, mv1]) in &far_vertex_moves {
        if let Some(pos) = sink.edges.iter().position(|e| e.id.value() == eid_u64) {
            let v0 = mv0.unwrap_or(sink.edges[pos].vertices[0]);
            let v1 = mv1.unwrap_or(sink.edges[pos].vertices[1]);
            let p0 = sink.point_of(v0).ok_or(KernelError::Degenerate {
                what: "shortened far edge missing start vertex",
            })?;
            let p1 = sink.point_of(v1).ok_or(KernelError::Degenerate {
                what: "shortened far edge missing end vertex",
            })?;
            if p0.distance(p1) <= tolerance.linear() * 4.0 {
                return Err(refuse(format!(
                    "vertex setback at Vertex({}) collapsed far Edge({eid_u64}) to zero length",
                    vertex.value()
                )));
            }
            let cref = CurveRef(sink.curves.len());
            sink.curves.push(line_between(p0, p1));
            sink.edges[pos].vertices = [v0, v1];
            sink.edges[pos].curve = cref;
        }
    }

    // Refuse if any surviving non-updated edge still terminates at a retired `far_v` (far vertex valence > 3).
    let retired_far_vs: BTreeSet<u64> = arms.iter().map(|a| a.far_v.value()).collect();
    for e in &sink.edges {
        if e.vertices
            .iter()
            .any(|v| retired_far_vs.contains(&v.value()))
        {
            return Err(refuse(format!(
                "vertex setback at Vertex({}) encountered an unsupported >3-valent far vertex on Edge({})",
                vertex.value(),
                e.id.value()
            )));
        }
    }

    // Rebuild faces in the body:
    // - `ordered_faces[i]` replaces `edge_i` + `edge_{next}` with
    //   `rail_right[i] -> e_left[2*i+1] -> e_right[2*i+1] -> rail_left[next]`
    // - Non-incident faces touching `far_v` splice `arc_far[i]` between `b_left[i]` and `b_right[i]`.
    let face_to_idx: BTreeMap<u64, usize> = cycle
        .ordered_faces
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
                let e_curr = cycle.ordered_edges[i];
                let e_next = cycle.ordered_edges[next];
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

    finalize_blend_body(
        sink,
        rebuilt_shells(body, occupants)?,
        &cycle.ordered_edges,
        tolerance,
    )
}
