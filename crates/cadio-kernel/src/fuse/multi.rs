use super::*;

// ---------------------------------------------------------------------------------------------
// Pre-boolean fuzzy tolerance alignment
// ---------------------------------------------------------------------------------------------

pub(super) fn fuzzy_align_bodies(a: &mut Body, b: &mut Body, ft: f64, tolerance: Tolerance) {
    // 1. Snap vertices of `b` to nearby vertices of `a` within `ft`.
    let a_points: Vec<Point3> = a.vertices.iter().map(|v| v.point).collect();
    let mut snapped_vertices: BTreeMap<EntityId, Point3> = BTreeMap::new();
    for vertex in &mut b.vertices {
        let mut best: Option<(f64, Point3)> = None;
        for &target in &a_points {
            let dist = vertex.point.distance(target);
            if dist <= ft && best.is_none_or(|(d, _)| dist < d) {
                best = Some((dist, target));
            }
        }
        if let Some((_, target)) = best {
            vertex.point = target;
            snapped_vertices.insert(vertex.id, target);
        }
    }
    update_line_edges_from_vertices(b, &snapped_vertices);

    // 2. Align nearly-coplanar planes and nearly-coaxial cylinders within angular tol & gap <= ft.
    let ang_tol = tolerance.angular().max(1e-6);
    let a_faces: Vec<(Aabb3, SurfaceDef)> = a
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter_map(|f| {
            let surf = a.surface(f.surface)?.clone();
            let bounds = face_aabb_quick(a, f)?;
            Some((bounds.expanded(ft), surf))
        })
        .collect();

    #[derive(Default)]
    struct CircleAlignUpdate {
        plane: Option<(Point3, Vector3)>,
        cylinder: Option<(Point3, Vector3, f64)>,
    }

    let mut b_surface_updates: BTreeMap<usize, SurfaceDef> = BTreeMap::new();
    let mut b_vertex_projections: BTreeMap<EntityId, Point3> = BTreeMap::new();
    let mut b_circle_updates: BTreeMap<usize, CircleAlignUpdate> = BTreeMap::new();

    for face in b.shells.iter().flat_map(|s| &s.faces) {
        let Some(bounds_b) = face_aabb_quick(b, face) else {
            continue;
        };
        let Some(surf_b) = b.surface(face.surface) else {
            continue;
        };
        for (bounds_a, surf_a) in &a_faces {
            if !bounds_a.intersects(&bounds_b) {
                continue;
            }
            match (surf_a, surf_b) {
                (
                    SurfaceDef::Plane {
                        origin: oa,
                        normal: na,
                    },
                    SurfaceDef::Plane {
                        origin: ob,
                        normal: nb,
                    },
                ) => {
                    let (Some(na_u), Some(nb_u)) = (na.normalized(), nb.normalized()) else {
                        continue;
                    };
                    if na_u.cross(nb_u).length() <= ang_tol {
                        let gap = (*ob - *oa).dot(na_u).abs();
                        if gap <= ft {
                            let aligned_n = if na_u.dot(nb_u) >= 0.0 {
                                na_u
                            } else {
                                na_u * -1.0
                            };
                            b_surface_updates.insert(
                                face.surface.0,
                                SurfaceDef::Plane {
                                    origin: *oa,
                                    normal: aligned_n,
                                },
                            );
                            for vid in face_vertex_ids(b, face) {
                                if let Some(v) = b.vertices.iter().find(|v| v.id == vid) {
                                    let base_pt =
                                        b_vertex_projections.get(&vid).copied().unwrap_or(v.point);
                                    let d = (base_pt - *oa).dot(na_u);
                                    if d.abs() <= ft {
                                        b_vertex_projections.insert(vid, base_pt + na_u * (-d));
                                    }
                                }
                            }
                            for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
                                if let Some(edge) = b.edge(coedge.edge) {
                                    b_circle_updates.entry(edge.curve.0).or_default().plane =
                                        Some((*oa, na_u));
                                }
                            }
                            break;
                        }
                    }
                }
                (
                    SurfaceDef::Cylinder {
                        origin: oa,
                        axis: aa,
                        radius: ra,
                    },
                    SurfaceDef::Cylinder {
                        origin: ob,
                        axis: ab,
                        radius: rb,
                    },
                ) => {
                    let (Some(aa_u), Some(ab_u)) = (aa.normalized(), ab.normalized()) else {
                        continue;
                    };
                    if aa_u.cross(ab_u).length() <= ang_tol && (*ra - *rb).abs() <= ft {
                        let diff = *ob - *oa;
                        let perp = diff - aa_u * diff.dot(aa_u);
                        if perp.length() <= ft {
                            let aligned_axis = if aa_u.dot(ab_u) >= 0.0 {
                                aa_u
                            } else {
                                aa_u * -1.0
                            };
                            b_surface_updates.insert(
                                face.surface.0,
                                SurfaceDef::Cylinder {
                                    origin: *oa,
                                    axis: aligned_axis,
                                    radius: *ra,
                                },
                            );
                            for vid in face_vertex_ids(b, face) {
                                if let Some(v) = b.vertices.iter().find(|v| v.id == vid) {
                                    let base_pt =
                                        b_vertex_projections.get(&vid).copied().unwrap_or(v.point);
                                    let rel = base_pt - *oa;
                                    let axial = aligned_axis * rel.dot(aligned_axis);
                                    let radial = rel - axial;
                                    if let Some(r_dir) = radial.normalized()
                                        && (radial.length() - *ra).abs() <= ft
                                    {
                                        b_vertex_projections.insert(vid, *oa + axial + r_dir * *ra);
                                    }
                                }
                            }
                            for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
                                if let Some(edge) = b.edge(coedge.edge) {
                                    b_circle_updates.entry(edge.curve.0).or_default().cylinder =
                                        Some((*oa, aligned_axis, *ra));
                                }
                            }
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    for (idx, surf) in b_surface_updates {
        if let Some(slot) = b.surfaces.get_mut(idx) {
            *slot = surf;
        }
    }
    for (curve_idx, upd) in b_circle_updates {
        if let Some(CurveDef::Circle {
            centre,
            normal,
            radius,
            ..
        }) = b.curves.get_mut(curve_idx)
        {
            if let Some((oa, na_u)) = upd.plane {
                let d = (*centre - oa).dot(na_u);
                if d.abs() <= ft {
                    *centre = *centre + na_u * (-d);
                }
            }
            if let Some((oa, aligned_axis, ra)) = upd.cylinder {
                let h = (*centre - oa).dot(aligned_axis);
                *centre = oa + aligned_axis * h;
                *radius = ra;
                if let Some(n_u) = normal.normalized()
                    && n_u.cross(aligned_axis).length() <= ang_tol
                {
                    *normal = if n_u.dot(aligned_axis) >= 0.0 {
                        aligned_axis
                    } else {
                        aligned_axis * -1.0
                    };
                }
            }
        }
    }
    if !b_vertex_projections.is_empty() {
        for vertex in &mut b.vertices {
            if let Some(&proj) = b_vertex_projections.get(&vertex.id) {
                vertex.point = proj;
            }
        }
        update_line_edges_from_vertices(b, &b_vertex_projections);
    }
    for face in b.shells.iter_mut().flat_map(|s| &mut s.faces) {
        face.domain = None;
        for coedge in face.loops.iter_mut().flat_map(|l| &mut l.coedges) {
            coedge.pcurve = None;
        }
    }
}

pub(super) fn update_line_edges_from_vertices(body: &mut Body, moved: &BTreeMap<EntityId, Point3>) {
    if moved.is_empty() {
        return;
    }
    let vertex_points: BTreeMap<EntityId, Point3> =
        body.vertices.iter().map(|v| (v.id, v.point)).collect();
    for edge in &mut body.edges {
        if (moved.contains_key(&edge.vertices[0]) || moved.contains_key(&edge.vertices[1]))
            && let (Some(&start), Some(&end)) = (
                vertex_points.get(&edge.vertices[0]),
                vertex_points.get(&edge.vertices[1]),
            )
            && start.distance(end) > 0.0
            && let Some(slot) = body.curves.get_mut(edge.curve.0)
            && matches!(slot, CurveDef::Line { .. })
        {
            *slot = CurveDef::line(start, end);
        }
    }
}

pub(super) fn face_vertex_ids(body: &Body, face: &Face) -> Vec<EntityId> {
    let mut ids = Vec::new();
    for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
        if let Some(edge) = body.edge(coedge.edge) {
            ids.push(edge.vertices[0]);
            ids.push(edge.vertices[1]);
        }
    }
    ids.sort_by_key(|id| id.value());
    ids.dedup();
    ids
}

pub(super) fn face_aabb_quick(body: &Body, face: &Face) -> Option<Aabb3> {
    let mut pts: Vec<Point3> = face_vertex_ids(body, face)
        .into_iter()
        .filter_map(|id| body.vertices.iter().find(|v| v.id == id).map(|v| v.point))
        .collect();
    for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
        if let Some(edge) = body.edge(coedge.edge)
            && let Some(curve) = body.curve(edge.curve)
            && !matches!(curve, CurveDef::Line { .. })
        {
            for step in 1..4 {
                pts.push(curve.point_at(step as f64 / 4.0));
            }
        }
    }
    Aabb3::from_points(pts)
}

// ---------------------------------------------------------------------------------------------
// Multi-body boolean (`general_fuse_many`)
// ---------------------------------------------------------------------------------------------

/// Boolean combination of multiple bodies under `operation`.
///
/// Uses an AABB overlap graph to partition into connected components and dispatches overlapping
/// multi-body groups (`N >= 3`) through simultaneous N-body cellular decomposition
/// (`super::nbody::general_fuse_nbody`):
/// - `Union`: disjoint components pass through or merge directly; overlapping groups of `N >= 3`
///   solids partition simultaneously in one cellular pass (invariant to operand permutation).
/// - `Intersection`: fails early on empty global AABB overlap; intersecting `N >= 3` solids
///   partition simultaneously in one cellular pass.
/// - `Removal`: subtracts overlapping tools from `bodies[0]` — routing mutually overlapping tools
///   through simultaneous N-body cellular partitioning (`bodies[0] \ union(tools)`) and applying
///   deterministic sequential subtraction when all cutting tools are pairwise disjoint.
#[tracing::instrument(level = "debug", skip_all)]
pub fn general_fuse_many(
    bodies: &[&Body],
    operation: BooleanOperation,
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<FuseResult, KernelError> {
    let refuse = |reason: String| KernelError::unsupported(Capability::Boolean(operation), reason);
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(refuse(
            "the tolerance is not a positive finite distance".to_owned(),
        ));
    }
    if bodies.is_empty() {
        return Err(refuse(
            "general_fuse_many requires at least one body".to_owned(),
        ));
    }
    if bodies.len() == 2 {
        return general_fuse_with_options(bodies[0], bodies[1], operation, options, tolerance);
    }

    // Disjoint tools may never reach a pairwise operation.
    check_operands(bodies, operation)?;
    if bodies.len() == 1 {
        return Ok(FuseResult {
            body: bodies[0].clone(),
            journal: TopologyJournal::default(),
        });
    }
    for (idx, body) in bodies.iter().enumerate() {
        if body.kind != BodyKind::Solid {
            return Err(refuse(format!(
                "simultaneous N-body boolean requires all solid operands, got {} at operand {idx}",
                body_kind_name(body.kind),
            )));
        }
    }
    let expand = options
        .fuzzy_tolerance
        .unwrap_or(tolerance.linear())
        .max(0.0);
    let aabbs: Vec<Aabb3> = bodies
        .iter()
        .map(|b| body_aabb(b).expanded(expand))
        .collect();

    // Build AABB overlap graph and find connected components.
    let n = bodies.len();
    let mut adj = vec![Vec::new(); n];
    for i in 0..n {
        for j in (i + 1)..n {
            if aabbs[i].intersects(&aabbs[j]) {
                adj[i].push(j);
                adj[j].push(i);
            }
        }
    }
    let mut visited = vec![false; n];
    let mut components: Vec<Vec<usize>> = Vec::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        let mut comp = Vec::new();
        let mut queue = std::collections::VecDeque::new();
        visited[start] = true;
        queue.push_back(start);
        while let Some(u) = queue.pop_front() {
            comp.push(u);
            for &v in &adj[u] {
                if !visited[v] {
                    visited[v] = true;
                    queue.push_back(v);
                }
            }
        }
        comp.sort_unstable();
        components.push(comp);
    }

    match operation {
        BooleanOperation::Union => {
            let mut comp_results: Vec<FuseResult> = Vec::with_capacity(components.len());
            for comp in components {
                match comp.len() {
                    1 => comp_results.push(FuseResult {
                        body: bodies[comp[0]].clone(),
                        journal: TopologyJournal::default(),
                    }),
                    2 => comp_results.push(general_fuse_with_options(
                        bodies[comp[0]],
                        bodies[comp[1]],
                        BooleanOperation::Union,
                        options,
                        tolerance,
                    )?),
                    _ => {
                        let comp_bodies: Vec<&Body> = comp.iter().map(|&idx| bodies[idx]).collect();
                        comp_results.push(super::nbody::general_fuse_nbody(
                            &comp_bodies,
                            BooleanOperation::Union,
                            options,
                            tolerance,
                        )?);
                    }
                }
            }
            if comp_results.len() == 1 {
                Ok(comp_results.swap_remove(0))
            } else {
                Ok(merge_disjoint_results(&comp_results))
            }
        }
        BooleanOperation::Intersection => {
            if components.len() > 1 {
                return Err(refuse(
                    "the Intersection leaves no boundary: the bodies have disjoint bounding boxes"
                        .to_owned(),
                ));
            }
            // Global AABB intersection check: refuse early if no common point lies in all N boxes.
            let mut common_min = aabbs[0].min;
            let mut common_max = aabbs[0].max;
            for bb in &aabbs[1..] {
                common_min = Point3::new(
                    common_min.x.max(bb.min.x),
                    common_min.y.max(bb.min.y),
                    common_min.z.max(bb.min.z),
                );
                common_max = Point3::new(
                    common_max.x.min(bb.max.x),
                    common_max.y.min(bb.max.y),
                    common_max.z.min(bb.max.z),
                );
            }
            if common_min.x > common_max.x
                || common_min.y > common_max.y
                || common_min.z > common_max.z
            {
                return Err(refuse(
                    "the Intersection leaves no boundary: the bodies share no common bounding region"
                        .to_owned(),
                ));
            }
            super::nbody::general_fuse_nbody(
                bodies,
                BooleanOperation::Intersection,
                options,
                tolerance,
            )
        }
        BooleanOperation::Removal => {
            let overlapping: Vec<usize> =
                (1..n).filter(|&i| aabbs[0].intersects(&aabbs[i])).collect();
            if overlapping.is_empty() {
                return Ok(FuseResult {
                    body: bodies[0].clone(),
                    journal: TopologyJournal::default(),
                });
            }
            if overlapping.len() == 1 {
                return general_fuse_with_options(
                    bodies[0],
                    bodies[overlapping[0]],
                    BooleanOperation::Removal,
                    options,
                    tolerance,
                );
            }
            let tools_mutually_overlap = overlapping.iter().enumerate().any(|(i, &ti)| {
                overlapping[i + 1..]
                    .iter()
                    .any(|&tj| aabbs[ti].intersects(&aabbs[tj]))
            });
            if !tools_mutually_overlap {
                let mut acc = bodies[0].clone();
                let mut journal = TopologyJournal::default();
                for (step_idx, &idx) in overlapping.iter().enumerate() {
                    let is_final = step_idx + 1 == overlapping.len();
                    let step_opts = if is_final {
                        options
                    } else {
                        FuseOptions {
                            no_volumic_simplif: true,
                            ..options
                        }
                    };
                    let res = general_fuse_with_options(
                        &acc,
                        bodies[idx],
                        BooleanOperation::Removal,
                        step_opts,
                        tolerance,
                    )?;
                    compose_journal(&mut journal, &res.journal);
                    acc = res.body;
                }
                return Ok(FuseResult { body: acc, journal });
            }
            let mut active: Vec<&Body> = Vec::with_capacity(overlapping.len() + 1);
            active.push(bodies[0]);
            for idx in overlapping {
                active.push(bodies[idx]);
            }
            super::nbody::general_fuse_nbody(&active, BooleanOperation::Removal, options, tolerance)
        }
    }
}

pub(super) fn compose_journal(dst: &mut TopologyJournal, src: &TopologyJournal) {
    if dst.changes().is_empty() {
        for change in src.changes() {
            match change {
                cadio_model::TopologyChange::Created { id } => dst.created(*id),
                cadio_model::TopologyChange::Split { from, into } => dst.split(*from, into.clone()),
                cadio_model::TopologyChange::Merged { from, into } => {
                    dst.merged(from.clone(), *into)
                }
                cadio_model::TopologyChange::Deleted { id } => dst.deleted(*id),
            }
        }
        return;
    }

    let mut src_map: BTreeMap<EntityId, BTreeSet<EntityId>> = BTreeMap::new();
    let mut src_created: Vec<EntityId> = Vec::new();
    for change in src.changes() {
        match change {
            cadio_model::TopologyChange::Created { id } => src_created.push(*id),
            cadio_model::TopologyChange::Split { from, into } => {
                src_map.insert(*from, into.iter().copied().collect());
            }
            cadio_model::TopologyChange::Deleted { id } => {
                src_map.insert(*id, BTreeSet::new());
            }
            cadio_model::TopologyChange::Merged { from, into } => {
                for &id in from {
                    for targets in src_map.values_mut() {
                        if targets.remove(&id) {
                            targets.insert(*into);
                        }
                    }
                    if id != *into {
                        src_map.insert(id, BTreeSet::from([*into]));
                    }
                }
            }
        }
    }

    let mut dst_targets: BTreeSet<EntityId> = BTreeSet::new();
    let mut dst_origins: BTreeSet<EntityId> = BTreeSet::new();
    let mut composed = TopologyJournal::default();

    for change in dst.changes() {
        match change {
            cadio_model::TopologyChange::Created { id } => {
                if !src_map.contains_key(id) {
                    composed.created(*id);
                }
            }
            cadio_model::TopologyChange::Split { from, into } => {
                dst_origins.insert(*from);
                dst_targets.extend(into.iter().copied());
            }
            cadio_model::TopologyChange::Merged { from, into } => {
                dst_origins.extend(from.iter().copied());
                dst_targets.insert(*into);
            }
            cadio_model::TopologyChange::Deleted { id } => {
                dst_origins.insert(*id);
            }
        }
    }
    for id in src_created {
        composed.created(id);
    }

    for change in dst.changes() {
        match change {
            cadio_model::TopologyChange::Created { .. } => {}
            cadio_model::TopologyChange::Deleted { id } => composed.deleted(*id),
            cadio_model::TopologyChange::Split { from, into } => {
                let mut next = BTreeSet::new();
                for &mid in into {
                    match src_map.get(&mid) {
                        Some(children) => next.extend(children.iter().copied()),
                        None => {
                            next.insert(mid);
                        }
                    }
                }
                if next.is_empty() {
                    composed.deleted(*from);
                } else {
                    composed.split(*from, next.into_iter().collect());
                }
            }
            cadio_model::TopologyChange::Merged { from, into } => match src_map.get(into) {
                Some(children) if children.is_empty() => {
                    for &id in from {
                        composed.deleted(id);
                    }
                }
                Some(children) if children.len() == 1 => {
                    if let Some(&target) = children.iter().next() {
                        composed.merged(from.clone(), target);
                    }
                }
                Some(children) => {
                    let targets: Vec<EntityId> = children.iter().copied().collect();
                    for &id in from {
                        composed.split(id, targets.clone());
                    }
                }
                None => composed.merged(from.clone(), *into),
            },
        }
    }

    for (from, children) in &src_map {
        if dst_targets.contains(from) || dst_origins.contains(from) {
            continue;
        }
        if children.is_empty() {
            composed.deleted(*from);
        } else {
            composed.split(*from, children.iter().copied().collect());
        }
    }
    *dst = composed;
}

pub(super) fn body_aabb(body: &Body) -> Aabb3 {
    let mut pts: Vec<Point3> = body.vertices.iter().map(|v| v.point).collect();
    for curve in &body.curves {
        match curve {
            CurveDef::Line { .. } => {}
            CurveDef::Circle {
                centre,
                normal,
                radius,
                ..
            } => {
                if let Some(n) = normal.normalized() {
                    let rx = radius * (1.0 - n.x * n.x).max(0.0).sqrt();
                    let ry = radius * (1.0 - n.y * n.y).max(0.0).sqrt();
                    let rz = radius * (1.0 - n.z * n.z).max(0.0).sqrt();
                    pts.push(Point3::new(centre.x - rx, centre.y - ry, centre.z - rz));
                    pts.push(Point3::new(centre.x + rx, centre.y + ry, centre.z + rz));
                } else {
                    for k in 0..=16 {
                        pts.push(curve.point_at(k as f64 / 16.0));
                    }
                }
            }
            _ => {
                for k in 0..=16 {
                    pts.push(curve.point_at(k as f64 / 16.0));
                }
            }
        }
    }
    for surface in &body.surfaces {
        match surface {
            SurfaceDef::Nurbs(patch) => {
                for row in &patch.control {
                    pts.extend(row.iter().copied());
                }
            }
            SurfaceDef::Sphere { centre, radius } => {
                pts.push(Point3::new(
                    centre.x - radius,
                    centre.y - radius,
                    centre.z - radius,
                ));
                pts.push(Point3::new(
                    centre.x + radius,
                    centre.y + radius,
                    centre.z + radius,
                ));
            }
            SurfaceDef::Torus {
                centre,
                major_radius,
                minor_radius,
                ..
            } => {
                let r = major_radius + minor_radius;
                pts.push(Point3::new(centre.x - r, centre.y - r, centre.z - r));
                pts.push(Point3::new(centre.x + r, centre.y + r, centre.z + r));
            }
            _ => {}
        }
    }
    if let Some(aabb) = Aabb3::from_points(pts) {
        return aabb;
    }
    Aabb3::new(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0))
}

