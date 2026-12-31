//! Direct B-Rep face modeling: offset, move, replace, and delete faces.
//!
//! Operates directly on a solid `Body`'s B-Rep topology and analytic carrier surfaces,
//! re-intersecting affected neighboring faces, updating 3D edge curves, 2D `PCurve`s,
//! shared vertices, and face domains, and validating the resulting manifold.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, EntityId, Face, Sense, SurfaceDef, SurfaceRef, TopologyJournal, Vector3,
};

use crate::capability::{BooleanOperation, Capability};
use crate::error::KernelError;

mod change;
pub use change::{FaceChange, support_planes};
mod delete;
mod edge_curves;
mod evolve;
pub mod lineage;
mod round_regen;
mod round_regen_rims;
mod rounds;
mod sphere;
mod surface;
mod validation;

use delete::{
    can_close_via_internal_loops, close_outer_gap, close_via_internal_loops, delete_whole_shell,
};
pub(crate) use evolve::{detect_collapsed_faces, evolve_topology_after_surface_edits};
pub(crate) use round_regen::{
    ChamferPolicy, PreservedRound, prepare_round_preserving_edit, reapply_preserved_rounds,
};

pub(crate) fn prepare_fillet_preserving_edit(
    body: &Body,
    edited_faces: &[EntityId],
    tol: cadio_model::Tolerance,
) -> Result<(Body, Vec<PreservedRound>), KernelError> {
    prepare_round_preserving_edit(body, edited_faces, ChamferPolicy::FilletsOnly, tol)
}

pub(crate) fn reapply_preserved_fillets(
    original: &Body,
    cur: Body,
    preserved: &[PreservedRound],
    tol: cadio_model::Tolerance,
) -> Result<(Body, TopologyJournal), KernelError> {
    reapply_preserved_rounds(original, cur, preserved, tol)
}
use surface::{
    check_face_outward_orientation, finite_vector, offset_surface, translate_surface,
    validate_surface,
};
use validation::validate_body;

/// Push or pull selected faces along their outward surface normals by `distance`.
///
/// Positive `distance` moves faces outward (adding material); negative `distance` pulls
/// faces inward (removing material). Adjacent neighbor faces are re-intersected, and
/// shared edges, `PCurve`s, and vertices are updated and validated.
pub fn offset_faces(body: &Body, faces: &[EntityId], distance: f64) -> Result<Body, KernelError> {
    offset_faces_journalled(body, faces, distance).map(|(body, _)| body)
}

/// Push or pull selected faces along their outward surface normals by `distance`, returning
/// the updated body together with its [`TopologyJournal`].
pub fn offset_faces_journalled(
    body: &Body,
    faces: &[EntityId],
    distance: f64,
) -> Result<(Body, TopologyJournal), KernelError> {
    check_solid_body(body)?;
    if !distance.is_finite() {
        return Err(KernelError::Degenerate {
            what: "offset distance must be finite",
        });
    }
    let selected = collect_selected_faces(body, faces)?;
    if distance.abs() <= 0.0 {
        let mut out = body.clone();
        out.sweep = None;
        validate_body(&out)?;
        return Ok((out, TopologyJournal::default()));
    }

    let mut edits: BTreeMap<EntityId, (SurfaceDef, Sense)> = BTreeMap::new();
    for face_id in &selected {
        let face = find_face(body, *face_id)?;
        let surface = body
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing face surface",
            })?;
        let offset_surface = offset_surface(body, face, surface, distance)?;
        edits.insert(*face_id, (offset_surface, face.sense));
    }

    apply_surface_edits(body, &edits, None, Some(distance))
}

/// Rigidly translate selected faces by `translation`, trimming or extending adjacent
/// neighbor faces along updated surface-surface intersections.
pub fn move_faces(
    body: &Body,
    faces: &[EntityId],
    translation: Vector3,
) -> Result<Body, KernelError> {
    move_faces_journalled(body, faces, translation).map(|(body, _)| body)
}

