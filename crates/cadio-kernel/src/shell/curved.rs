use super::offset::{
    OffsetMap, fill_nurbs_trim_pcurves, offset_solid_mapped_with_open,
    offset_solid_mapped_with_open_step,
};
use super::rim::closed_rim;
use super::*;

// -------------------------------------------------------------------------------------------------
// Curved & mixed analytic / filleted / NURBS shelling
// -------------------------------------------------------------------------------------------------

pub(super) fn curved_shell_faces(
    body: &Body,
    open_set: &BTreeSet<EntityId>,
    wall: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let (inner, map) = match offset_solid_mapped_with_open(body, -wall, Some(open_set), tolerance) {
        Ok(result) => result,
        Err(open_err) => {
            if !opens_split_carrier(body, open_set) {
                if let Ok(trimmed) =
                    trim_offset::shell_with_local_trimming(body, open_set, wall, tolerance)
                {
                    return Ok(trimmed);
                }
                return Err(open_err);
            }
            // A carrier split into multiple faces (e.g. two sphere or torus patches) cannot keep
            // an open patch on the unoffset carrier while its kept neighbour offsets away:
            // their shared boundary no longer lies on the open carrier. Offset every face by
            // the wall so the kept and open patches still meet along one rim.
            match offset_solid_mapped_with_open(body, -wall, None, tolerance) {
                Ok(res) => res,
                Err(_) => {
                    if let Ok(trimmed) =
                        trim_offset::shell_with_local_trimming(body, open_set, wall, tolerance)
                    {
                        return Ok(trimmed);
                    }
                    return Err(open_err);
                }
            }
        }
    };
    let inner_open_set: BTreeSet<EntityId> = open_set
        .iter()
        .filter_map(|id| map.face_map.get(id).copied())
        .collect();

    let sewn = match assemble_curved_shell(body, &inner, &map, open_set, &inner_open_set, tolerance)
    {
        Ok(sewn) => {
            if crate::tessellate::tessellate(&sewn, tolerance)
                .is_ok_and(|tris| crate::tessellate::is_closed(&tris))
            {
                return Ok(sewn);
            }
            if let Ok(trimmed) =
                trim_offset::shell_with_local_trimming(body, open_set, wall, tolerance)
            {
                return Ok(trimmed);
            }
            return Ok(sewn);
        }
        Err(err) => err,
    };

    // Fallback: step every open face outward by `+wall` so the trimmed inner cavity opens
    // cleanly through curved as well as planar faces, then trim with a general boolean.
    if let Ok((trim_inner, _)) =
        offset_solid_mapped_with_open_step(body, -wall, Some(open_set), Some(wall), tolerance)
        && let Ok(res) =
            crate::fuse::general_fuse(body, &trim_inner, BooleanOperation::Removal, tolerance)
    {
        return Ok(res.body);
    }

    if let Ok(trimmed) = trim_offset::shell_with_local_trimming(body, open_set, wall, tolerance) {
        return Ok(trimmed);
    }

    Err(sewn)
}

