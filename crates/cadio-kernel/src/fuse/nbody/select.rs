//! Stage 5 of simultaneous N-body partitioning:
//! - Exact two-sided N-bit occupancy selection with canonical `min(coincident_group)` deduplication
//! - Solid manifold assembly with composed multi-operand `TopologyJournal` lineage
//! - All-vertex non-manifold pinch verification across every vertex of the assembled solid
//! - `AssembleNonManifold` cellular complex assembly + `CellTracker` provenance

use super::classify::ClassifiedCell;
use super::imprint::ImprintedNBody;
use super::*;

/// Evaluate the exact two-sided boolean occupancy predicate on `(minus_side, plus_side)`.
///
/// Returns `Some(flip)` when this cell belongs to the selected boundary (`flip == true` means
/// reverse cell orientation so its outward normal points from material into void), or `None` when
/// discarded. Canonical `min(coincident_group)` deduplication makes `Union` and `Intersection`
/// symmetric under operand permutations.
pub(super) fn select_cell(
    cell: &ClassifiedCell,
    n_operands: usize,
    selection: NBodySelection,
) -> Option<bool> {
    let minus = cell.minus_side(n_operands);
    let plus = cell.plus_side();
    let group = cell.coincident_group(n_operands);
    let is_canonical = group.min_member() == Some(cell.owner);

    match selection {
        NBodySelection::AssembleNonManifold => is_canonical.then_some(false),
        NBodySelection::Union => {
            let p_minus = !minus.is_empty();
            let p_plus = !plus.is_empty();
            if p_minus == p_plus {
                return None;
            }
            // Only the canonical owner emits a coincident boundary cell.
            if !is_canonical {
                return None;
            }
            Some(p_plus && !p_minus)
        }
        NBodySelection::Intersection => {
            let p_minus = minus.count() == n_operands;
            let p_plus = plus.count() == n_operands;
            if p_minus == p_plus {
                return None;
            }
            if !is_canonical {
                return None;
            }
            Some(p_plus && !p_minus)
        }
        NBodySelection::Removal => {
            // `bodies[0] \ union(bodies[1..])`: occupied iff the occupancy set is `{0}`.
            let p_minus = minus.contains(0) && minus.count() == 1;
            let p_plus = plus.contains(0) && plus.count() == 1;
            if p_minus == p_plus {
                return None;
            }
            // If operand 0 owns a boundary face in a coincident group, operand 0 is `min_member == 0`.
            // If multiple tools share a cavity wall (`min_member >= 1`), only the canonical tool emits it.
            if !is_canonical {
                return None;
            }
            Some(p_plus && !p_minus)
        }
    }
}