/// Rigidly translate selected faces by `translation`, returning the updated body together
/// with its [`TopologyJournal`].
pub fn move_faces_journalled(
    body: &Body,
    faces: &[EntityId],
    translation: Vector3,
) -> Result<(Body, TopologyJournal), KernelError> {
    check_solid_body(body)?;
    if !finite_vector(translation) {
        return Err(KernelError::Degenerate {
            what: "translation vector must be finite",
        });
    }
    let selected = collect_selected_faces(body, faces)?;
    if translation.length() <= 0.0 {
        let mut out = body.clone();
        out.sweep = None;
        validate_body(&out)?;
        return Ok((out, TopologyJournal::default()));
    }

    let mut edits: BTreeMap<EntityId, (SurfaceDef, Sense)> = BTreeMap::new();
    for face_id in &selected {
        let face = find_face(body, *face_id)?;
        let surface = body
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing face surface",
            })?;
        let moved = translate_surface(surface, translation)?;
        edits.insert(*face_id, (moved, face.sense));
    }

    apply_surface_edits(body, &edits, Some(translation), None)
}

/// Replace a face's carrier surface and orientation (`sense`), recomputing neighbor
/// intersections, 3D edge curves, 2D `PCurve`s, and shared vertices.
pub fn replace_face(
    body: &Body,
    face_id: EntityId,
    surface: SurfaceDef,
    sense: Sense,
) -> Result<Body, KernelError> {
    replace_face_journalled(body, face_id, surface, sense).map(|(body, _)| body)
}

/// Replace a face's carrier surface and orientation (`sense`), returning the updated body
/// together with its [`TopologyJournal`].
pub fn replace_face_journalled(
    body: &Body,
    face_id: EntityId,
    surface: SurfaceDef,
    sense: Sense,
) -> Result<(Body, TopologyJournal), KernelError> {
    check_solid_body(body)?;
    let _ = find_face(body, face_id)?;
    validate_surface(&surface, body.tolerance.linear())?;

    let mut edits: BTreeMap<EntityId, (SurfaceDef, Sense)> = BTreeMap::new();
    edits.insert(face_id, (surface, sense));
    let (out, journal) = apply_surface_edits(body, &edits, None, None)?;
    check_face_outward_orientation(body, &out, face_id)?;
    Ok((out, journal))
}

/// Delete a selected set of faces and close the resulting gap by removing internal
/// loops or extending and re-intersecting surviving neighboring faces.
pub fn delete_faces(body: &Body, faces: &[EntityId]) -> Result<Body, KernelError> {
    delete_faces_journalled(body, faces).map(|(body, _)| body)
}

/// Delete a selected set of faces and close the resulting gap, returning the updated body
/// together with its [`TopologyJournal`].
pub fn delete_faces_journalled(
    body: &Body,
    faces: &[EntityId],
) -> Result<(Body, TopologyJournal), KernelError> {
    check_solid_body(body)?;
    let deleted = collect_selected_faces(body, faces)?;
    let total_faces = body.face_count();
    if deleted.len() >= total_faces {
        return Err(KernelError::Degenerate {
            what: "cannot delete every face of a solid",
        });
    }

    let adj = Adjacency::build(body);

    // Partition edges into internal-to-deleted, boundary-between-deleted-and-surviving, and surviving.
    let mut boundary_edges: BTreeSet<EntityId> = BTreeSet::new();
    for (edge_id, edge_faces) in &adj.edge_faces {
        let any_del = edge_faces.iter().any(|f| deleted.contains(f));
        let any_surv = edge_faces.iter().any(|f| !deleted.contains(f));
        if any_del && any_surv {
            boundary_edges.insert(*edge_id);
        }
    }

    let out = if boundary_edges.is_empty() {
        // Deleting an entire disconnected shell.
        delete_whole_shell(body, &deleted)?
    } else if can_close_via_internal_loops(body, &deleted, &boundary_edges) {
        // Strategy 1: Check if all boundary edges belong solely to internal (hole/boss/pocket) loops
        // on surviving faces, where every coedge in each touched internal loop is a boundary edge.
        close_via_internal_loops(body, &deleted, &boundary_edges)?
    } else {
        // Strategy 2: Outer-loop gap closure (e.g., corner chamfer or edge chamfer/bevel).
        close_outer_gap(body, &deleted, &boundary_edges, &adj)?
    };

    let journal = journal_id_diff(body, &out);
    Ok((out, journal))
}

fn body_cell_ids(body: &Body) -> BTreeSet<EntityId> {
    let mut ids: BTreeSet<EntityId> = body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .map(|f| f.id)
        .collect();
    ids.extend(body.edges.iter().map(|e| e.id));
    ids.extend(body.vertices.iter().map(|v| v.id));
    ids
}