/// Whether an open face borders a kept face on the same carrier surface. Only then does
/// leaving the open patch unoffset split one carrier between two offset distances.
fn opens_split_carrier(body: &Body, open_set: &BTreeSet<EntityId>) -> bool {
    let adj = Adjacency::build(body);
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if !open_set.contains(&face.id) {
            continue;
        }
        let carrier = body.surface(face.surface);
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                let Some(neighbors) = adj.edge_faces.get(&coedge.edge) else {
                    continue;
                };
                for neighbor_id in neighbors {
                    if open_set.contains(neighbor_id) {
                        continue;
                    }
                    let Some(neighbor) = find_face(body, *neighbor_id) else {
                        continue;
                    };
                    if neighbor.surface == face.surface
                        || (carrier.is_some() && body.surface(neighbor.surface) == carrier)
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn assemble_curved_shell(
    body: &Body,
    inner: &Body,
    map: &OffsetMap,
    open_set: &BTreeSet<EntityId>,
    inner_open_set: &BTreeSet<EntityId>,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let outer_faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    let inner_faces: Vec<&Face> = inner.shells.iter().flat_map(|s| &s.faces).collect();

    let mut b = SolidAssembler::new(tolerance);
    let mut out_v_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut in_v_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut out_e_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut in_e_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();

    // Pre-allocate all vertices and edges from outer and inner that belong to kept faces.
    let adj = Adjacency::build(body);
    let mut kept_outer_edges = BTreeSet::new();
    for face in &outer_faces {
        if open_set.contains(&face.id) {
            continue;
        }
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                kept_outer_edges.insert(coedge.edge);
            }
        }
    }

    let mut kept_inner_edges = BTreeSet::new();
    for in_face in &inner_faces {
        if inner_open_set.contains(&in_face.id) {
            continue;
        }
        for loop_ in &in_face.loops {
            for coedge in &loop_.coedges {
                kept_inner_edges.insert(coedge.edge);
            }
        }
    }

    for edge in &body.edges {
        if !kept_outer_edges.contains(&edge.id) {
            continue;
        }
        for vid in edge.vertices {
            if let std::collections::btree_map::Entry::Vacant(e) = out_v_map.entry(vid) {
                e.insert(b.add_vertex(req_vertex(body, vid)?));
            }
        }
        let orig_curve = req_curve(body, edge.curve)?.clone();
        let oe = b.add_edge(
            orig_curve,
            [out_v_map[&edge.vertices[0]], out_v_map[&edge.vertices[1]]],
        );
        out_e_map.insert(edge.id, oe);
    }

    for in_edge in &inner.edges {
        if !kept_inner_edges.contains(&in_edge.id) {
            continue;
        }
        for vid in in_edge.vertices {
            if let std::collections::btree_map::Entry::Vacant(e) = in_v_map.entry(vid) {
                e.insert(b.add_vertex(req_vertex(inner, vid)?));
            }
        }
        let in_curve = req_curve(inner, in_edge.curve)?.clone();
        let ie = b.add_edge(
            in_curve,
            [
                in_v_map[&in_edge.vertices[0]],
                in_v_map[&in_edge.vertices[1]],
            ],
        );
        in_e_map.insert(in_edge.id, ie);
    }

    // Add kept outer faces and flipped kept inner faces.
    for face in &outer_faces {
        if open_set.contains(&face.id) {
            continue;
        }
        let surf = req_surface(body, face.surface)?.clone();
        let loops = remap_loops(&face.loops, &out_e_map, false);
        b.add_face(surf, face.sense, loops, face.domain);
    }
    for in_face in &inner_faces {
        if inner_open_set.contains(&in_face.id) {
            continue;
        }
        let in_surf = req_surface(inner, in_face.surface)?.clone();
        let in_loops = remap_loops(&in_face.loops, &in_e_map, true);
        b.add_face(in_surf, flip_sense(in_face.sense), in_loops, in_face.domain);
    }

    // Bridge open faces:
    // If an open face is planar (single outer loop) OR its boundary lies in one plane (e.g. a
    // hemisphere opened at its equator), we can bridge its rim with a single planar annulus face!
    // A rim can cross several removed faces. A connector belongs to
    // the rim vertex shared by its two neighbours.
    let mut side_edges = BTreeMap::new();
    let mut bridged_edges = BTreeSet::new();
    for (idx, face) in outer_faces.iter().enumerate() {
        if !open_set.contains(&face.id) {
            continue;
        }
        // Collect boundary edges of this open face that border a kept face.
        let mut rim_coedges_outer = Vec::new();
        let mut rim_coedges_inner = Vec::new();
        let mut all_rim_in_one_plane = false;

        if face.loops.len() == 1 {
            let mut single_rim = true;
            for coedge in &face.loops[0].coedges {
                let adj_faces = adj
                    .edge_faces
                    .get(&coedge.edge)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                if adj_faces.iter().any(|fid| !open_set.contains(fid)) {
                    let Some(&in_eid) = map.edge_map.get(&coedge.edge) else {
                        single_rim = false;
                        break;
                    };
                    let Some(&out_eid) = out_e_map.get(&coedge.edge) else {
                        single_rim = false;
                        break;
                    };
                    let Some(&mapped_in_eid) = in_e_map.get(&in_eid) else {
                        single_rim = false;
                        break;
                    };
                    rim_coedges_outer.push(Coedge {
                        edge: out_eid,
                        sense: coedge.sense,
                        pcurve: None,
                    });
                    rim_coedges_inner.push(Coedge {
                        edge: mapped_in_eid,
                        sense: flip_sense(coedge.sense),
                        pcurve: None,
                    });
                } else {
                    single_rim = false;
                }
            }
            if single_rim && !rim_coedges_outer.is_empty() {
                let rim_plane = match body.surface(face.surface) {
                    Some(SurfaceDef::Plane { origin, normal }) => Some((*origin, *normal)),
                    Some(SurfaceDef::Sphere { .. }) if rim_coedges_outer.len() == 1 => {
                        match body
                            .edge(face.loops[0].coedges[0].edge)
                            .and_then(|e| body.curve(e.curve))
                        {
                            Some(CurveDef::Circle { centre, normal, .. }) => {
                                Some((*centre, *normal))
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if let Some((plane_origin, plane_normal)) = rim_plane
                    && let Some(unit_n) = plane_normal.normalized()
                {
                    let plane_tol = (tolerance.linear() * 10.0).max(1e-6);
                    all_rim_in_one_plane = face.loops[0].coedges.iter().all(|coedge| {
                        let Some(&in_eid) = map.edge_map.get(&coedge.edge) else {
                            return false;
                        };
                        let Some(in_edge) = inner.edge(in_eid) else {
                            return false;
                        };
                        let Some(in_curve) = inner.curve(in_edge.curve) else {
                            return false;
                        };
                        let pts_on_plane = [0.0, 0.25, 0.5, 0.75, 1.0].into_iter().all(|t| {
                            (in_curve.point_at(t) - plane_origin).dot(unit_n).abs() <= plane_tol
                        });
                        if !pts_on_plane {
                            return false;
                        }
                        if let CurveDef::Circle { normal, .. } = in_curve {
                            normal.dot(unit_n).abs() > 1.0 - 1e-6
                        } else {
                            true
                        }
                    });
                }
            }
        }

        if all_rim_in_one_plane {
            let plane_surf = match body.surface(face.surface) {
                Some(SurfaceDef::Plane { origin, normal }) => SurfaceDef::plane(*origin, *normal),
                _ => {
                    // Equator circle plane for hemisphere.
                    let e0 = req_edge(body, face.loops[0].coedges[0].edge)?;
                    let CurveDef::Circle { centre, normal, .. } = req_curve(body, e0.curve)? else {
                        return Err(KernelError::Degenerate {
                            what: "expected circle rim",
                        });
                    };
                    SurfaceDef::plane(*centre, *normal)
                }
            };
            // Reverse inner loop order so coedges form a valid closed chain with flipped sense.
            rim_coedges_inner.reverse();
            for c in &face.loops[0].coedges {
                bridged_edges.insert(c.edge);
            }
            let face_sense = match body.surface(face.surface) {
                Some(SurfaceDef::Plane { .. }) => face.sense,
                _ => {
                    // Orient hemisphere equator rim outward (toward the removed hemisphere).
                    let e0 = req_edge(body, face.loops[0].coedges[0].edge)?;
                    let CurveDef::Circle { span, .. } = req_curve(body, e0.curve)? else {
                        return Err(KernelError::Degenerate {
                            what: "expected circle rim",
                        });
                    };
                    let rem_sense = face.loops[0].coedges[0].sense;
                    if (rem_sense == Sense::Forward) == (*span >= 0.0) {
                        Sense::Forward
                    } else {
                        Sense::Reversed
                    }
                }
            };
            b.add_face(
                plane_surf,
                face_sense,
                vec![
                    Loop {
                        internal: false,
                        split: None,
                        coedges: rim_coedges_outer,
                    },
                    Loop {
                        internal: true,
                        split: None,
                        coedges: rim_coedges_inner,
                    },
                ],
                None,
            );
            let _ = idx;
            continue;
        }

        // General non-planar open face: bridge each boundary edge individually.
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                if bridged_edges.contains(&coedge.edge) {
                    continue;
                }
                let adj_faces = adj
                    .edge_faces
                    .get(&coedge.edge)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                if !adj_faces.iter().any(|fid| !open_set.contains(fid)) {
                    continue;
                }
                bridged_edges.insert(coedge.edge);

                let orig_edge = req_edge(body, coedge.edge)?;
                let Some(&in_eid) = map.edge_map.get(&coedge.edge) else {
                    continue;
                };
                let in_edge = req_edge(inner, in_eid)?;
                let out_e = *out_e_map.get(&coedge.edge).ok_or(KernelError::Degenerate {
                    what: "missing outer rim edge mapping",
                })?;
                let in_e = *in_e_map.get(&in_eid).ok_or(KernelError::Degenerate {
                    what: "missing inner rim edge mapping",
                })?;

                let [v0, v1] = orig_edge.vertices;
                let [iv0, iv1] = in_edge.vertices;
                let c0 = req_curve(body, orig_edge.curve)?;
                let c1 = req_curve(inner, in_edge.curve)?;

                if v0 == v1 {
                    let (wall_surf, loops) = closed_rim(
                        c0,
                        c1,
                        [(out_e, coedge.sense), (in_e, flip_sense(coedge.sense))],
                        tolerance,
                    )?;
                    let wall_sense = orient_rim_wall_to_open_face(&wall_surf, c0, c1, face, body)?;
                    b.add_face(wall_surf, wall_sense, loops, None);
                } else {
                    let p_o0 = req_vertex(body, v0)?;
                    let p_o1 = req_vertex(body, v1)?;
                    let p_i0 = req_vertex(inner, iv0)?;
                    let p_i1 = req_vertex(inner, iv1)?;
                    let ov0 = *out_v_map.get(&v0).ok_or(KernelError::Degenerate {
                        what: "missing outer rim vertex mapping",
                    })?;
                    let ov1 = *out_v_map.get(&v1).ok_or(KernelError::Degenerate {
                        what: "missing outer rim vertex mapping",
                    })?;
                    let iv0_new = *in_v_map.get(&iv0).ok_or(KernelError::Degenerate {
                        what: "missing inner rim vertex mapping",
                    })?;
                    let iv1_new = *in_v_map.get(&iv1).ok_or(KernelError::Degenerate {
                        what: "missing inner rim vertex mapping",
                    })?;
                    let se0 = *side_edges
                        .entry(v0)
                        .or_insert_with(|| b.add_edge(CurveDef::line(p_o0, p_i0), [ov0, iv0_new]));
                    let se1 = *side_edges
                        .entry(v1)
                        .or_insert_with(|| b.add_edge(CurveDef::line(p_o1, p_i1), [ov1, iv1_new]));

                    let co = |edge, sense| Coedge {
                        edge,
                        sense,
                        pcurve: None,
                    };
                    let coedges = if coedge.sense == Sense::Forward {
                        vec![
                            co(out_e, Sense::Forward),
                            co(se1, Sense::Forward),
                            co(in_e, Sense::Reversed),
                            co(se0, Sense::Reversed),
                        ]
                    } else {
                        vec![
                            co(out_e, Sense::Reversed),
                            co(se0, Sense::Forward),
                            co(in_e, Sense::Forward),
                            co(se1, Sense::Reversed),
                        ]
                    };

                    let (wall_surf, wall_dom) =
                        build_open_rim_surface(c0, c1, p_o0, p_o1, p_i0, p_i1, tolerance)?;
                    let wall_sense = orient_rim_wall_to_open_face(&wall_surf, c0, c1, face, body)?;
                    b.add_face(
                        wall_surf,
                        wall_sense,
                        vec![Loop {
                            internal: false,
                            split: None,
                            coedges,
                        }],
                        wall_dom,
                    );
                }
            }
        }
    }

    if body.face_count() > 3 && !inner_stays_inside_body(body, inner, inner_open_set, tolerance) {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "inner offset shell requires boolean trimming",
        ));
    }

    let mut out = b.finish(BodyKind::Solid);
    pcurve::fill_pcurves(&mut out);
    fill_nurbs_trim_pcurves(&mut out);
    map_validation(validate(&out))?;
    Ok(out)
}