pub(super) fn select_and_assemble_solid(
    imprinted: &ImprintedNBody,
    classified: &[ClassifiedCell],
    operation: BooleanOperation,
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<Option<FuseResult>, KernelError> {
    let refuse = |reason: String| KernelError::unsupported(Capability::Boolean(operation), reason);
    let n = imprinted.prepared.len();
    let selection = NBodySelection::from(operation);

    // Map operands `k >= 1` onto disjoint synthetic `Side::Right` tag IDs so `assemble_cells`
    // tracks every operand's faces without colliding on reused numeric `EntityId`s across bodies.
    let max_input_id = imprinted
        .prepared
        .iter()
        .map(|p| max_entity_id(&p.body))
        .max()
        .unwrap_or(0);
    let tag_base = max_input_id + 1;
    let mut right_tags: Vec<EntityId> = Vec::new();
    let mut tag_to_real: BTreeMap<EntityId, (usize, EntityId)> = BTreeMap::new();
    let mut op_face_tag: Vec<Vec<EntityId>> = Vec::with_capacity(n);
    op_face_tag.push(imprinted.prepared[0].faces.clone());
    let mut next_tag = tag_base;
    for k in 1..n {
        let mut tags = Vec::with_capacity(imprinted.prepared[k].faces.len());
        for &real_id in &imprinted.prepared[k].faces {
            let tag = EntityId::new(next_tag);
            next_tag += 1;
            right_tags.push(tag);
            tag_to_real.insert(tag, (k, real_id));
            tags.push(tag);
        }
        op_face_tag.push(tags);
    }

    let mut contacts = imprinted.contacts.clone();

    // Collect kept cells with canonical ordering for operand-order-invariant assembly.
    let mut kept: Vec<CellData> = Vec::new();

    for cell in classified {
        let Some(flip) = select_cell(cell, n, selection) else {
            continue;
        };
        let body = match cell.sheet {
            Some(index) => &imprinted.sheets[index],
            None => &imprinted.prepared[cell.owner].body,
        };
        let Some(face) = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .find(|f| f.id == cell.face)
        else {
            continue;
        };
        for contact in &mut contacts {
            if contact
                .mark_and_check_pinch(cell.owner, cell.origin, body, face, tolerance)
                .ok_or_else(|| refuse("cannot verify the trim at a tangent contact".into()))?
            {
                return Err(refuse("tangent walls leave a zero-thickness web".into()));
            }
        }
        let (side, tag_id) = if cell.owner == 0 {
            (Side::Left, op_face_tag[0][cell.origin])
        } else {
            (Side::Right, op_face_tag[cell.owner][cell.origin])
        };
        let mut data = cell_of(side, tag_id, body, face, Some(cell.probe));
        if flip {
            data.sense = data.sense.flipped();
            for loop_ in &mut data.loops {
                loop_.coedges.reverse();
                for coedge in &mut loop_.coedges {
                    coedge.sense = coedge.sense.flipped();
                }
            }
        }
        kept.push(data);
    }

    if kept.is_empty() {
        return Ok(None);
    }

    let kept = merge_cells(kept, tolerance);
    let kept = upright_frames(kept);

    let left_faces = &imprinted.prepared[0].faces;
    let built = assemble_cells(
        &kept,
        left_faces,
        &right_tags,
        next_tag + 1,
        options,
        tolerance,
    )?;

    // Check ALL vertices of the assembled solid for non-manifold pinch stars (including 3-way
    // corner/vertex pinches that are not visited twice by a single face loop).
    check_all_vertex_pinches(&built.body, operation)?;

    crate::validate::validate(&built.body).map_err(|error| {
        if error == crate::validate::ValidationError::EdgeUse {
            if has_overused_non_manifold_edge(&built.body) {
                return refuse(
                    "non-manifold tangent pinch: three or more faces meet along a single edge"
                        .to_owned(),
                );
            }
            return refuse(
                "the assembled N-body solid has an open or non-manifold boundary edge".to_owned(),
            );
        }
        refuse(format!(
            "the assembled N-body solid is not a valid solid: {}",
            error.check()
        ))
    })?;

    // Remap synthetic `Side::Right` tag IDs back to the real input face EntityIds (keeping earlier
    // operands primary if independently constructed inputs reused numeric EntityIds).
    let remapped_journal = remap_nbody_journal(&built.journal, left_faces, &tag_to_real);
    Ok(Some(FuseResult {
        body: built.body,
        journal: remapped_journal,
    }))
}

fn has_overused_non_manifold_edge(body: &Body) -> bool {
    let mut counts: BTreeMap<u64, usize> = BTreeMap::new();
    for coedge in body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .flat_map(|f| &f.loops)
        .flat_map(|l| &l.coedges)
    {
        *counts.entry(coedge.edge.value()).or_default() += 1;
    }
    counts.values().any(|&c| c > 2)
}

/// Verify that every vertex star in every shell forms a single unbraided manifold disk (`umbrellas == 1`).
///
/// Unlike `orient::check_non_manifold_pinch_vertex` (which only inspects vertices repeated inside
/// one face loop), this checks ALL vertices of every edge-manifold shell so 3-way corner/vertex
/// pinches where two solid wedges kiss at a single shared point are explicitly refused, while
/// genuine higher-valence manifold vertices (such as the valence-4 axis tips of a 3-cylinder
/// Steinmetz tricylinder, which have `umbrellas == 1`) pass cleanly.
fn check_all_vertex_pinches(body: &Body, operation: BooleanOperation) -> Result<(), KernelError> {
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
        for face in &shell.faces {
            let face_id = face.id.value();
            for loop_ in &face.loops {
                let count = loop_.coedges.len();
                if count == 0 {
                    continue;
                }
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
                    corners_by_vertex
                        .entry(arrive_v)
                        .or_default()
                        .push((arrive_end, depart_end, face_id));
                }
            }
        }
        for (&vertex_id, corners) in &corners_by_vertex {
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
                    Capability::Boolean(operation),
                    format!(
                        "non-manifold pinch vertex at {location} \
                         ({umbrellas} surface fan(s) pinched at a single point)"
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn has_alternating_faces(cycle: &[u64]) -> bool {
    let n = cycle.len();
    for i in 0..n {
        for j in (i + 1)..n {
            if cycle[j] == cycle[i] {
                continue;
            }
            for k in (j + 1)..n {
                if cycle[k] != cycle[i] {
                    continue;
                }
                if cycle[(k + 1)..n].contains(&cycle[j]) {
                    return true;
                }
            }
        }
    }
    false
}

fn remap_nbody_journal(
    raw: &TopologyJournal,
    left_faces: &[EntityId],
    tag_to_real: &BTreeMap<EntityId, (usize, EntityId)>,
) -> TopologyJournal {
    let mut out = TopologyJournal::default();
    let mut emitted_origins: BTreeSet<EntityId> = BTreeSet::new();
    let left_set: BTreeSet<EntityId> = left_faces.iter().copied().collect();

    for change in raw.changes() {
        match change {
            TopologyChange::Created { id } => out.created(*id),
            TopologyChange::Split { from, into } => {
                if let Some(&(_, real_id)) = tag_to_real.get(from) {
                    if !left_set.contains(&real_id) && emitted_origins.insert(real_id) {
                        out.split(real_id, into.clone());
                    }
                } else if emitted_origins.insert(*from) {
                    out.split(*from, into.clone());
                }
            }
            TopologyChange::Merged { from, into } => {
                let mapped_from: Vec<EntityId> = from
                    .iter()
                    .map(|id| tag_to_real.get(id).map_or(*id, |&(_, r)| r))
                    .collect();
                out.merged(mapped_from, *into);
            }
            TopologyChange::Deleted { id } => {
                if let Some(&(_, real_id)) = tag_to_real.get(id) {
                    if !left_set.contains(&real_id) && emitted_origins.insert(real_id) {
                        out.deleted(real_id);
                    }
                } else if emitted_origins.insert(*id) {
                    out.deleted(*id);
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// AssembleNonManifold cellular complex + CellTracker provenance
// ---------------------------------------------------------------------------------------------

pub(super) fn assemble_non_manifold(
    input_bodies: &[&Body],
    imprinted: &ImprintedNBody,
    classified: &[ClassifiedCell],
    _options: FuseOptions,
    tolerance: Tolerance,
) -> Result<NBodyPartitionResult, KernelError> {
    let refuse = |reason: String| {
        KernelError::unsupported(Capability::Boolean(BooleanOperation::Union), reason)
    };
    let n = imprinted.prepared.len();

    let mut selected: Vec<(&ClassifiedCell, CellData)> = Vec::new();
    for cell in classified {
        if select_cell(cell, n, NBodySelection::AssembleNonManifold).is_none() {
            continue;
        }
        let body = match cell.sheet {
            Some(index) => &imprinted.sheets[index],
            None => &imprinted.prepared[cell.owner].body,
        };
        let Some(face) = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .find(|f| f.id == cell.face)
        else {
            continue;
        };
        let origin_id = imprinted.prepared[cell.owner].faces[cell.origin];
        let side = if cell.owner == 0 {
            Side::Left
        } else {
            Side::Right
        };
        let data = cell_of(side, origin_id, body, face, Some(cell.probe));
        selected.push((cell, data));
    }

    if selected.is_empty() {
        return Err(refuse(
            "simultaneous N-body partition produced no cells".to_owned(),
        ));
    }

    let next_id = input_bodies
        .iter()
        .map(|b| max_entity_id(b))
        .max()
        .unwrap_or(0)
        + 1;
    let entity = selected
        .iter()
        .map(|(_, c)| c.tolerance.linear())
        .fold(tolerance.linear(), f64::max);

    let mut builder = Builder::starting_at(next_id.max(1)).journalled();
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut edges: Vec<SharedEdge> = Vec::new();
    let mut vertices = VertexTable {
        points: Vec::new(),
        merge: entity * 10.0,
    };

    let find_or_add_vertex = |vt: &mut VertexTable, pt: Point3, b: &mut Builder| -> EntityId {
        if let Some((_, id)) = vt
            .points
            .iter()
            .find(|(stated, _)| stated.distance(pt) <= vt.merge)
        {
            return *id;
        }
        let id = b.id();
        vt.points.push((pt, id));
        id
    };

    let mut nodes: Vec<(Point3, CurveDef)> = Vec::new();
    for (_, cell) in &selected {
        for loop_ in &cell.loops {
            for coedge in &loop_.coedges {
                find_or_add_vertex(&mut vertices, coedge.from, &mut builder);
                find_or_add_vertex(&mut vertices, coedge.to, &mut builder);
                nodes.push((coedge.from, coedge.curve.clone()));
                nodes.push((coedge.to, coedge.curve.clone()));
            }
        }
    }

    let mut split_cells: Vec<(&ClassifiedCell, CellData)> = selected
        .into_iter()
        .map(|(meta, mut cell)| {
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
            (meta, cell)
        })
        .collect();

    let mut face_entities: Vec<Face> = Vec::with_capacity(split_cells.len());
    let mut provenances: Vec<NBodyCellProvenance> = Vec::with_capacity(split_cells.len());
    let mut by_origin: BTreeMap<(usize, EntityId), Vec<EntityId>> = BTreeMap::new();

    for (meta, cell) in split_cells.drain(..) {
        let surf_idx = surface_index(&mut surfaces, &cell.surface);
        let mut built_loops = Vec::new();
        for loop_ in &cell.loops {
            let mut coedges = Vec::with_capacity(loop_.coedges.len());
            for coedge in &loop_.coedges {
                let from = find_or_add_vertex(&mut vertices, coedge.from, &mut builder);
                let to = find_or_add_vertex(&mut vertices, coedge.to, &mut builder);
                let pair = ordered_pair(from, to);
                let found = edges.iter().enumerate().find_map(|(idx, edge)| {
                    (ordered_pair(edge.vertices[0], edge.vertices[1]) == pair
                        && curve_direction(&edge.curve, &coedge.curve, tolerance).is_some())
                    .then_some(idx)
                });
                let (edge_idx, same_dir) = match found {
                    Some(idx) => {
                        let same = curve_direction(&edges[idx].curve, &coedge.curve, tolerance)
                            == Some(true);
                        (idx, same)
                    }
                    None => {
                        let id = builder.id();
                        curves.push(coedge.curve.clone());
                        edges.push(SharedEdge {
                            id,
                            curve: coedge.curve.clone(),
                            vertices: [from, to],
                        });
                        (edges.len() - 1, true)
                    }
                };
                let sense = if same_dir {
                    coedge.sense
                } else {
                    coedge.sense.flipped()
                };
                let edge_curve = &edges[edge_idx].curve;
                let stated = if let Some(source) = coedge.pcurve.as_ref() {
                    if pcurve::agrees(&cell.surface, edge_curve, source, tolerance.linear()) {
                        Some(source.clone())
                    } else {
                        let rev = pcurve_reversed(source);
                        if pcurve::agrees(&cell.surface, edge_curve, &rev, tolerance.linear()) {
                            Some(rev)
                        } else {
                            sampled_pcurve(&cell.surface, edge_curve, tolerance)
                        }
                    }
                } else {
                    sampled_pcurve(&cell.surface, edge_curve, tolerance)
                };
                coedges.push(Coedge {
                    edge: edges[edge_idx].id,
                    sense,
                    pcurve: stated,
                });
            }
            if !coedges.is_empty() {
                built_loops.push(Loop {
                    internal: loop_.internal,
                    split: None,
                    coedges,
                });
            }
        }
        if built_loops.is_empty() {
            continue;
        }
        let face_id = builder.id();
        let origin_face = imprinted.prepared[meta.owner].faces[meta.origin];
        by_origin
            .entry((meta.owner, origin_face))
            .or_default()
            .push(face_id);
        face_entities.push(Face {
            id: face_id,
            surface: SurfaceRef(surf_idx),
            sense: cell.sense,
            loops: built_loops,
            domain: cell.domain,
            tolerance: tolerance.with_linear(entity).unwrap_or(tolerance),
        });
        provenances.push(NBodyCellProvenance {
            face_id,
            owner_operand: meta.owner,
            origin_face,
            minus_operands: meta.minus_side(n),
            plus_operands: meta.plus_side(),
            coincident_operands: meta.coincident_group(n),
        });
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
    vertices_out.sort_by_key(|v| v.id.value());

    let mut edges_out: Vec<Edge> = edges
        .iter()
        .map(|edge| Edge {
            id: edge.id,
            curve: CurveRef(curve_index(&mut curves, &edge.curve)),
            vertices: edge.vertices,
            tolerance: tolerance.with_linear(entity).unwrap_or(tolerance),
        })
        .collect();
    edges_out.sort_by_key(|e| e.id.value());

    let mut body = Body {
        kind: BodyKind::NonManifold,
        id: builder.id(),
        tolerance,
        sweep: None,
        shells: vec![Shell::new(face_entities)],
        edges: edges_out,
        vertices: vertices_out,
        surfaces,
        curves,
    };
    pcurve::fill_pcurves(&mut body);
    normalize_tolerances(&mut body);

    crate::validate::validate(&body).map_err(|error| {
        refuse(format!(
            "the assembled non-manifold cellular complex failed validation: {}",
            error.check()
        ))
    })?;

    let mut journal = builder.take_journal().unwrap_or_default();
    let mut emitted: BTreeSet<EntityId> = BTreeSet::new();
    for k in 0..n {
        for &orig_id in &imprinted.prepared[k].faces {
            if !emitted.insert(orig_id) {
                continue;
            }
            match by_origin.get(&(k, orig_id)) {
                Some(children) if !children.is_empty() => {
                    journal.split(orig_id, children.clone());
                }
                _ => journal.deleted(orig_id),
            }
        }
    }

    let mut tracker = CellTracker::new();
    if let Some(primary) = input_bodies.first() {
        tracker.push_journal_with_bodies(&journal, primary, &body);
    } else {
        tracker.push_journal(&journal);
    }

    Ok(NBodyPartitionResult {
        body,
        cells: provenances,
        tracker,
        journal,
    })
}
