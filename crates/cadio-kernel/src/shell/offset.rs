use super::offset_surface::{extend_offset_surface_for_trim, offset_surface_def};
use super::planar::{convex_body, intersect_three, is_convex_planar, planar_half_spaces};
use super::*;

/// Offset a valid solid outward (`distance > 0`) or inward (`distance < 0`).
pub fn offset_solid(body: &Body, distance: f64, tolerance: Tolerance) -> Result<Body, KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "offset_solid requires a solid body",
        ));
    }
    if body.shells.is_empty() || body.face_count() == 0 {
        return Err(KernelError::Degenerate {
            what: "solid body has no faces",
        });
    }
    if !distance.is_finite() {
        return Err(KernelError::Degenerate {
            what: "offset distance must be finite",
        });
    }
    check_tolerance(tolerance)?;

    if distance.abs() <= 0.0 {
        let mut out = body.clone();
        out.sweep = None;
        map_validation(validate(&out))?;
        return Ok(out);
    }

    if is_pure_planar(body) && is_convex_planar(body, tolerance) {
        let half_spaces = planar_half_spaces(body)?;
        let shifted: Vec<(Point3, Vector3)> = half_spaces
            .into_iter()
            .map(|(origin, outward)| (origin + outward * distance, outward))
            .collect();
        let refuse = |reason: String| {
            KernelError::unsupported(Capability::Boolean(BooleanOperation::Removal), reason)
        };
        let mut out = convex_body(&shifted, tolerance, &refuse)?;
        out.sweep = None;
        map_validation(validate(&out))?;
        ensure_positive_offset_volume(&out)?;
        return Ok(out);
    }

    let out = match offset_solid_mapped(body, distance, tolerance) {
        Ok((out, _)) => out,
        Err(err) => {
            if distance > 0.0 && is_pure_planar(body) {
                trim_offset::outward_offset_with_local_trimming(body, distance, tolerance)?
            } else {
                return Err(err);
            }
        }
    };
    ensure_positive_offset_volume(&out)?;
    Ok(out)
}

fn ensure_positive_offset_volume(body: &Body) -> Result<(), KernelError> {
    let volume = crate::mass::try_volume(body)?;
    if !volume.is_finite() || volume <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "offset solid inverted or has non-positive volume",
        });
    }
    Ok(())
}

// -------------------------------------------------------------------------------------------------
// Mapped solid offsetting
// -------------------------------------------------------------------------------------------------

pub(super) struct OffsetIncidence<'a> {
    pub(super) faces: Vec<&'a Face>,
    vertex_faces: BTreeMap<EntityId, Vec<usize>>,
    edge_faces: BTreeMap<EntityId, Vec<usize>>,
}

impl<'a> OffsetIncidence<'a> {
    pub(super) fn build(body: &'a Body, released: &BTreeSet<(EntityId, EntityId)>) -> Self {
        let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
        let mut vertex_faces: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
        let mut edge_faces: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
        for (idx, face) in faces.iter().enumerate() {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if released.contains(&(face.id, coedge.edge)) {
                        continue;
                    }
                    let e_list = edge_faces.entry(coedge.edge).or_default();
                    if e_list.last() != Some(&idx) && !e_list.contains(&idx) {
                        e_list.push(idx);
                    }
                    if let Some(edge) = body.edge(coedge.edge) {
                        for vid in edge.vertices {
                            let v_list = vertex_faces.entry(vid).or_default();
                            if v_list.last() != Some(&idx) && !v_list.contains(&idx) {
                                v_list.push(idx);
                            }
                        }
                    }
                }
            }
        }
        Self {
            faces,
            vertex_faces,
            edge_faces,
        }
    }

    pub(super) fn for_vertex(&self, id: EntityId) -> &[usize] {
        self.vertex_faces.get(&id).map_or(&[], Vec::as_slice)
    }

    pub(super) fn for_edge(&self, id: EntityId) -> &[usize] {
        self.edge_faces.get(&id).map_or(&[], Vec::as_slice)
    }
}

pub(super) struct OffsetMap {
    pub(super) edge_map: BTreeMap<EntityId, EntityId>,
    pub(super) face_map: BTreeMap<EntityId, EntityId>,
}

pub(super) fn offset_solid_mapped(
    body: &Body,
    distance: f64,
    tolerance: Tolerance,
) -> Result<(Body, OffsetMap), KernelError> {
    offset_solid_mapped_with_open(body, distance, None, tolerance)
}

