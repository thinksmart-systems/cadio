use super::*;

// ---------------------------------------------------------------------------------------------
// Assembly
// ---------------------------------------------------------------------------------------------

pub(super) struct SharedEdge {
    pub(super) id: EntityId,
    pub(super) curve: CurveDef,
    pub(super) vertices: [EntityId; 2],
}

pub(super) struct VertexTable {
    pub(super) points: Vec<(Point3, EntityId)>,
    pub(super) merge: f64,
}

impl VertexTable {
    fn id_of(&mut self, point: Point3, builder: &mut Builder) -> EntityId {
        if let Some((_, id)) = self
            .points
            .iter()
            .find(|(stated, _)| stated.distance(point) <= self.merge)
        {
            return *id;
        }
        let id = builder.id();
        self.points.push((point, id));
        id
    }
}

pub(super) struct MaterializedCoedge {
    pub(super) edge: usize,
    pub(super) sense: Sense,
    pub(super) pcurve: Option<PCurve>,
}

pub(super) fn max_entity_id(body: &Body) -> u64 {
    body.vertices
        .iter()
        .map(|vertex| vertex.id.value())
        .chain(body.edges.iter().map(|edge| edge.id.value()))
        .chain(
            body.shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .map(|face| face.id.value()),
        )
        .chain(
            body.shells
                .iter()
                .filter_map(|shell| match shell.boundary? {
                    cadio_model::SolidBoundary::Outer(id)
                    | cadio_model::SolidBoundary::Void(id) => Some(id.value()),
                }),
        )
        .chain(std::iter::once(body.id.value()))
        .max()
        .unwrap_or(0)
}

// Keep the incoming orientation and parameterization. Matching endpoints
// alone cannot distinguish the two arcs of a lens or a complete loop.
fn shared_analytic(curve: &CurveDef, candidates: &[&CurveDef], tolerance: f64) -> Option<CurveDef> {
    let CurveDef::Nurbs(_) = curve else {
        return None;
    };
    for &candidate in candidates {
        for reverse in [false, true] {
            if (0..=32).all(|step| {
                let t = step as f64 / 32.;
                let u = if reverse { 1. - t } else { t };
                curve.point_at(t).distance(candidate.point_at(u)) <= tolerance
            }) {
                return if reverse {
                    curve_reversed(candidate)
                } else {
                    Some(candidate.clone())
                };
            }
        }
    }
    None
}