pub(super) fn merge_disjoint_results(results: &[FuseResult]) -> FuseResult {
    let next_id = results
        .iter()
        .map(|res| max_entity_id(&res.body))
        .max()
        .unwrap_or(0)
        + 1;
    let mut builder = Builder::starting_at(next_id).journalled();
    let mut surfaces = Vec::new();
    let mut curves = Vec::new();
    let mut vertices = Vec::new();
    let mut edges = Vec::new();
    let mut shells = Vec::new();
    let mut journal = TopologyJournal::default();
    let mut emitted_origins: BTreeSet<EntityId> = BTreeSet::new();

    for res in results {
        let surf_offset = surfaces.len();
        surfaces.extend(res.body.surfaces.iter().cloned());
        let curve_offset = curves.len();
        curves.extend(res.body.curves.iter().cloned());

        let mut vid_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
        for v in &res.body.vertices {
            let new_id = builder.id();
            vid_map.insert(v.id, new_id);
            vertices.push(Vertex {
                id: new_id,
                point: v.point,
                tolerance: v.tolerance,
            });
        }

        let mut eid_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
        for e in &res.body.edges {
            let new_id = builder.id();
            eid_map.insert(e.id, new_id);
            edges.push(Edge {
                id: new_id,
                curve: CurveRef(e.curve.0 + curve_offset),
                vertices: [vid_map[&e.vertices[0]], vid_map[&e.vertices[1]]],
                tolerance: e.tolerance,
            });
        }

        let mut fid_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
        let mut owners = BTreeMap::new();
        for shell in &res.body.shells {
            let mut faces = Vec::with_capacity(shell.faces.len());
            for face in &shell.faces {
                let new_face_id = builder.id();
                fid_map.insert(face.id, new_face_id);
                journal.created(new_face_id);
                let loops = face
                    .loops
                    .iter()
                    .map(|lp| Loop {
                        coedges: lp
                            .coedges
                            .iter()
                            .map(|ce| Coedge {
                                edge: eid_map[&ce.edge],
                                sense: ce.sense,
                                pcurve: ce.pcurve.clone(),
                            })
                            .collect(),
                        internal: lp.internal,
                        split: lp.split,
                    })
                    .collect();
                faces.push(Face {
                    id: new_face_id,
                    surface: SurfaceRef(face.surface.0 + surf_offset),
                    sense: face.sense,
                    loops,
                    domain: face.domain,
                    tolerance: face.tolerance,
                });
            }
            shells.push(Shell {
                faces,
                boundary: crate::solid_boundary::copy_boundary(shell, &mut owners, &mut builder),
            });
        }

        if res.journal.changes().is_empty() {
            for (old_id, new_id) in &fid_map {
                if emitted_origins.insert(*old_id) {
                    journal.split(*old_id, vec![*new_id]);
                }
            }
        } else {
            for change in res.journal.changes() {
                match change {
                    cadio_model::TopologyChange::Created { .. } => {}
                    cadio_model::TopologyChange::Split { from, into } => {
                        if emitted_origins.insert(*from) {
                            let mapped: Vec<EntityId> = into
                                .iter()
                                .map(|id| fid_map.get(id).copied().unwrap_or(*id))
                                .collect();
                            journal.split(*from, mapped);
                        }
                    }
                    cadio_model::TopologyChange::Merged { from, into } => {
                        let mapped_into = fid_map.get(into).copied().unwrap_or(*into);
                        if from.iter().all(|id| emitted_origins.insert(*id)) {
                            journal.merged(from.clone(), mapped_into);
                        }
                    }
                    cadio_model::TopologyChange::Deleted { id } => {
                        if emitted_origins.insert(*id) {
                            journal.deleted(*id);
                        }
                    }
                }
            }
        }
    }

    let mut tolerance = results[0].body.tolerance;
    let max_linear = results
        .iter()
        .map(|r| r.body.tolerance.linear())
        .fold(tolerance.linear(), f64::max);
    tolerance.set_linear(max_linear);
    let body = Body {
        id: builder.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells,
        surfaces,
        curves,
        edges,
        vertices,
        tolerance,
    };
    FuseResult { body, journal }
}
