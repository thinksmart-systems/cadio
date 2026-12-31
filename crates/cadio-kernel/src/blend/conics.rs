use super::*;

/// One circular rim (whole circle or split into arcs) between a plane and a sphere.
pub(super) fn sphere_plane_rim(
    body: &Body,
    group: &[EntityId],
    shape: Shape,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    use crate::surface_eval::SurfaceEval;

    let Shape::Fillet(radius) = shape else {
        return Err(refuse(
            "chamfer along a spherical rim is outside this closure",
        ));
    };
    let id = group[0];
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
        start,
        span,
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
            "a spherical rim is a whole circle; a partial arc meeting a plane is outside this \
             closure",
        ));
    }
    let old_vertices: BTreeSet<u64> = group
        .iter()
        .filter_map(|eid| body.edge(*eid))
        .flat_map(|e| e.vertices.into_iter())
        .map(|v| v.value())
        .collect();
    let old_vertex = edge.vertices[0];
    let faces = index.faces_of_edge(id);
    if faces.len() != 2 {
        return Err(refuse(format!(
            "a solid's edge Edge({}) is bounded by exactly two faces, and this one has {}",
            id.value(),
            faces.len()
        )));
    }
    let mut plane: Option<(&Face, Point3, Vector3)> = None;
    let mut sphere: Option<(&Face, Point3, f64)> = None;
    for &face in faces {
        let Some(found) = find_face(body, face) else {
            return Err(KernelError::Degenerate {
                what: "the edge names a face this body does not have",
            });
        };
        match body.surface(found.surface) {
            Some(SurfaceDef::Plane { origin, normal }) => plane = Some((found, *origin, *normal)),
            Some(SurfaceDef::Sphere {
                centre: sph_c,
                radius: sph_r,
            }) => sphere = Some((found, *sph_c, *sph_r)),
            _ => {
                return Err(refuse(
                    "a spherical rim is blended between a plane and a sphere, and these faces are \
                     not",
                ));
            }
        }
    }
    let (Some((plane_face, plane_origin, plane_normal)), Some((sph_face, sph_c, sph_r))) =
        (plane, sphere)
    else {
        return Err(refuse(
            "a spherical rim is blended between a plane and a sphere, and these faces are not",
        ));
    };
    let Some(plane_normal) = plane_normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the plane beside the rim states no normal",
        });
    };
    let Some(circle_normal) = normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the rim states no plane",
        });
    };
    let ang_tol = tolerance.angular().max(1e-5);
    let len_tol = tolerance.linear().max(1e-5) * (1.0 + sph_r);
    if (plane_normal.dot(circle_normal).abs() - 1.0).abs() > ang_tol {
        return Err(refuse(
            "the sphere–plane rim circle is not parallel to the plane",
        ));
    }
    let plane_outward = match plane_face.sense {
        Sense::Forward => plane_normal,
        Sense::Reversed => plane_normal * -1.0,
    };
    let sph_side = match sph_face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    let axis = plane_outward;
    let radial_offset = centre - sph_c;
    let along = radial_offset.dot(axis);
    if (radial_offset - axis * along).length() > len_tol {
        return Err(refuse(
            "the rim centre does not lie on the sphere normal line through the sphere centre",
        ));
    }
    if ((along * along + rim_radius * rim_radius).sqrt() - sph_r).abs() > len_tol {
        return Err(refuse(
            "the circular rim does not lie on the adjacent sphere surface",
        ));
    }
    let old_point =
        body.vertex(old_vertex)
            .map(|found| found.point)
            .ok_or(KernelError::Degenerate {
                what: "the rim names a corner the body does not have",
            })?;
    let sph_surf = body
        .surface(sph_face.surface)
        .ok_or(KernelError::Degenerate {
            what: "spherical face states no surface",
        })?;
    let sph_dom = sph_face
        .domain
        .or_else(|| parting::PartingContext::face_domain(body, sph_face))
        .unwrap_or(Domain::new(
            0.0,
            TAU,
            -std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2,
        ));
    let mut best_p_int: Option<(f64, Point3)> = None;
    if sph_face.loops.len() == 1
        && plane_face.loops.len() == 1
        && plane_face.loops[0]
            .coedges
            .iter()
            .all(|c| group.contains(&c.edge))
        && sph_side > 0.0
    {
        let pt = sph_c + plane_outward * (-sph_r);
        let h = (pt - centre).dot(plane_outward).abs();
        if h > tolerance.linear() * 64.0 {
            best_p_int = Some((h, pt));
        }
    }
    let pole_eps = (sph_r * 0.05)
        .max(tolerance.linear() * 64.0)
        .min(sph_r * 0.25);
    if best_p_int.is_none() {
        for dir_sign in [1.0_f64, -1.0_f64] {
            let dir = plane_outward * dir_sign;
            let (lat_r, lat_u) = CurveDef::basis(dir);
            let candidates = [
                dir,
                (dir * 0.7071067811865475
                    + (lat_r * 0.4_f64.cos() + lat_u * 0.4_f64.sin()) * 0.7071067811865475)
                    .normalized()
                    .unwrap_or(dir),
                (dir * 0.7071067811865475
                    + (lat_r * 2.5_f64.cos() + lat_u * 2.5_f64.sin()) * 0.7071067811865475)
                    .normalized()
                    .unwrap_or(dir),
                (dir * 0.7071067811865475
                    + (lat_r * 4.7_f64.cos() + lat_u * 4.7_f64.sin()) * 0.7071067811865475)
                    .normalized()
                    .unwrap_or(dir),
            ];
            for unit_pt in candidates {
                let pt = sph_c + unit_pt * sph_r;
                let n_out = unit_pt * sph_side;
                let in_side =
                    crate::classify::classify_point(body, pt + n_out * (-pole_eps), tolerance);
                let out_side =
                    crate::classify::classify_point(body, pt + n_out * pole_eps, tolerance);
                if matches!(in_side, Ok(crate::classify::PointLocation::Inside))
                    && matches!(out_side, Ok(crate::classify::PointLocation::Outside))
                {
                    let h = (pt - centre).dot(plane_outward).abs();
                    if best_p_int.is_none_or(|(bh, _)| h > bh) {
                        best_p_int = Some((h, pt));
                    }
                    break;
                }
            }
        }
    }
    if best_p_int.is_none_or(|(h, _)| h <= tolerance.linear() * 64.0)
        && sph_face.loops.len() == 1
        && let Some(d) = sph_face.domain
        && (d.v1 - d.v0).abs() > 1e-4
    {
        let pt = sph_surf
            .eval(0.5 * (d.u0 + d.u1), 0.5 * (d.v0 + d.v1))
            .point;
        let h = (pt - centre).dot(plane_outward).abs();
        if h > tolerance.linear() * 64.0 {
            best_p_int = Some((h, pt));
        }
    }
    if best_p_int.is_none_or(|(h, _)| h <= tolerance.linear() * 64.0) {
        for iu in 1..=5 {
            for iv in 1..=5 {
                let u = sph_dom.u0 + (sph_dom.u1 - sph_dom.u0) * (iu as f64 / 6.0);
                let v = sph_dom.v0 + (sph_dom.v1 - sph_dom.v0) * (iv as f64 / 6.0);
                let pt = sph_surf.eval(u, v).point;
                if point_inside_face_uv(
                    body,
                    sph_face,
                    sph_surf,
                    pt,
                    tolerance.linear() * 16.0,
                    tolerance,
                ) {
                    let h = (pt - centre).dot(plane_outward).abs();
                    if best_p_int.is_none_or(|(bh, _)| h > bh) {
                        best_p_int = Some((h, pt));
                    }
                }
            }
        }
    }
    if best_p_int.is_none_or(|(h, _)| h <= tolerance.linear() * 64.0)
        && let Some((pt, _)) = crate::classify::sample_interior_point(body, sph_face, tolerance)
    {
        let h = (pt - centre).dot(plane_outward).abs();
        if best_p_int.is_none_or(|(bh, _)| h > bh) {
            best_p_int = Some((h, pt));
        }
    }
    let p_int = best_p_int
        .map(|(_, pt)| pt)
        .or_else(|| {
            sph_face
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter_map(|c| body.edge(c.edge))
                .flat_map(|e| e.vertices)
                .filter_map(|vid| body.vertex(vid))
                .map(|v| v.point)
                .max_by(|a, b| {
                    (*a - centre)
                        .dot(plane_outward)
                        .abs()
                        .total_cmp(&(*b - centre).dot(plane_outward).abs())
                })
        })
        .ok_or_else(|| refuse("the spherical face beside the rim states no interior"))?;
    let h_int = (p_int - centre).dot(plane_outward);
    if h_int.abs() <= tolerance.linear() {
        return Err(refuse("the spherical face beside the rim has zero span"));
    }
    let n_sph_geom = (old_point - sph_c)
        .normalized()
        .ok_or(KernelError::Degenerate {
            what: "rim point coincides with sphere centre",
        })?;
    let t_pos = (plane_outward - n_sph_geom * plane_outward.dot(n_sph_geom))
        .normalized()
        .ok_or_else(|| refuse("the sphere is tangent to the plane along this rim"))?;
    let inward_sph = if h_int >= 0.0 { t_pos } else { t_pos * -1.0 };
    let convex = inward_sph.dot(plane_outward) < 0.0;
    let sign = if convex { -1.0 } else { 1.0 };

    let d_sph = sph_r + sign * radius * sph_side;
    if !(d_sph.is_finite() && d_sph > tolerance.linear()) {
        return Err(refuse(
            "the radius is wider than the spherical face it would blend, so no rim is left to trim",
        ));
    }
    let dz_ball = (plane_origin - sph_c).dot(plane_outward) + sign * radius;
    let r_major_sq = d_sph * d_sph - dz_ball * dz_ball;
    if !(r_major_sq.is_finite() && r_major_sq > tolerance.linear() * tolerance.linear()) {
        return Err(refuse(
            "the rolling ball cannot bridge the sphere and plane at this radius",
        ));
    }
    let r_major = r_major_sq.sqrt();
    let torus_centre = sph_c + axis * dz_ball;
    let plane_rim_c = torus_centre + axis * (-sign * radius);
    let sph_rim_c = sph_c + axis * (dz_ball * sph_r / d_sph);
    let r_sph_rim = r_major * (sph_r / d_sph);

    let (right, up) = CurveDef::basis(axis);
    let offset_v = old_point - centre;
    let seam = offset_v.dot(up).atan2(offset_v.dot(right));
    let radial_dir = right * seam.cos() + up * seam.sin();
    let sph_vertex = sph_rim_c + radial_dir * r_sph_rim;
    let plane_vertex = plane_rim_c + radial_dir * r_major;

    if let Some(plane_frame) = frame_of(body, plane_face.id) {
        let slack = tolerance.linear() * 32.0;
        for step in 0..16 {
            let at = TAU * step as f64 / 16.0;
            let probe = plane_rim_c + (right * at.cos() + up * at.sin()) * r_major;
            if !inside_face(body, plane_face.id, plane_frame, probe, slack) {
                return Err(refuse(
                    "the rim's blend would run past the boundary of the plane it lands on, so the \
                     face it leaves is not the shape asked for",
                ));
            }
        }
    }
    for step in 0..16 {
        let at = TAU * step as f64 / 16.0;
        let probe = sph_rim_c + (right * at.cos() + up * at.sin()) * r_sph_rim;
        let on_sph_cap = if sph_face.loops.len() == 1 {
            (probe - plane_origin).dot(p_int - plane_origin) > 0.0
                && (probe - sph_c).dot(axis).abs() < sph_r - tolerance.linear()
        } else {
            point_inside_face_uv(body, sph_face, sph_surf, probe, radius * 0.1, tolerance)
        };
        if !on_sph_cap {
            return Err(refuse(
                "the rim's blend would run past the boundary of the sphere it lands on, so no \
                 face is left to trim",
            ));
        }
    }

    let group_set: BTreeSet<u64> = group.iter().map(|eid| eid.value()).collect();
    if old_vertices.len() > 1 {
        let mut attached: BTreeSet<u64> = BTreeSet::new();
        for edge in &body.edges {
            if group_set.contains(&edge.id.value()) {
                continue;
            }
            for v in edge.vertices {
                if old_vertices.contains(&v.value()) {
                    attached.insert(v.value());
                }
            }
        }
        if attached.len() > 1 || attached.iter().any(|v| *v != old_vertex.value()) {
            return Err(refuse(
                "a split spherical rim with surviving edges at multiple vertices is outside this \
                 closure",
            ));
        }
    }
    let full_span = if span >= 0.0 { TAU } else { -TAU };
    let circ_normal = if circle_normal.dot(axis) >= 0.0 {
        axis
    } else {
        axis * -1.0
    };
    let (c_right, c_up) = CurveDef::basis(circ_normal);
    let c_start = radial_dir.dot(c_up).atan2(radial_dir.dot(c_right));
    let _ = start;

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
    let sph_id = sink.vertex_at(sph_vertex);
    let plane_id = sink.vertex_at(plane_vertex);
    let sph_circle = sink.push_edge(
        CurveDef::Circle {
            centre: sph_rim_c,
            normal: circ_normal,
            radius: r_sph_rim,
            start: c_start,
            span: full_span,
        },
        [sph_id, sph_id],
    );
    let plane_circle = sink.push_edge(
        CurveDef::Circle {
            centre: plane_rim_c,
            normal: circ_normal,
            radius: r_major,
            start: c_start,
            span: full_span,
        },
        [plane_id, plane_id],
    );

    let mut sph_sense = Sense::Forward;
    let mut plane_sense = Sense::Forward;
    let mut occupants: Vec<Vec<Face>> = vec![Vec::new(); body.shells.len()];
    let mut blend_shell = 0usize;
    for (index, shell) in body.shells.iter().enumerate() {
        let occupants = &mut occupants[index];
        for face in &shell.faces {
            if face.id != sph_face.id && face.id != plane_face.id {
                occupants.push(face.clone());
                continue;
            }
            blend_shell = index;
            let (rim_edge, target) = if face.id == sph_face.id {
                (sph_circle, sph_id)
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
                            let arc_span_sign =
                                match body.edge(coedge.edge).and_then(|e| body.curve(e.curve)) {
                                    Some(CurveDef::Circle { span: s, .. }) => s.signum(),
                                    _ => full_span.signum(),
                                };
                            let effective_sense = if arc_span_sign * full_span.signum() < 0.0 {
                                coedge.sense.flipped()
                            } else {
                                coedge.sense
                            };
                            if face.id == sph_face.id {
                                sph_sense = effective_sense;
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
            let domain = if face.id == plane_face.id {
                Frame::of(plane_origin, plane_normal)
                    .and_then(|frame| loop_domain(frame, &loops, &sink))
            } else {
                None
            };
            occupants.push(Face {
                id: face.id,
                surface: face.surface,
                sense: face.sense,
                loops,
                domain,
                tolerance: face.tolerance,
            });
        }
    }

    let tube = |point: Point3| -> f64 {
        let offset = point - torus_centre;
        let axial = offset.dot(axis);
        let across = (offset - axis * axial).length();
        axial.atan2(across - r_major)
    };
    let from_sph = tube(sph_vertex);
    let to_plane = tube(plane_vertex);
    let mut turn = to_plane - from_sph;
    while turn > std::f64::consts::PI {
        turn -= TAU;
    }
    while turn <= -std::f64::consts::PI {
        turn += TAU;
    }
    let v_lo = from_sph.min(from_sph + turn);
    let v_hi = from_sph.max(from_sph + turn);
    let domain = Domain::new(0.0, TAU, v_lo, v_hi);
    let torus_def = SurfaceDef::torus(torus_centre, axis, r_major, radius);
    let n_torus = torus_def
        .eval(0.0, 0.5 * (v_lo + v_hi))
        .normal
        .normalized()
        .unwrap_or(axis);
    let u0_dir = CurveDef::basis(axis).0;
    let ball_c0 = torus_centre + u0_dir * r_major;
    let q_sph_0 = sph_rim_c + u0_dir * r_sph_rim;
    let q_pln_0 = plane_rim_c + u0_dir * r_major;
    let expected_outward = ((q_sph_0 - ball_c0) + (q_pln_0 - ball_c0)) * (-sign);
    let blend_sense = if n_torus.dot(expected_outward) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };
    let surface = sink.push_surface(torus_def);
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
            band(sph_circle, sph_sense.flipped()),
            band(plane_circle, plane_sense.flipped()),
        ],
        domain: Some(domain),
        tolerance,
    };
    if let Some(shell) = occupants.get_mut(blend_shell) {
        shell.push(blend);
    }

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