pub(super) fn assemble_cells(
    cells: &[CellData],
    left_faces: &[EntityId],
    right_faces: &[EntityId],
    next_id: u64,
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<FuseResult, KernelError> {
    let entity = cells
        .iter()
        .map(|cell| cell.tolerance.linear())
        .fold(tolerance.linear(), f64::max);
    let mut builder = Builder::starting_at(next_id.max(1)).journalled();
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut edges: Vec<SharedEdge> = Vec::new();
    let mut edge_senses: Vec<Option<Sense>> = Vec::new();
    let mut edge_uses: Vec<usize> = Vec::new();
    let mut edge_origin: Vec<Option<(Side, EntityId)>> = Vec::new();
    let mut edge_multi_face: Vec<bool> = Vec::new();
    let mut edge_first_cell: Vec<usize> = Vec::new();
    let mut vertices = VertexTable {
        points: Vec::new(),
        merge: entity * 10.0,
    };
    let mut built_faces: Vec<BuiltFace> = Vec::new();

    // Every rim every kept cell states is a node of the assembled body. Stating them all before an
    // edge is matched lets a rim that one face split at one place and its neighbour at another be
    // cut at every place, so both sides of it segment the same way.
    for cell in cells {
        for loop_ in &cell.loops {
            for coedge in &loop_.coedges {
                vertices.id_of(coedge.from, &mut builder);
                vertices.id_of(coedge.to, &mut builder);
            }
        }
    }
    // The endpoints the body states, each beside the curve it ends. A node only splits a rim when
    // another stated run lies along that rim through it.
    let mut nodes: Vec<(Point3, CurveDef)> = Vec::new();
    for cell in cells {
        for loop_ in &cell.loops {
            for coedge in &loop_.coedges {
                nodes.push((coedge.from, coedge.curve.clone()));
                nodes.push((coedge.to, coedge.curve.clone()));
            }
        }
    }
    let mut split_cells = cells.to_vec();
    for cell in &mut split_cells {
        for loop_ in &mut cell.loops {
            let stated = std::mem::take(&mut loop_.coedges);
            let mut split = Vec::with_capacity(stated.len());
            for coedge in stated {
                split.extend(split_coedge(
                    coedge,
                    &vertices,
                    &nodes,
                    &mut builder,
                    tolerance,
                ));
            }
            loop_.coedges = split;
        }
    }
    let cells = &split_cells;
    // Two cells can state the same edge with an analytic curve on one side
    // and a fitted spline on the other. Decide before either pcurve is built.
    let mut analytic: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for edge in cells
        .iter()
        .flat_map(|cell| &cell.loops)
        .flat_map(|ring| &ring.coedges)
    {
        if !matches!(edge.curve, CurveDef::Nurbs(_)) {
            let from = vertices.id_of(edge.from, &mut builder);
            let to = vertices.id_of(edge.to, &mut builder);
            analytic
                .entry(ordered_pair(from, to))
                .or_default()
                .push(&edge.curve);
        }
    }

    for (cell_index, cell) in cells.iter().enumerate() {
        let cell_origin = single_origin(&cell.origins);
        let surface = surface_index(&mut surfaces, &cell.surface);
        let mut built_loops = Vec::new();
        for loop_ in &cell.loops {
            let mut pieces = Vec::new();
            for coedge in &loop_.coedges {
                let from = vertices.id_of(coedge.from, &mut builder);
                let to = vertices.id_of(coedge.to, &mut builder);
                let pair = ordered_pair(from, to);
                let found = edges.iter().enumerate().find_map(|(index, edge)| {
                    // A cut that split one original face leaves its sub-faces sharing that imprint;
                    // another body's imprint on the same line is its own edge, not this face's.
                    let other_body_imprint = edge_uses[index] >= 2
                        && edge_multi_face[index]
                        && matches!(
                            (edge_origin[index], cell_origin),
                            (Some(owner), Some(cell_orig)) if owner != cell_orig
                        );
                    (!other_body_imprint
                        && ordered_pair(edge.vertices[0], edge.vertices[1]) == pair
                        && edge_curve_match(&edge.curve, &coedge.curve, tolerance).is_some())
                    .then_some(index)
                });
                let (edge_index, same_direction) = match found {
                    Some(index) => {
                        let same = edge_curve_match(&edges[index].curve, &coedge.curve, tolerance)
                            == Some(true);
                        (index, same)
                    }
                    None => {
                        let id = builder.id();
                        let curve = analytic
                            .get(&pair)
                            .and_then(|candidates| {
                                shared_analytic(&coedge.curve, candidates, entity)
                            })
                            .unwrap_or_else(|| coedge.curve.clone());
                        curves.push(curve.clone());
                        edges.push(SharedEdge {
                            id,
                            curve,
                            vertices: [from, to],
                        });
                        edge_senses.push(None);
                        edge_uses.push(0);
                        edge_origin.push(cell_origin);
                        edge_multi_face.push(false);
                        edge_first_cell.push(cell_index);
                        (edges.len() - 1, true)
                    }
                };
                let sense = if same_direction {
                    coedge.sense
                } else {
                    coedge.sense.flipped()
                };
                // The edge this coedge joined may state the same arc from another start: its
                // pcurve is restated against the edge the body actually carries.
                let stated = if let Some(source) = coedge.pcurve.as_ref() {
                    if crate::pcurve::agrees(
                        &cell.surface,
                        &edges[edge_index].curve,
                        source,
                        tolerance.linear(),
                    ) {
                        Some(source.clone())
                    } else {
                        let reversed = pcurve_reversed(source);
                        if crate::pcurve::agrees(
                            &cell.surface,
                            &edges[edge_index].curve,
                            &reversed,
                            tolerance.linear(),
                        ) {
                            Some(reversed)
                        } else {
                            sampled_pcurve(&cell.surface, &edges[edge_index].curve, tolerance)
                        }
                    }
                } else {
                    sampled_pcurve(&cell.surface, &edges[edge_index].curve, tolerance)
                };
                pieces.push((edge_index, sense, stated));
            }
            // A rim is walked once each way. When a loop already assembled across one of its rims
            // walked it the same way, this loop is the one that turns round — the **whole** loop,
            // order and senses together, because turning one coedge of a chain would open it. A
            // two-coedge cell is a chain whose first and last coedge are the same pair of corners,
            // so it keeps the orientation it was built with.
            let turned = loop_.coedges.len() > 2
                && pieces.iter().any(|(edge_index, sense, _)| {
                    edge_senses[*edge_index].is_some_and(|stated| stated == *sense)
                });
            let mut built = Vec::with_capacity(pieces.len());
            for (edge_index, sense, pcurve) in pieces {
                let sense = if turned { sense.flipped() } else { sense };
                if edge_senses[edge_index].is_none() {
                    edge_senses[edge_index] = Some(sense);
                }
                edge_uses[edge_index] += 1;
                if edge_first_cell[edge_index] != cell_index {
                    edge_multi_face[edge_index] = true;
                }
                if edge_origin[edge_index] != cell_origin {
                    edge_origin[edge_index] = None;
                }
                built.push(MaterializedCoedge {
                    edge: edge_index,
                    sense,
                    pcurve,
                });
            }
            if turned {
                built.reverse();
            }
            if !built.is_empty() {
                built_loops.push((loop_.internal, built));
            }
        }
        if built_loops.is_empty() {
            continue;
        }
        built_faces.push(BuiltFace {
            surface,
            sense: cell.sense,
            domain: cell.domain,
            tolerance: tolerance.with_linear(entity).unwrap_or(tolerance),
            probe: cell.probe,
            loops: built_loops,
            edges: Vec::new(),
            origins: cell.origins.clone(),
        });
        // The cell's edges, for shell grouping.
        let index = built_faces.len() - 1;
        let used: Vec<usize> = built_faces[index]
            .loops
            .iter()
            .flat_map(|(_, coedges)| coedges.iter().map(|coedge| coedge.edge))
            .collect();
        built_faces[index].edges = used;
    }

    // Faces and their identities, in cell order.
    let mut face_entities = Vec::with_capacity(built_faces.len());
    let mut probes: BTreeMap<EntityId, Point3> = BTreeMap::new();
    let mut pre_merge_origins: BTreeMap<EntityId, BTreeSet<(Side, EntityId)>> = BTreeMap::new();
    for face in &built_faces {
        let id = builder.id();
        if let Some(probe) = face.probe {
            probes.insert(id, probe);
        }
        pre_merge_origins.insert(id, face.origins.clone());
        let loops: Vec<Loop> = face
            .loops
            .iter()
            .map(|(internal, coedges)| Loop {
                internal: *internal,
                split: None,
                coedges: coedges
                    .iter()
                    .map(|coedge| Coedge {
                        pcurve: coedge.pcurve.clone(),
                        edge: edges[coedge.edge].id,
                        sense: coedge.sense,
                    })
                    .collect(),
            })
            .collect();
        face_entities.push(Face {
            id,
            surface: SurfaceRef(face.surface),
            sense: face.sense,
            loops,
            domain: face.domain,
            tolerance: face.tolerance,
        });
    }

    // Shells: the faces that share an edge bound one shell.
    let shell_of_face = shell_groups(&built_faces);
    let mut shells: Vec<Shell> = Vec::new();
    let mut slot: BTreeMap<usize, usize> = BTreeMap::new();
    for (index, group) in shell_of_face.iter().enumerate() {
        let entry = *slot.entry(*group).or_insert_with(|| {
            shells.push(Shell::default());
            shells.len() - 1
        });
        shells[entry].faces.push(face_entities[index].clone());
    }

    let mut vertices_out: Vec<Vertex> = vertices
        .points
        .iter()
        .map(|(point, id)| Vertex {
            id: *id,
            point: *point,
            tolerance: tolerance.with_linear(vertices.merge).unwrap_or(tolerance),
        })
        .collect();
    vertices_out.sort_by_key(|vertex| vertex.id.value());
    let edges_out: Vec<Edge> = edges
        .iter()
        .map(|edge| Edge {
            id: edge.id,
            curve: CurveRef(curve_index(&mut curves, &edge.curve)),
            vertices: edge.vertices,
            tolerance: tolerance.with_linear(entity).unwrap_or(tolerance),
        })
        .collect();
    let mut edges_out = edges_out;
    edges_out.sort_by_key(|edge| edge.id.value());

    let mut body = Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        tolerance,
        sweep: None,
        shells,
        edges: edges_out,
        vertices: vertices_out,
        surfaces: surfaces.clone(),
        curves: curves.clone(),
    };
    orient_loops(&mut body, &probes);
    pcurve::fill_pcurves(&mut body);
    let mut merge_journal = cadio_model::TopologyJournal::default();
    if options.simplify_faces && !options.no_volumic_simplif {
        let (merged_body, journal) = crate::solid_boolean::merge_faces_journalled(&body, tolerance);
        body = merged_body;
        merge_journal = journal;
    }
    if options.simplify_merged_curves {
        collapse_circular_loops(&mut body, tolerance);
    }
    orient_loops(&mut body, &probes);
    pcurve::fill_pcurves(&mut body);
    // Imprinting can leave a short edge on an exact, much larger
    // trim. Removing it moves the neighbouring endpoints, so it
    // requires an explicit cleanup or alignment allowance.
    if let Some(micro_tol) = options.micro_edge_tol.filter(|v| v.is_finite() && *v > 0.) {
        collapse_micro_edges(&mut body, micro_tol);
    }
    for face in body.shells.iter_mut().flat_map(|s| &mut s.faces) {
        if matches!(body.surfaces[face.surface.0], SurfaceDef::Cylinder { .. })
            && let [ring] = face.loops.as_mut_slice()
        {
            mark_band_turn(ring, tolerance.angular());
        }
    }
    // Simplification can replace several arcs with one shared closed rim.
    // Keep only curves that still support an edge of the final solid.
    let curves = std::mem::take(&mut body.curves);
    let mut remap = BTreeMap::new();
    for edge in &mut body.edges {
        let old = edge.curve.0;
        edge.curve = *remap.entry(old).or_insert_with(|| {
            body.curves.push(curves[old].clone());
            CurveRef(body.curves.len() - 1)
        });
    }
    normalize_tolerances(&mut body);
    check_non_manifold_pinch_vertex(&body)?;
    crate::solid_boundary::assign_cavities(&mut body, &mut builder)?;
    let mut journal = builder.take_journal().unwrap_or_default();
    record_face_lineage(
        &mut journal,
        &pre_merge_origins,
        &merge_journal,
        left_faces,
        right_faces,
        &body,
    );
    Ok(FuseResult { body, journal })
}

