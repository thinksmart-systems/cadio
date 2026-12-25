use super::*;

mod circles;
mod cleanup;
mod orient;

pub(super) use circles::{chain_coedges, loop_circle};
use circles::{collapse_circular_loops, edge_curve_match};
use cleanup::{collapse_micro_edges, record_face_lineage};
use orient::{check_non_manifold_pinch_vertex, orient_loops};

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

    for cell in cells {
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
                    // An edge already closed inside one original face—whether an imprint shared
                    // by its split sub-faces or a periodic seam used twice by one face—belongs to
                    // that face alone and must not absorb coedges from a different face on a
                    // tangent contact line.
                    let other_body_imprint = edge_uses[index] >= 2
                        && edge_origin[index].is_some_and(|owner| !cell.origins.contains(&owner));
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