pub(super) fn offset_solid_mapped_with_open(
    body: &Body,
    distance: f64,
    open_set: Option<&BTreeSet<EntityId>>,
    tolerance: Tolerance,
) -> Result<(Body, OffsetMap), KernelError> {
    offset_solid_mapped_with_open_step(body, distance, open_set, None, tolerance)
}

pub(super) fn offset_solid_mapped_with_open_step(
    body: &Body,
    distance: f64,
    open_set: Option<&BTreeSet<EntityId>>,
    open_plane_step: Option<f64>,
    tolerance: Tolerance,
) -> Result<(Body, OffsetMap), KernelError> {
    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    let mut face_offsets: Vec<(EntityId, SurfaceDef, Sense, Option<Domain>)> =
        Vec::with_capacity(faces.len());
    for face in &faces {
        let surface = body
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing face surface",
            })?;
        // A planar spline can end at a pole. Its offset is still a plane,
        // even when the new trim crosses the old patch's radial boundaries.
        let plane = match surface {
            SurfaceDef::Nurbs(ns) => crate::nurbs::support_plane(ns, tolerance.linear())
                .map(|(p, n)| SurfaceDef::plane(p, n)),
            _ => None,
        };
        let support = plane.as_ref().unwrap_or(surface);
        let step = if open_set.is_some_and(|s| s.contains(&face.id)) {
            open_plane_step.unwrap_or(0.0)
        } else {
            distance
        };
        let (off_surf, domain) = offset_surface_def(body, face, support, step, tolerance)?;
        let off_dom = if plane.is_some() { None } else { domain };
        face_offsets.push((face.id, off_surf, face.sense, off_dom));
    }

    let released = match (open_set, open_plane_step) {
        (Some(open), None) => rim::tangent_contacts(body, open, tolerance)?,
        _ => BTreeSet::new(),
    };
    let incidence = OffsetIncidence::build(body, &released);
    let mut new_vertex_pts: BTreeMap<EntityId, Point3> = BTreeMap::new();
    let mut vertex_err: Option<KernelError> = None;
    for vertex in &body.vertices {
        match compute_offset_vertex(
            body,
            vertex,
            &incidence.faces,
            incidence.for_vertex(vertex.id),
            &face_offsets,
            distance,
            tolerance,
        ) {
            Ok(pt) => {
                new_vertex_pts.insert(vertex.id, pt);
            }
            Err(err) => {
                vertex_err = Some(err);
                break;
            }
        }
    }

    // If a vertex projection failed because a bounded NURBS/Offset surface stopped slightly
    // short of an open cap or concave crease, extend NURBS carrier boundaries tangentially and
    // retry vertex solving.
    if let Some(err) = vertex_err {
        let has_nurbs = face_offsets.iter().any(|(_, s, _, _)| {
            matches!(s, SurfaceDef::Nurbs(_))
                || matches!(s, SurfaceDef::Offset { base, .. } if matches!(base.as_ref(), SurfaceDef::Nurbs(_)))
        });
        if !has_nurbs {
            return Err(err);
        }
        let mut extended_offsets = Vec::with_capacity(face_offsets.len());
        for (fid, surf, sense, dom) in &face_offsets {
            let ext_surf = extend_offset_surface_for_trim(surf);
            extended_offsets.push((*fid, ext_surf, *sense, *dom));
        }
        new_vertex_pts.clear();
        for vertex in &body.vertices {
            let pt = compute_offset_vertex(
                body,
                vertex,
                &incidence.faces,
                incidence.for_vertex(vertex.id),
                &extended_offsets,
                distance,
                tolerance,
            )?;
            new_vertex_pts.insert(vertex.id, pt);
        }
        // Only retain tangent extension on faces whose solved vertices actually fall outside
        // the unextended carrier surface's domain or miss it beyond residual tolerance.
        let residual_limit = (tolerance.linear() * 10.0).max(1e-5);
        for (idx, (fid, orig_surf, _, _)) in face_offsets.iter_mut().enumerate() {
            let Some(face) = find_face(body, *fid) else {
                continue;
            };
            let orig_domain = match orig_surf {
                SurfaceDef::Nurbs(p) => Some(p.domain()),
                SurfaceDef::Offset { base, .. } => match base.as_ref() {
                    SurfaceDef::Nurbs(p) => Some(p.domain()),
                    _ => None,
                },
                _ => None,
            };
            let mut face_verts_on_orig = true;
            for l in &face.loops {
                for c in &l.coedges {
                    let Some(e) = body.edge(c.edge) else {
                        continue;
                    };
                    for vid in e.vertices {
                        if let Some(&pt) = new_vertex_pts.get(&vid) {
                            let ok = if let Some(([u0, u1], [v0, v1])) = orig_domain {
                                extended_offsets[idx]
                                    .1
                                    .closest_point(pt, None, tolerance.linear())
                                    .is_some_and(|p| {
                                        p.distance <= residual_limit
                                            && p.u >= u0 - 1e-7
                                            && p.u <= u1 + 1e-7
                                            && p.v >= v0 - 1e-7
                                            && p.v <= v1 + 1e-7
                                    })
                            } else {
                                orig_surf
                                    .closest_point(pt, None, tolerance.linear())
                                    .is_some_and(|p| p.distance <= residual_limit)
                            };
                            if !ok {
                                face_verts_on_orig = false;
                                break;
                            }
                        }
                    }
                    if !face_verts_on_orig {
                        break;
                    }
                }
                if !face_verts_on_orig {
                    break;
                }
            }
            if !face_verts_on_orig {
                *orig_surf = extended_offsets[idx].1.clone();
            }
        }
    }

    // Check if any face loop collapsed/inverted or any open edge shrank/inverted, requiring
    // face-disappearance & neighbor re-intersection evolution.
    let mut working_body = body.clone();
    working_body.sweep = None;
    let mut all_face_ids = BTreeSet::new();
    for (face, (fid, off_surf, _, off_dom)) in working_body
        .shells
        .iter_mut()
        .flat_map(|s| &mut s.faces)
        .zip(&face_offsets)
    {
        all_face_ids.insert(*fid);
        let sref = SurfaceRef(working_body.surfaces.len());
        working_body.surfaces.push(off_surf.clone());
        face.surface = sref;
        face.domain = *off_dom;
    }
    let tol_lin = tolerance.linear().max(body.tolerance.linear());
    let collapsed =
        crate::direct::detect_collapsed_faces(body, &working_body, &new_vertex_pts, tol_lin);

    if !collapsed.is_empty() {
        let evolved = crate::direct::evolve_topology_after_surface_edits(
            body,
            working_body,
            &all_face_ids,
            None,
            Some(&new_vertex_pts),
            tolerance,
        )?;
        map_validation(validate(&evolved))?;
        let edge_map = evolved.edges.iter().map(|e| (e.id, e.id)).collect();
        let face_map = evolved
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .map(|f| (f.id, f.id))
            .collect();
        return Ok((evolved, OffsetMap { edge_map, face_map }));
    }

    let mut new_curves: BTreeMap<EntityId, CurveDef> = BTreeMap::new();
    for edge in &body.edges {
        let curve = compute_offset_edge_curve(
            body,
            edge,
            &incidence.faces,
            incidence.for_edge(edge.id),
            &face_offsets,
            &new_vertex_pts,
            distance,
            tolerance,
        )?;
        new_curves.insert(edge.id, curve);
    }

    let mut b = SolidAssembler::new(tolerance);
    let mut vertex_map = BTreeMap::new();
    for vertex in &body.vertices {
        let id = b.add_vertex(new_vertex_pts[&vertex.id]);
        vertex_map.insert(vertex.id, id);
    }

    let mut edge_map = BTreeMap::new();
    for edge in &body.edges {
        let id = b.add_edge(
            new_curves[&edge.id].clone(),
            [vertex_map[&edge.vertices[0]], vertex_map[&edge.vertices[1]]],
        );
        edge_map.insert(edge.id, id);
    }

    let mut face_idx = 0usize;
    for shell_item in &body.shells {
        for face in &shell_item.faces {
            let loops = offset_loops(&face.loops, &edge_map, false);
            b.add_face(
                face_offsets[face_idx].1.clone(),
                face_offsets[face_idx].2,
                loops,
                face_offsets[face_idx].3,
            );
            face_idx += 1;
        }
        b.flush_shell();
    }

    let mut out = b.finish(BodyKind::Solid);
    let face_map: BTreeMap<EntityId, EntityId> = faces
        .iter()
        .zip(out.shells.iter().flat_map(|s| &s.faces))
        .map(|(old_f, new_f)| (old_f.id, new_f.id))
        .collect();
    if !released.is_empty()
        && let Some(openings) = open_set
    {
        // Only the retained sheet is real. A tangent rim has left the cap plane.
        let caps: BTreeSet<_> = openings
            .iter()
            .filter_map(|id| face_map.get(id).copied())
            .collect();
        for shell in &mut out.shells {
            shell.faces.retain(|f| !caps.contains(&f.id));
        }
        out.kind = BodyKind::Sheet;
    }
    pcurve::fill_pcurves(&mut out);
    fill_nurbs_trim_pcurves(&mut out);
    map_validation(validate(&out))?;
    Ok((out, OffsetMap { edge_map, face_map }))
}

