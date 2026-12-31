use super::*;

/// Fillet `edges` at `radius` with explicit keep-edge / overflow relimitation (`SeasonI` trim vs
/// `SeasonII` roll-over across the keep-edge onto the adjacent face as a multi-face ribbon).
pub fn fillet_edges_with_overflow(
    body: &Body,
    edges: &[EntityId],
    keep_edges: &[EntityId],
    radius: f64,
    mode: OverflowMode,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(refuse(
            "a blend rebuilds the closed boundary of a solid, and this body is not one",
        ));
    }
    if !(radius.is_finite() && radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a blend needs a positive, finite distance or radius",
        });
    }
    if edges.is_empty() {
        return Err(KernelError::Degenerate {
            what: "a blend names no edge",
        });
    }
    if edges.len() > 1 {
        return fillet_multi_edges_with_overflow(body, edges, keep_edges, radius, mode, tolerance);
    }
    let tol = stated(body, tolerance);
    if keep_edges.is_empty() {
        let index = body.index();
        if let Ok(plan) = plan_of(body, &index, edges[0], Shape::Fillet(radius), tol) {
            let edge_mid = plan.points[0].midpoint(plan.points[1]);
            for side_idx in [0usize, 1usize] {
                let sf_id = plan.sides[side_idx].face;
                if let Some(sf) = find_face(body, sf_id) {
                    let span =
                        face_span_along_inward(body, sf, edge_mid, plan.sides[side_idx].inward);
                    if span > tol.linear() && plan.setbacks[side_idx] >= span - tol.linear() {
                        return Err(KernelError::unsupported(
                            Capability::FilletFourEdges,
                            format!(
                                "blend setback overflows and absorbs Face({})",
                                sf_id.value()
                            ),
                        ));
                    }
                }
            }
        }
        return fillet_edges(body, edges, radius, tolerance);
    }
    let edge_id = edges[0];
    let index = body.index();
    let plan = match plan_of(body, &index, edge_id, Shape::Fillet(radius), tol) {
        Ok(plan) => plan,
        Err(_) => return fillet_edges(body, edges, radius, tol),
    };
    let centre = plan.centre.ok_or(KernelError::Degenerate {
        what: "overflow fillet states no centre line",
    })?;

    // Check if any `keep_edge` lies on one of `plan.sides` and is overflowed by the setback.
    let mut overflow_target: Option<(usize, EntityId, EntityId)> = None; // (side_idx, keep_edge, adj_face)
    for &ke_id in keep_edges {
        if ke_id == edge_id {
            continue;
        }
        let ke_faces = index.faces_of_edge(ke_id);
        for side_idx in [0usize, 1usize] {
            let side_face = plan.sides[side_idx].face;
            if ke_faces.contains(&side_face)
                && let Some(&adj_face) = ke_faces.iter().find(|&&f| f != side_face)
            {
                let ke = body.edge(ke_id).ok_or(KernelError::Degenerate {
                    what: "keep-edge does not exist in body",
                })?;
                let ke_p0 = body.vertex(ke.vertices[0]).map(|v| v.point);
                let ke_p1 = body.vertex(ke.vertices[1]).map(|v| v.point);
                if let (Some(kp0), Some(kp1)) = (ke_p0, ke_p1) {
                    let ke_mid = kp0.midpoint(kp1);
                    let edge_mid = plan.points[0].midpoint(plan.points[1]);
                    let dist_to_ke = (ke_mid - edge_mid).dot(plan.sides[side_idx].inward);
                    if dist_to_ke > 0.0 && plan.setbacks[side_idx] >= dist_to_ke - tol.linear() {
                        overflow_target = Some((side_idx, ke_id, adj_face));
                        break;
                    }
                }
            }
        }
        if overflow_target.is_some() {
            break;
        }
    }

    let Some((over_side, keep_edge_id, adj_face_id)) = overflow_target else {
        let edge_mid = plan.points[0].midpoint(plan.points[1]);
        for side_idx in [0usize, 1usize] {
            let sf_id = plan.sides[side_idx].face;
            if let Some(sf) = find_face(body, sf_id) {
                let span = face_span_along_inward(body, sf, edge_mid, plan.sides[side_idx].inward);
                if span > tol.linear() && plan.setbacks[side_idx] >= span - tol.linear() {
                    return Err(KernelError::unsupported(
                        Capability::FilletFourEdges,
                        format!(
                            "blend setback overflows and absorbs Face({})",
                            sf_id.value()
                        ),
                    ));
                }
            }
        }
        // No keep-edge was overflowed: standard fillet applies cleanly.
        return fillet_edges(body, edges, radius, tol);
    };

    let keep_side_face_id = plan.sides[over_side].face;
    let other_side_face_id = plan.sides[1 - over_side].face;
    let keep_side_face = find_face(body, keep_side_face_id).ok_or(KernelError::Degenerate {
        what: "missing keep-side face",
    })?;
    let other_face = find_face(body, other_side_face_id).ok_or(KernelError::Degenerate {
        what: "missing opposite support face",
    })?;
    let adj_face = find_face(body, adj_face_id).ok_or(KernelError::Degenerate {
        what: "missing keep-edge adjacent face",
    })?;

    let other_rail_0 =
        plan.points[0] + plan.sides[1 - over_side].inward * plan.setbacks[1 - over_side];
    let other_rail_1 =
        plan.points[1] + plan.sides[1 - over_side].inward * plan.setbacks[1 - over_side];
    let cyl_axis = plan.direction;
    let cyl_surf = SurfaceDef::cylinder(centre, cyl_axis, radius);

    match mode {
        OverflowMode::TrimAtKeepEdge => {
            // Season I: intersect the blend ribbon with `adj_face` via `PartingContext` (`ssi`)
            // and trim the ribbon at the parting curve without rolling past `keep_edge`.
            let ctx = parting::PartingContext::default();
            let edge_len = plan.points[0].distance(plan.points[1]);
            let ribbon = parting::EdgeRibbon {
                edge: edge_id,
                faces: [other_side_face_id, keep_side_face_id],
                surface: cyl_surf.clone(),
                domain: Domain::new(0.0, TAU, -edge_len * 0.25, edge_len * 1.25),
                sense: if plan.convex {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                spine_ends: plan.points,
            };
            let splits = ctx.part_against_face(body, &ribbon, adj_face_id, tol)?;
            if splits.is_empty() {
                return Err(KernelError::unsupported(
                    Capability::FilletFourEdges,
                    format!(
                        "blend setback overflows and absorbs Face({})",
                        keep_side_face_id.value()
                    ),
                ));
            }
            // Pick the parting branch closest to `keep_edge`
            let ke = body.edge(keep_edge_id).ok_or(KernelError::Degenerate {
                what: "missing keep-edge",
            })?;
            let ke_mid = body
                .vertex(ke.vertices[0])
                .and_then(|v0| Some(v0.point.midpoint(body.vertex(ke.vertices[1])?.point)))
                .unwrap_or(plan.points[0].midpoint(plan.points[1]));
            let Some(best_split) = splits.iter().min_by(|a, b| {
                a.curve_3d
                    .point_at(0.5)
                    .distance(ke_mid)
                    .total_cmp(&b.curve_3d.point_at(0.5).distance(ke_mid))
            }) else {
                return Err(KernelError::Degenerate {
                    what: "empty keep-edge split list",
                });
            };

            let mut adj_p0 = best_split.curve_3d.point_at(0.0);
            let mut adj_p1 = best_split.curve_3d.point_at(1.0);
            if adj_p1.distance(plan.points[0]) < adj_p0.distance(plan.points[0]) {
                std::mem::swap(&mut adj_p0, &mut adj_p1);
            }
            if let Some(d_p) = (adj_p1 - adj_p0).normalized() {
                let denom = d_p.dot(plan.direction);
                if denom.abs() > 1e-9 {
                    let t0 = (plan.points[0] - adj_p0).dot(plan.direction) / denom;
                    let t1 = (plan.points[1] - adj_p0).dot(plan.direction) / denom;
                    let base = adj_p0;
                    adj_p0 = base + d_p * t0;
                    adj_p1 = base + d_p * t1;
                }
            }
            let parting_curve = line_between(adj_p0, adj_p1);

            let mut sink = Sink {
                builder: Builder::starting_at(first_free_id(body)).journalled(),
                tolerance: tol,
                vertices: body.vertices.clone(),
                edges: body.edges.clone(),
                curves: body.curves.clone(),
                surfaces: body.surfaces.clone(),
            };
            let v_o0 = sink.vertex_at(other_rail_0);
            let v_o1 = sink.vertex_at(other_rail_1);
            let v_a0 = sink.vertex_at(adj_p0);
            let v_a1 = sink.vertex_at(adj_p1);
            let e_rail_other =
                sink.push_edge(line_between(other_rail_0, other_rail_1), [v_o0, v_o1]);
            let e_parting = sink.push_edge(parting_curve, [v_a0, v_a1]);

            let c_0 = centre;
            let c_1 = centre + (plan.points[1] - plan.points[0]);
            let arc0 = arc_between(c_0, cyl_axis, radius, other_rail_0, adj_p0)
                .ok_or_else(|| refuse("SeasonI end arc 0 failed"))?;
            let arc1 = arc_between(c_1, cyl_axis, radius, other_rail_1, adj_p1)
                .ok_or_else(|| refuse("SeasonI end arc 1 failed"))?;
            let e_arc0 = sink.push_edge(arc0, [v_o0, v_a0]);
            let e_arc1 = sink.push_edge(arc1, [v_o1, v_a1]);

            // Rewire end edges on `other_face` and `adj_face`
            let ke_v0 = ke.vertices[0];
            let ke_v1 = ke.vertices[1];
            let (ke_start, ke_end) = if body.vertex(ke_v0).is_some_and(|v| {
                v.point.distance(plan.points[0]) <= v.point.distance(plan.points[1])
            }) {
                (ke_v0, ke_v1)
            } else {
                (ke_v1, ke_v0)
            };
            let (ed_start, ed_end) = if body
                .vertex(plan.ends[0])
                .is_some_and(|v| v.point.distance(plan.points[0]) <= tol.linear() * 16.0)
            {
                (plan.ends[0], plan.ends[1])
            } else {
                (plan.ends[1], plan.ends[0])
            };
            for e in &mut sink.edges {
                if e.id == edge_id
                    || e.id == keep_edge_id
                    || e.id == e_rail_other
                    || e.id == e_parting
                {
                    continue;
                }
                let mut changed = false;
                for v in &mut e.vertices {
                    if *v == ed_start {
                        *v = v_o0;
                        changed = true;
                    } else if *v == ed_end {
                        *v = v_o1;
                        changed = true;
                    } else if *v == ke_start {
                        *v = v_a0;
                        changed = true;
                    } else if *v == ke_end {
                        *v = v_a1;
                        changed = true;
                    }
                }
                if changed {
                    let p0 = sink
                        .vertices
                        .iter()
                        .find(|v| v.id == e.vertices[0])
                        .map_or(other_rail_0, |v| v.point);
                    let p1 = sink
                        .vertices
                        .iter()
                        .find(|v| v.id == e.vertices[1])
                        .map_or(other_rail_1, |v| v.point);
                    let cref = CurveRef(sink.curves.len());
                    sink.curves.push(line_between(p0, p1));
                    e.curve = cref;
                }
            }

            let replace_e = |f: &Face, old_e: EntityId, new_e: EntityId, flip: bool| -> Face {
                let mut out = f.clone();
                for l in &mut out.loops {
                    for c in &mut l.coedges {
                        if c.edge == old_e {
                            c.edge = new_e;
                            if flip {
                                c.sense = c.sense.flipped();
                            }
                        }
                        c.pcurve = None;
                    }
                }
                out
            };
            let flip_other = body
                .edge(edge_id)
                .is_some_and(|e| e.vertices[0] != ed_start);
            let flip_adj = ke.vertices[0] != ke_start;
            let new_other = replace_e(other_face, edge_id, e_rail_other, flip_other);
            let new_adj = replace_e(adj_face, keep_edge_id, e_parting, flip_adj);
            let ro_sense = new_other
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .find(|c| c.edge == e_rail_other)
                .map_or(Sense::Forward, |c| c.sense.flipped());
            let ra_sense = new_adj
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .find(|c| c.edge == e_parting)
                .map_or(Sense::Reversed, |c| c.sense.flipped());

            let cyl_ref = sink.push_surface(cyl_surf);
            let rib_face = Face {
                id: sink.builder.id(),
                surface: cyl_ref,
                sense: if plan.convex {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: e_rail_other,
                            sense: ro_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: if ro_sense == Sense::Forward {
                                e_arc1
                            } else {
                                e_arc0
                            },
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e_parting,
                            sense: ra_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: if ro_sense == Sense::Forward {
                                e_arc0
                            } else {
                                e_arc1
                            },
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            };

            let consumed_other_edges: Vec<EntityId> = keep_side_face
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .map(|c| c.edge)
                .filter(|&eid| eid != edge_id && eid != keep_edge_id)
                .collect();

            let mut occupants = Vec::with_capacity(body.shells.len());
            let mut rib_shell = 0usize;
            for (s_idx, shell) in body.shells.iter().enumerate() {
                let mut faces_out = Vec::with_capacity(shell.faces.len());
                for f in &shell.faces {
                    if f.id == keep_side_face_id {
                        rib_shell = s_idx;
                        continue;
                    } else if f.id == other_side_face_id {
                        faces_out.push(new_other.clone());
                    } else if f.id == adj_face_id {
                        faces_out.push(new_adj.clone());
                    } else {
                        let mut f_cloned = f.clone();
                        for &old_e in &consumed_other_edges {
                            if let Some(edge_obj) = sink.edges.iter().find(|e| e.id == old_e) {
                                let [ev0, ev1] = edge_obj.vertices;
                                let target = if (ev0 == v_o0 && ev1 == v_a0)
                                    || (ev0 == v_a0 && ev1 == v_o0)
                                {
                                    Some((e_arc0, ev0 == v_a0))
                                } else if (ev0 == v_o1 && ev1 == v_a1)
                                    || (ev0 == v_a1 && ev1 == v_o1)
                                {
                                    Some((e_arc1, ev0 == v_a1))
                                } else {
                                    None
                                };
                                if let Some((arc_e, flip)) = target {
                                    for l in &mut f_cloned.loops {
                                        for c in &mut l.coedges {
                                            if c.edge == old_e {
                                                c.edge = arc_e;
                                                if flip {
                                                    c.sense = c.sense.flipped();
                                                }
                                                c.pcurve = None;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        for l in &mut f_cloned.loops {
                            for c in &mut l.coedges {
                                c.pcurve = None;
                            }
                        }
                        ensure_face_pcurves(&sink, &mut f_cloned, tolerance);
                        faces_out.push(f_cloned);
                    }
                }
                occupants.push(faces_out);
            }
            if let Some(shell) = occupants.get_mut(rib_shell) {
                shell.push(rib_face);
            }

            let mut gone = Vec::new();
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
            journal.deleted(keep_side_face_id);
            for e in gone {
                journal.deleted(e);
            }
            let body_id = sink.builder.id();
            let mut out = Body {
                id: body_id,
                kind: BodyKind::Solid,
                sweep: None,
                shells: rebuilt_shells(body, occupants)?,
                edges: sink.edges,
                vertices: sink.vertices,
                surfaces: sink.surfaces,
                curves: sink.curves,
                tolerance: tol,
            };
            wind_outward(&mut out);
            crate::pcurve::fill_pcurves(&mut out);
            grade_blend_tolerance_order(&mut out, &journal);
            crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
                check: error.check(),
            })?;
            Ok(BlendResult { body: out, journal })
        }
        OverflowMode::RollOverKeepEdge => {
            // Season II: roll the blend across `keep_edge` onto `adj_face` as a multi-face
            // tangent ribbon bridging `other_face` -> `adj_face`.
            let ke = body.edge(keep_edge_id).ok_or(KernelError::Degenerate {
                what: "missing keep-edge",
            })?;
            let ke_mid = body
                .vertex(ke.vertices[0])
                .and_then(|v0| Some(v0.point.midpoint(body.vertex(ke.vertices[1])?.point)))
                .unwrap_or_else(|| plan.points[0].midpoint(plan.points[1]));
            let ke_dir = body
                .vertex(ke.vertices[0])
                .and_then(|v0| (body.vertex(ke.vertices[1])?.point - v0.point).normalized())
                .unwrap_or(plan.direction);
            let adj_absorbed =
                if let Some(SurfaceDef::Plane { normal, .. }) = body.surface(adj_face.surface) {
                    let adj_out = if adj_face.sense == Sense::Forward {
                        *normal
                    } else {
                        *normal * -1.0
                    }
                    .normalized()
                    .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                    if let Some(adj_in) =
                        inward_of(body, adj_face, adj_out, ke_dir, ke_mid, ke_mid + ke_dir)
                    {
                        let adj_span = face_span_along_inward(body, adj_face, ke_mid, adj_in);
                        adj_span > tol.linear() && radius >= adj_span - tol.linear()
                    } else {
                        false
                    }
                } else {
                    false
                };
            if adj_absorbed {
                return Err(KernelError::unsupported(
                    Capability::FilletFourEdges,
                    format!(
                        "blend setback overflows and absorbs Face({})",
                        adj_face_id.value()
                    ),
                ));
            }
            match fillet_tritangent(
                body,
                other_side_face_id,
                adj_face_id,
                keep_side_face_id,
                tol,
            ) {
                Ok(tritangent) => {
                    let has_degenerate_edge = tritangent.body.edges.iter().any(|e| {
                        let (Some(p0), Some(p1)) = (
                            tritangent.body.vertex(e.vertices[0]).map(|v| v.point),
                            tritangent.body.vertex(e.vertices[1]).map(|v| v.point),
                        ) else {
                            return false;
                        };
                        e.vertices[0] != e.vertices[1] && p0.distance(p1) <= tol.linear()
                    });
                    if has_degenerate_edge {
                        Err(KernelError::unsupported(
                            Capability::FilletFourEdges,
                            format!(
                                "blend setback overflows and absorbs Face({})",
                                adj_face_id.value()
                            ),
                        ))
                    } else {
                        Ok(tritangent)
                    }
                }
                Err(_) => Err(KernelError::unsupported(
                    Capability::FilletFourEdges,
                    format!(
                        "blend setback overflows and absorbs Face({})",
                        adj_face_id.value()
                    ),
                )),
            }
        }
    }
}

/// Whether blending `edge_id` at `radius` hits a keep-edge or absorbs one of its faces.
fn overflow_required(
    body: &Body,
    index: &BodyIndex,
    edge_id: EntityId,
    keep_edges: &[EntityId],
    radius: f64,
    tol: Tolerance,
) -> Result<bool, KernelError> {
    let plan = plan_of(body, index, edge_id, Shape::Fillet(radius), tol)?;
    let edge_mid = plan.points[0].midpoint(plan.points[1]);
    for side_idx in [0usize, 1usize] {
        let sf_id = plan.sides[side_idx].face;
        if let Some(sf) = find_face(body, sf_id) {
            let span = face_span_along_inward(body, sf, edge_mid, plan.sides[side_idx].inward);
            if span > tol.linear() && plan.setbacks[side_idx] >= span - tol.linear() {
                return Ok(true);
            }
        }
    }
    for &ke_id in keep_edges {
        if ke_id == edge_id {
            continue;
        }
        let ke_faces = index.faces_of_edge(ke_id);
        for side_idx in [0usize, 1usize] {
            let side_face = plan.sides[side_idx].face;
            if ke_faces.contains(&side_face)
                && let Some(&adj_face) = ke_faces.iter().find(|&&f| f != side_face)
            {
                let Some(ke) = body.edge(ke_id) else {
                    continue;
                };
                let (Some(v0), Some(v1)) =
                    (body.vertex(ke.vertices[0]), body.vertex(ke.vertices[1]))
                else {
                    continue;
                };
                let ke_mid = v0.point.midpoint(v1.point);
                let dist_to_ke = (ke_mid - edge_mid).dot(plan.sides[side_idx].inward);
                if dist_to_ke > 0.0 && plan.setbacks[side_idx] >= dist_to_ke - tol.linear() {
                    let _ = adj_face;
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// Multi-edge overflow dispatch: each selected edge is relimitated in turn on the body the
/// previous step produced, relocating the remaining edges and keep-edges by their own geometry.
fn fillet_multi_edges_with_overflow(
    body: &Body,
    edges: &[EntityId],
    keep_edges: &[EntityId],
    radius: f64,
    mode: OverflowMode,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let unique = validate_unique_edges(body, edges)?;
    for &keep in keep_edges {
        if body.edge(keep).is_none() {
            return Err(KernelError::Degenerate {
                what: "a keep-edge overflow names an edge this body does not have",
            });
        }
    }
    if keep_edges.is_empty() {
        let tol = stated(body, tolerance);
        let index = body.index();
        for &edge_id in &unique {
            if let Ok(plan) = plan_of(body, &index, edge_id, Shape::Fillet(radius), tol) {
                let edge_mid = plan.points[0].midpoint(plan.points[1]);
                for side_idx in [0usize, 1usize] {
                    let sf_id = plan.sides[side_idx].face;
                    if let Some(sf) = find_face(body, sf_id) {
                        let span =
                            face_span_along_inward(body, sf, edge_mid, plan.sides[side_idx].inward);
                        if span > tol.linear() && plan.setbacks[side_idx] >= span - tol.linear() {
                            return Err(KernelError::unsupported(
                                Capability::FilletFourEdges,
                                format!(
                                    "blend setback overflows and absorbs Face({})",
                                    sf_id.value()
                                ),
                            ));
                        }
                    }
                }
            }
        }
        return fillet_edges(body, edges, radius, tolerance);
    }

    let tol = stated(body, tolerance);
    let components = variable::edge_connected_components(body, &unique);
    let mut current = body.clone();
    let mut tracker = crate::cell_tracker::CellTracker::new();
    let mut total_journal = TopologyJournal::default();
    for component in components {
        let mut comp_keys = Vec::with_capacity(component.len());
        for &eid in &component {
            let key = variable::edge_geom_key(body, eid).ok_or(KernelError::Degenerate {
                what: "the blend names an edge this body does not have",
            })?;
            comp_keys.push((eid, key));
        }
        let keep_keys: Vec<(EntityId, variable::EdgeGeomKey)> = keep_edges
            .iter()
            .filter_map(|&ke| Some((ke, variable::edge_geom_key(body, ke)?)))
            .collect();
        let mut live_component: Vec<EntityId> = Vec::new();
        for &(orig_eid, key) in &comp_keys {
            for id in variable::relocate_edges(&tracker, &current, orig_eid, key, tol) {
                if !live_component.contains(&id) {
                    live_component.push(id);
                }
            }
        }
        if live_component.is_empty() {
            continue;
        }
        let mut live_keep_all: Vec<EntityId> = Vec::new();
        for &(ke_orig, ke_key) in &keep_keys {
            for id in variable::relocate_edges(&tracker, &current, ke_orig, ke_key, tol) {
                if live_component.contains(&id) {
                    continue;
                }
                if !live_keep_all.contains(&id) {
                    live_keep_all.push(id);
                }
            }
        }
        // A multi-edge component that does not overflow any keep-edge and does not absorb a face
        // is the ordinary chain/corner blend, so hand the whole chain to the shared machinery.
        if live_component.len() > 1 {
            let index = current.index();
            let mut needs_overflow = false;
            for &edge_id in &live_component {
                if matches!(
                    overflow_required(&current, &index, edge_id, &live_keep_all, radius, tol),
                    Ok(true)
                ) {
                    needs_overflow = true;
                }
            }
            if !needs_overflow {
                let step = fillet_edges(&current, &live_component, radius, tol)?;
                tracker.push_journal_with_bodies(&step.journal, &current, &step.body);
                for change in step.journal.changes() {
                    match change.clone() {
                        TopologyChange::Created { id } => total_journal.created(id),
                        TopologyChange::Split { from, into } => total_journal.split(from, into),
                        TopologyChange::Merged { from, into } => total_journal.merged(from, into),
                        TopologyChange::Deleted { id } => total_journal.deleted(id),
                    }
                }
                current = step.body;
                continue;
            }
        }
        for &(orig_eid, key) in &comp_keys {
            let live = variable::relocate_edges(&tracker, &current, orig_eid, key, tol);
            let Some(&edge_id) = live.first() else {
                continue;
            };
            let mut live_keeps: Vec<EntityId> = Vec::new();
            for &(ke_orig, ke_key) in &keep_keys {
                if ke_orig == orig_eid {
                    continue;
                }
                for id in variable::relocate_edges(&tracker, &current, ke_orig, ke_key, tol) {
                    if !live.contains(&id) && !live_keeps.contains(&id) {
                        live_keeps.push(id);
                    }
                }
            }
            let step =
                fillet_edges_with_overflow(&current, &[edge_id], &live_keeps, radius, mode, tol)?;
            tracker.push_journal_with_bodies(&step.journal, &current, &step.body);
            for change in step.journal.changes() {
                match change.clone() {
                    TopologyChange::Created { id } => total_journal.created(id),
                    TopologyChange::Split { from, into } => total_journal.split(from, into),
                    TopologyChange::Merged { from, into } => total_journal.merged(from, into),
                    TopologyChange::Deleted { id } => total_journal.deleted(id),
                }
            }
            current = step.body;
        }
    }
    Ok(BlendResult {
        body: current,
        journal: total_journal,
    })
}

fn face_span_along_inward(body: &Body, face: &Face, edge_mid: Point3, inward: Vector3) -> f64 {
    let mut max_proj = 0.0f64;
    for l in &face.loops {
        for c in &l.coedges {
            if let Some(e) = body.edge(c.edge) {
                for vid in e.vertices {
                    if let Some(v) = body.vertex(vid) {
                        let proj = (v.point - edge_mid).dot(inward);
                        if proj > max_proj {
                            max_proj = proj;
                        }
                    }
                }
            }
        }
    }
    max_proj
}

/// The edges a blend of `seed_edge` would run into, as one chain in walk order.
///
/// Two edges continue one another at a shared vertex when the tangent each states there is the same
/// to `angle_tolerance` radians — a straight run, or the tangent junction between a line and an arc.
/// The walk is deterministic: the body's own edge order decides which neighbour is taken when more
/// than one qualifies. A closed edge is its own chain and comes back alone.
pub fn propagate_tangent_chain(
    body: &Body,
    seed_edge: EntityId,
    angle_tolerance: f64,
) -> Vec<EntityId> {
    let Some(seed) = body.edge(seed_edge) else {
        return Vec::new();
    };
    // A tolerance wider than a half turn would wrap `cos()` back round and turn the widest chain
    // into the narrowest: clamped, "anything goes" is exactly what a half turn means.
    let tolerance = if angle_tolerance.is_finite() {
        angle_tolerance.clamp(0.0, std::f64::consts::PI)
    } else {
        0.0
    };
    if seed.vertices[0] == seed.vertices[1] {
        return vec![seed_edge];
    }
    let index = body.index();
    let mut seen: BTreeSet<EntityId> = BTreeSet::from([seed_edge]);
    let mut forward: Vec<EntityId> = Vec::new();
    let mut backward: Vec<EntityId> = Vec::new();
    for (end, into) in [
        (seed.vertices[1], &mut forward),
        (seed.vertices[0], &mut backward),
    ] {
        let mut previous = seed_edge;
        let mut at = end;
        while let Some(next) = continuing(body, &index, previous, at, tolerance) {
            // A closed loop comes back to the seed, and a walk that met its other half has closed
            // the run: either way the chain is complete rather than doubled.
            if !seen.insert(next) {
                break;
            }
            into.push(next);
            previous = next;
            let Some(edge) = body.edge(next) else {
                break;
            };
            if edge.vertices[0] == edge.vertices[1] {
                break;
            }
            at = if edge.vertices[0] == at {
                edge.vertices[1]
            } else {
                edge.vertices[0]
            };
        }
    }
    backward.reverse();
    backward.push(seed_edge);
    backward.extend(forward);
    backward
}

/// The edge that continues `previous` at `vertex`, tangent to it.
fn continuing(
    body: &Body,
    index: &BodyIndex,
    previous: EntityId,
    vertex: EntityId,
    tolerance: f64,
) -> Option<EntityId> {
    let arriving = tangent_away(body, previous, vertex)? * -1.0;
    let mut best: Option<(f64, EntityId)> = None;
    for &candidate in index.edges_of_vertex(vertex) {
        if candidate == previous {
            continue;
        }
        let Some(leaving) = tangent_away(body, candidate, vertex) else {
            continue;
        };
        let cosine = arriving.dot(leaving).clamp(-1.0, 1.0);
        if cosine >= tolerance.cos() && best.is_none_or(|(found, _)| cosine > found) {
            best = Some((cosine, candidate));
        }
    }
    best.map(|(_, edge)| edge)
}

/// The unit tangent of `edge` at `vertex`, pointing away from the vertex along the edge.
///
/// A line, an arc and an ellipse answer in closed form, so a tangent junction between two of them is
/// compared at the precision the geometry states and not at the precision of a chord. A spline or a
/// seam edge falls back to a chord, and its tangent is then only as good as the step it is read at.
pub(super) fn tangent_away(body: &Body, edge: EntityId, vertex: EntityId) -> Option<Vector3> {
    let edge = body.edge(edge)?;
    let curve = body.curve(edge.curve)?;
    let closed = edge.vertices[0] == edge.vertices[1];
    let forward = edge.vertices[0] == vertex;
    let at: f64 = if forward { 0.0 } else { 1.0 };
    let along = match curve {
        CurveDef::Line { direction, .. } => *direction,
        CurveDef::Circle {
            normal,
            radius,
            start,
            span,
            ..
        } => {
            let (u, v) = CurveDef::basis(*normal);
            let angle = start + span * at;
            let (sin, cos) = angle.sin_cos();
            (u * -sin + v * cos) * (span * radius).signum()
        }
        CurveDef::Ellipse {
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
            ..
        } => {
            let y_axis = normal.cross(*x_axis);
            let angle = start + span * at;
            let (sin, cos) = angle.sin_cos();
            (*x_axis * (-sin * major) + y_axis * (cos * minor)) * span.signum()
        }
        CurveDef::Nurbs(nurbs) => {
            let [low, high] = nurbs.domain();
            let u = if forward { low } else { high };
            let d1 = crate::nurbs_ops::evaluate_curve_d2(nurbs, u).d1;
            if d1.dot(d1) > 1e-24 {
                d1
            } else {
                let span = (high - low).abs().max(1e-9);
                let eps = span * 1e-5;
                let u_in = if forward { low + eps } else { high - eps };
                let d1_in = crate::nurbs_ops::evaluate_curve_d2(nurbs, u_in).d1;
                if d1_in.dot(d1_in) > 1e-24 {
                    d1_in
                } else {
                    let step = 1e-4;
                    let low_t = (at - step).max(0.0);
                    let high_t = (at + step).min(1.0);
                    curve.point_at(high_t) - curve.point_at(low_t)
                }
            }
        }
        _ => {
            let step = 1e-4;
            let low = (at - step).max(0.0);
            let high = (at + step).min(1.0);
            curve.point_at(high) - curve.point_at(low)
        }
    };
    let along = along.normalized()?;
    Some(if closed || forward {
        along
    } else {
        along * -1.0
    })
}