/// Convert `P(theta) = centre + a * cos(theta) + b * sin(theta)` to a canonical `CurveDef::Ellipse`
/// whose `t = 0.0` lands at `theta = theta_seam`.
fn ellipse_from_trig(
    centre: Point3,
    a: Vector3,
    b: Vector3,
    theta_seam: f64,
    desired_tangent: Vector3,
) -> Option<CurveDef> {
    let two_phi = (2.0 * a.dot(b)).atan2(a.dot(a) - b.dot(b));
    let mut phi = 0.5 * two_phi;
    let mut v1 = a * phi.cos() + b * phi.sin();
    let mut v2 = a * (-phi.sin()) + b * phi.cos();
    if v1.length() < v2.length() {
        phi += std::f64::consts::FRAC_PI_2;
        v1 = a * phi.cos() + b * phi.sin();
        v2 = a * (-phi.sin()) + b * phi.cos();
    }
    let x_axis = v1.normalized()?;
    let major = v1.length();
    let minor = v2.length();
    let normal = v1.cross(v2).normalized()?;
    let y_axis = normal.cross(x_axis);
    let start = theta_seam - phi;
    let tangent0 =
        (x_axis * (-major * start.sin()) + y_axis * (minor * start.cos())).normalized()?;
    let span = if tangent0.dot(desired_tangent) >= 0.0 {
        TAU
    } else {
        -TAU
    };
    Some(CurveDef::Ellipse {
        centre,
        normal,
        x_axis,
        major,
        minor,
        start,
        span,
    })
}