/// A lobe walks one monotone angular rim and returns along the other.
/// Recover the turn from the oriented parameter curves after welding and
/// simplification, when the final coedge order and indices are known.
fn mark_band_turn(ring: &mut Loop, angular: f64) -> Option<()> {
    let mut turns = Vec::new();
    let mut previous = None;
    let mut winding = 0.;
    for (i, c) in ring.coedges.iter().enumerate() {
        let PCurve::Nurbs2(pc) = c.pcurve.as_ref()? else {
            return None;
        };
        let delta = c.pcurve_at(1.)?.x - c.pcurve_at(0.)?.x;
        let forward = delta > 0.;
        if delta.abs() <= angular
            || pc
                .control
                .windows(2)
                .any(|p| (p[1].x - p[0].x) * c.sense.sign() * delta.signum() < -angular)
        {
            return None;
        }
        winding += delta;
        if previous != Some(forward) {
            turns.push(i);
            previous = Some(forward);
        }
    }
    if winding.abs() > angular * ring.coedges.len() as f64 {
        return None;
    }
    // If the loop starts mid-rim, the first and last runs are one run.
    if turns.len() == 3 {
        turns.remove(0);
    }
    let [start, other] = turns.as_slice() else {
        return None;
    };
    ring.coedges.rotate_left(*start);
    ring.split = Some(other - start);
    Some(())
}

pub(super) fn record_face_lineage(
    journal: &mut TopologyJournal,
    pre_merge_origins: &BTreeMap<EntityId, BTreeSet<(Side, EntityId)>>,
    merge_journal: &TopologyJournal,
    left_faces: &[EntityId],
    right_faces: &[EntityId],
    final_body: &Body,
) {
    let mut merged_into: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for change in merge_journal.changes() {
        if let cadio_model::TopologyChange::Merged { from, into } = change {
            for &id in from {
                if id != *into {
                    merged_into.insert(id, *into);
                }
            }
        }
    }
    let resolve = |mut id: EntityId| -> EntityId {
        for _ in 0..=merged_into.len() {
            let Some(&next) = merged_into.get(&id) else {
                break;
            };
            id = next;
        }
        id
    };
    let final_faces: BTreeSet<EntityId> = final_body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .map(|face| face.id)
        .collect();
    let mut by_origin: BTreeMap<(Side, EntityId), BTreeSet<EntityId>> = BTreeMap::new();
    for (pre_id, origins) in pre_merge_origins {
        let final_id = resolve(*pre_id);
        if final_faces.contains(&final_id) {
            for &orig in origins {
                by_origin.entry(orig).or_default().insert(final_id);
            }
        }
    }
    let mut emitted_left: BTreeSet<EntityId> = BTreeSet::new();
    for &id in left_faces {
        if !emitted_left.insert(id) {
            continue;
        }
        match by_origin.get(&(Side::Left, id)) {
            Some(children) if !children.is_empty() => {
                journal.split(id, children.iter().copied().collect());
            }
            _ => journal.deleted(id),
        }
    }
    let mut emitted_right: BTreeSet<EntityId> = BTreeSet::new();
    for &id in right_faces {
        // Keep Left primary if independently built bodies happened to reuse numeric EntityIds.
        if emitted_left.contains(&id) || !emitted_right.insert(id) {
            continue;
        }
        match by_origin.get(&(Side::Right, id)) {
            Some(children) if !children.is_empty() => {
                journal.split(id, children.iter().copied().collect());
            }
            _ => journal.deleted(id),
        }
    }
}