fn journal_id_diff(before: &Body, after: &Body) -> TopologyJournal {
    let before_ids = body_cell_ids(before);
    let after_ids = body_cell_ids(after);
    let mut journal = TopologyJournal::default();
    for id in before_ids.difference(&after_ids) {
        journal.deleted(*id);
    }
    for id in after_ids.difference(&before_ids) {
        journal.created(*id);
    }
    journal
}

// -------------------------------------------------------------------------------------------------
// Input validation helpers
// -------------------------------------------------------------------------------------------------

fn unsupported(reason: &'static str) -> KernelError {
    KernelError::unsupported(Capability::Boolean(BooleanOperation::Removal), reason)
}

fn check_solid_body(body: &Body) -> Result<(), KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(unsupported("direct face modeling requires a solid body"));
    }
    if body.shells.is_empty() || body.face_count() == 0 {
        return Err(KernelError::Degenerate {
            what: "solid body has no faces",
        });
    }
    Ok(())
}

fn collect_selected_faces(
    body: &Body,
    faces: &[EntityId],
) -> Result<BTreeSet<EntityId>, KernelError> {
    if faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "no faces selected",
        });
    }
    let mut selected = BTreeSet::new();
    for id in faces {
        let _ = find_face(body, *id)?;
        selected.insert(*id);
    }
    Ok(selected)
}

fn find_face(body: &Body, id: EntityId) -> Result<&Face, KernelError> {
    body.shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| f.id == id)
        .ok_or(KernelError::Degenerate {
            what: "selected face not found in body",
        })
}

// -------------------------------------------------------------------------------------------------
// Adjacency & Surface-Edit Propagation
// -------------------------------------------------------------------------------------------------

struct Adjacency {
    edge_faces: BTreeMap<EntityId, Vec<EntityId>>,
    vertex_faces: BTreeMap<EntityId, BTreeSet<EntityId>>,
}

impl Adjacency {
    fn build(body: &Body) -> Self {
        let mut edge_faces: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        let mut vertex_faces: BTreeMap<EntityId, BTreeSet<EntityId>> = BTreeMap::new();

        for shell in &body.shells {
            for face in &shell.faces {
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        let list = edge_faces.entry(coedge.edge).or_default();
                        if !list.contains(&face.id) {
                            list.push(face.id);
                        }
                        if let Some(edge) = body.edge(coedge.edge) {
                            for vid in edge.vertices {
                                vertex_faces.entry(vid).or_default().insert(face.id);
                            }
                        }
                    }
                }
            }
        }

        Self {
            edge_faces,
            vertex_faces,
        }
    }
}

fn apply_surface_edits(
    original: &Body,
    edits: &BTreeMap<EntityId, (SurfaceDef, Sense)>,
    rigid_translation: Option<Vector3>,
    offset_distance: Option<f64>,
) -> Result<(Body, TopologyJournal), KernelError> {
    // All support changes need the same temporary sharp intersections.
    let faces: Vec<_> = edits.keys().copied().collect();
    let policy = ChamferPolicy::FilletsAndChamfers {
        inward_offset: offset_distance,
    };
    let (body, preserved) =
        prepare_round_preserving_edit(original, &faces, policy, original.tolerance)?;
    let mut out = body.clone();
    out.sweep = None;

    // 1. Allocate new SurfaceDef entries for modified faces so shared refs are never aliased.
    for (face_id, (new_surf, new_sense)) in edits {
        let new_ref = SurfaceRef(out.surfaces.len());
        out.surfaces.push(new_surf.clone());
        let mut found = false;
        for shell in &mut out.shells {
            for face in &mut shell.faces {
                if face.id == *face_id {
                    face.surface = new_ref;
                    face.sense = *new_sense;
                    found = true;
                }
            }
        }
        if !found {
            return Err(KernelError::Degenerate {
                what: "selected face not found",
            });
        }
    }

    let edited_ids = faces.into_iter().collect();
    let edited = evolve_topology_after_surface_edits(
        &body,
        out,
        &edited_ids,
        rigid_translation,
        None,
        body.tolerance,
    )?;
    reapply_preserved_rounds(original, edited, &preserved, original.tolerance)
}