/// One elliptical tilted-cap or flange rim between a plane and a cylinder.
pub(super) fn ellipse_rim(
    body: &Body,
    id: EntityId,
    shape: Shape,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let size = shape.size();
    let index = body.index();
    let Some(edge) = body.edge(id) else {
        return Err(KernelError::Degenerate {
            what: "the blend names an edge this body does not have",
        });
    };
    let Some(CurveDef::Ellipse {
        centre: rim_centre,
        normal: rim_normal,
        x_axis: rim_x,
        major: rim_major,
        minor: rim_minor,
        start: rim_start,
        span: rim_span,
    }) = body.curve(edge.curve).cloned()
    else {
        return Err(refuse("an elliptical rim expects an ellipse curve"));
    };
    if (rim_span.abs() - TAU).abs() > 1e-6 || edge.vertices[0] != edge.vertices[1] {
        return Err(refuse("a tilted rim blend requires a closed ellipse edge"));
    }
    let old_vertex = edge.vertices[0];
    let faces = index.faces_of_edge(id);
    if faces.len() != 2 {
        return Err(refuse(format!(
            "a solid's edge Edge({}) is bounded by exactly two faces, and this one has {}",
            id.value(),
            faces.len()
        )));
    }
    let mut plane: Option<(&Face, Point3, Vector3)> = None;
    let mut wall: Option<(&Face, Point3, Vector3, f64)> = None;
    for &face in faces {
        let Some(found) = find_face(body, face) else {
            return Err(KernelError::Degenerate {
                what: "the edge names a face this body does not have",
            });
        };
        match body.surface(found.surface) {
            Some(SurfaceDef::Plane { origin, normal }) => plane = Some((found, *origin, *normal)),
            Some(SurfaceDef::Cylinder {
                origin,
                axis,
                radius: stated,
            }) => wall = Some((found, *origin, *axis, *stated)),
            _ => {
                return Err(refuse(
                    "an elliptical rim is blended between a plane and a cylinder, and these faces \
                     are not",
                ));
            }
        }
    }
    let (
        Some((plane_face, plane_origin, plane_normal)),
        Some((wall_face, wall_origin, wall_axis, wall_radius)),
    ) = (plane, wall)
    else {
        return Err(refuse(
            "an elliptical rim is blended between a plane and a cylinder, and these faces are not",
        ));
    };
    let Some(axis) = wall_axis.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the cylinder beside the rim states no axis",
        });
    };
    let Some(plane_normal) = plane_normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the plane beside the rim states no normal",
        });
    };
    let cos_tilt = axis.dot(plane_normal);
    if cos_tilt.abs() < 1e-6 {
        return Err(refuse(
            "the plane beside the rim is parallel to the cylinder axis",
        ));
    }
    let plane_outward = match plane_face.sense {
        Sense::Forward => plane_normal,
        Sense::Reversed => plane_normal * -1.0,
    };
    let wall_side = match wall_face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    let mut reach = 0.0f64;
    for loop_ in &wall_face.loops {
        for coedge in &loop_.coedges {
            let Some(other) = body.edge(coedge.edge) else {
                continue;
            };
            for vertex in other.vertices {
                if let Some(found) = body.vertex(vertex) {
                    let offset = (found.point - rim_centre).dot(axis);
                    if offset.abs() > reach.abs() {
                        reach = offset;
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
    let ball_radius = wall_radius + sign * size * wall_side;
    if !(ball_radius.is_finite() && ball_radius > tolerance.linear()) {
        return Err(refuse(
            "the radius is wider than the rim it would blend, so no rim is left to trim",
        ));
    }
    if size >= reach.abs() - tolerance.linear() {
        return Err(refuse(
            "the radius reaches the far end of the wall it would trim, so the rim has no room for \
             a blend",
        ));
    }
    let (right, up) = CurveDef::basis(axis);
    let old_point =
        body.vertex(old_vertex)
            .map(|found| found.point)
            .ok_or(KernelError::Degenerate {
                what: "the rim names a corner the body does not have",
            })?;
    let radial_seam = old_point - wall_origin;
    let theta_seam = radial_seam.dot(up).atan2(radial_seam.dot(right));
    let denom = axis.dot(plane_outward);
    let base_dot = (plane_origin - wall_origin).dot(plane_outward);
    let w0 = wall_origin + axis * ((base_dot + sign * size) / denom);
    let a_w = right * wall_radius - axis * (ball_radius * right.dot(plane_outward) / denom);
    let b_w = up * wall_radius - axis * (ball_radius * up.dot(plane_outward) / denom);

    let c0 = w0;
    let a_c = right * ball_radius - axis * (ball_radius * right.dot(plane_outward) / denom);
    let b_c = up * ball_radius - axis * (ball_radius * up.dot(plane_outward) / denom);

    let q0 = c0 + plane_outward * (-(sign * size));
    let a_q = a_c;
    let b_q = b_c;

    let eval_trig = |c: Point3, a: Vector3, b: Vector3, th: f64| c + a * th.cos() + b * th.sin();
    if let Some(plane_frame) = frame_of(body, plane_face.id) {
        let slack = tolerance.linear() * 32.0;
        for step in 0..16 {
            let th = TAU * step as f64 / 16.0;
            let probe = eval_trig(q0, a_q, b_q, th);
            if !inside_face(body, plane_face.id, plane_frame, probe, slack) {
                return Err(refuse(
                    "the rim's blend would run past the boundary of the plane it lands on, so the \
                     face it leaves is not the shape asked for",
                ));
            }
        }
    }

    let rim_y = rim_normal.cross(rim_x);
    let desired_tangent = (rim_x * (-rim_major * rim_start.sin())
        + rim_y * (rim_minor * rim_start.cos()))
        * rim_span.signum();
    let wall_curve = ellipse_from_trig(w0, a_w, b_w, theta_seam, desired_tangent)
        .ok_or_else(|| refuse("could not parameterize the cylinder trim ellipse"))?;
    let plane_curve = ellipse_from_trig(q0, a_q, b_q, theta_seam, desired_tangent)
        .ok_or_else(|| refuse("could not parameterize the plane trim ellipse"))?;
    let wall_vertex = eval_trig(w0, a_w, b_w, theta_seam);
    let plane_vertex = eval_trig(q0, a_q, b_q, theta_seam);

    // Exact 4-quarter degree-2 rational NURBS in `u` so both `W(theta)` and `Q(theta)` match
    // `CurveDef::Ellipse` to machine precision, and degree-2 (fillet) / degree-1 (chamfer) in `v`.
    let w_quarter = std::f64::consts::FRAC_1_SQRT_2;
    let d_eval_trig =
        |a: Vector3, b: Vector3, th: f64| -> Vector3 { a * (-th.sin()) + b * th.cos() };
    let mid_arc_point = |w_pt: Point3, q_pt: Point3, c_pt: Point3, radius: f64| -> (Point3, f64) {
        let u0 = (w_pt - c_pt).normalized().unwrap_or(right);
        let u1 = (q_pt - c_pt).normalized().unwrap_or(plane_outward);
        let cos_half = ((1.0 + u0.dot(u1)) * 0.5).max(1e-6).sqrt();
        let mid_dir = (u0 + u1).normalized().unwrap_or(u0);
        (c_pt + mid_dir * (radius / cos_half), cos_half)
    };
    let mut control: Vec<Vec<Point3>> = Vec::with_capacity(9);
    let mut weights: Vec<Vec<f64>> = Vec::with_capacity(9);
    for q in 0..4 {
        let th0 = theta_seam + std::f64::consts::FRAC_PI_2 * (q as f64);
        let th_mid = th0 + std::f64::consts::FRAC_PI_4;
        let th1 = th0 + std::f64::consts::FRAC_PI_2;
        let w_0 = eval_trig(w0, a_w, b_w, th0);
        let w_1 = w_0 + d_eval_trig(a_w, b_w, th0);
        let q_0 = eval_trig(q0, a_q, b_q, th0);
        let q_1 = q_0 + d_eval_trig(a_q, b_q, th0);
        match shape {
            Shape::Fillet(radius) => {
                let c_0 = eval_trig(c0, a_c, b_c, th0);
                let (m_0, mw_0) = mid_arc_point(w_0, q_0, c_0, radius);
                let w_2 = eval_trig(w0, a_w, b_w, th1);
                let q_2 = eval_trig(q0, a_q, b_q, th1);
                let c_2 = eval_trig(c0, a_c, b_c, th1);
                let (m_2, mw_2) = mid_arc_point(w_2, q_2, c_2, radius);
                let w_m = eval_trig(w0, a_w, b_w, th_mid);
                let q_m = eval_trig(q0, a_q, b_q, th_mid);
                let c_m = eval_trig(c0, a_c, b_c, th_mid);
                let (m_half, mw_half) = mid_arc_point(w_m, q_m, c_m, radius);
                let mw_1 = (mw_half * w_quarter).max(1e-6);
                let denom_m = 2.0 * mw_1;
                let m_1_vec = (Vector3::from(m_half) * (mw_0 + 2.0 * mw_1 + mw_2)
                    + Vector3::from(m_0) * (-mw_0)
                    + Vector3::from(m_2) * (-mw_2))
                    * (1.0 / denom_m);
                let m_1 = Point3::new(m_1_vec.x, m_1_vec.y, m_1_vec.z);
                control.push(vec![w_0, m_0, q_0]);
                weights.push(vec![1.0, mw_0, 1.0]);
                control.push(vec![w_1, m_1, q_1]);
                weights.push(vec![w_quarter, mw_1, w_quarter]);
            }
            Shape::Chamfer(_)
            | Shape::ChamferAsymmetric { .. }
            | Shape::ChamferDistanceAngle { .. } => {
                control.push(vec![w_0, q_0]);
                weights.push(vec![1.0, 1.0]);
                control.push(vec![w_1, q_1]);
                weights.push(vec![w_quarter, w_quarter]);
            }
        }
    }
    // Closing point at `theta_seam + TAU`.
    let w_end = eval_trig(w0, a_w, b_w, theta_seam);
    let q_end = eval_trig(q0, a_q, b_q, theta_seam);
    match shape {
        Shape::Fillet(radius) => {
            let c_end = eval_trig(c0, a_c, b_c, theta_seam);
            let (m_end, mw_end) = mid_arc_point(w_end, q_end, c_end, radius);
            control.push(vec![w_end, m_end, q_end]);
            weights.push(vec![1.0, mw_end, 1.0]);
        }
        Shape::Chamfer(_)
        | Shape::ChamferAsymmetric { .. }
        | Shape::ChamferDistanceAngle { .. } => {
            control.push(vec![w_end, q_end]);
            weights.push(vec![1.0, 1.0]);
        }
    }
    let knots_u = vec![
        0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
    ];
    let (degree_v, knots_v) = match shape {
        Shape::Fillet(_) => (2usize, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]),
        Shape::Chamfer(_)
        | Shape::ChamferAsymmetric { .. }
        | Shape::ChamferDistanceAngle { .. } => (1usize, vec![0.0, 0.0, 1.0, 1.0]),
    };
    let nurbs = NurbsSurface {
        degree_u: 2,
        degree_v,
        control,
        weights,
        knots_u,
        knots_v,
    };
    let th_mid = theta_seam + std::f64::consts::PI;
    let w_mid = eval_trig(w0, a_w, b_w, th_mid);
    let q_mid = eval_trig(q0, a_q, b_q, th_mid);
    let c_mid = eval_trig(c0, a_c, b_c, th_mid);
    let expected_outward = ((w_mid - c_mid) + (q_mid - c_mid)) * (if convex { 1.0 } else { -1.0 });
    let blend_sense = match crate::nurbs::normal(&nurbs, 0.5, 0.5) {
        Some(n) if n.dot(expected_outward) < 0.0 => Sense::Reversed,
        _ => Sense::Forward,
    };

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|vertex| vertex.id != old_vertex)
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|found| found.id != id)
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };
    let wall_id = sink.vertex_at(wall_vertex);
    let plane_id = sink.vertex_at(plane_vertex);
    let wall_edge = sink.push_edge(wall_curve, [wall_id, wall_id]);
    let plane_edge = sink.push_edge(plane_curve, [plane_id, plane_id]);

    let mut wall_sense = Sense::Forward;
    let mut plane_sense = Sense::Forward;
    let mut occupants: Vec<Vec<Face>> = vec![Vec::new(); body.shells.len()];
    let mut blend_shell = 0usize;
    for (index, shell) in body.shells.iter().enumerate() {
        let occupants = &mut occupants[index];
        for face in &shell.faces {
            if face.id != wall_face.id && face.id != plane_face.id {
                occupants.push(face.clone());
                continue;
            }
            blend_shell = index;
            let (rim_edge, target) = if face.id == wall_face.id {
                (wall_edge, wall_id)
            } else {
                (plane_edge, plane_id)
            };
            let mut loops = Vec::new();
            for loop_ in &face.loops {
                let mut coedges = Vec::new();
                for coedge in &loop_.coedges {
                    if coedge.edge == id {
                        if face.id == wall_face.id {
                            wall_sense = coedge.sense;
                        } else {
                            plane_sense = coedge.sense;
                        }
                        coedges.push(Coedge {
                            edge: rim_edge,
                            sense: coedge.sense,
                            pcurve: None,
                        });
                        continue;
                    }
                    let Some(other) = body.edge(coedge.edge) else {
                        continue;
                    };
                    if !other.vertices.contains(&old_vertex) {
                        coedges.push(coedge.clone());
                        continue;
                    }
                    let (from, to) = directed(other, coedge.sense);
                    let (edge, sense) = if to == old_vertex {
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
            let domain = if face.id == plane_face.id {
                Frame::of(plane_origin, plane_normal)
                    .and_then(|frame| loop_domain(frame, &loops, &sink))
            } else {
                let z0 = (w0 - wall_origin).dot(axis);
                let amp = a_w.dot(axis).hypot(b_w.dot(axis));
                let (w_min, w_max) = (z0 - amp, z0 + amp);
                face.domain.map(|stated| {
                    if reach > 0.0 {
                        Domain::new(stated.u0, stated.u1, w_min, stated.v1.max(w_max))
                    } else {
                        Domain::new(stated.u0, stated.u1, stated.v0.min(w_min), w_max)
                    }
                })
            };
            occupants.push(Face {
                id: face.id,
                surface: face.surface,
                sense: face.sense,
                loops,
                domain,
                tolerance: face.tolerance,
            });
        }
    }
    let surface = sink.push_surface(SurfaceDef::Nurbs(Box::new(nurbs)));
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
            band(wall_edge, wall_sense.flipped()),
            band(plane_edge, plane_sense.flipped()),
        ],
        domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance,
    };
    if let Some(shell) = occupants.get_mut(blend_shell) {
        shell.push(blend);
    }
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
    journal.deleted(id);
    journal.deleted(old_vertex);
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