pub(super) fn fill_nurbs_trim_pcurves(body: &mut Body) {
    let mut updates = Vec::new();
    for (s_idx, shell) in body.shells.iter().enumerate() {
        for (f_idx, face) in shell.faces.iter().enumerate() {
            let Some(surf @ SurfaceDef::Nurbs(_)) = body.surface(face.surface) else {
                continue;
            };
            for (l_idx, wire) in face.loops.iter().enumerate() {
                for (c_idx, coedge) in wire.coedges.iter().enumerate() {
                    if coedge.pcurve.is_none()
                        && let Some(edge) = body.edge(coedge.edge)
                        && let Some(curve) = body.curve(edge.curve)
                        && let Some(trim) =
                            crate::nurbs::fit::on_surface(surf, curve, edge.tolerance.linear())
                    {
                        updates.push((s_idx, f_idx, l_idx, c_idx, trim));
                    }
                }
            }
        }
    }
    for (s, f, l, c, trim) in updates {
        body.shells[s].faces[f].loops[l].coedges[c].pcurve = Some(trim);
    }
}

// -------------------------------------------------------------------------------------------------
// Vertex & Edge Offset Recomputation
// -------------------------------------------------------------------------------------------------

pub(super) fn compute_offset_vertex(
    body: &Body,
    vertex: &Vertex,
    faces: &[&Face],
    incident_indices: &[usize],
    face_offsets: &[(EntityId, SurfaceDef, Sense, Option<Domain>)],
    distance: f64,
    tolerance: Tolerance,
) -> Result<Point3, KernelError> {
    let mut incident: Vec<(usize, &Face, &SurfaceDef, &SurfaceDef)> =
        Vec::with_capacity(incident_indices.len());
    for &idx in incident_indices {
        let face = faces[idx];
        let old_s = req_surface(body, face.surface)?;
        let new_s = &face_offsets[idx].1;
        incident.push((idx, face, old_s, new_s));
    }
    if incident.is_empty() {
        return Ok(vertex.point);
    }

    // Fast path 1: all Sphere with same centre.
    if let SurfaceDef::Sphere { centre, radius: _ } = incident[0].3
        && incident
            .iter()
            .all(|(_, _, _, s)| matches!(s, SurfaceDef::Sphere { centre: c, .. } if c.distance(*centre) <= 1e-9))
    {
        let new_r = match incident[0].3 {
            SurfaceDef::Sphere { radius, .. } => *radius,
            _ => unreachable!(),
        };
        let dir = (vertex.point - *centre)
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        return Ok(*centre + dir * new_r);
    }

    // Fast path 2: all Torus with same centre & axis.
    if let SurfaceDef::Torus {
        centre,
        axis,
        major_radius,
        minor_radius: new_minor,
    } = incident[0].3
        && incident.iter().all(|(_, _, _, s)| {
            matches!(s, SurfaceDef::Torus { centre: c, axis: a, .. } if c.distance(*centre) <= 1e-9 && a.dot(*axis).abs() > 1.0 - 1e-9)
        })
    {
        let ax = axis
            .normalized()
            .ok_or(KernelError::Degenerate { what: "zero torus axis" })?;
        let off = vertex.point - *centre;
        let radial_vec = off - ax * off.dot(ax);
        let r_hat = radial_vec
            .normalized()
            .unwrap_or_else(|| CurveDef::basis(ax).0);
        let major_pt = *centre + r_hat * *major_radius;
        let tube_dir = (vertex.point - major_pt).normalized().unwrap_or(r_hat);
        return Ok(major_pt + tube_dir * *new_minor);
    }

    // Fast path 3: Sharp Cone apex vertex.
    for (_, _, old_s, new_s) in &incident {
        if let (SurfaceDef::Cone { apex: old_a, .. }, SurfaceDef::Cone { apex: new_a, .. }) =
            (old_s, new_s)
            && vertex.point.distance(*old_a) <= tolerance.linear().max(1e-9)
        {
            return Ok(*new_a);
        }
    }

    // Fast path 4: All Plane (3+ planes).
    if incident
        .iter()
        .all(|(_, _, _, s)| matches!(s, SurfaceDef::Plane { .. }))
    {
        let planes: Vec<(Point3, Vector3)> = incident
            .iter()
            .filter_map(|(_, _, _, s)| match s {
                SurfaceDef::Plane { origin, normal } => Some((*origin, *normal)),
                _ => None,
            })
            .collect();
        for i in 0..planes.len() {
            for j in (i + 1)..planes.len() {
                for k in (j + 1)..planes.len() {
                    if let Some(pt) = intersect_three(planes[i], planes[j], planes[k]) {
                        let ok = planes.iter().all(|(o, n)| {
                            ((pt - *o).dot(*n)).abs() <= tolerance.linear().max(1e-6)
                        });
                        if ok {
                            return Ok(pt);
                        }
                    }
                }
            }
        }
    }

    // Fast path 5: Closed-rim vertex on Cylinder/Cone + Plane (2 incident faces).
    if incident.len() == 2 {
        let pair = (incident[0].3, incident[1].3);
        let (plane_info, cyl_cone) = match pair {
            (SurfaceDef::Plane { origin, normal }, other) => {
                (Some((*origin, *normal)), Some(other))
            }
            (other, SurfaceDef::Plane { origin, normal }) => {
                (Some((*origin, *normal)), Some(other))
            }
            _ => (None, None),
        };
        if let (Some((p_orig, p_norm)), Some(surf)) = (plane_info, cyl_cone) {
            match surf {
                SurfaceDef::Cylinder {
                    origin: c_orig,
                    axis,
                    radius,
                } => {
                    let ax = axis.normalized().ok_or(KernelError::Degenerate {
                        what: "zero cylinder axis",
                    })?;
                    if ax.dot(p_norm).abs() > 1.0 - 1e-6 {
                        let proj = vertex.point - *c_orig;
                        let rad = (proj - ax * proj.dot(ax))
                            .normalized()
                            .unwrap_or_else(|| CurveDef::basis(ax).0);
                        let h = (p_orig - *c_orig).dot(ax);
                        return Ok(*c_orig + ax * h + rad * *radius);
                    }
                }
                SurfaceDef::Cone { apex, axis, slope } => {
                    let ax = axis.normalized().ok_or(KernelError::Degenerate {
                        what: "zero cone axis",
                    })?;
                    if ax.dot(p_norm).abs() > 1.0 - 1e-6 {
                        let proj = vertex.point - *apex;
                        let rad = (proj - ax * proj.dot(ax))
                            .normalized()
                            .unwrap_or_else(|| CurveDef::basis(ax).0);
                        let h = (p_orig - *apex).dot(ax);
                        let r = *slope * h;
                        return Ok(*apex + ax * h + rad * r);
                    }
                }
                _ => {}
            }
        }
    }

    // General regularized Gauss-Newton projection onto all incident offset surfaces.
    // Build a least-squares linear displacement seed from `(n_i, signed_i)` so coplanar/tangent
    // incident faces do not double-count the shift.
    let mut seed_h = [[0.0_f64; 3]; 3];
    let mut seed_g = [0.0_f64; 3];
    for (_, face, old_s, new_s) in &incident {
        let n = surface_normal_at(old_s, face.sense, vertex.point);
        let signed = new_s
            .closest_point(vertex.point, None, tolerance.linear())
            .map_or(distance, |proj| (proj.point - vertex.point).dot(n));
        let nv = [n.x, n.y, n.z];
        for r in 0..3 {
            seed_g[r] += signed * nv[r];
            for c in 0..3 {
                seed_h[r][c] += nv[r] * nv[c];
            }
        }
    }
    for (r, row) in seed_h.iter_mut().enumerate() {
        row[r] += 1e-8;
    }
    let seed_mat: Vec<Vec<f64>> = seed_h.iter().map(|r| r.to_vec()).collect();
    let seed_rhs: Vec<[f64; 1]> = seed_g.iter().map(|&v| [v]).collect();
    let seed = if let Some(sol) = solve_linear_system(&seed_mat, &seed_rhs) {
        vertex.point + Vector3::new(sol[0][0], sol[1][0], sol[2][0])
    } else {
        vertex.point
    };
    let mut x = seed;

    for _ in 0..32 {
        let mut h_mat = [[0.0_f64; 3]; 3];
        let mut g_vec = [0.0_f64; 3];
        let mut max_err = 0.0_f64;

        for (_, _, _, new_s) in &incident {
            let Some(proj) = new_s.closest_point(x, None, tolerance.linear()) else {
                continue;
            };
            let diff = x - proj.point;
            let err = diff.length();
            max_err = max_err.max(err);
            let n = surface_normal_at(new_s, Sense::Forward, proj.point);
            let d = diff.dot(n);
            let nv = [n.x, n.y, n.z];
            for r in 0..3 {
                g_vec[r] += d * nv[r];
                for c in 0..3 {
                    h_mat[r][c] += nv[r] * nv[c];
                }
            }
        }
        if max_err <= 1e-12 {
            break;
        }
        // Small Tikhonov regularization towards `seed` handles tangent surfaces cleanly.
        let reg = 1e-12;
        let dx = [x.x - seed.x, x.y - seed.y, x.z - seed.z];
        for r in 0..3 {
            h_mat[r][r] += reg;
            g_vec[r] += reg * dx[r];
        }
        let mat_vec: Vec<Vec<f64>> = h_mat.iter().map(|r| r.to_vec()).collect();
        let rhs_vec: Vec<[f64; 1]> = g_vec.iter().map(|&v| [-v]).collect();
        if let Some(step) = solve_linear_system(&mat_vec, &rhs_vec) {
            let delta = Vector3::new(step[0][0], step[1][0], step[2][0]);
            x = x + delta;
            if delta.length() <= 1e-12 {
                break;
            }
        } else {
            break;
        }
    }

    // Snap softly onto any incident analytic planes so coplanar vertices stay within strict plane tolerance.
    let residual_limit = (tolerance.linear() * 10.0).max(1e-5);
    let mut snapped = x;
    for _ in 0..2 {
        for (_, _, _, new_s) in &incident {
            if let SurfaceDef::Plane { origin, normal } = new_s
                && let Some(unit_n) = normal.normalized()
            {
                snapped = snapped + unit_n * (-((snapped - *origin).dot(unit_n)));
            }
        }
    }
    if snapped.distance(x) <= residual_limit
        && incident.iter().all(|(_, _, _, new_s)| {
            new_s
                .closest_point(snapped, None, tolerance.linear())
                .is_some_and(|p| p.distance <= residual_limit)
        })
    {
        x = snapped;
    }

    // Verify final point lies on every incident offset surface within tolerance.
    for (_, _, _, new_s) in &incident {
        let Some(proj) = new_s.closest_point(x, None, tolerance.linear()) else {
            return Err(KernelError::Degenerate {
                what: "offset vertex projection failed",
            });
        };
        if proj.distance > residual_limit {
            return Err(KernelError::Degenerate {
                what: "offset surfaces do not meet at vertex within tolerance",
            });
        }
    }

    Ok(x)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compute_offset_edge_curve(
    body: &Body,
    edge: &Edge,
    faces: &[&Face],
    incident_indices: &[usize],
    face_offsets: &[(EntityId, SurfaceDef, Sense, Option<Domain>)],
    new_vertex_pts: &BTreeMap<EntityId, Point3>,
    distance: f64,
    tolerance: Tolerance,
) -> Result<CurveDef, KernelError> {
    let old_curve = body.curve(edge.curve).ok_or(KernelError::InvalidTopology {
        check: "missing edge curve",
    })?;
    let p0 = new_vertex_pts[&edge.vertices[0]];
    let p1 = new_vertex_pts[&edge.vertices[1]];

    match old_curve {
        CurveDef::Line { .. } => {
            if p0.distance(p1) <= tolerance.linear() {
                return Err(KernelError::Degenerate {
                    what: "edge collapsed during offset",
                });
            }
            Ok(CurveDef::line(p0, p1))
        }
        CurveDef::Circle {
            centre,
            normal,
            radius: _,
            start: _,
            span,
        } => {
            if edge.vertices[0] == edge.vertices[1] {
                // Closed circle: project old centre onto plane through p0 with `normal`, then
                // verify the circle actually lies on all adjacent offset surfaces (e.g. a plane
                // shifted parallel to a torus meridian intersects the offset torus in a non-circular
                // curve, which must fall back to exact intersection fitting).
                let adj_surfs =
                    edge_adjacent_offset_surfaces(body, faces, incident_indices, face_offsets);
                let n = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                let new_c = *centre + n * ((p0 - *centre).dot(n));
                let new_r = p0.distance(new_c);
                if new_r > tolerance.linear() {
                    let new_start = CurveDef::angle_of(new_c, n, p0);
                    let circ = CurveDef::arc(new_c, n, new_r, new_start, *span);
                    let fits_surfs = [0.25, 0.5, 0.75].into_iter().all(|t| {
                        let q = circ.point_at(t);
                        adj_surfs.iter().all(|(_, _, new_s)| {
                            new_s
                                .closest_point(q, None, tolerance.linear())
                                .is_some_and(|p| p.distance <= tolerance.linear())
                        })
                    });
                    if fits_surfs {
                        return Ok(circ);
                    }
                }
                if !adj_surfs.is_empty() {
                    return fit_offset_nurbs_curve(
                        old_curve, &adj_surfs, p0, p1, distance, tolerance,
                    );
                }
                return Err(KernelError::Degenerate {
                    what: "circle edge collapsed during offset",
                });
            }
            // Open arc: offset midpoint onto adjacent offset surfaces and fit circle through 3 pts.
            let old_mid = old_curve.point_at(0.5);
            let adj_surfs =
                edge_adjacent_offset_surfaces(body, faces, incident_indices, face_offsets);
            let mid_pt = project_point_onto_surfaces(old_mid, &adj_surfs, distance, tolerance)?;
            if let Some(circ) = circle_through_three_points(p0, mid_pt, p1, *normal, *span) {
                let q1 = circ.point_at(0.25);
                let q3 = circ.point_at(0.75);
                let fits_surfs = adj_surfs.iter().all(|(_, _, new_s)| {
                    new_s
                        .closest_point(q1, None, tolerance.linear())
                        .is_some_and(|p| p.distance <= tolerance.linear())
                        && new_s
                            .closest_point(q3, None, tolerance.linear())
                            .is_some_and(|p| p.distance <= tolerance.linear())
                });
                if fits_surfs {
                    return Ok(circ);
                }
            }
            // Fallback to NURBS curve if degenerate or non-circular.
            fit_offset_nurbs_curve(old_curve, &adj_surfs, p0, p1, distance, tolerance)
        }
        _ => {
            let adj_surfs =
                edge_adjacent_offset_surfaces(body, faces, incident_indices, face_offsets);
            fit_offset_nurbs_curve(old_curve, &adj_surfs, p0, p1, distance, tolerance)
        }
    }
}

fn edge_adjacent_offset_surfaces<'a>(
    body: &'a Body,
    faces: &[&Face],
    incident_indices: &[usize],
    face_offsets: &'a [(EntityId, SurfaceDef, Sense, Option<Domain>)],
) -> Vec<(Sense, &'a SurfaceDef, &'a SurfaceDef)> {
    let mut out = Vec::with_capacity(incident_indices.len());
    for &idx in incident_indices {
        let face = faces[idx];
        if let Some(surf) = body.surface(face.surface) {
            out.push((face.sense, surf, &face_offsets[idx].1));
        }
    }
    out
}

