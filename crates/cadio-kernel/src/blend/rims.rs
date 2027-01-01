use super::*;

/// Split `seam_edge` in each non-affected `far_face` referenced by `model.tangent_caps`, and
/// promote a split analytic cylinder to an exact rational NURBS cylinder patch so `tessellate`
/// preserves the intermediate split vertex watertightly.
pub(super) fn split_tangent_seam_faces(
    body: &Body,
    occupants: &mut [Vec<Face>],
    cutter: &mut Cutter<'_>,
    model: &Model,
    tolerance: Tolerance,
) -> Result<(), KernelError> {
    use crate::surface_eval::SurfaceEval;
    for shell in occupants.iter_mut() {
        for face in shell.iter_mut() {
            if model.affected.contains(&face.id.value()) {
                continue;
            }
            let matching_caps: Vec<(EntityId, TangentCap)> = model
                .tangent_caps
                .iter()
                .filter(|(_, cap)| cap.far_face == face.id)
                .map(|(&v, &cap)| (v, cap))
                .collect();
            if matching_caps.is_empty() {
                continue;
            }
            for loop_ in &mut face.loops {
                let mut new_coedges = Vec::with_capacity(loop_.coedges.len() + matching_caps.len());
                for coedge in &loop_.coedges {
                    let Some(orig_edge) = body.edge(coedge.edge) else {
                        new_coedges.push(coedge.clone());
                        continue;
                    };
                    let (orig_start, orig_end) = directed(orig_edge, coedge.sense);
                    let start_cap = matching_caps
                        .iter()
                        .find(|&&(v, cap)| v == orig_start && cap.seam_edge == coedge.edge)
                        .copied();
                    let end_cap = matching_caps
                        .iter()
                        .find(|&&(v, cap)| v == orig_end && cap.seam_edge == coedge.edge)
                        .copied();
                    if start_cap.is_none() && end_cap.is_none() {
                        new_coedges.push(coedge.clone());
                        continue;
                    }
                    if let Some((v, cap)) = start_cap {
                        let key = Piece::CapLeg {
                            vertex: v.value(),
                            side: cap.tangent_side as u8,
                        };
                        let side_face =
                            cutter.plans[cutter.crossing(v)?].sides[cap.tangent_side].face;
                        let anchor_pt = cutter.anchor(side_face, v)?;
                        let anchor_v = cutter.sink.vertex_at(anchor_pt);
                        let (leg_edge, leg_sense) = cutter.use_piece(key, v, anchor_v)?;
                        new_coedges.push(Coedge {
                            edge: leg_edge,
                            sense: leg_sense,
                            pcurve: None,
                        });
                    }
                    new_coedges.push(Coedge {
                        edge: coedge.edge,
                        sense: coedge.sense,
                        pcurve: None,
                    });
                    if let Some((v, cap)) = end_cap {
                        let key = Piece::CapLeg {
                            vertex: v.value(),
                            side: cap.tangent_side as u8,
                        };
                        let side_face =
                            cutter.plans[cutter.crossing(v)?].sides[cap.tangent_side].face;
                        let anchor_pt = cutter.anchor(side_face, v)?;
                        let anchor_v = cutter.sink.vertex_at(anchor_pt);
                        let (leg_edge, leg_sense) = cutter.use_piece(key, anchor_v, v)?;
                        new_coedges.push(Coedge {
                            edge: leg_edge,
                            sense: leg_sense,
                            pcurve: None,
                        });
                    }
                }
                loop_.coedges = new_coedges;
            }
            if let Some(&SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            }) = cutter.sink.surfaces.get(face.surface.0)
                && let Some(outer) = face.loops.first()
                && let Some(axis_u) = axis.normalized()
                && let Ok((_, dom, surf_def)) =
                    exact_cylinder_nurbs_patch(origin, axis_u, radius, outer, &cutter.sink)
            {
                let mid = surf_def.eval(0.5 * (dom.u0 + dom.u1), 0.5 * (dom.v0 + dom.v1));
                let radial = (mid.point - origin) - axis_u * (mid.point - origin).dot(axis_u);
                let orig_outward = match face.sense {
                    Sense::Forward => radial,
                    Sense::Reversed => radial * -1.0,
                };
                face.sense = if mid.normal.dot(orig_outward) >= 0.0 {
                    Sense::Forward
                } else {
                    Sense::Reversed
                };
                face.surface = cutter.sink.push_surface(surf_def.clone());
                face.domain = Some(dom);
                for loop_ in &mut face.loops {
                    for coedge in &mut loop_.coedges {
                        if let Some(edge) = cutter.sink.edges.iter().find(|e| e.id == coedge.edge)
                            && let Some(curve) = cutter.sink.curves.get(edge.curve.0)
                        {
                            let pc = parting::PartingContext::project_curve_pcurve(
                                &surf_def,
                                Some(dom),
                                curve,
                                tolerance,
                            );
                            coedge.pcurve = pc.filter(|p| {
                                crate::pcurve::agrees(&surf_def, curve, p, edge.tolerance.linear())
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The rim: a circular edge between a plane and a coaxial cylinder.
// ---------------------------------------------------------------------------------------------

/// Blend every named circular rim, one after another, on the body as it evolves.
///
/// A plate with a hole has two rims on one bore, and they are independent: each is its own surgery
/// on a body that is already valid, so the second is asked the same question of the first's answer.
pub(super) fn rims(
    body: &Body,
    edges: &[EntityId],
    shape: Shape,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut current = body.clone();
    let mut journal = TopologyJournal::default();
    let mut handled: BTreeSet<u64> = BTreeSet::new();
    for &edge in edges {
        if !handled.insert(edge.value()) {
            continue;
        }
        // If a previous rim surgery merged a split circular rim, this edge may already be gone.
        if current.edge(edge).is_none() {
            continue;
        }
        let one = match current
            .edge(edge)
            .and_then(|found| current.curve(found.curve))
        {
            Some(CurveDef::Ellipse { .. }) => ellipse_rim(&current, edge, shape, tolerance)?,
            _ => {
                // If this circular edge is a partial arc of a split circular rim, collect all
                // sibling arcs on the same circle so they are blended as one closed rim.
                let group = split_circle_group(&current, edge);
                for &member in &group {
                    handled.insert(member.value());
                }
                let idx = current.index();
                let group_faces: BTreeSet<u64> = group
                    .iter()
                    .flat_map(|eid| idx.faces_of_edge(*eid).iter().map(|f| f.value()))
                    .collect();
                let mut has_plane = false;
                let mut has_sphere = false;
                let mut cylinder_count = 0usize;
                let mut other_count = 0usize;
                for fid_val in &group_faces {
                    if let Some(face) = find_face(&current, EntityId::new(*fid_val))
                        && let Some(surf) = current.surface(face.surface)
                    {
                        match surf {
                            SurfaceDef::Plane { .. } => has_plane = true,
                            SurfaceDef::Sphere { .. } => has_sphere = true,
                            SurfaceDef::Cylinder { .. } => cylinder_count += 1,
                            _ => other_count += 1,
                        }
                    }
                }
                if has_plane && has_sphere && cylinder_count == 0 && other_count == 0 {
                    sphere_plane_rim(&current, &group, shape, tolerance)?
                } else {
                    match rim(&current, &group, shape, tolerance) {
                        Ok(res) => res,
                        Err(KernelError::Unsupported { .. })
                            if (group.len() > 1 || cylinder_count > 1)
                                && let Shape::Fillet(radius) = shape =>
                        {
                            multi_ribbon_components_with_continuity(
                                &current,
                                &group,
                                &RadiusLaw::Constant(radius),
                                None,
                                BlendContinuity::G1Circular,
                                tolerance,
                            )?
                        }
                        Err(err) => return Err(err),
                    }
                }
            }
        };
        for change in one.journal.changes() {
            match change.clone() {
                TopologyChange::Created { id } => journal.created(id),
                TopologyChange::Split { from, into } => journal.split(from, into),
                TopologyChange::Merged { from, into } => journal.merged(from, into),
                TopologyChange::Deleted { id } => journal.deleted(id),
            }
        }
        current = one.body;
    }
    Ok(BlendResult {
        body: current,
        journal,
    })
}

/// Collect all edges in `body` that belong to the same circular rim as `seed`.
fn split_circle_group(body: &Body, seed: EntityId) -> Vec<EntityId> {
    let Some(seed_edge) = body.edge(seed) else {
        return vec![seed];
    };
    let Some(CurveDef::Circle {
        centre,
        normal,
        radius,
        span,
        ..
    }) = body.curve(seed_edge.curve).cloned()
    else {
        return vec![seed];
    };
    if (span.abs() - TAU).abs() <= 1e-9 {
        return vec![seed];
    }
    let Some(seed_n) = normal.normalized() else {
        return vec![seed];
    };
    let index = body.index();
    let mut seed_faces = index.faces_of_edge(seed).to_vec();
    seed_faces.sort_by_key(|f| f.value());
    let mut group = Vec::new();
    for edge in &body.edges {
        let Some(CurveDef::Circle {
            centre: c2,
            normal: n2,
            radius: r2,
            ..
        }) = body.curve(edge.curve)
        else {
            continue;
        };
        let Some(n2) = n2.normalized() else {
            continue;
        };
        if c2.distance(centre) > 1e-6 * (1.0 + radius)
            || (r2 - radius).abs() > 1e-6 * (1.0 + radius)
            || n2.dot(seed_n).abs() < 1.0 - 1e-6
        {
            continue;
        }
        let mut faces = index.faces_of_edge(edge.id).to_vec();
        faces.sort_by_key(|f| f.value());
        if faces == seed_faces {
            group.push(edge.id);
        }
    }
    let span_sum: f64 = group
        .iter()
        .filter_map(|eid| body.edge(*eid).and_then(|e| body.curve(e.curve)))
        .filter_map(|c| match c {
            CurveDef::Circle { span, .. } => Some(span.abs()),
            _ => None,
        })
        .sum();
    if (span_sum - TAU).abs() > 1e-6 {
        // Also check sibling arcs on the same circle sharing at least one common face
        // (for example a circular rim along a cylinder wall split into two coaxial half-cylinders).
        let mut shared_plane_group = Vec::new();
        for edge in &body.edges {
            let Some(CurveDef::Circle {
                centre: c2,
                normal: n2,
                radius: r2,
                ..
            }) = body.curve(edge.curve)
            else {
                continue;
            };
            let Some(n2) = n2.normalized() else {
                continue;
            };
            if c2.distance(centre) > 1e-6 * (1.0 + radius)
                || (r2 - radius).abs() > 1e-6 * (1.0 + radius)
                || n2.dot(seed_n).abs() < 1.0 - 1e-6
            {
                continue;
            }
            let faces = index.faces_of_edge(edge.id);
            if faces.iter().any(|f| seed_faces.contains(f)) {
                shared_plane_group.push(edge.id);
            }
        }
        let shared_span: f64 = shared_plane_group
            .iter()
            .filter_map(|eid| body.edge(*eid).and_then(|e| body.curve(e.curve)))
            .filter_map(|c| match c {
                CurveDef::Circle { span, .. } => Some(span.abs()),
                _ => None,
            })
            .sum();
        if (shared_span - TAU).abs() <= 1e-6 {
            return shared_plane_group;
        }
    }
    if group.is_empty() { vec![seed] } else { group }
}

/// One circular rim (whole circle or split into arcs) between a plane and a coaxial cylinder.
fn rim(
    body: &Body,
    group: &[EntityId],
    shape: Shape,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let id = group[0];
    let size = shape.size();
    let index = body.index();
    let Some(edge) = body.edge(id) else {
        return Err(KernelError::Degenerate {
            what: "the blend names an edge this body does not have",
        });
    };
    let Some(CurveDef::Circle {
        centre,
        normal,
        radius: rim_radius,
        span,
        ..
    }) = body.curve(edge.curve).cloned()
    else {
        return Err(refuse("a rim is a circular edge, and this one is not"));
    };
    let total_span: f64 = group
        .iter()
        .filter_map(|eid| body.edge(*eid).and_then(|e| body.curve(e.curve)))
        .filter_map(|c| match c {
            CurveDef::Circle { span, .. } => Some(span.abs()),
            _ => None,
        })
        .sum();
    if (total_span - TAU).abs() > 1e-6 {
        return Err(refuse(
            "a rim is a whole circle; a partial arc meeting a plane is outside this closure",
        ));
    }
    let old_vertices: BTreeSet<u64> = group
        .iter()
        .filter_map(|eid| body.edge(*eid))
        .flat_map(|e| e.vertices.into_iter())
        .map(|v| v.value())
        .collect();
    let old_vertex = edge.vertices[0];
    let mut plane: Option<(&Face, Point3, Vector3)> = None;
    let mut walls: Vec<(&Face, Point3, Vector3, f64)> = Vec::new();
    let mut wall_seen: BTreeSet<u64> = BTreeSet::new();
    for &gid in group {
        let faces = index.faces_of_edge(gid);
        if faces.len() != 2 {
            return Err(refuse(format!(
                "a solid's edge Edge({}) is bounded by exactly two faces, and this one has {}",
                gid.value(),
                faces.len()
            )));
        }
        for &face in faces {
            let Some(found) = find_face(body, face) else {
                return Err(KernelError::Degenerate {
                    what: "the edge names a face this body does not have",
                });
            };
            match body.surface(found.surface) {
                Some(SurfaceDef::Plane { origin, normal }) => {
                    if let Some((prev_p, _, _)) = plane {
                        if prev_p.id != found.id {
                            return Err(refuse(
                                "a circular rim is blended against a single plane face",
                            ));
                        }
                    } else {
                        plane = Some((found, *origin, *normal));
                    }
                }
                Some(SurfaceDef::Cylinder {
                    origin,
                    axis,
                    radius: stated,
                }) => {
                    if wall_seen.insert(found.id.value()) {
                        walls.push((found, *origin, *axis, *stated));
                    }
                }
                _ => {
                    return Err(refuse(
                        "a circular rim is blended between a plane and a cylinder, and these \
                         faces are not",
                    ));
                }
            }
        }
    }
    let Some((plane_face, plane_origin, plane_normal)) = plane else {
        return Err(refuse(
            "a circular rim is blended between a plane and a cylinder, and these faces are not",
        ));
    };
    let Some(&(wall_face, wall_origin, wall_axis, wall_radius)) = walls.first() else {
        return Err(refuse(
            "a circular rim is blended between a plane and a cylinder, and these faces are not",
        ));
    };
    let Some(axis) = wall_axis.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the cylinder beside the rim states no axis",
        });
    };
    let Some(circle_normal) = normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the rim states no plane",
        });
    };
    let Some(plane_normal) = plane_normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the plane beside the rim states no normal",
        });
    };
    let ang_tol = tolerance.angular().max(1e-5);
    let len_tol = tolerance.linear().max(1e-5) * (1.0 + wall_radius);
    for &(wf, wo, wa, wr) in &walls {
        let Some(wa_u) = wa.normalized() else {
            return Err(KernelError::Degenerate {
                what: "the cylinder beside the rim states no axis",
            });
        };
        let off = wo - wall_origin;
        let off_perp = (off - axis * off.dot(axis)).length();
        if wf.sense != wall_face.sense
            || (wr - wall_radius).abs() > len_tol
            || wa_u.dot(axis).abs() < 1.0 - ang_tol
            || off_perp > len_tol
        {
            return Err(refuse(
                "split cylinder walls beside a circular rim must lie on one coaxial cylinder",
            ));
        }
    }
    if (axis.dot(circle_normal).abs() - 1.0).abs() > ang_tol
        || (wall_radius - rim_radius).abs() > len_tol
    {
        return Err(refuse(
            "a rim is blended where the circle is the cylinder's own wall meeting the plane",
        ));
    }
    if plane_normal.dot(axis).abs() < 1.0 - ang_tol {
        return Err(refuse(
            "the plane a rim is blended against is not square to the cylinder's axis",
        ));
    }
    let radial = centre - wall_origin;
    let along = radial.dot(axis);
    if (radial - axis * along).length() > len_tol {
        return Err(refuse(
            "the rim and the cylinder beside it are not about one axis",
        ));
    }
    // Snap the rim centre to the cylinder axis and the plane so post-boolean fitted circles
    // produce exact analytic trim circles on both support surfaces.
    let rim_radius = wall_radius;
    let circle_normal = axis;
    let centre = wall_origin + axis * along;
    let plane_outward = match plane_face.sense {
        Sense::Forward => plane_normal,
        Sense::Reversed => plane_normal * -1.0,
    };
    // Which side of the wall the material is on, and with it which way the ball stands.
    let wall_side = match wall_face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    // The wall runs away from the rim on one side of the plane, and that side is where its material
    // is. A rim whose wall leaves on the plane's own outward side is an inside corner and gains
    // material; one whose wall leaves on the material's side is a convex rim and loses it. Reading
    // it from the wall's extent, not from a loop's winding, is the same rule the straight edges use.
    let mut reach = 0.0f64;
    for &(wf, _, _, _) in &walls {
        for loop_ in &wf.loops {
            for coedge in &loop_.coedges {
                let Some(other) = body.edge(coedge.edge) else {
                    continue;
                };
                for vertex in other.vertices {
                    if let Some(found) = body.vertex(vertex) {
                        let offset = (found.point - centre).dot(axis);
                        if offset.abs() > reach.abs() {
                            reach = offset;
                        }
                    }
                }
            }
        }
    }
    if reach == 0.0 {
        return Err(refuse(
            "the wall beside the rim states no height to stand on",
        ));
    }
    let convex = (axis * reach.signum()).dot(plane_outward) < 0.0;
    let sign = if convex { -1.0 } else { 1.0 };
    let plane_side = plane_outward.dot(axis);
    // The ball (or chamfer): `size` from the plane and `size` from the wall, on the material's
    // side of a convex rim and in the notch of a concave one. `height` is measured along `axis`
    // from the rim's own circle, `ball_radius` from the axis.
    let height = sign * size * plane_side;
    let ball_radius = rim_radius + sign * size * wall_side;
    if !(ball_radius.is_finite() && ball_radius > tolerance.linear()) {
        return Err(refuse(
            "the radius is wider than the rim it would blend, so no rim is left to trim",
        ));
    }
    // The blend has to fit the faces it lands on, or it would cut past their own far boundaries:
    // the wall's other rim is `reach` away, and the plane's own boundary is only as wide as its
    // face. Both are stated here rather than discovered as a self-crossing face later.
    if size >= reach.abs() - tolerance.linear() {
        return Err(refuse(
            "the radius reaches the far end of the wall it would trim, so the rim has no room for \
             a blend",
        ));
    }
    let torus_centre = centre + axis * height;
    let (right, up) = CurveDef::basis(circle_normal);
    let old_point =
        body.vertex(old_vertex)
            .map(|found| found.point)
            .ok_or(KernelError::Degenerate {
                what: "the rim names a corner the body does not have",
            })?;
    let offset = old_point - centre;
    let seam = offset.dot(up).atan2(offset.dot(right));
    let place = |at: f64, reach: f64, height: f64| -> Point3 {
        centre + (right * at.cos() + up * at.sin()) * reach + axis * height
    };
    if let Some(plane_frame) = frame_of(body, plane_face.id) {
        let slack = tolerance.linear() * 32.0;
        for step in 0..16 {
            let at = TAU * step as f64 / 16.0;
            let probe = centre + (right * at.cos() + up * at.sin()) * ball_radius;
            if !inside_face(body, plane_face.id, plane_frame, probe, slack) {
                return Err(refuse(
                    "the rim's blend would run past the boundary of the plane it lands on, so the \
                     face it leaves is not the shape asked for",
                ));
            }
        }
    }
    let wall_vertex = place(seam, rim_radius, height);
    let plane_vertex = place(seam, ball_radius, 0.0);
    let group_set: BTreeSet<u64> = group.iter().map(|eid| eid.value()).collect();
    let split_panel_rim = walls.len() > 1 || group.len() > 1;
    if old_vertices.len() > 1 {
        let mut attached: BTreeSet<u64> = BTreeSet::new();
        for edge in &body.edges {
            if group_set.contains(&edge.id.value()) {
                continue;
            }
            let touches_old = edge
                .vertices
                .iter()
                .any(|v| old_vertices.contains(&v.value()));
            if !touches_old {
                continue;
            }
            if split_panel_rim {
                let edge_faces = index.faces_of_edge(edge.id);
                if edge_faces.is_empty()
                    || !edge_faces.iter().all(|f| wall_seen.contains(&f.value()))
                {
                    return Err(refuse(
                        "a split circular rim with surviving non-cylinder edges is outside this \
                         closure",
                    ));
                }
            } else {
                for v in edge.vertices {
                    if old_vertices.contains(&v.value()) {
                        attached.insert(v.value());
                    }
                }
            }
        }
        if !split_panel_rim
            && (attached.len() > 1 || attached.iter().any(|v| *v != old_vertex.value()))
        {
            return Err(refuse(
                "a split circular rim with surviving edges at multiple vertices is outside this \
                 closure",
            ));
        }
    }
    let full_span = if span >= 0.0 { TAU } else { -TAU };

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|vertex| !old_vertices.contains(&vertex.id.value()))
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|found| !group_set.contains(&found.id.value()))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };
    let (surface, blend_sense, domain) = match shape {
        Shape::Fillet(radius) => {
            // The tube's quarter, from the wall's tangency round to the plane's.
            let tube = |point: Point3| -> f64 {
                let offset = point - torus_centre;
                let axial = offset.dot(axis);
                let across = (offset - axis * axial).length();
                axial.atan2(across - ball_radius)
            };
            let from_wall = tube(place(0.0, rim_radius, height));
            let to_plane = tube(place(0.0, ball_radius, 0.0));
            let mut turn = to_plane - from_wall;
            while turn > std::f64::consts::PI {
                turn -= TAU;
            }
            while turn <= -std::f64::consts::PI {
                turn += TAU;
            }
            let domain = Domain::new(
                0.0,
                TAU,
                from_wall.min(from_wall + turn),
                from_wall.max(from_wall + turn),
            );
            let surface =
                sink.push_surface(SurfaceDef::torus(torus_centre, axis, ball_radius, radius));
            let sense = if convex {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            (surface, sense, domain)
        }
        Shape::Chamfer(_)
        | Shape::ChamferAsymmetric { .. }
        | Shape::ChamferDistanceAngle { .. } => {
            let cone_axis = axis * (-(height.signum()) * (ball_radius - rim_radius).signum());
            let apex = centre + cone_axis * (-ball_radius);
            let domain = Domain::new(
                0.0,
                TAU,
                rim_radius.min(ball_radius),
                rim_radius.max(ball_radius),
            );
            let surface = sink.push_surface(SurfaceDef::Cone {
                apex,
                axis: cone_axis,
                slope: 1.0,
            });
            (surface, wall_face.sense, domain)
        }
    };
    let mut occupants: Vec<Vec<Face>> = vec![Vec::new(); body.shells.len()];
    let mut blend_shell = 0usize;
    if !split_panel_rim {
        let wall_id = sink.vertex_at(wall_vertex);
        let plane_id = sink.vertex_at(plane_vertex);
        let wall_circle = sink.push_edge(
            CurveDef::Circle {
                centre: torus_centre,
                normal: circle_normal,
                radius: rim_radius,
                start: seam,
                span: full_span,
            },
            [wall_id, wall_id],
        );
        let plane_circle = sink.push_edge(
            CurveDef::Circle {
                centre,
                normal: circle_normal,
                radius: ball_radius,
                start: seam,
                span: full_span,
            },
            [plane_id, plane_id],
        );
        let mut wall_sense = Sense::Forward;
        let mut plane_sense = Sense::Forward;
        for (index, shell) in body.shells.iter().enumerate() {
            let occupants = &mut occupants[index];
            for face in &shell.faces {
                if face.id != wall_face.id && face.id != plane_face.id {
                    occupants.push(face.clone());
                    continue;
                }
                blend_shell = index;
                let (rim_edge, target) = if face.id == wall_face.id {
                    (wall_circle, wall_id)
                } else {
                    (plane_circle, plane_id)
                };
                let mut loops = Vec::new();
                for loop_ in &face.loops {
                    let mut coedges = Vec::new();
                    let mut inserted_rim = false;
                    for coedge in &loop_.coedges {
                        if group_set.contains(&coedge.edge.value()) {
                            if !inserted_rim {
                                inserted_rim = true;
                                // The replacement uses the cylinder frame. A source arc may
                                // run about the opposite axis or against its ordered vertices.
                                let arc =
                                    body.edge(coedge.edge).ok_or(KernelError::Degenerate {
                                        what: "missing rim arc",
                                    })?;
                                let Some(CurveDef::Circle { normal, span, .. }) =
                                    body.curve(arc.curve)
                                else {
                                    return Err(refuse("rim edge is not a circle"));
                                };
                                let turn =
                                    normal.dot(axis) * span * body.edge_curve_sense(arc).sign();
                                let effective_sense = if turn * full_span < 0.0 {
                                    coedge.sense.flipped()
                                } else {
                                    coedge.sense
                                };
                                if face.id == wall_face.id {
                                    wall_sense = effective_sense;
                                } else {
                                    plane_sense = effective_sense;
                                }
                                coedges.push(Coedge {
                                    edge: rim_edge,
                                    sense: effective_sense,
                                    pcurve: None,
                                });
                            }
                            continue;
                        }
                        let Some(other) = body.edge(coedge.edge) else {
                            continue;
                        };
                        if !other
                            .vertices
                            .iter()
                            .any(|v| old_vertices.contains(&v.value()))
                        {
                            coedges.push(coedge.clone());
                            continue;
                        }
                        let (from, to) = directed(other, coedge.sense);
                        let (edge, sense) = if old_vertices.contains(&to.value())
                            && old_vertices.contains(&from.value())
                        {
                            continue;
                        } else if old_vertices.contains(&to.value()) {
                            edge_between(&mut sink, from, target)?
                        } else {
                            edge_between(&mut sink, target, to)?
                        };
                        coedges.push(Coedge {
                            edge,
                            sense,
                            pcurve: None,
                        });
                    }
                    loops.push(Loop {
                        coedges,
                        split: loop_.split,
                        internal: loop_.internal,
                    });
                }
                let face_dom = if face.id == plane_face.id {
                    let frame = Frame::of(plane_origin, plane_normal);
                    frame.and_then(|frame| loop_domain(frame, &loops, &sink))
                } else {
                    face.domain.map(|stated| {
                        if ((along + height) - stated.v1).abs()
                            <= ((along + height) - stated.v0).abs()
                        {
                            Domain::new(stated.u0, stated.u1, stated.v0, along + height)
                        } else {
                            Domain::new(stated.u0, stated.u1, along + height, stated.v1)
                        }
                    })
                };
                occupants.push(Face {
                    id: face.id,
                    surface: face.surface,
                    sense: face.sense,
                    loops,
                    domain: face_dom,
                    tolerance: face.tolerance,
                });
            }
        }
        let band = |edge: EntityId, sense: Sense| Loop {
            coedges: vec![Coedge {
                edge,
                sense,
                pcurve: None,
            }],
            split: None,
            internal: false,
        };
        let blend = Face {
            id: sink.builder.id(),
            surface,
            sense: blend_sense,
            loops: vec![
                band(wall_circle, wall_sense.flipped()),
                band(plane_circle, plane_sense.flipped()),
            ],
            domain: Some(domain),
            tolerance,
        };
        if let Some(shell) = occupants.get_mut(blend_shell) {
            shell.push(blend);
        }
    } else {
        let mut v_map: BTreeMap<u64, (EntityId, EntityId, EntityId, Point3)> = BTreeMap::new();
        for &vid_u64 in &old_vertices {
            let old_pt = body.vertex(EntityId::new(vid_u64)).map(|v| v.point).ok_or(
                KernelError::Degenerate {
                    what: "split rim vertex missing",
                },
            )?;
            let off_v = old_pt - centre;
            let th = off_v.dot(up).atan2(off_v.dot(right));
            let w_pt = place(th, rim_radius, height);
            let p_pt = place(th, ball_radius, 0.0);
            let w_vid = sink.vertex_at(w_pt);
            let p_vid = sink.vertex_at(p_pt);
            let rad_dir = right * th.cos() + up * th.sin();
            let meridian_curve = match shape {
                Shape::Fillet(radius) => {
                    let m_c = torus_centre + rad_dir * ball_radius;
                    let mut m_n = circle_normal.cross(rad_dir).normalized().ok_or(
                        KernelError::Degenerate {
                            what: "degenerate torus meridian normal",
                        },
                    )?;
                    let (mut mr, mut mu) = CurveDef::basis(m_n);
                    let mut aw = (w_pt - m_c).dot(mu).atan2((w_pt - m_c).dot(mr));
                    let mut ap = (p_pt - m_c).dot(mu).atan2((p_pt - m_c).dot(mr));
                    let mut d_a = (ap - aw).rem_euclid(TAU);
                    if d_a > std::f64::consts::PI {
                        m_n = m_n * -1.0;
                        (mr, mu) = CurveDef::basis(m_n);
                        aw = (w_pt - m_c).dot(mu).atan2((w_pt - m_c).dot(mr));
                        ap = (p_pt - m_c).dot(mu).atan2((p_pt - m_c).dot(mr));
                        d_a = (ap - aw).rem_euclid(TAU);
                    }
                    CurveDef::Circle {
                        centre: m_c,
                        normal: m_n,
                        radius,
                        start: aw,
                        span: d_a,
                    }
                }
                Shape::Chamfer(_)
                | Shape::ChamferAsymmetric { .. }
                | Shape::ChamferDistanceAngle { .. } => CurveDef::line(w_pt, p_pt),
            };
            let m_edge = sink.push_edge(meridian_curve, [w_vid, p_vid]);
            v_map.insert(vid_u64, (w_vid, p_vid, m_edge, w_pt));
        }

        struct ArcReplace {
            wall_arc: EntityId,
            plane_arc: EntityId,
            w0: EntityId,
            w1: EntityId,
            m0: EntityId,
            m1: EntityId,
            mid_pt: Point3,
        }
        let mut arc_map: BTreeMap<u64, ArcReplace> = BTreeMap::new();
        for &eid in group {
            let e = body.edge(eid).ok_or(KernelError::Degenerate {
                what: "split rim edge missing",
            })?;
            let Some(CurveDef::Circle {
                normal: en,
                start: es,
                span: esp,
                ..
            }) = body.curve(e.curve).cloned()
            else {
                return Err(refuse("split rim edge is not a circle"));
            };
            let [ev0, ev1] = e.vertices;
            let &(w0, p0, m0, _) = v_map
                .get(&ev0.value())
                .ok_or(KernelError::Degenerate { what: "v0 missing" })?;
            let &(w1, p1, m1, _) = v_map
                .get(&ev1.value())
                .ok_or(KernelError::Degenerate { what: "v1 missing" })?;
            let wall_curve = CurveDef::Circle {
                centre: torus_centre,
                normal: en,
                radius: rim_radius,
                start: es,
                span: esp,
            };
            let mid_pt = wall_curve.point_at(0.5);
            let wall_arc = sink.push_edge(wall_curve, [w0, w1]);
            let plane_arc = sink.push_edge(
                CurveDef::Circle {
                    centre,
                    normal: en,
                    radius: ball_radius,
                    start: es,
                    span: esp,
                },
                [p0, p1],
            );
            arc_map.insert(
                eid.value(),
                ArcReplace {
                    wall_arc,
                    plane_arc,
                    w0,
                    w1,
                    m0,
                    m1,
                    mid_pt,
                },
            );
        }

        let mut wall_senses: BTreeMap<u64, Sense> = BTreeMap::new();
        let mut plane_senses: BTreeMap<u64, Sense> = BTreeMap::new();
        for (index, shell) in body.shells.iter().enumerate() {
            let occupants = &mut occupants[index];
            for face in &shell.faces {
                let is_wall = wall_seen.contains(&face.id.value());
                let is_plane = face.id == plane_face.id;
                if !is_wall && !is_plane {
                    occupants.push(face.clone());
                    continue;
                }
                blend_shell = index;
                let mut loops = Vec::new();
                for loop_ in &face.loops {
                    let mut coedges = Vec::new();
                    for coedge in &loop_.coedges {
                        if let Some(rep) = arc_map.get(&coedge.edge.value()) {
                            let new_edge = if is_wall {
                                wall_senses.insert(coedge.edge.value(), coedge.sense);
                                rep.wall_arc
                            } else {
                                plane_senses.insert(coedge.edge.value(), coedge.sense);
                                rep.plane_arc
                            };
                            coedges.push(Coedge {
                                edge: new_edge,
                                sense: coedge.sense,
                                pcurve: None,
                            });
                            continue;
                        }
                        let Some(other) = body.edge(coedge.edge) else {
                            continue;
                        };
                        if !other
                            .vertices
                            .iter()
                            .any(|v| old_vertices.contains(&v.value()))
                        {
                            coedges.push(coedge.clone());
                            continue;
                        }
                        let (from, to) = directed(other, coedge.sense);
                        let (edge, sense) = if old_vertices.contains(&to.value())
                            && old_vertices.contains(&from.value())
                        {
                            continue;
                        } else if old_vertices.contains(&to.value()) {
                            let target = v_map[&to.value()].0;
                            edge_between(&mut sink, from, target)?
                        } else {
                            let target = v_map[&from.value()].0;
                            edge_between(&mut sink, target, to)?
                        };
                        coedges.push(Coedge {
                            edge,
                            sense,
                            pcurve: None,
                        });
                    }
                    loops.push(Loop {
                        coedges,
                        split: loop_.split,
                        internal: loop_.internal,
                    });
                }
                let face_dom = if is_plane {
                    let frame = Frame::of(plane_origin, plane_normal);
                    frame.and_then(|frame| loop_domain(frame, &loops, &sink))
                } else {
                    face.domain.map(|stated| {
                        if ((along + height) - stated.v1).abs()
                            <= ((along + height) - stated.v0).abs()
                        {
                            Domain::new(stated.u0, stated.u1, stated.v0, along + height)
                        } else {
                            Domain::new(stated.u0, stated.u1, along + height, stated.v1)
                        }
                    })
                };
                occupants.push(Face {
                    id: face.id,
                    surface: face.surface,
                    sense: face.sense,
                    loops,
                    domain: face_dom,
                    tolerance: face.tolerance,
                });
            }
        }
        let mut blend_panels: Vec<Face> = Vec::with_capacity(group.len());
        let pt_ang = |p: Point3| -> f64 {
            let off = p - torus_centre;
            off.dot(up).atan2(off.dot(right))
        };
        for &eid in group {
            let rep = &arc_map[&eid.value()];
            let w_sense = wall_senses[&eid.value()].flipped();
            let p_sense = plane_senses[&eid.value()].flipped();
            let (ws_id, we_id, m_start, m_end) = if w_sense == Sense::Forward {
                (rep.w0, rep.w1, rep.m0, rep.m1)
            } else {
                (rep.w1, rep.w0, rep.m1, rep.m0)
            };
            let p_ws = sink.point_of(ws_id).unwrap_or(rep.mid_pt);
            let p_we = sink.point_of(we_id).unwrap_or(rep.mid_pt);
            let u0 = pt_ang(p_ws);
            let mut du_m = (pt_ang(rep.mid_pt) - u0).rem_euclid(TAU);
            if du_m > std::f64::consts::PI {
                du_m -= TAU;
            }
            let mut du_e = (pt_ang(p_we) - u0).rem_euclid(TAU);
            if du_m >= 0.0 && du_e < 0.0 {
                du_e += TAU;
            } else if du_m < 0.0 && du_e > 0.0 {
                du_e -= TAU;
            } else if du_e.abs() < 1e-6 {
                du_e = if du_m >= 0.0 { TAU } else { -TAU };
            }
            let u1 = u0 + du_e;
            let panel_dom = Domain::new(u0.min(u1), u0.max(u1), domain.v0, domain.v1);
            blend_panels.push(Face {
                id: sink.builder.id(),
                surface,
                sense: blend_sense,
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: rep.wall_arc,
                            sense: w_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: m_end,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: rep.plane_arc,
                            sense: p_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: m_start,
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: Some(panel_dom),
                tolerance,
            });
        }
        if let Some(shell) = occupants.get_mut(blend_shell) {
            shell.extend(blend_panels);
        }
    }
    // The seams the blend moved, and the rim it replaced, are gone: an edge the faces no longer
    // state must not stay in the body pointing at a corner that has left it.
    let mut gone: Vec<EntityId> = Vec::new();
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|face| face.loops.iter())
        .flat_map(|loop_| loop_.coedges.iter())
        .map(|coedge| coedge.edge.value())
        .collect();
    sink.edges.retain(|edge| {
        if live.contains(&edge.id.value()) {
            true
        } else {
            gone.push(edge.id);
            false
        }
    });
    let mut journal = sink.builder.take_journal().unwrap_or_default();
    for &eid in group {
        journal.deleted(eid);
    }
    for &vid in &old_vertices {
        journal.deleted(EntityId::new(vid));
    }
    for edge in gone {
        journal.deleted(edge);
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