// -------------------------------------------------------------------------------------------------
// Rim-wall surface builders (for thicken_sheet and open curved shelling)
// -------------------------------------------------------------------------------------------------

pub(super) fn build_open_rim_surface(
    c0: &CurveDef,
    c1: &CurveDef,
    p00: Point3,
    p01: Point3,
    p10: Point3,
    p11: Point3,
    tolerance: Tolerance,
) -> Result<(SurfaceDef, Option<Domain>), KernelError> {
    let plane_fits = |origin: Point3, unit_n: Vector3| -> bool {
        (0..=4).all(|step| {
            let t = step as f64 / 4.0;
            (c0.point_at(t) - origin).dot(unit_n).abs() <= tolerance.linear()
                && (c1.point_at(t) - origin).dot(unit_n).abs() <= tolerance.linear()
        })
    };
    // Check if both curves are lines and lie on a common plane within tolerance.
    if matches!(c0, CurveDef::Line { .. }) && matches!(c1, CurveDef::Line { .. }) {
        let u = p01 - p00;
        let v = p10 - p00;
        let n = u.cross(v);
        if let Some(unit_n) = n.normalized()
            && ((p11 - p00).dot(unit_n)).abs() <= tolerance.linear()
            && plane_fits(p00, unit_n)
        {
            return Ok((SurfaceDef::plane(p00, unit_n), None));
        }
    }
    // Check if both curves are circles in the same plane (planar arc band).
    if let (
        CurveDef::Circle {
            centre: cen0,
            normal: n0,
            ..
        },
        CurveDef::Circle {
            centre: cen1,
            normal: n1,
            ..
        },
    ) = (c0, c1)
    {
        let ax = n0.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        if (*cen1 - *cen0).dot(ax).abs() <= tolerance.linear()
            && n0.dot(*n1).abs() > 1.0 - 1e-12
            && plane_fits(*cen0, ax)
        {
            return Ok((SurfaceDef::plane(*cen0, ax), None));
        }
        // Check if coaxial cylinder (same radius, shifted along axis).
        if let (CurveDef::Circle { radius: r0, .. }, CurveDef::Circle { radius: r1, .. }) = (c0, c1)
            && (r0 - r1).abs() <= tolerance.linear()
            && n0.dot(*n1).abs() > 1.0 - 1e-12
        {
            let radial_shift = (*cen1 - *cen0) - ax * ((*cen1 - *cen0).dot(ax));
            let cyl_fits = radial_shift.length() <= tolerance.linear()
                && (0..=4).all(|step| {
                    let t = step as f64 / 4.0;
                    let on_cyl = |pt: Point3| {
                        let out = pt - *cen0;
                        ((out - ax * out.dot(ax)).length() - *r0).abs() <= tolerance.linear()
                    };
                    on_cyl(c0.point_at(t)) && on_cyl(c1.point_at(t))
                });
            if cyl_fits {
                return Ok((SurfaceDef::cylinder(*cen0, ax, *r0), None));
            }
        }
    }

    // If either curve is a NURBS curve and the other is Line/Nurbs, unify their degrees/knots
    // so the ruled patch matches both boundary curves to machine precision.
    let line_as_nurbs = |c: &CurveDef| -> Option<cadio_model::nurbs::NurbsCurve> {
        match c {
            CurveDef::Nurbs(nc) => Some(nc.clone()),
            CurveDef::Line { .. } => cadio_model::nurbs::NurbsCurve::new(
                1,
                vec![c.point_at(0.0), c.point_at(1.0)],
                vec![1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .ok(),
            _ => None,
        }
    };
    if (matches!(c0, CurveDef::Nurbs(_)) || matches!(c1, CurveDef::Nurbs(_)))
        && let (Some(nc0), Some(nc1)) = (line_as_nurbs(c0), line_as_nurbs(c1))
        && let Ok(surf) = build_ruled_nurbs_between_curves(&nc0, &nc1)
    {
        return Ok((
            SurfaceDef::nurbs(surf),
            Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
        ));
    }

    // General ruled NURBS surface between c0(u) and c1(u) over [0, 1] x [0, 1].
    let n_u = 9usize;
    let knots_u = clamped_uniform_knots(0.0, 1.0, 3, n_u);
    let grev_u = greville_abscissae(&knots_u, 3);
    let mat_u: Vec<Vec<f64>> = grev_u
        .iter()
        .map(|&u| bspline_basis_row(&knots_u, 3, n_u, u))
        .collect();

    let rhs0: Vec<[f64; 3]> = grev_u
        .iter()
        .map(|&u| {
            let p = c0.point_at(u);
            [p.x, p.y, p.z]
        })
        .collect();
    let rhs1: Vec<[f64; 3]> = grev_u
        .iter()
        .map(|&u| {
            let p = c1.point_at(u);
            [p.x, p.y, p.z]
        })
        .collect();
    let sol0 = solve_linear_system(&mat_u, &rhs0).ok_or(KernelError::Degenerate {
        what: "ruled rim curve fitting failed",
    })?;
    let sol1 = solve_linear_system(&mat_u, &rhs1).ok_or(KernelError::Degenerate {
        what: "ruled rim curve fitting failed",
    })?;

    let mut control = Vec::with_capacity(n_u);
    for i in 0..n_u {
        control.push(vec![
            Point3::new(sol0[i][0], sol0[i][1], sol0[i][2]),
            Point3::new(sol1[i][0], sol1[i][1], sol1[i][2]),
        ]);
    }
    let weights = vec![vec![1.0; 2]; n_u];
    let knots_v = vec![0.0, 0.0, 1.0, 1.0];
    let surf = NurbsSurface::new(3, 1, control, weights, knots_u, knots_v).map_err(|_| {
        KernelError::Degenerate {
            what: "ruled rim NURBS surface is invalid",
        }
    })?;
    Ok((
        SurfaceDef::nurbs(surf),
        Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
    ))
}

fn build_ruled_nurbs_between_curves(
    c0: &cadio_model::nurbs::NurbsCurve,
    c1: &cadio_model::nurbs::NurbsCurve,
) -> Result<NurbsSurface, KernelError> {
    let mut a = c0.clone();
    let mut b = c1.clone();
    let max_deg = a.degree.max(b.degree);
    if a.degree < max_deg {
        a = nurbs_ops::elevate_curve_degree(&a, max_deg - a.degree)?;
    }
    if b.degree < max_deg {
        b = nurbs_ops::elevate_curve_degree(&b, max_deg - b.degree)?;
    }
    // Insert any knot present in `b` into `a`, and vice versa, so both share the exact same knot vector.
    let knots_a = a.knots.clone();
    let knots_b = b.knots.clone();
    for &k in &knots_b {
        if a.knots.iter().filter(|&&x| (x - k).abs() <= 1e-12).count()
            < knots_b.iter().filter(|&&x| (x - k).abs() <= 1e-12).count()
        {
            a = nurbs_ops::insert_curve_knot(&a, k, 1)?;
        }
    }
    for &k in &knots_a {
        if b.knots.iter().filter(|&&x| (x - k).abs() <= 1e-12).count()
            < knots_a.iter().filter(|&&x| (x - k).abs() <= 1e-12).count()
        {
            b = nurbs_ops::insert_curve_knot(&b, k, 1)?;
        }
    }
    if a.control.len() != b.control.len() {
        return Err(KernelError::Degenerate {
            what: "ruled NURBS curves have mismatched control counts",
        });
    }
    let mut control = Vec::with_capacity(a.control.len());
    let mut weights = Vec::with_capacity(a.control.len());
    for i in 0..a.control.len() {
        control.push(vec![a.control[i], b.control[i]]);
        weights.push(vec![a.weights[i], b.weights[i]]);
    }
    NurbsSurface::new(
        max_deg,
        1,
        control,
        weights,
        a.knots,
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .map_err(|_| KernelError::Degenerate {
        what: "ruled NURBS surface is invalid",
    })
}

/// Orient a rim wall that bridges an open face to its offset boundary.
///
/// With the open face carrier unchanged, the rim wall lies on that carrier, so its outward
/// normal follows the removed face's outward normal rather than the winding of an adjacent
/// face's trim loop.
fn orient_rim_wall_to_open_face(
    wall_surf: &SurfaceDef,
    c0: &CurveDef,
    c1: &CurveDef,
    open_face: &Face,
    body: &Body,
) -> Result<Sense, KernelError> {
    let p0 = c0.point_at(0.5);
    let p1 = c1.point_at(0.5);
    let mid = Point3::new(
        0.5 * (p0.x + p1.x),
        0.5 * (p0.y + p1.y),
        0.5 * (p0.z + p1.z),
    );
    let surf_n = surface_normal_at(wall_surf, Sense::Forward, mid);
    let target_surf = req_surface(body, open_face.surface)?;
    let target_n = surface_normal_at(target_surf, open_face.sense, p0);
    Ok(if surf_n.dot(target_n) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    })
}

pub(super) fn orient_rim_wall_sense(
    wall_surf: &SurfaceDef,
    c0: &CurveDef,
    c1: &CurveDef,
    adj_face: &Face,
    adj_coedge_sense: Sense,
    body: &Body,
) -> Result<Sense, KernelError> {
    let p0 = c0.point_at(0.5);
    let p1 = c1.point_at(0.5);
    let mid = Point3::new(
        0.5 * (p0.x + p1.x),
        0.5 * (p0.y + p1.y),
        0.5 * (p0.z + p1.z),
    );
    let surf_n = surface_normal_at(wall_surf, Sense::Forward, mid);

    // Local outward direction on the sheet's boundary: `T × N`, where `T` is the oriented
    // coedge tangent along `adj_face`'s boundary and `N` is `adj_face`'s outward normal.
    let eps = 1e-5;
    let raw_t = (c0.point_at(0.5 + eps) - c0.point_at(0.5 - eps))
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    let tangent = if adj_coedge_sense == Sense::Forward {
        raw_t
    } else {
        raw_t * -1.0
    };
    let adj_surf = req_surface(body, adj_face.surface)?;
    let sheet_n = surface_normal_at(adj_surf, adj_face.sense, p0);
    let local_outward = tangent.cross(sheet_n);

    Ok(if surf_n.dot(local_outward) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    })
}