fn project_point_onto_surfaces(
    old_pt: Point3,
    surfs: &[(Sense, &SurfaceDef, &SurfaceDef)],
    distance: f64,
    tolerance: Tolerance,
) -> Result<Point3, KernelError> {
    let mut avg_n = Vector3::ZERO;
    for (sense, old_s, _) in surfs {
        avg_n = avg_n + surface_normal_at(old_s, *sense, old_pt);
    }
    let dir = avg_n.normalized().unwrap_or(Vector3::ZERO);
    let seed = old_pt + dir * distance;
    project_point_onto_surfaces_with_seed(seed, surfs, tolerance)
}

fn project_point_onto_surfaces_with_seed(
    seed: Point3,
    surfs: &[(Sense, &SurfaceDef, &SurfaceDef)],
    tolerance: Tolerance,
) -> Result<Point3, KernelError> {
    if surfs.len() == 1 {
        let proj = surfs[0]
            .2
            .closest_point(seed, None, tolerance.linear())
            .ok_or(KernelError::Degenerate {
                what: "offset curve point projection failed",
            })?;
        return Ok(proj.point);
    }
    let mut x = seed;
    for _ in 0..32 {
        let mut h_mat = [[0.0_f64; 3]; 3];
        let mut g_vec = [0.0_f64; 3];
        let mut max_err = 0.0_f64;
        for (_, _, new_s) in surfs {
            let Some(proj) = new_s.closest_point(x, None, tolerance.linear()) else {
                continue;
            };
            let diff = x - proj.point;
            max_err = max_err.max(diff.length());
            let n = surface_normal_at(new_s, Sense::Forward, proj.point);
            let d = diff.dot(n);
            let nv = [n.x, n.y, n.z];
            for r in 0..3 {
                g_vec[r] += d * nv[r];
                for c in 0..3 {
                    h_mat[r][c] += nv[r] * nv[c];
                }
            }
        }
        if max_err <= 1e-12 {
            break;
        }
        let reg = 1e-12;
        let dx = [x.x - seed.x, x.y - seed.y, x.z - seed.z];
        for r in 0..3 {
            h_mat[r][r] += reg;
            g_vec[r] += reg * dx[r];
        }
        let mat_vec: Vec<Vec<f64>> = h_mat.iter().map(|r| r.to_vec()).collect();
        let rhs_vec: Vec<[f64; 1]> = g_vec.iter().map(|&v| [-v]).collect();
        if let Some(step) = solve_linear_system(&mat_vec, &rhs_vec) {
            let mut delta = Vector3::new(step[0][0], step[1][0], step[2][0]);
            // Guard against large linear steps jumping branches near tangent intersections.
            let step_len = delta.length();
            if step_len > 1.0 {
                delta = delta * (1.0 / step_len);
            }
            x = x + delta;
            if delta.length() <= 1e-12 {
                break;
            }
        } else {
            break;
        }
    }
    let residual_limit = (tolerance.linear() * 10.0).max(1e-5);
    for (_, _, new_s) in surfs {
        let Some(proj) = new_s.closest_point(x, None, tolerance.linear()) else {
            return Err(KernelError::Degenerate {
                what: "offset curve point projection failed",
            });
        };
        if proj.distance > residual_limit {
            return Err(KernelError::Degenerate {
                what: "offset surfaces do not intersect along curve within tolerance",
            });
        }
    }
    Ok(x)
}