/// Collapse edges shorter than `micro_tol` by merging endpoint vertices and re-pointing coedges,
/// preserving `tol(vertex) >= tol(edge) >= tol(face)`.
pub(super) fn collapse_micro_edges(body: &mut Body, micro_tol: f64) {
    let limit = body.edges.len();
    for _ in 0..limit {
        let mut candidate: Option<(EntityId, EntityId, EntityId, f64, f64)> = None;
        for edge in &body.edges {
            if edge.vertices[0] == edge.vertices[1] {
                continue;
            }
            let (Some(v0), Some(v1)) =
                (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
            else {
                continue;
            };
            let chord = v0.point.distance(v1.point);
            if chord >= micro_tol {
                continue;
            }
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let mid = curve.point_at(0.5);
            if v0.point.distance(mid) >= micro_tol || v1.point.distance(mid) >= micro_tol {
                continue;
            }
            let parallel_exists = body.edges.iter().any(|other| {
                other.id != edge.id
                    && ((other.vertices[0] == edge.vertices[0]
                        && other.vertices[1] == edge.vertices[1])
                        || (other.vertices[0] == edge.vertices[1]
                            && other.vertices[1] == edge.vertices[0]))
            });
            if parallel_exists {
                continue;
            }
            let safe = body
                .shells
                .iter()
                .flat_map(|shell| &shell.faces)
                .flat_map(|face| &face.loops)
                .filter(|loop_| loop_.coedges.iter().any(|c| c.edge == edge.id))
                .all(|loop_| loop_.coedges.len() >= 3);
            if safe {
                candidate = Some((
                    edge.id,
                    edge.vertices[0],
                    edge.vertices[1],
                    chord,
                    edge.tolerance.linear(),
                ));
                break;
            }
        }
        let Some((edge_id, v_keep, v_drop, chord, base_edge_tol)) = candidate else {
            break;
        };
        let drop_tol = body.vertex(v_drop).map_or(0.0, |v| v.tolerance.linear());
        for shell in &mut body.shells {
            for face in &mut shell.faces {
                for loop_ in &mut face.loops {
                    loop_.coedges.retain(|c| c.edge != edge_id);
                }
            }
        }
        body.edges.retain(|e| e.id != edge_id);
        let mut max_incident_edge_tol = base_edge_tol + chord * 1.1;
        for edge in &mut body.edges {
            let mut touched = false;
            for vid in &mut edge.vertices {
                if *vid == v_drop {
                    *vid = v_keep;
                    touched = true;
                }
            }
            if touched {
                edge.tolerance
                    .set_linear((edge.tolerance.linear() + chord * 1.1).max(base_edge_tol));
                max_incident_edge_tol = max_incident_edge_tol.max(edge.tolerance.linear());
            }
        }
        if let Some(keep_v) = body.vertices.iter_mut().find(|v| v.id == v_keep) {
            keep_v.tolerance.set_linear(
                (keep_v.tolerance.linear().max(drop_tol) + chord * 1.1).max(max_incident_edge_tol),
            );
        }
        let still_used = body
            .edges
            .iter()
            .any(|e| e.vertices[0] == v_drop || e.vertices[1] == v_drop);
        if !still_used {
            body.vertices.retain(|v| v.id != v_drop);
        }
    }
}

pub(super) struct BuiltFace {
    pub(super) surface: usize,
    pub(super) sense: Sense,
    pub(super) domain: Option<Domain>,
    pub(super) tolerance: Tolerance,
    pub(super) probe: Option<Point3>,
    pub(super) loops: Vec<(bool, Vec<MaterializedCoedge>)>,
    pub(super) edges: Vec<usize>,
    pub(super) origins: BTreeSet<(Side, EntityId)>,
}

pub(super) fn surface_index(surfaces: &mut Vec<SurfaceDef>, surface: &SurfaceDef) -> usize {
    if let Some(index) = surfaces.iter().position(|stated| stated == surface) {
        return index;
    }
    surfaces.push(surface.clone());
    surfaces.len() - 1
}

pub(super) fn curve_index(curves: &mut Vec<CurveDef>, curve: &CurveDef) -> usize {
    // Every edge states its own curve, so the index is the one it was pushed at. The lookup keeps
    // this honest if two edges ever share one.
    if let Some(index) = curves.iter().position(|stated| stated == curve) {
        return index;
    }
    curves.push(curve.clone());
    curves.len() - 1
}

fn single_origin(origins: &BTreeSet<(Side, EntityId)>) -> Option<(Side, EntityId)> {
    let mut iter = origins.iter();
    let first = *iter.next()?;
    iter.next().is_none().then_some(first)
}

pub(super) fn ordered_pair(one: EntityId, two: EntityId) -> (u64, u64) {
    let (one, two) = (one.value(), two.value());
    if one <= two { (one, two) } else { (two, one) }
}

/// The shell each face belongs to: faces connected by shared edges, in creation order.
pub(super) fn shell_groups(faces: &[BuiltFace]) -> Vec<usize> {
    let mut parent: Vec<usize> = (0..faces.len()).collect();
    fn root(parent: &mut [usize], index: usize) -> usize {
        let mut index = index;
        while parent[index] != index {
            parent[index] = parent[parent[index]];
            index = parent[index];
        }
        index
    }
    let mut owner: BTreeMap<usize, usize> = BTreeMap::new();
    for (index, face) in faces.iter().enumerate() {
        for edge in &face.edges {
            match owner.get(edge) {
                Some(other) => {
                    let (one, two) = (root(&mut parent, index), root(&mut parent, *other));
                    if one != two {
                        parent[one.max(two)] = one.min(two);
                    }
                }
                None => {
                    owner.insert(*edge, index);
                }
            }
        }
    }
    (0..faces.len())
        .map(|index| root(&mut parent, index))
        .collect()
}

/// State a loop that is one whole circle as one closed edge.
///
/// Two arcs of one rim are one rim: stating them as two edges lets two faces sample the same circle
/// from different ends, and a mesher pairs samples by position. One closed edge gives both faces the
/// same samples, and a lens rim is then one edge walked once each way, which is the shape ADR 0035
/// asks for.
pub(super) fn collapse_circular_loops(body: &mut Body, tolerance: Tolerance) {
    struct Collapsed {
        edge: EntityId,
        curve: CurveDef,
    }
    let highest = body
        .vertices
        .iter()
        .map(|vertex| vertex.id.value())
        .chain(body.edges.iter().map(|edge| edge.id.value()))
        .chain(
            body.shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .map(|face| face.id.value()),
        )
        .max()
        .unwrap_or(0);
    let mut builder = Builder::starting_at(highest + 1);
    let mut collapsed: Vec<Collapsed> = body
        .edges
        .iter()
        .filter(|edge| edge.vertices[0] == edge.vertices[1])
        .filter_map(|edge| {
            let curve = body.curve(edge.curve)?;
            match curve {
                CurveDef::Circle { span, .. }
                    if (span.abs() - std::f64::consts::TAU).abs() <= 1e-9 =>
                {
                    Some(Collapsed {
                        edge: edge.id,
                        curve: curve.clone(),
                    })
                }
                _ => None,
            }
        })
        .collect();
    let mut used_senses: Vec<Option<Sense>> = collapsed
        .iter()
        .map(|stated| {
            body.shells
                .iter()
                .flat_map(|shell| &shell.faces)
                .flat_map(|face| &face.loops)
                .flat_map(|loop_| &loop_.coedges)
                .find(|coedge| coedge.edge == stated.edge)
                .map(|coedge| coedge.sense)
        })
        .collect();
    let mut total_uses: std::collections::BTreeMap<EntityId, usize> =
        std::collections::BTreeMap::new();
    let mut circle_uses: std::collections::BTreeMap<EntityId, usize> =
        std::collections::BTreeMap::new();
    let mut candidates: Vec<(usize, usize, usize, CurveDef, PCurve)> = Vec::new();
    for (shell_index, shell) in body.shells.iter().enumerate() {
        for (face_index, face) in shell.faces.iter().enumerate() {
            let surface = body.surfaces.get(face.surface.0);
            for (loop_index, loop_) in face.loops.iter().enumerate() {
                for coedge in &loop_.coedges {
                    *total_uses.entry(coedge.edge).or_default() += 1;
                }
                if loop_.coedges.len() >= 2
                    && let Some((_, circle)) = loop_circle(body, loop_, tolerance)
                    && let Some(surface) = surface
                    && let Some(stated_pcurve) = pcurve::curve_on(surface, &circle)
                        .filter(|pc| pcurve::agrees(surface, &circle, pc, tolerance.linear()))
                        .or_else(|| sampled_pcurve(surface, &circle, tolerance))
                {
                    for coedge in &loop_.coedges {
                        *circle_uses.entry(coedge.edge).or_default() += 1;
                    }
                    candidates.push((shell_index, face_index, loop_index, circle, stated_pcurve));
                }
            }
        }
    }
    let mut replacements: Vec<(usize, usize, usize, Coedge)> = Vec::new();
    for (shell_index, face_index, loop_index, circle, stated_pcurve) in candidates {
        let face = &body.shells[shell_index].faces[face_index];
        let loop_ = &face.loops[loop_index];
        let has_existing = collapsed
            .iter()
            .any(|stated| circle_direction(&stated.curve, &circle, tolerance).is_some());
        let all_edges_collapsible = loop_
            .coedges
            .iter()
            .all(|coedge| total_uses.get(&coedge.edge) == circle_uses.get(&coedge.edge));
        if !has_existing && !all_edges_collapsible {
            continue;
        }
        let Some(surface) = body.surfaces.get(face.surface.0).cloned() else {
            continue;
        };
        let (edge, _canonical, same) = match collapsed
            .iter()
            .find(|stated| circle_direction(&stated.curve, &circle, tolerance).is_some())
        {
            Some(stated) => {
                let same = circle_direction(&stated.curve, &circle, tolerance) == Some(true);
                (stated.edge, stated.curve.clone(), same)
            }
            None => {
                let vertex = builder.id();
                body.vertices.push(Vertex {
                    id: vertex,
                    point: circle.point_at(0.0),
                    tolerance: tolerance
                        .with_linear(tolerance.linear() * 10.0)
                        .unwrap_or(tolerance),
                });
                let index = body.curves.len();
                body.curves.push(circle.clone());
                let edge = builder.id();
                body.edges.push(Edge {
                    id: edge,
                    curve: CurveRef(index),
                    vertices: [vertex, vertex],
                    tolerance,
                });
                collapsed.push(Collapsed {
                    edge,
                    curve: circle.clone(),
                });
                used_senses.push(None);
                (edge, circle.clone(), true)
            }
        };
        let _ = &surface;
        let mut sense = if same {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let slot = collapsed
            .iter()
            .position(|stated| stated.edge == edge)
            .unwrap_or(0);
        match used_senses.get(slot).copied().flatten() {
            Some(stated) if stated == sense => sense = sense.flipped(),
            Some(_) => {}
            None => {
                if let Some(entry) = used_senses.get_mut(slot) {
                    *entry = Some(sense);
                }
            }
        }
        let pcurve = if same {
            stated_pcurve
        } else {
            pcurve_reversed(&stated_pcurve)
        };
        replacements.push((
            shell_index,
            face_index,
            loop_index,
            Coedge {
                pcurve: Some(pcurve),
                edge,
                sense,
            },
        ));
    }
    for (shell, face, loop_index, coedge) in replacements {
        body.shells[shell].faces[face].loops[loop_index].coedges = vec![coedge];
    }
    let used: std::collections::BTreeSet<EntityId> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .flat_map(|face| face.loops.iter())
        .flat_map(|loop_| loop_.coedges.iter())
        .map(|coedge| coedge.edge)
        .collect();
    body.edges.retain(|edge| used.contains(&edge.id));
    let vertices: std::collections::BTreeSet<EntityId> =
        body.edges.iter().flat_map(|edge| edge.vertices).collect();
    body.vertices.retain(|vertex| vertices.contains(&vertex.id));
    body.vertices.sort_by_key(|vertex| vertex.id.value());
    body.edges.sort_by_key(|edge| edge.id.value());
}

/// Whether two curves state the same run, whatever parameter each starts at.
///
/// Two faces split the same intersection curve with their own knot insertions, so the same arc can
/// come back as two splines with different parameterizations. The run is the same when the two
/// sampled point sets agree, and its direction follows from where each curve starts.
pub(super) fn edge_curve_match(
    one: &CurveDef,
    other: &CurveDef,
    tolerance: Tolerance,
) -> Option<bool> {
    if let Some(same) = circle_direction(one, other, tolerance) {
        return Some(same);
    }
    let admitted = (tolerance.linear() * 100.0).max(1e-6);
    let samples = |curve: &CurveDef| -> Vec<Point3> {
        (0..=32)
            .map(|step| curve.point_at(step as f64 / 32.0))
            .collect()
    };
    let left = samples(one);
    let right = samples(other);
    let near = |point: Point3, set: &[Point3]| {
        set.iter()
            .any(|candidate| candidate.distance(point) <= admitted)
    };
    if !left.iter().all(|point| near(*point, &right))
        || !right.iter().all(|point| near(*point, &left))
    {
        return None;
    }
    let head = one.point_at(0.0);
    Some(head.distance(other.point_at(0.0)) <= head.distance(other.point_at(1.0)))
}

/// A loop's own parameter-plane statement, sampled in the order the loop walks it.
///
/// Whether two whole circles are one run, whatever parameter each starts at.
pub(super) fn circle_direction(a: &CurveDef, b: &CurveDef, tolerance: Tolerance) -> Option<bool> {
    let (
        CurveDef::Circle {
            centre: one_centre,
            normal: one_normal,
            radius: one_radius,
            ..
        },
        CurveDef::Circle {
            centre: other_centre,
            normal: other_normal,
            radius: other_radius,
            ..
        },
    ) = (a, b)
    else {
        return curve_direction(a, b, tolerance);
    };
    let whole = |curve: &CurveDef| match curve {
        CurveDef::Circle { span, .. } => (span.abs() - std::f64::consts::TAU).abs() <= 1e-9,
        _ => false,
    };
    if !whole(a) || !whole(b) {
        return curve_direction(a, b, tolerance);
    }
    let close = (tolerance.linear() * 100.0).max(1e-9);
    let n1 = one_normal.normalized()?;
    let n2 = other_normal.normalized()?;
    if one_centre.distance(*other_centre) > close
        || (one_radius - other_radius).abs() > close
        || ((n1 - n2).length() > 1e-6 && (n1 + n2).length() > 1e-6)
    {
        return None;
    }
    // The same physical point on both: read where the second reaches the first's start, and compare
    // the direction they leave it.
    let point = a.point_at(0.0);
    let CurveDef::Circle { start, span, .. } = b else {
        return None;
    };
    let angle = CurveDef::angle_of(*other_centre, other_normal.normalized()?, point);
    let mut at = (angle - start) / span;
    at = at.rem_euclid(1.0);
    let step = 1e-3;
    let one = a.point_at(step) - a.point_at(0.0);
    let two = b.point_at((at + step).rem_euclid(1.0)) - b.point_at(at);
    Some(one.dot(two) >= 0.0)
}

/// Order loop coedges head-to-tail when a closed loop stores reversed edges in unreversed order.
pub(super) fn chain_coedges(body: &Body, coedges: &[Coedge]) -> Vec<Coedge> {
    if coedges.len() <= 1 {
        return coedges.to_vec();
    }
    let ends: Option<Vec<(EntityId, EntityId)>> = coedges
        .iter()
        .map(|coedge| {
            let edge = body.edge(coedge.edge)?;
            Some(match coedge.sense {
                Sense::Forward => (edge.vertices[0], edge.vertices[1]),
                Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
            })
        })
        .collect();
    let Some(ends) = ends else {
        return coedges.to_vec();
    };
    if ends
        .iter()
        .enumerate()
        .all(|(i, (_, end))| *end == ends[(i + 1) % ends.len()].0)
    {
        return coedges.to_vec();
    }
    let mut used = vec![false; coedges.len()];
    let mut ordered = Vec::with_capacity(coedges.len());
    used[0] = true;
    ordered.push(coedges[0].clone());
    let mut tail = ends[0].1;
    for _ in 1..coedges.len() {
        let Some(next) = (0..coedges.len()).find(|&idx| !used[idx] && ends[idx].0 == tail) else {
            return coedges.to_vec();
        };
        used[next] = true;
        ordered.push(coedges[next].clone());
        tail = ends[next].1;
    }
    ordered
}

/// The circle a loop is, when its whole boundary is one: the ring it walks and the circle it lies on.
pub(super) fn loop_circle(
    body: &Body,
    loop_: &Loop,
    tolerance: Tolerance,
) -> Option<(Vec<Point3>, CurveDef)> {
    let mut points = Vec::new();
    let mut start: Option<Point3> = None;
    let mut normal: Option<Vector3> = None;
    let mut centre: Option<Point3> = None;
    let mut radius = 0.0;
    let mut all_circles = true;
    for coedge in chain_coedges(body, &loop_.coedges) {
        let edge = body.edge(coedge.edge)?;
        let curve = body.curve(edge.curve)?;
        match curve {
            CurveDef::Circle {
                centre: at,
                normal: axis,
                radius: arc,
                ..
            } => {
                if all_circles {
                    match (centre, normal) {
                        (Some(known), Some(known_axis)) => {
                            if known.distance(*at) > tolerance.linear() * 100.0
                                || (known_axis.normalized()? - axis.normalized()?).length() > 1e-9
                                || (radius - arc).abs() > tolerance.linear() * 100.0
                            {
                                all_circles = false;
                            }
                        }
                        _ => {
                            centre = Some(*at);
                            normal = Some(axis.normalized()?);
                            radius = *arc;
                        }
                    }
                }
            }
            CurveDef::Nurbs(_) => {
                all_circles = false;
            }
            _ => return None,
        }
        const STEPS: usize = 16;
        let sequence: Vec<f64> = if coedge.sense == Sense::Forward {
            (0..=STEPS).map(|step| step as f64 / STEPS as f64).collect()
        } else {
            (0..=STEPS)
                .rev()
                .map(|step| step as f64 / STEPS as f64)
                .collect()
        };
        for t in sequence {
            let point = curve.point_at(t);
            if points
                .last()
                .is_none_or(|last: &Point3| last.distance(point) > tolerance.linear())
            {
                points.push(point);
            }
        }
        if start.is_none() {
            start = points.first().copied();
        }
    }
    if !all_circles {
        if points.len() < 6 {
            return None;
        }
        let n = points.len();
        let (fit_c, fit_n, fit_r) = circumcircle(points[0], points[n / 3], points[2 * n / 3])?;
        let unit_n = fit_n.normalized()?;
        let extent = points
            .iter()
            .map(|pt| pt.distance(points[0]))
            .fold(0.0_f64, f64::max);
        if fit_r <= tolerance.linear() || extent <= tolerance.linear() || fit_r > extent * 1e3 {
            return None;
        }
        let admitted = (tolerance.linear() * 100.0).max(fit_r * 1e-6);
        if !points
            .iter()
            .all(|pt| on_circle(*pt, fit_c, unit_n, fit_r, admitted))
        {
            return None;
        }
        centre = Some(fit_c);
        normal = Some(unit_n);
        radius = fit_r;
    }
    let (Some(centre), Some(axis), Some(first)) = (centre, normal, start) else {
        return None;
    };
    if points.len() < 6 {
        return None;
    }
    // The loop is a whole turn when its sampled angles add up to one, whichever way it runs.
    let mut sweep = 0.0;
    let mut previous = CurveDef::angle_of(centre, axis, points[0]);
    for point in &points[1..] {
        let angle = CurveDef::angle_of(centre, axis, *point);
        let mut delta = angle - previous;
        while delta > std::f64::consts::PI {
            delta -= std::f64::consts::TAU;
        }
        while delta < -std::f64::consts::PI {
            delta += std::f64::consts::TAU;
        }
        sweep += delta;
        previous = angle;
    }
    // The first-to-last step closes the ring.
    let mut closing = CurveDef::angle_of(centre, axis, first) - previous;
    while closing > std::f64::consts::PI {
        closing -= std::f64::consts::TAU;
    }
    while closing < -std::f64::consts::PI {
        closing += std::f64::consts::TAU;
    }
    sweep += closing;
    if (sweep.abs() - std::f64::consts::TAU).abs() > 1e-6 {
        return None;
    }
    let canonical = canonical_circle_point(centre, axis, radius)?;
    let start = CurveDef::angle_of(centre, axis, canonical);
    Some((
        points,
        CurveDef::Circle {
            centre,
            normal: axis,
            radius,
            start,
            span: sweep.signum() * std::f64::consts::TAU,
        },
    ))
}

/// Turn whole loops round until every shared rim is walked once each way.
///
/// A cell's side is a datum, but the direction its loop happens to be built in is not: two cells
/// that meet along one rim must walk it opposite ways. Turning a single coedge would open the
/// chain, so the unit of choice is the loop, and the constraints between loops are parity
/// equations. Geometry selects the material side of each two-coloured component.
pub(super) fn orient_loops(body: &mut Body, probes: &BTreeMap<EntityId, Point3>) {
    let mut keys: Vec<(usize, usize, usize)> = Vec::new();
    for (shell, shell_) in body.shells.iter().enumerate() {
        for (face, face_) in shell_.faces.iter().enumerate() {
            for loop_ in 0..face_.loops.len() {
                keys.push((shell, face, loop_));
            }
        }
    }
    if keys.is_empty() {
        return;
    }
    let mut parent: Vec<usize> = (0..keys.len()).collect();
    let mut parity: Vec<bool> = vec![false; keys.len()];
    // Use a simple recursive resolution instead of the helper above.
    fn find(parent: &mut [usize], parity: &mut [bool], index: usize) -> (usize, bool) {
        if parent[index] == index {
            return (index, false);
        }
        let next = parent[index];
        let (root, above) = find(parent, parity, next);
        parent[index] = root;
        parity[index] ^= above;
        (root, parity[index])
    }
    // The uses of each edge, as (loop index, forward).
    let mut uses: BTreeMap<EntityId, Vec<(usize, bool)>> = BTreeMap::new();
    for (loop_index, (shell, face, loop_)) in keys.iter().enumerate() {
        for coedge in &body.shells[*shell].faces[*face].loops[*loop_].coedges {
            uses.entry(coedge.edge)
                .or_default()
                .push((loop_index, coedge.sense == Sense::Forward));
        }
    }
    for entries in uses.values() {
        if entries.len() != 2 {
            continue;
        }
        let (one, one_forward) = entries[0];
        let (other, other_forward) = entries[1];
        if one == other {
            continue;
        }
        // After turning one of them, their directions must differ.
        let wanted = one_forward == other_forward;
        let (root_one, above_one) = find(&mut parent, &mut parity, one);
        let (root_other, above_other) = find(&mut parent, &mut parity, other);
        if root_one == root_other {
            continue;
        }
        parent[root_other] = root_one;
        parity[root_other] = above_one ^ above_other ^ wanted;
    }
    let mut turn: Vec<bool> = vec![false; keys.len()];
    for (index, slot) in turn.iter_mut().enumerate() {
        let (_, above) = find(&mut parent, &mut parity, index);
        *slot = above;
    }
    // Choose the material side for each connected component.
    let mut roots: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..keys.len() {
        let (root, _) = find(&mut parent, &mut parity, index);
        roots.entry(root).or_default().push(index);
    }
    for members in roots.values() {
        let mut oriented_area = 0.0;
        for &index in members {
            let (shell, face, loop_) = keys[index];
            let face_ = &body.shells[shell].faces[face];
            let loop_ref = &face_.loops[loop_];
            // Decide for the whole connected component. Reversing a cap alone
            // after assembly can leave both uses of its rim facing the same way.
            let outward = match body.surface(face_.surface) {
                Some(SurfaceDef::Plane { normal, .. }) => *normal * face_.sense.sign(),
                Some(SurfaceDef::Sphere { centre, .. }) if face_.loops.len() == 1 => {
                    let Some(axis) = probes
                        .get(&face_.id)
                        .and_then(|p| (*p - *centre).normalized())
                    else {
                        continue;
                    };
                    axis * face_.sense.sign()
                }
                _ => continue,
            };
            let signed = crate::mass::loop_vector_area(body, loop_ref).dot(outward);
            // Inner rims run clockwise in the outward frame. Their component
            // may contain only the two loops shared by a cap and a bore.
            oriented_area += if turn[index] ^ loop_ref.internal {
                -signed
            } else {
                signed
            };
        }
        let flip_all = if oriented_area.abs() > body.tolerance.linear().powi(2) {
            oriented_area < 0.
        } else if let Some(inverted) = members.iter().find_map(|&index| {
            // Without a cap, a closed chart wire can select the patch
            // instead of its complement, even when both walks sew.
            let (shell, face, ring) = keys[index];
            let face = &body.shells[shell].faces[face];
            let sense = crate::classify::periodic_trim(body, face, ring)?.sense;
            Some((sense != face.sense) ^ face.loops[ring].internal ^ turn[index])
        }) {
            inverted
        } else {
            let flipped = members.iter().filter(|index| turn[**index]).count();
            flipped * 2 > members.len()
        };
        if flip_all {
            for index in members {
                turn[*index] = !turn[*index];
            }
        }
    }
    for (index, (shell, face, loop_)) in keys.iter().enumerate() {
        if !turn[index] {
            continue;
        }
        let coedges = &mut body.shells[*shell].faces[*face].loops[*loop_].coedges;
        coedges.reverse();
        for coedge in coedges.iter_mut() {
            coedge.sense = coedge.sense.flipped();
        }
    }
}

/// Refuse an assembled shell that self-pinches at a single non-manifold vertex.
///
/// When a cutting boundary meets a face rim tangentially at a single point (for example, an
/// eccentric cylinder cutting a tapered cone while kissing its base rim at one point), a face loop
/// visits that vertex twice and the vertex link either splits into multiple disjoint surface fans
/// (`umbrellas > 1`, dropping `V - E + F - L` by one per extra fan) or braids two distinct faces
/// in an alternating `A, B, A, B` cycle around the vertex (violating disk embeddability and
/// preventing closed tessellation). Only edge-manifold shells are checked here so edge-use
/// diagnostics are never masked, and valid tangent-disk neighborhoods where a single face wraps a
/// coplanar island without alternating (`A, B, A, C, D`) are preserved.
fn check_non_manifold_pinch_vertex(body: &Body) -> Result<(), KernelError> {
    for shell in &body.shells {
        let mut uses: BTreeMap<u64, (usize, usize)> = BTreeMap::new();
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let entry = uses.entry(coedge.edge.value()).or_default();
                    match coedge.sense {
                        Sense::Forward => entry.0 += 1,
                        Sense::Reversed => entry.1 += 1,
                    }
                }
            }
        }
        if uses.values().any(|&(fwd, rev)| fwd != 1 || rev != 1) {
            continue;
        }
        type EndKey = (u64, bool);
        let mut corners_by_vertex: BTreeMap<u64, Vec<(EndKey, EndKey, u64)>> = BTreeMap::new();
        let mut repeated_in_loop: BTreeSet<u64> = BTreeSet::new();
        for face in &shell.faces {
            let face_id = face.id.value();
            for loop_ in &face.loops {
                let count = loop_.coedges.len();
                if count == 0 {
                    continue;
                }
                let mut seen: BTreeSet<u64> = BTreeSet::new();
                for index in 0..count {
                    let prev = &loop_.coedges[index];
                    let next = &loop_.coedges[(index + 1) % count];
                    let (Some(prev_edge), Some(next_edge)) =
                        (body.edge(prev.edge), body.edge(next.edge))
                    else {
                        continue;
                    };
                    let (arrive_v, arrive_end) = match prev.sense {
                        Sense::Forward => {
                            (prev_edge.vertices[1].value(), (prev.edge.value(), true))
                        }
                        Sense::Reversed => {
                            (prev_edge.vertices[0].value(), (prev.edge.value(), false))
                        }
                    };
                    let (depart_v, depart_end) = match next.sense {
                        Sense::Forward => {
                            (next_edge.vertices[0].value(), (next.edge.value(), false))
                        }
                        Sense::Reversed => {
                            (next_edge.vertices[1].value(), (next.edge.value(), true))
                        }
                    };
                    if arrive_v != depart_v {
                        continue;
                    }
                    if !seen.insert(arrive_v) {
                        repeated_in_loop.insert(arrive_v);
                    }
                    corners_by_vertex
                        .entry(arrive_v)
                        .or_default()
                        .push((arrive_end, depart_end, face_id));
                }
            }
        }
        for vertex_id in repeated_in_loop {
            let Some(corners) = corners_by_vertex.get(&vertex_id) else {
                continue;
            };
            let mut incident: BTreeMap<EndKey, Vec<usize>> = BTreeMap::new();
            for (ci, &(a, b, _)) in corners.iter().enumerate() {
                incident.entry(a).or_default().push(ci);
                if b != a {
                    incident.entry(b).or_default().push(ci);
                }
            }
            let mut used = vec![false; corners.len()];
            let mut umbrellas = 0usize;
            let mut braided = false;
            for start_corner in 0..corners.len() {
                if used[start_corner] {
                    continue;
                }
                umbrellas += 1;
                let mut face_cycle = Vec::new();
                let mut current_corner = start_corner;
                let mut current_end = corners[start_corner].1;
                loop {
                    used[current_corner] = true;
                    face_cycle.push(corners[current_corner].2);
                    let next_corner = incident
                        .get(&current_end)
                        .and_then(|list| list.iter().copied().find(|&ci| !used[ci]));
                    let Some(next_ci) = next_corner else {
                        break;
                    };
                    let (a, b, _) = corners[next_ci];
                    current_end = if a == current_end { b } else { a };
                    current_corner = next_ci;
                }
                if has_alternating_faces(&face_cycle) {
                    braided = true;
                }
            }
            if umbrellas > 1 || braided {
                let location = body
                    .vertex(EntityId::new(vertex_id))
                    .map(|v| format!("({:.4}, {:.4}, {:.4})", v.point.x, v.point.y, v.point.z))
                    .unwrap_or_else(|| format!("vertex {vertex_id}"));
                return Err(KernelError::unsupported(
                    Capability::Boolean(BooleanOperation::Removal),
                    format!(
                        "tangent contact leaves a non-manifold pinch vertex at {location} \
                         ({umbrellas} surface fan(s) pinched at a single point)"
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Whether two distinct faces alternate `A, B, A, B` in the cyclic wheel around a vertex,
/// proving the vertex star cannot embed in a manifold disk without self-intersection.
fn has_alternating_faces(cycle: &[u64]) -> bool {
    let n = cycle.len();
    for i in 0..n {
        for j in i + 1..n {
            if cycle[j] == cycle[i] {
                continue;
            }
            for k in j + 1..n {
                if cycle[k] != cycle[i] {
                    continue;
                }
                if cycle[k + 1..n].contains(&cycle[j]) {
                    return true;
                }
            }
        }
    }
    false
}