fn circle_through_three_points(
    p0: Point3,
    pm: Point3,
    p1: Point3,
    fallback_normal: Vector3,
    old_span: f64,
) -> Option<CurveDef> {
    let a = p1 - p0;
    let b = pm - p0;
    let cross = a.cross(b);
    let area2 = cross.length();
    if area2 <= 1e-12 {
        return None;
    }
    let mut n = cross * (1.0 / area2);
    if n.dot(fallback_normal) < 0.0 {
        n = n * -1.0;
    }
    let a2 = a.dot(a);
    let b2 = b.dot(b);
    let c_off = (b * a2 - a * b2).cross(cross) * (0.5 / (area2 * area2));
    let centre = p0 + c_off;
    let radius = centre.distance(p0);
    if radius <= 1e-12 || !radius.is_finite() {
        return None;
    }
    let start = CurveDef::angle_of(centre, n, p0);
    let end = CurveDef::angle_of(centre, n, p1);
    let mut span = end - start;
    if old_span >= 0.0 {
        while span <= 0.0 {
            span += std::f64::consts::TAU;
        }
    } else {
        while span >= 0.0 {
            span -= std::f64::consts::TAU;
        }
    }
    Some(CurveDef::arc(centre, n, radius, start, span))
}

fn fit_offset_nurbs_curve(
    old_curve: &CurveDef,
    adj_surfs: &[(Sense, &SurfaceDef, &SurfaceDef)],
    p0: Point3,
    p1: Point3,
    distance: f64,
    tolerance: Tolerance,
) -> Result<CurveDef, KernelError> {
    let start = p0 - old_curve.point_at(0.);
    let end = p1 - old_curve.point_at(1.);
    let closed = p0.distance(p1) <= tolerance.linear()
        && old_curve.point_at(0.).distance(old_curve.point_at(1.)) <= tolerance.linear();
    crate::nurbs::fit::cubic(
        6,
        |t| {
            let p = if t == 0. {
                p0
            } else if t == 1. {
                p1
            } else if closed {
                // Around a closed rim (e.g. a torus cross-section), surface normals turn 360°,
                // so local-normal offset seeding tracks the opposite side accurately.
                let old = old_curve.point_at(t);
                project_point_onto_surfaces(old, adj_surfs, distance, tolerance)
                    .or_else(|_| {
                        let seed = old + start * (1. - t) + end * t;
                        project_point_onto_surfaces_with_seed(seed, adj_surfs, tolerance)
                    })
                    .ok()?
            } else {
                // A free intersection has no preferred point along its
                // tangent. Anchor the prediction at both trimmed ends.
                let old = old_curve.point_at(t);
                let seed = old + start * (1. - t) + end * t;
                project_point_onto_surfaces_with_seed(seed, adj_surfs, tolerance)
                    .or_else(|_| project_point_onto_surfaces(old, adj_surfs, distance, tolerance))
                    .ok()?
            };
            Some([p.x, p.y, p.z])
        },
        |points, knots| {
            let weights = vec![1.; points.len()];
            let control = points
                .into_iter()
                .map(|[x, y, z]| Point3::new(x, y, z))
                .collect();
            cadio_model::NurbsCurve::new(3, control, weights, knots).ok()
        },
        |curve, t| {
            let p = curve.point_at(t);
            adj_surfs.iter().all(|(_, _, surface)| {
                surface
                    .closest_point(p, None, tolerance.linear())
                    .is_some_and(|q| q.distance <= tolerance.linear() * 0.5)
            })
        },
    )
    .map(CurveDef::Nurbs)
    .ok_or(KernelError::Degenerate {
        what: "the offset trim leaves its supporting surfaces",
    })
}
