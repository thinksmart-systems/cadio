//! Direct B-Rep face modeling: offset, move, replace, and delete faces.
//!
//! Operates directly on a solid `Body`'s B-Rep topology and analytic carrier surfaces,
//! re-intersecting affected neighboring faces, updating 3D edge curves, 2D `PCurve`s,
//! shared vertices, and face domains, and validating the resulting manifold.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, Builder, CurveDef, CurveRef, Domain, Edge, EntityId, Face, NurbsCurve, Point3,
    Sense, SurfaceDef, SurfaceRef, Tolerance, TopologyChange, TopologyJournal, Vector3,
};

use crate::blend;
use crate::capability::{BooleanOperation, Capability};
use crate::error::KernelError;
use crate::nurbs_ops;
use crate::pcurve::{fill_pcurves, parameters};
use crate::recognition;
use crate::ssi::{self, SsiOutcome};
use crate::surface_eval::SurfaceEval;
use crate::validate::{ValidationError, validate};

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

    let (working_body, preserved) = prepare_fillet_preserving_edit(body, faces, body.tolerance)?;

    let mut edits: BTreeMap<EntityId, (SurfaceDef, Sense)> = BTreeMap::new();
    for face_id in &selected {
        let face = find_face(&working_body, *face_id)?;
        let surface = working_body
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing face surface",
            })?;
        let offset_surface = offset_surface(&working_body, face, surface, distance)?;
        edits.insert(*face_id, (offset_surface, face.sense));
    }

    let edited = apply_surface_edits(&working_body, &edits, None)?;
    let edit_journal = journal_id_diff(body, &edited);
    if preserved.is_empty() {
        Ok((edited, edit_journal))
    } else {
        reapply_preserved_fillets(&edited, &edit_journal, &preserved, body.tolerance)
    }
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

    let (working_body, preserved) = prepare_fillet_preserving_edit(body, faces, body.tolerance)?;

    let mut edits: BTreeMap<EntityId, (SurfaceDef, Sense)> = BTreeMap::new();
    for face_id in &selected {
        let face = find_face(&working_body, *face_id)?;
        let surface = working_body
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing face surface",
            })?;
        let moved = translate_surface(surface, translation)?;
        edits.insert(*face_id, (moved, face.sense));
    }

    let edited = apply_surface_edits(&working_body, &edits, Some(translation))?;
    let edit_journal = journal_id_diff(body, &edited);
    if preserved.is_empty() {
        Ok((edited, edit_journal))
    } else {
        reapply_preserved_fillets(&edited, &edit_journal, &preserved, body.tolerance)
    }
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
    validate_surface(&surface, body.tolerance.linear)?;

    let mut edits: BTreeMap<EntityId, (SurfaceDef, Sense)> = BTreeMap::new();
    edits.insert(face_id, (surface, sense));
    let out = apply_surface_edits(body, &edits, None)?;
    check_face_outward_orientation(body, &out, face_id)?;
    let journal = journal_id_diff(body, &out);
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
// Input & surface validation helpers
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

fn finite_point(p: Point3) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}

fn finite_vector(v: Vector3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

fn validate_surface(surface: &SurfaceDef, min_scale: f64) -> Result<(), KernelError> {
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            if !finite_point(*origin) || !finite_vector(*normal) || normal.normalized().is_none() {
                return Err(KernelError::Degenerate {
                    what: "plane must have finite origin and non-zero normal",
                });
            }
            Ok(())
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            if !finite_point(*origin)
                || !finite_vector(*axis)
                || axis.normalized().is_none()
                || !radius.is_finite()
                || *radius <= min_scale
            {
                return Err(KernelError::Degenerate {
                    what: "cylinder must have positive radius, finite origin, and non-zero axis",
                });
            }
            Ok(())
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            if !finite_point(*apex)
                || !finite_vector(*axis)
                || axis.normalized().is_none()
                || !slope.is_finite()
                || slope.abs() <= 1e-12
            {
                return Err(KernelError::Degenerate {
                    what: "cone must have non-zero slope, finite apex, and non-zero axis",
                });
            }
            Ok(())
        }
        SurfaceDef::Sphere { centre, radius } => {
            if !finite_point(*centre) || !radius.is_finite() || *radius <= min_scale {
                return Err(KernelError::Degenerate {
                    what: "sphere must have positive radius and finite centre",
                });
            }
            Ok(())
        }
        _ => Err(unsupported(
            "surface kind is outside the direct modeling closure",
        )),
    }
}

fn offset_surface(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    distance: f64,
) -> Result<SurfaceDef, KernelError> {
    let min_r = body.tolerance.linear.max(1e-9);
    let sense_sign = match face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let n = normal.normalized().ok_or(KernelError::Degenerate {
                what: "plane normal is zero",
            })?;
            Ok(SurfaceDef::plane(*origin + n * (sense_sign * distance), n))
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let new_radius = *radius + sense_sign * distance;
            if !new_radius.is_finite() || new_radius <= min_r {
                return Err(KernelError::Degenerate {
                    what: "cylinder offset collapses radius to zero or negative",
                });
            }
            Ok(SurfaceDef::cylinder(*origin, *axis, new_radius))
        }
        SurfaceDef::Sphere { centre, radius } => {
            let new_radius = *radius + sense_sign * distance;
            if !new_radius.is_finite() || new_radius <= min_r {
                return Err(KernelError::Degenerate {
                    what: "sphere offset collapses radius to zero or negative",
                });
            }
            Ok(SurfaceDef::sphere(*centre, new_radius))
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let ax = axis.normalized().ok_or(KernelError::Degenerate {
                what: "cone axis is zero",
            })?;
            if !slope.is_finite() || slope.abs() <= 1e-12 {
                return Err(KernelError::Degenerate {
                    what: "cone slope is zero",
                });
            }
            // Shift apex along axis so the perpendicular distance between old and new cone
            // surfaces equals `sense_sign * distance`.
            let delta_apex = -sense_sign * distance * (1.0 + slope * slope).sqrt() / *slope;
            let new_apex = *apex + ax * delta_apex;
            // Verify none of the face's vertices collapse past the cone apex.
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if let Some(edge) = body.edge(coedge.edge) {
                        for vid in edge.vertices {
                            if let Some(v) = body.vertex(vid) {
                                let along = (v.point - new_apex).dot(ax);
                                let new_r = *slope * along;
                                if new_r <= min_r {
                                    return Err(KernelError::Degenerate {
                                        what: "cone offset collapses past apex",
                                    });
                                }
                            }
                        }
                    }
                }
            }
            Ok(SurfaceDef::cone(new_apex, ax, *slope))
        }
        _ => Err(unsupported(
            "offset_faces supports only planar, cylindrical, conical, and spherical faces",
        )),
    }
}

fn translate_surface(
    surface: &SurfaceDef,
    translation: Vector3,
) -> Result<SurfaceDef, KernelError> {
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            Ok(SurfaceDef::plane(*origin + translation, *normal))
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => Ok(SurfaceDef::cylinder(*origin + translation, *axis, *radius)),
        SurfaceDef::Cone { apex, axis, slope } => {
            Ok(SurfaceDef::cone(*apex + translation, *axis, *slope))
        }
        SurfaceDef::Sphere { centre, radius } => {
            Ok(SurfaceDef::sphere(*centre + translation, *radius))
        }
        _ => Err(unsupported(
            "move_faces supports only planar, cylindrical, conical, and spherical faces",
        )),
    }
}

fn check_face_outward_orientation(
    old_body: &Body,
    new_body: &Body,
    face_id: EntityId,
) -> Result<(), KernelError> {
    let old_face = find_face(old_body, face_id)?;
    let old_surface = old_body
        .surface(old_face.surface)
        .ok_or(KernelError::InvalidTopology {
            check: "missing old face surface",
        })?;
    let new_face = find_face(new_body, face_id)?;
    let new_surface = new_body
        .surface(new_face.surface)
        .ok_or(KernelError::InvalidTopology {
            check: "missing new face surface",
        })?;

    let Some(outer) = new_face.outer_loop() else {
        return Err(KernelError::InvalidTopology {
            check: "face without loop",
        });
    };
    let mut sum = Vector3::new(0.0, 0.0, 0.0);
    let mut count = 0usize;
    for coedge in &outer.coedges {
        if let Some(edge) = new_body.edge(coedge.edge)
            && let Some(curve) = new_body.curve(edge.curve)
        {
            sum = sum + Vector3::from(curve.point_at(0.5));
            count += 1;
        }
    }
    let sample_pt = if count > 0 {
        Point3::new(
            sum.x / count as f64,
            sum.y / count as f64,
            sum.z / count as f64,
        )
    } else {
        Point3::new(0.0, 0.0, 0.0)
    };

    let (_, old_surf_n) = signed_distance_and_normal(old_surface, sample_pt)?;
    let old_outward = match old_face.sense {
        Sense::Forward => old_surf_n,
        Sense::Reversed => old_surf_n * -1.0,
    };

    let (_, new_surf_n) = signed_distance_and_normal(new_surface, sample_pt)?;
    let new_outward = match new_face.sense {
        Sense::Forward => new_surf_n,
        Sense::Reversed => new_surf_n * -1.0,
    };

    if new_outward.dot(old_outward) <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "replacement surface and sense orient the face inward",
        });
    }
    Ok(())
}

fn validate_body(body: &Body) -> Result<(), KernelError> {
    validate(body).map_err(|err| match err {
        ValidationError::PositiveVolume | ValidationError::DegenerateEdge => {
            KernelError::Degenerate { what: err.check() }
        }
        other => KernelError::InvalidTopology {
            check: other.check(),
        },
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
    body: &Body,
    edits: &BTreeMap<EntityId, (SurfaceDef, Sense)>,
    rigid_translation: Option<Vector3>,
) -> Result<Body, KernelError> {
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

    let edited_ids: BTreeSet<EntityId> = edits.keys().copied().collect();
    evolve_topology_after_surface_edits(
        body,
        out,
        &edited_ids,
        rigid_translation,
        None,
        body.tolerance,
    )
}

// -------------------------------------------------------------------------------------------------
// Vertex intersection solver
// -------------------------------------------------------------------------------------------------

fn solve_vertex_intersection(
    seed: Point3,
    surfaces: &[SurfaceDef],
    tol: f64,
) -> Result<Point3, KernelError> {
    if surfaces.is_empty() {
        return Ok(seed);
    }

    // Collect planes and curved surfaces separately.
    let mut planes: Vec<(Point3, Vector3)> = Vec::new();
    let mut has_curved = false;
    for s in surfaces {
        match s {
            SurfaceDef::Plane { origin, normal } => {
                let n = normal.normalized().ok_or(KernelError::Degenerate {
                    what: "zero plane normal",
                })?;
                planes.push((*origin, n));
            }
            SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } | SurfaceDef::Sphere { .. } => {
                has_curved = true;
            }
            _ => {
                return Err(unsupported(
                    "vertex intersection supports only analytic surfaces",
                ));
            }
        }
    }

    // Fast exact 3-plane solver when all incident surfaces are planes.
    if !has_curved
        && planes.len() >= 3
        && let Some(pt) = solve_best_three_planes(&planes)
    {
        // Check all incident planes are satisfied.
        for (o, n) in &planes {
            if (*o - pt).dot(*n).abs() > tol.max(1e-6) {
                return Err(KernelError::Degenerate {
                    what: "incident planes do not meet at a common vertex",
                });
            }
        }
        return Ok(pt);
    }

    // Fast exact 2-plane + 1-curved solver (common for cylinder/cone/sphere caps & fillets).
    if planes.len() >= 2
        && surfaces.len() - planes.len() == 1
        && let Some((line_origin, line_dir)) = best_two_plane_line(&planes)
    {
        let curved = surfaces
            .iter()
            .find(|s| !matches!(s, SurfaceDef::Plane { .. }))
            .expect("one curved surface");
        if let Some(pt) = intersect_line_with_curved(line_origin, line_dir, curved, seed, tol) {
            return Ok(pt);
        }
    }

    // General damped Gauss-Newton solver starting from `seed`.
    let mut p = seed;
    for _ in 0..32 {
        let mut residuals = Vec::with_capacity(surfaces.len());
        let mut normals = Vec::with_capacity(surfaces.len());
        let mut max_r = 0.0f64;

        for s in surfaces {
            let (r, n) = signed_distance_and_normal(s, p)?;
            max_r = max_r.max(r.abs());
            residuals.push(r);
            normals.push(n);
        }
        if max_r <= 1e-12 {
            return Ok(p);
        }

        // Normal equations: (J^T J + lambda I) dx = -J^T r.
        // Use adaptive Tikhonov damping so rank-1 / rank-2 cases (e.g., 1 or 2 surfaces)
        // still project cleanly along the surface normal(s) without singular 3x3 determinant.
        let mut ata_base = [[0.0f64; 3]; 3];
        let mut atb = [0.0f64; 3];
        for (r, n) in residuals.iter().zip(normals.iter()) {
            let nv = [n.x, n.y, n.z];
            for i in 0..3 {
                atb[i] -= nv[i] * r;
                for j in 0..3 {
                    ata_base[i][j] += nv[i] * nv[j];
                }
            }
        }
        let mut dx_opt = None;
        for lambda in [1e-12, 1e-6, 1e-3] {
            let mut ata = ata_base;
            for (i, row) in ata.iter_mut().enumerate() {
                row[i] += lambda;
            }
            if let Some(dx) = solve_3x3(ata, atb) {
                dx_opt = Some(dx);
                break;
            }
        }
        let Some(dx) = dx_opt else {
            break;
        };
        let step = Vector3::new(dx[0], dx[1], dx[2]);
        if step.length() <= 1e-14 {
            break;
        }
        p = p + step;
    }

    // Verify final residual on all incident surfaces.
    for s in surfaces {
        let (r, _) = signed_distance_and_normal(s, p)?;
        if r.abs() > tol.max(1e-5) {
            return Err(KernelError::Degenerate {
                what: "incident faces do not meet at a common vertex",
            });
        }
    }
    Ok(p)
}

fn solve_best_three_planes(planes: &[(Point3, Vector3)]) -> Option<Point3> {
    let mut best_det = 0.0f64;
    let mut best: Option<Point3> = None;

    for i in 0..planes.len() {
        for j in (i + 1)..planes.len() {
            for k in (j + 1)..planes.len() {
                let (o1, n1) = planes[i];
                let (o2, n2) = planes[j];
                let (o3, n3) = planes[k];
                let det = n1.cross(n2).dot(n3).abs();
                if det > best_det && det > 1e-10 {
                    let a = [[n1.x, n1.y, n1.z], [n2.x, n2.y, n2.z], [n3.x, n3.y, n3.z]];
                    let b = [
                        n1.dot(Vector3::from(o1)),
                        n2.dot(Vector3::from(o2)),
                        n3.dot(Vector3::from(o3)),
                    ];
                    if let Some(sol) = solve_3x3(a, b) {
                        best_det = det;
                        best = Some(Point3::new(sol[0], sol[1], sol[2]));
                    }
                }
            }
        }
    }
    best
}

fn best_two_plane_line(planes: &[(Point3, Vector3)]) -> Option<(Point3, Vector3)> {
    let mut best_sin = 0.0f64;
    let mut best: Option<(Point3, Vector3)> = None;
    for i in 0..planes.len() {
        for j in (i + 1)..planes.len() {
            let (o1, n1) = planes[i];
            let (o2, n2) = planes[j];
            let cross = n1.cross(n2);
            let sin = cross.length();
            if sin > best_sin
                && sin > 1e-10
                && let Some((p0, dir)) = intersect_two_planes(o1, n1, o2, n2)
            {
                best_sin = sin;
                best = Some((p0, dir));
            }
        }
    }
    best
}

fn intersect_two_planes(
    o1: Point3,
    n1: Vector3,
    o2: Point3,
    n2: Vector3,
) -> Option<(Point3, Vector3)> {
    let dir = n1.cross(n2).normalized()?;
    let d1 = n1.dot(Vector3::from(o1));
    let d2 = n2.dot(Vector3::from(o2));
    // Solve with third equation `dir . p = 0`
    let a = [
        [n1.x, n1.y, n1.z],
        [n2.x, n2.y, n2.z],
        [dir.x, dir.y, dir.z],
    ];
    let sol = solve_3x3(a, [d1, d2, 0.0])?;
    Some((Point3::new(sol[0], sol[1], sol[2]), dir))
}

fn intersect_line_with_curved(
    line_origin: Point3,
    line_dir: Vector3,
    surface: &SurfaceDef,
    seed: Point3,
    tol: f64,
) -> Option<Point3> {
    let d = line_dir.normalized()?;
    match surface {
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let ax = axis.normalized()?;
            let oc = line_origin - *origin;
            let d_perp = d - ax * d.dot(ax);
            let oc_perp = oc - ax * oc.dot(ax);
            let a = d_perp.dot(d_perp);
            if a <= 1e-14 {
                return None;
            }
            let b = 2.0 * d_perp.dot(oc_perp);
            let c = oc_perp.dot(oc_perp) - radius * radius;
            let disc = b * b - 4.0 * a * c;
            if disc < -tol {
                return None;
            }
            let sqrt_d = disc.max(0.0).sqrt();
            let t1 = (-b - sqrt_d) / (2.0 * a);
            let t2 = (-b + sqrt_d) / (2.0 * a);
            let p1 = line_origin + d * t1;
            let p2 = line_origin + d * t2;
            Some(if p1.distance(seed) <= p2.distance(seed) {
                p1
            } else {
                p2
            })
        }
        SurfaceDef::Sphere { centre, radius } => {
            let oc = line_origin - *centre;
            let b = 2.0 * d.dot(oc);
            let c = oc.dot(oc) - radius * radius;
            let disc = b * b - 4.0 * c;
            if disc < -tol {
                return None;
            }
            let sqrt_d = disc.max(0.0).sqrt();
            let t1 = (-b - sqrt_d) / 2.0;
            let t2 = (-b + sqrt_d) / 2.0;
            let p1 = line_origin + d * t1;
            let p2 = line_origin + d * t2;
            Some(if p1.distance(seed) <= p2.distance(seed) {
                p1
            } else {
                p2
            })
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let ax = axis.normalized()?;
            let oc = line_origin - *apex;
            let d_ax = d.dot(ax);
            let oc_ax = oc.dot(ax);
            let d_perp = d - ax * d_ax;
            let oc_perp = oc - ax * oc_ax;
            let s2 = slope * slope;
            let a = d_perp.dot(d_perp) - s2 * d_ax * d_ax;
            let b = 2.0 * (d_perp.dot(oc_perp) - s2 * d_ax * oc_ax);
            let c = oc_perp.dot(oc_perp) - s2 * oc_ax * oc_ax;
            if a.abs() <= 1e-14 {
                if b.abs() <= 1e-14 {
                    return None;
                }
                return Some(line_origin + d * (-c / b));
            }
            let disc = b * b - 4.0 * a * c;
            if disc < -tol {
                return None;
            }
            let sqrt_d = disc.max(0.0).sqrt();
            let t1 = (-b - sqrt_d) / (2.0 * a);
            let t2 = (-b + sqrt_d) / (2.0 * a);
            let p1 = line_origin + d * t1;
            let p2 = line_origin + d * t2;
            let valid1 = *slope * (p1 - *apex).dot(ax) > 0.0;
            let valid2 = *slope * (p2 - *apex).dot(ax) > 0.0;
            match (valid1, valid2) {
                (true, true) => Some(if p1.distance(seed) <= p2.distance(seed) {
                    p1
                } else {
                    p2
                }),
                (true, false) => Some(p1),
                (false, true) => Some(p2),
                (false, false) => None,
            }
        }
        _ => None,
    }
}

fn signed_distance_and_normal(
    surface: &SurfaceDef,
    point: Point3,
) -> Result<(f64, Vector3), KernelError> {
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let n = normal.normalized().ok_or(KernelError::Degenerate {
                what: "zero plane normal",
            })?;
            Ok(((point - *origin).dot(n), n))
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let ax = axis.normalized().ok_or(KernelError::Degenerate {
                what: "zero cylinder axis",
            })?;
            let off = point - *origin;
            let radial = off - ax * off.dot(ax);
            let r = radial.length();
            let n = radial.normalized().unwrap_or_else(|| CurveDef::basis(ax).0);
            Ok((r - *radius, n))
        }
        SurfaceDef::Sphere { centre, radius } => {
            let off = point - *centre;
            let r = off.length();
            let n = off.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
            Ok((r - *radius, n))
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let ax = axis.normalized().ok_or(KernelError::Degenerate {
                what: "zero cone axis",
            })?;
            let off = point - *apex;
            let along = off.dot(ax);
            let radial_vec = off - ax * along;
            let r = radial_vec.length();
            let radial_dir = radial_vec
                .normalized()
                .unwrap_or_else(|| CurveDef::basis(ax).0);
            let inv_norm = 1.0 / (1.0 + slope * slope).sqrt();
            let dist = (r - slope * along) * inv_norm;
            let n = (radial_dir - ax * *slope)
                .normalized()
                .unwrap_or(radial_dir);
            Ok((dist, n))
        }
        _ => Err(unsupported(
            "surface kind is outside the direct modeling closure",
        )),
    }
}

fn solve_3x3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if det.abs() <= 1e-14 || !det.is_finite() {
        return None;
    }
    let inv = 1.0 / det;
    let x0 = (b[0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (b[1] * a[2][2] - a[1][2] * b[2])
        + a[0][2] * (b[1] * a[2][1] - a[1][1] * b[2]))
        * inv;
    let x1 = (a[0][0] * (b[1] * a[2][2] - a[1][2] * b[2])
        - b[0] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * b[2] - b[1] * a[2][0]))
        * inv;
    let x2 = (a[0][0] * (a[1][1] * b[2] - b[1] * a[2][1])
        - a[0][1] * (a[1][0] * b[2] - b[1] * a[2][0])
        + b[0] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]))
        * inv;
    Some([x0, x1, x2])
}

// -------------------------------------------------------------------------------------------------
// Edge curve recomputation
// -------------------------------------------------------------------------------------------------

fn recompute_seam_curve(
    surface: &SurfaceDef,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
) -> Result<CurveDef, KernelError> {
    match (surface, old_curve) {
        (SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. }, CurveDef::Line { .. }) => {
            Ok(CurveDef::line(p0, p1))
        }
        (SurfaceDef::Sphere { centre, radius }, _) => {
            let r0 = Vector3::from(p0) - Vector3::from(*centre);
            let r1 = Vector3::from(p1) - Vector3::from(*centre);
            let normal = r0
                .cross(r1)
                .normalized()
                .or_else(|| r0.normalized().map(|dir| CurveDef::basis(dir).0))
                .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
            Ok(CurveDef::arc_between(
                *centre, normal, *radius, p0, p1, true,
            ))
        }
        _ => Ok(CurveDef::line(p0, p1)),
    }
}

fn recompute_edge_curve(
    s_a: &SurfaceDef,
    s_b: &SurfaceDef,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    match (s_a, s_b) {
        (SurfaceDef::Plane { .. }, SurfaceDef::Plane { .. }) => Ok(CurveDef::line(p0, p1)),
        (
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
            SurfaceDef::Cylinder {
                origin: c_orig,
                axis: c_ax,
                radius,
            },
        )
        | (
            SurfaceDef::Cylinder {
                origin: c_orig,
                axis: c_ax,
                radius,
            },
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
        ) => intersect_plane_cylinder(
            *p_orig,
            *p_norm,
            *c_orig,
            *c_ax,
            *radius,
            old_curve,
            p0,
            p1,
            is_closed_edge,
            tol,
        ),
        (
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
            SurfaceDef::Cone { apex, axis, slope },
        )
        | (
            SurfaceDef::Cone { apex, axis, slope },
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
        ) => intersect_plane_cone(
            *p_orig,
            *p_norm,
            *apex,
            *axis,
            *slope,
            old_curve,
            p0,
            p1,
            is_closed_edge,
            tol,
        ),
        (
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
            SurfaceDef::Sphere { centre, radius },
        )
        | (
            SurfaceDef::Sphere { centre, radius },
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
        ) => intersect_plane_sphere(
            *p_orig,
            *p_norm,
            *centre,
            *radius,
            old_curve,
            p0,
            p1,
            is_closed_edge,
            tol,
        ),
        (
            SurfaceDef::Cylinder {
                origin: o1,
                axis: a1,
                radius: r1,
            },
            SurfaceDef::Cylinder {
                origin: o2,
                axis: a2,
                radius: r2,
            },
        ) => {
            // Parallel or coaxial cylinders meet along vertical lines.
            let ax1 = a1.normalized().ok_or(KernelError::Degenerate {
                what: "zero cylinder axis",
            })?;
            let ax2 = a2.normalized().ok_or(KernelError::Degenerate {
                what: "zero cylinder axis",
            })?;
            if ax1.cross(ax2).length() <= 1e-6 && !is_closed_edge {
                let _ = (o1, o2, r1, r2);
                Ok(CurveDef::line(p0, p1))
            } else {
                Err(unsupported(
                    "non-parallel cylinder-cylinder edge recomputation is outside this closure",
                ))
            }
        }
        (
            SurfaceDef::Sphere {
                centre: c1,
                radius: r1,
            },
            SurfaceDef::Sphere {
                centre: c2,
                radius: r2,
            },
        ) => {
            if c1.distance(*c2) <= tol && (r1 - r2).abs() <= tol && is_closed_edge {
                let (normal, start, span) = match old_curve {
                    CurveDef::Circle {
                        normal,
                        start,
                        span,
                        ..
                    } => (*normal, *start, *span),
                    _ => (Vector3::new(0.0, 0.0, 1.0), 0.0, std::f64::consts::TAU),
                };
                Ok(CurveDef::Circle {
                    centre: *c1,
                    normal,
                    radius: *r1,
                    start,
                    span,
                })
            } else {
                Err(unsupported(
                    "distinct sphere-sphere edge recomputation is outside this closure",
                ))
            }
        }
        _ => recompute_edge_curve_via_ssi(s_a, s_b, p0, p1, is_closed_edge, tol),
    }
}

fn recompute_edge_curve_via_ssi(
    s_a: &SurfaceDef,
    s_b: &SurfaceDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    if is_closed_edge {
        return Err(unsupported(
            "closed-loop SSI edge recomputation is outside this closure",
        ));
    }
    let dom_a = surface_domain_around_points(s_a, p0, p1);
    let dom_b = surface_domain_around_points(s_b, p0, p1);
    let tolerance = Tolerance {
        linear: tol.max(1e-7),
        angular: 1e-6,
        ..Tolerance::default()
    };
    let outcome = ssi::intersect_surfaces(s_a, dom_a, s_b, dom_b, tolerance).map_err(|_| {
        unsupported("surface pair intersection is outside the direct modeling closure")
    })?;
    let SsiOutcome::Transverse { branches } = outcome else {
        return Err(unsupported(
            "surface pair intersection did not produce a transverse branch",
        ));
    };

    let endpoint_tol = (tol * 25.0).max(1e-4);
    for branch in &branches {
        let t0 = closest_param_on_nurbs(&branch.curve_3d, p0);
        let t1 = closest_param_on_nurbs(&branch.curve_3d, p1);
        if branch.curve_3d.point_at(t0).distance(p0) <= endpoint_tol
            && branch.curve_3d.point_at(t1).distance(p1) <= endpoint_tol
            && let Some(trimmed) = trim_nurbs_curve_between(&branch.curve_3d, t0, t1)
        {
            return Ok(CurveDef::Nurbs(trimmed));
        }
    }

    Err(unsupported(
        "surface pair intersection is outside the direct modeling closure",
    ))
}

fn surface_domain_around_points(surface: &SurfaceDef, p0: Point3, p1: Point3) -> Domain {
    if let SurfaceDef::Nurbs(ns) = surface {
        let ([u0, u1], [v0, v1]) = ns.domain();
        return Domain::new(u0, u1, v0, v1);
    }
    let (u0, v0) = parameters(surface, p0).unwrap_or((0.0, 0.0));
    let (u1, v1) = parameters(surface, p1).unwrap_or((1.0, 1.0));
    let u_min = u0.min(u1);
    let u_max = u0.max(u1);
    let v_min = v0.min(v1);
    let v_max = v0.max(v1);
    let u_pad = ((u_max - u_min) * 0.5).max(0.5);
    let v_pad = ((v_max - v_min) * 0.5).max(0.5);
    Domain::new(u_min - u_pad, u_max + u_pad, v_min - v_pad, v_max + v_pad)
}

fn closest_param_on_nurbs(curve: &NurbsCurve, target: Point3) -> f64 {
    let [low, high] = curve.domain();
    let samples = 64usize;
    let mut best_t = low;
    let mut best_d2 = f64::INFINITY;
    for i in 0..=samples {
        let t = low + (high - low) * (i as f64 / samples as f64);
        let d2 = curve.point_at(t).distance(target);
        if d2 < best_d2 {
            best_d2 = d2;
            best_t = t;
        }
    }
    let mut step = (high - low) / (samples as f64);
    for _ in 0..24 {
        let left = (best_t - step).max(low);
        let right = (best_t + step).min(high);
        let dl = curve.point_at(left).distance(target);
        let dr = curve.point_at(right).distance(target);
        if dl < best_d2 {
            best_d2 = dl;
            best_t = left;
        }
        if dr < best_d2 {
            best_d2 = dr;
            best_t = right;
        }
        step *= 0.5;
    }
    best_t
}

fn trim_nurbs_curve_between(curve: &NurbsCurve, t0: f64, t1: f64) -> Option<NurbsCurve> {
    let [low, high] = curve.domain();
    let (a, b, reversed) = if t0 <= t1 {
        (t0, t1, false)
    } else {
        (t1, t0, true)
    };
    if (b - a).abs() <= 1e-12 {
        return None;
    }
    let mut seg = curve.clone();
    if b < high - 1e-12 {
        seg = nurbs_ops::split_curve(&seg, b).ok()?.0;
    }
    if a > low + 1e-12 {
        seg = nurbs_ops::split_curve(&seg, a).ok()?.1;
    }
    if reversed {
        let mut pts = seg.control.clone();
        pts.reverse();
        let mut weights = seg.weights.clone();
        weights.reverse();
        let k_low = seg.knots[0];
        let k_high = seg.knots[seg.knots.len() - 1];
        let mut knots: Vec<f64> = seg
            .knots
            .iter()
            .rev()
            .map(|&k| k_low + k_high - k)
            .collect();
        if let Some(first) = knots.first_mut() {
            *first = k_low;
        }
        if let Some(last) = knots.last_mut() {
            *last = k_high;
        }
        seg = NurbsCurve::new(seg.degree, pts, weights, knots).ok()?;
    }
    Some(seg)
}

#[allow(clippy::too_many_arguments)]
fn intersect_plane_cylinder(
    p_orig: Point3,
    p_norm: Vector3,
    c_orig: Point3,
    c_ax: Vector3,
    radius: f64,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    let pn = p_norm.normalized().ok_or(KernelError::Degenerate {
        what: "zero plane normal",
    })?;
    let ax = c_ax.normalized().ok_or(KernelError::Degenerate {
        what: "zero cylinder axis",
    })?;
    let cos_phi = pn.dot(ax);

    if cos_phi.abs() <= 1e-9 {
        // Plane parallel to cylinder axis -> straight line(s).
        if is_closed_edge {
            return Err(KernelError::Degenerate {
                what: "closed edge cannot lie on plane-parallel cylinder intersection",
            });
        }
        return Ok(CurveDef::line(p0, p1));
    }

    if (cos_phi.abs() - 1.0).abs() <= 1e-9 {
        // Plane perpendicular to cylinder axis -> circle.
        let along = (p_orig - c_orig).dot(ax);
        let centre = c_orig + ax * along;
        let old_normal = match old_curve {
            CurveDef::Circle { normal, .. } => *normal,
            _ => pn,
        };
        if is_closed_edge {
            let (start, span) = match old_curve {
                CurveDef::Circle { start, span, .. } => (*start, *span),
                _ => (0.0, std::f64::consts::TAU),
            };
            return Ok(CurveDef::Circle {
                centre,
                normal: old_normal,
                radius,
                start,
                span,
            });
        }
        let ccw = match old_curve {
            CurveDef::Circle { span, .. } => *span >= 0.0,
            _ => true,
        };
        return Ok(CurveDef::arc_between(
            centre, old_normal, radius, p0, p1, ccw,
        ));
    }

    // Oblique plane-cylinder intersection -> ellipse.
    let along = (p_orig - c_orig).dot(pn) / cos_phi;
    let centre = c_orig + ax * along;
    let minor = radius;
    let major = radius / cos_phi.abs();
    let x_axis = (ax - pn * cos_phi)
        .normalized()
        .unwrap_or_else(|| CurveDef::basis(pn).0);
    let old_normal = match old_curve {
        CurveDef::Ellipse { normal, .. } | CurveDef::Circle { normal, .. } => *normal,
        _ => pn,
    };
    let ellipse_normal = if old_normal.dot(pn) >= 0.0 {
        pn
    } else {
        pn * -1.0
    };
    let y_axis = ellipse_normal.cross(x_axis);
    let angle_of = |pt: Point3| {
        let off = pt - centre;
        (off.dot(y_axis) / minor).atan2(off.dot(x_axis) / major)
    };
    let (start, span) = if is_closed_edge {
        let old_span = match old_curve {
            CurveDef::Ellipse { span, .. } | CurveDef::Circle { span, .. } => *span,
            _ => std::f64::consts::TAU,
        };
        let span = if old_span < 0.0 {
            -std::f64::consts::TAU
        } else {
            std::f64::consts::TAU
        };
        (angle_of(p0), span)
    } else {
        let ccw = match old_curve {
            CurveDef::Ellipse { span, .. } | CurveDef::Circle { span, .. } => *span >= 0.0,
            _ => true,
        };
        let start = angle_of(p0);
        let end = angle_of(p1);
        let mut span = end - start;
        if ccw {
            while span <= 0.0 {
                span += std::f64::consts::TAU;
            }
        } else {
            while span >= 0.0 {
                span -= std::f64::consts::TAU;
            }
        }
        (start, span)
    };
    let _ = tol;
    Ok(CurveDef::Ellipse {
        centre,
        normal: ellipse_normal,
        x_axis,
        major,
        minor,
        start,
        span,
    })
}

#[allow(clippy::too_many_arguments)]
fn intersect_plane_cone(
    p_orig: Point3,
    p_norm: Vector3,
    apex: Point3,
    axis: Vector3,
    slope: f64,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    let pn = p_norm.normalized().ok_or(KernelError::Degenerate {
        what: "zero plane normal",
    })?;
    let ax = axis.normalized().ok_or(KernelError::Degenerate {
        what: "zero cone axis",
    })?;
    let cos_phi = pn.dot(ax);
    if (cos_phi.abs() - 1.0).abs() > 1e-9 {
        return Err(unsupported(
            "non-perpendicular plane-cone intersection is outside this closure",
        ));
    }
    let along = (p_orig - apex).dot(ax);
    let radius = slope * along;
    if !radius.is_finite() || radius <= tol {
        return Err(KernelError::Degenerate {
            what: "plane intersects cone at or beyond apex",
        });
    }
    let centre = apex + ax * along;
    let old_normal = match old_curve {
        CurveDef::Circle { normal, .. } => *normal,
        _ => pn,
    };
    if is_closed_edge {
        let (start, span) = match old_curve {
            CurveDef::Circle { start, span, .. } => (*start, *span),
            _ => (0.0, std::f64::consts::TAU),
        };
        return Ok(CurveDef::Circle {
            centre,
            normal: old_normal,
            radius,
            start,
            span,
        });
    }
    let ccw = match old_curve {
        CurveDef::Circle { span, .. } => *span >= 0.0,
        _ => true,
    };
    Ok(CurveDef::arc_between(
        centre, old_normal, radius, p0, p1, ccw,
    ))
}

#[allow(clippy::too_many_arguments)]
fn intersect_plane_sphere(
    p_orig: Point3,
    p_norm: Vector3,
    centre: Point3,
    radius: f64,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    let pn = p_norm.normalized().ok_or(KernelError::Degenerate {
        what: "zero plane normal",
    })?;
    let d = (p_orig - centre).dot(pn);
    let r2 = radius * radius - d * d;
    if r2 <= tol * tol {
        return Err(KernelError::Degenerate {
            what: "plane misses or is tangent to sphere",
        });
    }
    let circle_r = r2.sqrt();
    let circle_centre = centre + pn * d;
    let old_normal = match old_curve {
        CurveDef::Circle { normal, .. } => *normal,
        _ => pn,
    };
    if is_closed_edge {
        let (start, span) = match old_curve {
            CurveDef::Circle { start, span, .. } => (*start, *span),
            _ => (0.0, std::f64::consts::TAU),
        };
        return Ok(CurveDef::Circle {
            centre: circle_centre,
            normal: old_normal,
            radius: circle_r,
            start,
            span,
        });
    }
    let ccw = match old_curve {
        CurveDef::Circle { span, .. } => *span >= 0.0,
        _ => true,
    };
    Ok(CurveDef::arc_between(
        circle_centre,
        old_normal,
        circle_r,
        p0,
        p1,
        ccw,
    ))
}

fn update_face_domains(body: &mut Body, face_ids: &BTreeSet<EntityId>) {
    let surfaces = body.surfaces.clone();
    let curves = body.curves.clone();
    let edges: BTreeMap<EntityId, Edge> = body.edges.iter().map(|e| (e.id, e.clone())).collect();

    for shell in &mut body.shells {
        for face in &mut shell.faces {
            if !face_ids.contains(&face.id) || face.domain.is_none() {
                continue;
            }
            let Some(surface) = surfaces.get(face.surface.0) else {
                continue;
            };
            let mut u_min = f64::INFINITY;
            let mut u_max = f64::NEG_INFINITY;
            let mut v_min = f64::INFINITY;
            let mut v_max = f64::NEG_INFINITY;

            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if let Some(pcurve) = &coedge.pcurve {
                        for step in 0..=8 {
                            let uv = pcurve.point_at(step as f64 / 8.0);
                            u_min = u_min.min(uv.x);
                            u_max = u_max.max(uv.x);
                            v_min = v_min.min(uv.y);
                            v_max = v_max.max(uv.y);
                        }
                    } else if let Some(edge) = edges.get(&coedge.edge)
                        && let Some(curve) = curves.get(edge.curve.0)
                    {
                        for step in 0..=8 {
                            if let Some((u, v)) =
                                parameters(surface, curve.point_at(step as f64 / 8.0))
                            {
                                u_min = u_min.min(u);
                                u_max = u_max.max(u);
                                v_min = v_min.min(v);
                                v_max = v_max.max(v);
                            }
                        }
                    }
                }
            }

            if u_min.is_finite() && u_max > u_min && v_min.is_finite() && v_max > v_min {
                face.domain = Some(Domain::new(u_min, u_max, v_min, v_max));
            }
        }
    }
}

// -------------------------------------------------------------------------------------------------
// delete_faces strategies
// -------------------------------------------------------------------------------------------------

fn delete_whole_shell(body: &Body, deleted: &BTreeSet<EntityId>) -> Result<Body, KernelError> {
    let mut out = body.clone();
    out.sweep = None;
    for shell in &mut out.shells {
        shell.faces.retain(|f| !deleted.contains(&f.id));
    }
    out.shells.retain(|s| !s.faces.is_empty());
    prune_unreferenced_entities(&mut out);
    validate_body(&out)?;
    Ok(out)
}

fn is_internal_loop(face: &Face, loop_index: usize) -> bool {
    if face.states_holes() {
        face.loops[loop_index].internal
    } else {
        loop_index > 0
    }
}

fn can_close_via_internal_loops(
    body: &Body,
    deleted: &BTreeSet<EntityId>,
    boundary_edges: &BTreeSet<EntityId>,
) -> bool {
    let mut touched_any = false;
    for shell in &body.shells {
        for face in &shell.faces {
            if deleted.contains(&face.id) {
                continue;
            }
            for (idx, loop_) in face.loops.iter().enumerate() {
                let has_boundary = loop_
                    .coedges
                    .iter()
                    .any(|c| boundary_edges.contains(&c.edge));
                if !has_boundary {
                    continue;
                }
                if !is_internal_loop(face, idx) {
                    return false;
                }
                if !loop_
                    .coedges
                    .iter()
                    .all(|c| boundary_edges.contains(&c.edge))
                {
                    return false;
                }
                touched_any = true;
            }
        }
    }
    touched_any
}

fn close_via_internal_loops(
    body: &Body,
    deleted: &BTreeSet<EntityId>,
    boundary_edges: &BTreeSet<EntityId>,
) -> Result<Body, KernelError> {
    let mut out = body.clone();
    out.sweep = None;
    for shell in &mut out.shells {
        shell.faces.retain(|f| !deleted.contains(&f.id));
        for face in &mut shell.faces {
            let states = face.states_holes();
            let mut kept_loops = Vec::with_capacity(face.loops.len());
            for (idx, loop_) in face.loops.iter().enumerate() {
                let is_hole = if states { loop_.internal } else { idx > 0 };
                let is_deleted_boundary = is_hole
                    && loop_
                        .coedges
                        .iter()
                        .all(|c| boundary_edges.contains(&c.edge));
                if !is_deleted_boundary {
                    kept_loops.push(loop_.clone());
                }
            }
            face.loops = kept_loops;
        }
    }
    out.shells.retain(|s| !s.faces.is_empty());
    prune_unreferenced_entities(&mut out);
    validate_body(&out)?;
    Ok(out)
}

fn close_outer_gap(
    body: &Body,
    deleted: &BTreeSet<EntityId>,
    boundary_edges: &BTreeSet<EntityId>,
    adj: &Adjacency,
) -> Result<Body, KernelError> {
    // Collect surviving faces adjacent to `boundary_edges`.
    let mut surviving_neighbors: BTreeSet<EntityId> = BTreeSet::new();
    for eid in boundary_edges {
        if let Some(faces) = adj.edge_faces.get(eid) {
            for fid in faces {
                if !deleted.contains(fid) {
                    surviving_neighbors.insert(*fid);
                }
            }
        }
    }

    // Try Case 2A: Corner-like deletion (all surviving neighbors meet at one single point `v*`).
    // For example, deleting a triangular corner chamfer where 3 surviving faces meet at 1 corner.
    if surviving_neighbors.len() >= 3
        && can_collapse_to_single_vertex(body, &surviving_neighbors, adj, boundary_edges)
        && let Ok(closed) =
            try_close_corner_gap(body, deleted, boundary_edges, &surviving_neighbors)
    {
        return Ok(closed);
    }

    // Try Case 2B: Edge-chamfer / bevel deletion (4 surviving neighbors: 2 bridge faces + 2 cap faces).
    if surviving_neighbors.len() == 4
        && let Ok(closed) =
            try_close_edge_chamfer_gap(body, deleted, boundary_edges, &surviving_neighbors, adj)
    {
        return Ok(closed);
    }

    Err(unsupported(
        "delete_faces cannot unambiguously close this face set with surviving neighbors",
    ))
}

fn can_collapse_to_single_vertex(
    body: &Body,
    surviving_neighbors: &BTreeSet<EntityId>,
    adj: &Adjacency,
    boundary_edges: &BTreeSet<EntityId>,
) -> bool {
    // In a corner chamfer, each surviving neighbor has exactly 1 boundary edge,
    // and no two boundary edges are opposite sides of a 4-sided chamfer.
    let mut count_per_face: BTreeMap<EntityId, usize> = BTreeMap::new();
    for eid in boundary_edges {
        if let Some(faces) = adj.edge_faces.get(eid) {
            for fid in faces {
                if surviving_neighbors.contains(fid) {
                    *count_per_face.entry(*fid).or_default() += 1;
                }
            }
        }
    }
    let _ = body;
    count_per_face.values().all(|&c| c == 1) && surviving_neighbors.len() >= 3
}

fn try_close_corner_gap(
    body: &Body,
    deleted: &BTreeSet<EntityId>,
    boundary_edges: &BTreeSet<EntityId>,
    surviving_neighbors: &BTreeSet<EntityId>,
) -> Result<Body, KernelError> {
    let mut neighbor_surfaces = Vec::with_capacity(surviving_neighbors.len());
    let mut seed = Point3::new(0.0, 0.0, 0.0);
    let mut boundary_vertices: BTreeSet<EntityId> = BTreeSet::new();
    for eid in boundary_edges {
        if let Some(edge) = body.edge(*eid) {
            boundary_vertices.insert(edge.vertices[0]);
            boundary_vertices.insert(edge.vertices[1]);
        }
    }
    for vid in &boundary_vertices {
        if let Some(v) = body.vertex(*vid) {
            seed = seed + Vector3::from(v.point);
        }
    }
    let count = boundary_vertices.len().max(1) as f64;
    seed = Point3::new(seed.x / count, seed.y / count, seed.z / count);

    for fid in surviving_neighbors {
        let face = find_face(body, *fid)?;
        let surf = body
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing surface",
            })?;
        neighbor_surfaces.push(surf.clone());
    }

    let corner_pt = solve_vertex_intersection(seed, &neighbor_surfaces, body.tolerance.linear)?;

    let mut out = body.clone();
    out.sweep = None;

    let mut builder = next_builder(&out);
    let corner_vid = builder.id();
    let max_tol = out
        .vertices
        .iter()
        .filter(|v| boundary_vertices.contains(&v.id))
        .fold(out.tolerance, |acc, v| {
            if v.tolerance.linear > acc.linear {
                v.tolerance
            } else {
                acc
            }
        });
    out.vertices.push(cadio_model::Vertex {
        id: corner_vid,
        point: corner_pt,
        tolerance: max_tol,
    });

    // Remove deleted faces and strip boundary_edges from surviving face loops.
    for shell in &mut out.shells {
        shell.faces.retain(|f| !deleted.contains(&f.id));
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                loop_.coedges.retain(|c| !boundary_edges.contains(&c.edge));
            }
        }
    }
    out.shells.retain(|s| !s.faces.is_empty());

    // Remap boundary vertices on surviving edges to `corner_vid` and recompute their curves.
    let mut touched_edges: BTreeSet<EntityId> = BTreeSet::new();
    for edge in &mut out.edges {
        if boundary_edges.contains(&edge.id) {
            continue;
        }
        let mut changed = false;
        for v in &mut edge.vertices {
            if boundary_vertices.contains(v) {
                *v = corner_vid;
                changed = true;
            }
        }
        if changed {
            touched_edges.insert(edge.id);
        }
    }

    recompute_touched_edges_and_pcurves(&mut out, &touched_edges, surviving_neighbors)?;
    prune_unreferenced_entities(&mut out);
    validate_body(&out)?;
    Ok(out)
}

fn try_close_edge_chamfer_gap(
    body: &Body,
    deleted: &BTreeSet<EntityId>,
    boundary_edges: &BTreeSet<EntityId>,
    surviving_neighbors: &BTreeSet<EntityId>,
    adj: &Adjacency,
) -> Result<Body, KernelError> {
    // Only single-face or connected strip with 4 boundary edges around a quad-like gap:
    // 2 opposite "bridge" faces (f_a, f_b) that will meet along a new edge, and 2 "cap" faces.
    if deleted.len() != 1 || boundary_edges.len() != 4 {
        return Err(unsupported("unsupported gap topology for delete_faces"));
    }
    let del_face_id = *deleted.iter().next().expect("non-empty");
    let del_face = find_face(body, del_face_id)?;
    if del_face.loops.len() != 1 || del_face.loops[0].coedges.len() != 4 {
        return Err(unsupported("unsupported gap loop for delete_faces"));
    }

    // Order the 4 surviving neighbor faces around the deleted face's loop.
    let mut ordered_edges: Vec<EntityId> = Vec::with_capacity(4);
    let mut ordered_neighbors: Vec<EntityId> = Vec::with_capacity(4);
    for coedge in &del_face.loops[0].coedges {
        ordered_edges.push(coedge.edge);
        let other = adj
            .edge_faces
            .get(&coedge.edge)
            .and_then(|fs| fs.iter().find(|&&f| f != del_face_id))
            .copied()
            .ok_or(KernelError::InvalidTopology {
                check: "missing neighbor face",
            })?;
        ordered_neighbors.push(other);
    }

    // Try pairing (0, 2) as bridge faces with (1, 3) as caps, and (1, 3) as bridges with (0, 2) as caps.
    let mut valid_candidates: Vec<Body> = Vec::new();
    for (bridge_i, bridge_j, cap_k, cap_l) in [(0, 2, 1, 3), (1, 3, 0, 2)] {
        let f_a = ordered_neighbors[bridge_i];
        let f_b = ordered_neighbors[bridge_j];
        let f_cap1 = ordered_neighbors[cap_k];
        let f_cap2 = ordered_neighbors[cap_l];

        let s_a = body.surface(find_face(body, f_a)?.surface).cloned();
        let s_b = body.surface(find_face(body, f_b)?.surface).cloned();
        let s_c1 = body.surface(find_face(body, f_cap1)?.surface).cloned();
        let s_c2 = body.surface(find_face(body, f_cap2)?.surface).cloned();
        let (Some(sa), Some(sb), Some(sc1), Some(sc2)) = (s_a, s_b, s_c1, s_c2) else {
            continue;
        };

        let edge_c1 = body
            .edge(ordered_edges[cap_k])
            .ok_or(KernelError::InvalidTopology {
                check: "missing cap edge",
            })?;
        let edge_c2 = body
            .edge(ordered_edges[cap_l])
            .ok_or(KernelError::InvalidTopology {
                check: "missing cap edge",
            })?;
        let seed1 = body
            .vertex(edge_c1.vertices[0])
            .map(|v| v.point)
            .unwrap_or(Point3::new(0.0, 0.0, 0.0));
        let seed2 = body
            .vertex(edge_c2.vertices[0])
            .map(|v| v.point)
            .unwrap_or(Point3::new(0.0, 0.0, 0.0));

        let Ok(v1_pt) =
            solve_vertex_intersection(seed1, &[sa.clone(), sb.clone(), sc1], body.tolerance.linear)
        else {
            continue;
        };
        let Ok(v2_pt) =
            solve_vertex_intersection(seed2, &[sa.clone(), sb.clone(), sc2], body.tolerance.linear)
        else {
            continue;
        };
        if v1_pt.distance(v2_pt) <= body.tolerance.linear {
            continue;
        }

        // Build the healed body candidate.
        let mut out = body.clone();
        out.sweep = None;
        let mut builder = next_builder(&out);

        let v1_id = builder.id();
        let v2_id = builder.id();
        out.vertices.push(cadio_model::Vertex {
            id: v1_id,
            point: v1_pt,
            tolerance: out.tolerance,
        });
        out.vertices.push(cadio_model::Vertex {
            id: v2_id,
            point: v2_pt,
            tolerance: out.tolerance,
        });

        let e_a = ordered_edges[bridge_i];
        let e_b = ordered_edges[bridge_j];
        let e_c1 = ordered_edges[cap_k];
        let e_c2 = ordered_edges[cap_l];

        let c1_verts: BTreeSet<EntityId> = edge_c1.vertices.into_iter().collect();
        let c2_verts: BTreeSet<EntityId> = edge_c2.vertices.into_iter().collect();

        // Determine orientation of the new bridge edge `e_new: v1 -> v2` on `f_a`.
        let new_curve = CurveDef::line(v1_pt, v2_pt);
        let new_cref = CurveRef(out.curves.len());
        out.curves.push(new_curve);
        let new_eid = builder.id();
        out.edges.push(Edge {
            id: new_eid,
            curve: new_cref,
            vertices: [v1_id, v2_id],
            tolerance: out.tolerance,
        });

        // Determine sense of `e_new` on `f_a` by checking which end of `e_a` is in `c1_verts`.
        let edge_a_obj = body.edge(e_a).expect("e_a");
        let mut sense_on_a = Sense::Forward;
        for shell in &out.shells {
            for face in &shell.faces {
                if face.id == f_a {
                    for loop_ in &face.loops {
                        for coedge in &loop_.coedges {
                            if coedge.edge == e_a {
                                let start_v = match coedge.sense {
                                    Sense::Forward => edge_a_obj.vertices[0],
                                    Sense::Reversed => edge_a_obj.vertices[1],
                                };
                                sense_on_a = if c1_verts.contains(&start_v) {
                                    Sense::Forward
                                } else {
                                    Sense::Reversed
                                };
                            }
                        }
                    }
                }
            }
        }
        let sense_on_b = sense_on_a.flipped();

        // Update faces: remove deleted face, replace `e_a`/`e_b` with `new_eid`, strip `e_c1`/`e_c2`.
        for shell in &mut out.shells {
            shell.faces.retain(|f| !deleted.contains(&f.id));
            for face in &mut shell.faces {
                for loop_ in &mut face.loops {
                    if face.id == f_a {
                        for coedge in &mut loop_.coedges {
                            if coedge.edge == e_a {
                                coedge.edge = new_eid;
                                coedge.sense = sense_on_a;
                                coedge.pcurve = None;
                            }
                        }
                    } else if face.id == f_b {
                        for coedge in &mut loop_.coedges {
                            if coedge.edge == e_b {
                                coedge.edge = new_eid;
                                coedge.sense = sense_on_b;
                                coedge.pcurve = None;
                            }
                        }
                    } else {
                        loop_.coedges.retain(|c| c.edge != e_c1 && c.edge != e_c2);
                    }
                }
            }
        }
        out.shells.retain(|s| !s.faces.is_empty());

        // Remap vertices on surviving edges.
        let mut touched_edges: BTreeSet<EntityId> = BTreeSet::new();
        touched_edges.insert(new_eid);
        for edge in &mut out.edges {
            if boundary_edges.contains(&edge.id) || edge.id == new_eid {
                continue;
            }
            let mut changed = false;
            for v in &mut edge.vertices {
                if c1_verts.contains(v) {
                    *v = v1_id;
                    changed = true;
                } else if c2_verts.contains(v) {
                    *v = v2_id;
                    changed = true;
                }
            }
            if changed {
                touched_edges.insert(edge.id);
            }
        }

        if recompute_touched_edges_and_pcurves(&mut out, &touched_edges, surviving_neighbors)
            .is_err()
        {
            continue;
        }
        prune_unreferenced_entities(&mut out);
        if validate_body(&out).is_err() {
            continue;
        }
        valid_candidates.push(out);
    }

    match valid_candidates.len() {
        1 => Ok(valid_candidates.pop().expect("one candidate")),
        0 => Err(unsupported(
            "delete_faces could not find a valid bridge pairing to close the gap",
        )),
        _ => Err(unsupported(
            "delete_faces is ambiguous: multiple valid bridge pairings close this gap",
        )),
    }
}

fn recompute_touched_edges_and_pcurves(
    out: &mut Body,
    touched_edges: &BTreeSet<EntityId>,
    affected_faces: &BTreeSet<EntityId>,
) -> Result<(), KernelError> {
    let vert_map: BTreeMap<EntityId, Point3> =
        out.vertices.iter().map(|v| (v.id, v.point)).collect();
    let adj = Adjacency::build(out);
    let mut face_surface_map: BTreeMap<EntityId, SurfaceRef> = BTreeMap::new();
    for shell in &out.shells {
        for face in &shell.faces {
            face_surface_map.insert(face.id, face.surface);
        }
    }

    let mut all_touched = touched_edges.clone();
    for edge in &out.edges {
        if all_touched.contains(&edge.id) || !adj.edge_faces.contains_key(&edge.id) {
            continue;
        }
        let p0 = vert_map[&edge.vertices[0]];
        let p1 = vert_map[&edge.vertices[1]];
        if let Some(c) = out.curve(edge.curve) {
            let tol = edge.tolerance.linear.max(out.tolerance.linear);
            if c.point_at(0.0).distance(p0) > tol || c.point_at(1.0).distance(p1) > tol {
                all_touched.insert(edge.id);
            }
        }
    }

    let mut updates: Vec<(usize, CurveDef)> = Vec::new();
    for (idx, edge) in out.edges.iter().enumerate() {
        if !all_touched.contains(&edge.id) {
            continue;
        }
        let faces = adj
            .edge_faces
            .get(&edge.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if faces.is_empty() {
            continue;
        }
        let p0 = vert_map[&edge.vertices[0]];
        let p1 = vert_map[&edge.vertices[1]];
        if edge.vertices[0] != edge.vertices[1] && p0.distance(p1) <= edge.tolerance.linear {
            return Err(KernelError::Degenerate {
                what: "edge collapsed during gap closure",
            });
        }
        let old_curve = out.curves[edge.curve.0].clone();
        let faces = adj
            .edge_faces
            .get(&edge.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let new_curve = if faces.len() >= 2 {
            let s_a = &out.surfaces[face_surface_map[&faces[0]].0];
            let s_b = &out.surfaces[face_surface_map[&faces[1]].0];
            recompute_edge_curve(
                s_a,
                s_b,
                &old_curve,
                p0,
                p1,
                edge.vertices[0] == edge.vertices[1],
                edge.tolerance.linear.max(out.tolerance.linear),
            )?
        } else {
            CurveDef::line(p0, p1)
        };
        if let (
            CurveDef::Line {
                direction: old_dir, ..
            },
            CurveDef::Line {
                direction: new_dir, ..
            },
        ) = (&old_curve, &new_curve)
            && old_dir.dot(*new_dir) < -0.5
        {
            return Err(KernelError::Degenerate {
                what: "gap closure inverted an adjacent edge",
            });
        }
        updates.push((idx, new_curve));
    }
    for (idx, curve) in updates {
        let cref = CurveRef(out.curves.len());
        out.curves.push(curve);
        out.edges[idx].curve = cref;
    }

    for shell in &mut out.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                for coedge in &mut loop_.coedges {
                    if all_touched.contains(&coedge.edge) {
                        coedge.pcurve = None;
                    }
                }
            }
        }
    }

    fill_pcurves(out);
    update_face_domains(out, affected_faces);
    Ok(())
}

fn next_builder(body: &Body) -> Builder {
    let mut max_id = body.id.value();
    for v in &body.vertices {
        max_id = max_id.max(v.id.value());
    }
    for e in &body.edges {
        max_id = max_id.max(e.id.value());
    }
    for s in &body.shells {
        for f in &s.faces {
            max_id = max_id.max(f.id.value());
        }
    }
    Builder::starting_at(max_id + 1)
}

fn prune_unreferenced_entities(body: &mut Body) {
    let mut used_edges: BTreeSet<EntityId> = BTreeSet::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    used_edges.insert(coedge.edge);
                }
            }
        }
    }
    body.edges.retain(|e| used_edges.contains(&e.id));

    let mut used_vertices: BTreeSet<EntityId> = BTreeSet::new();
    for edge in &body.edges {
        used_vertices.insert(edge.vertices[0]);
        used_vertices.insert(edge.vertices[1]);
    }
    body.vertices.retain(|v| used_vertices.contains(&v.id));
}

// -------------------------------------------------------------------------------------------------
// Topology evolution (face disappearance & neighbor re-intersection)
// -------------------------------------------------------------------------------------------------

/// Compute the signed area of `face`'s outer loop using `vertex_pts` projected onto the face's
/// outward normal at the loop centroid. Returns `None` for single-edge closed loops.
pub(crate) fn outer_loop_signed_area(
    body: &Body,
    face: &Face,
    vertex_pts: &BTreeMap<EntityId, Point3>,
) -> Option<f64> {
    let outer = face.loops.first()?;
    if outer.coedges.len() < 2 {
        return None;
    }
    let mut pts: Vec<Point3> = Vec::with_capacity(outer.coedges.len());
    let mut seen_vids: BTreeSet<EntityId> = BTreeSet::new();
    for coedge in &outer.coedges {
        let edge = body.edge(coedge.edge)?;
        if edge.vertices[0] == edge.vertices[1] {
            return None;
        }
        let vid = match coedge.sense {
            Sense::Forward => edge.vertices[0],
            Sense::Reversed => edge.vertices[1],
        };
        if !seen_vids.insert(vid) {
            return None;
        }
        pts.push(*vertex_pts.get(&vid)?);
    }
    if pts.len() < 3 {
        return None;
    }
    let n = pts.len() as f64;
    let centroid = pts.iter().fold(Vector3::new(0.0, 0.0, 0.0), |acc, p| {
        acc + Vector3::from(*p)
    }) * (1.0 / n);
    let surface = body.surface(face.surface)?;
    let (u, v) = parameters(surface, Point3::new(centroid.x, centroid.y, centroid.z))?;
    let mut normal = surface.eval(u, v).normal.normalized()?;
    if face.sense == Sense::Reversed {
        normal = normal * -1.0;
    }

    let origin = pts[0];
    let mut area_vec = Vector3::new(0.0, 0.0, 0.0);
    for i in 1..pts.len() - 1 {
        let a = pts[i] - origin;
        let b = pts[i + 1] - origin;
        area_vec = area_vec + a.cross(b);
    }
    Some(0.5 * area_vec.dot(normal))
}

/// Detect faces in `working_body` whose outer loop area is `<= 0` (within `tol^2`), or whose
/// outer-loop edges all inverted `(v'_1 - v'_0) . (v_1 - v_0) < 0` or shrank `<= tol`.
pub(crate) fn detect_collapsed_faces(
    orig_body: &Body,
    working_body: &Body,
    new_vertex_pts: &BTreeMap<EntityId, Point3>,
    tol: f64,
) -> BTreeSet<EntityId> {
    let orig_pts: BTreeMap<EntityId, Point3> =
        orig_body.vertices.iter().map(|v| (v.id, v.point)).collect();
    let orig_faces: BTreeMap<EntityId, &Face> = orig_body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .map(|f| (f.id, f))
        .collect();
    let area_tol = tol * tol;
    let mut collapsed = BTreeSet::new();

    for shell in &working_body.shells {
        for face in &shell.faces {
            if matches!(
                working_body.surface(face.surface),
                Some(SurfaceDef::Torus { .. } | SurfaceDef::Sphere { .. })
            ) {
                continue;
            }
            if let Some(new_area) = outer_loop_signed_area(working_body, face, new_vertex_pts) {
                let orig_area = orig_faces
                    .get(&face.id)
                    .and_then(|of| outer_loop_signed_area(orig_body, of, &orig_pts));
                let area_collapsed = match orig_area {
                    Some(oa) if oa.abs() > area_tol => {
                        new_area.abs() <= area_tol || new_area * oa <= 0.0
                    }
                    _ => new_area.abs() <= area_tol,
                };
                if area_collapsed {
                    collapsed.insert(face.id);
                    continue;
                }
            }
            let Some(outer) = face.loops.first() else {
                continue;
            };
            if outer.coedges.len() < 2 {
                continue;
            }
            let mut open_edges = 0usize;
            let mut bad_edges = 0usize;
            for coedge in &outer.coedges {
                let Some(edge) = working_body.edge(coedge.edge) else {
                    continue;
                };
                if edge.vertices[0] == edge.vertices[1] {
                    continue;
                }
                open_edges += 1;
                let (Some(&p0_new), Some(&p1_new)) = (
                    new_vertex_pts.get(&edge.vertices[0]),
                    new_vertex_pts.get(&edge.vertices[1]),
                ) else {
                    continue;
                };
                let d_new = p1_new - p0_new;
                if d_new.length() <= tol {
                    bad_edges += 1;
                    continue;
                }
                if let (Some(&p0_old), Some(&p1_old)) = (
                    orig_pts.get(&edge.vertices[0]),
                    orig_pts.get(&edge.vertices[1]),
                ) {
                    let d_old = p1_old - p0_old;
                    if d_new.dot(d_old) < 0.0 {
                        bad_edges += 1;
                    }
                }
            }
            if open_edges >= 2 && bad_edges == open_edges {
                collapsed.insert(face.id);
            }
        }
    }
    collapsed
}

/// Evolve topology after carrier surfaces in `out` have been updated for `edited_faces`.
///
/// Computes tentative 3-face vertices, detects collapsed/inverted faces, removes them via
/// `delete_faces`-style rewiring, re-intersects newly-adjacent surviving faces, iterates until
/// all loops are positive/valid, rebuilds `PCurve`s, and validates.
pub(crate) fn evolve_topology_after_surface_edits(
    orig_body: &Body,
    mut out: Body,
    edited_faces: &BTreeSet<EntityId>,
    rigid_translation: Option<Vector3>,
    initial_vertex_pts: Option<&BTreeMap<EntityId, Point3>>,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let mut current_edited = edited_faces.clone();
    let max_iters = out.face_count().max(1);
    let mut final_vertex_positions: BTreeMap<EntityId, Point3> = BTreeMap::new();
    let mut final_affected_edges: BTreeSet<EntityId> = BTreeSet::new();
    let mut final_affected_faces: BTreeSet<EntityId> = current_edited.clone();

    for iter in 0..=max_iters {
        let adj = Adjacency::build(&out);
        let mut face_surface_map: BTreeMap<EntityId, SurfaceRef> = BTreeMap::new();
        for shell in &out.shells {
            for face in &shell.faces {
                face_surface_map.insert(face.id, face.surface);
            }
        }

        let mut affected_edges: BTreeSet<EntityId> = BTreeSet::new();
        let mut affected_vertices: BTreeSet<EntityId> = BTreeSet::new();
        for edge in &out.edges {
            let faces = adj
                .edge_faces
                .get(&edge.id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if faces.iter().any(|f| current_edited.contains(f)) {
                affected_edges.insert(edge.id);
                affected_vertices.insert(edge.vertices[0]);
                affected_vertices.insert(edge.vertices[1]);
            }
        }
        for (vid, vfaces) in &adj.vertex_faces {
            if vfaces.iter().any(|f| current_edited.contains(f)) {
                affected_vertices.insert(*vid);
            }
        }
        for edge in &out.edges {
            if affected_vertices.contains(&edge.vertices[0])
                || affected_vertices.contains(&edge.vertices[1])
            {
                affected_edges.insert(edge.id);
            }
        }

        let mut new_vertex_positions: BTreeMap<EntityId, Point3> = BTreeMap::new();
        if iter == 0
            && let Some(init_pts) = initial_vertex_pts
        {
            new_vertex_positions = init_pts.clone();
        } else {
            for vertex in &out.vertices {
                if !affected_vertices.contains(&vertex.id) {
                    new_vertex_positions.insert(vertex.id, vertex.point);
                    continue;
                }
                let incident_face_ids =
                    adj.vertex_faces
                        .get(&vertex.id)
                        .ok_or(KernelError::InvalidTopology {
                            check: "dangling vertex",
                        })?;
                if iter == 0
                    && let Some(t) = rigid_translation
                    && incident_face_ids
                        .iter()
                        .all(|fid| current_edited.contains(fid))
                {
                    new_vertex_positions.insert(vertex.id, vertex.point + t);
                    continue;
                }
                let mut incident_surfaces: Vec<SurfaceDef> =
                    Vec::with_capacity(incident_face_ids.len());
                for fid in incident_face_ids {
                    let sref = face_surface_map[fid];
                    incident_surfaces.push(out.surfaces[sref.0].clone());
                }
                let new_pt = solve_vertex_intersection(
                    vertex.point,
                    &incident_surfaces,
                    vertex.tolerance.linear.max(out.tolerance.linear),
                )?;
                new_vertex_positions.insert(vertex.id, new_pt);
            }
        }

        let collapsed = detect_collapsed_faces(
            orig_body,
            &out,
            &new_vertex_positions,
            tolerance.linear.max(out.tolerance.linear),
        );

        if !collapsed.is_empty() {
            if iter == max_iters || out.face_count() <= collapsed.len() + 3 {
                return Err(KernelError::Degenerate {
                    what: "edit collapsed the solid",
                });
            }
            // Update vertices to tentative positions to serve as seeds for gap closure.
            for vertex in &mut out.vertices {
                if let Some(pt) = new_vertex_positions.get(&vertex.id) {
                    vertex.point = *pt;
                }
            }
            let mut closed_one = None;
            let mut last_err = None;
            for fid in &collapsed {
                let del_set = BTreeSet::from([*fid]);
                let mut boundary_edges: BTreeSet<EntityId> = BTreeSet::new();
                for (edge_id, edge_faces) in &adj.edge_faces {
                    let any_del = edge_faces.iter().any(|f| del_set.contains(f));
                    let any_surv = edge_faces.iter().any(|f| !del_set.contains(f));
                    if any_del && any_surv {
                        boundary_edges.insert(*edge_id);
                    }
                }
                match close_outer_gap(&out, &del_set, &boundary_edges, &adj) {
                    Ok(next_body) => {
                        closed_one = Some(next_body);
                        break;
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            let Some(next_body) = closed_one else {
                let _ = last_err;
                return Err(KernelError::Degenerate {
                    what: "edit collapsed the solid",
                });
            };
            out = next_body;
            current_edited.retain(|fid| {
                out.shells
                    .iter()
                    .flat_map(|s| &s.faces)
                    .any(|f| f.id == *fid)
            });
            continue;
        }

        // Check for a single edge shrinking to zero while both incident faces remain positive.
        let mut short_edge: Option<EntityId> = None;
        for edge in &out.edges {
            if !affected_edges.contains(&edge.id) || edge.vertices[0] == edge.vertices[1] {
                continue;
            }
            let p0 = new_vertex_positions[&edge.vertices[0]];
            let p1 = new_vertex_positions[&edge.vertices[1]];
            if p0.distance(p1) <= edge.tolerance.linear.max(tolerance.linear) {
                short_edge = Some(edge.id);
                break;
            }
        }
        if let Some(eid) = short_edge {
            if iter == max_iters {
                return Err(KernelError::Degenerate {
                    what: "edge collapsed to zero length",
                });
            }
            for vertex in &mut out.vertices {
                if let Some(pt) = new_vertex_positions.get(&vertex.id) {
                    vertex.point = *pt;
                }
            }
            out = collapse_short_edge(&out, eid)?;
            continue;
        }

        final_vertex_positions = new_vertex_positions;
        final_affected_edges = affected_edges;
        final_affected_faces = current_edited.clone();
        break;
    }

    for vertex in &mut out.vertices {
        if let Some(pt) = final_vertex_positions.get(&vertex.id) {
            vertex.point = *pt;
        }
    }

    let adj = Adjacency::build(&out);
    let mut face_surface_map: BTreeMap<EntityId, SurfaceRef> = BTreeMap::new();
    for shell in &out.shells {
        for face in &shell.faces {
            face_surface_map.insert(face.id, face.surface);
        }
    }

    let mut new_curves: Vec<(usize, CurveDef)> = Vec::new();
    for (edge_idx, edge) in out.edges.iter().enumerate() {
        if !final_affected_edges.contains(&edge.id) {
            continue;
        }
        let old_curve = out
            .curve(edge.curve)
            .ok_or(KernelError::InvalidTopology {
                check: "missing edge curve",
            })?
            .clone();
        let faces = adj
            .edge_faces
            .get(&edge.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if faces.is_empty() {
            continue;
        }

        let p0 = final_vertex_positions[&edge.vertices[0]];
        let p1 = final_vertex_positions[&edge.vertices[1]];
        if edge.vertices[0] != edge.vertices[1] && p0.distance(p1) <= edge.tolerance.linear {
            return Err(KernelError::Degenerate {
                what: "edge collapsed to zero length",
            });
        }

        let updated_curve = if faces.len() == 1 {
            let surf = &out.surfaces[face_surface_map[&faces[0]].0];
            recompute_seam_curve(surf, &old_curve, p0, p1)?
        } else {
            let s_a = &out.surfaces[face_surface_map[&faces[0]].0];
            let s_b = &out.surfaces[face_surface_map[&faces[1]].0];
            recompute_edge_curve(
                s_a,
                s_b,
                &old_curve,
                p0,
                p1,
                edge.vertices[0] == edge.vertices[1],
                edge.tolerance.linear.max(out.tolerance.linear),
            )?
        };

        if let (
            CurveDef::Line {
                direction: old_dir, ..
            },
            CurveDef::Line {
                direction: new_dir, ..
            },
        ) = (&old_curve, &updated_curve)
            && old_dir.dot(*new_dir) < -0.5
        {
            return Err(KernelError::Degenerate {
                what: "edit inverted an adjacent edge",
            });
        }

        new_curves.push((edge_idx, updated_curve));
    }

    for (edge_idx, curve) in new_curves {
        let cref = CurveRef(out.curves.len());
        out.curves.push(curve);
        out.edges[edge_idx].curve = cref;
    }

    for shell in &mut out.shells {
        for face in &mut shell.faces {
            let mut face_touched = final_affected_faces.contains(&face.id);
            for loop_ in &mut face.loops {
                for coedge in &mut loop_.coedges {
                    if final_affected_edges.contains(&coedge.edge) {
                        coedge.pcurve = None;
                        face_touched = true;
                    }
                }
            }
            if face_touched {
                final_affected_faces.insert(face.id);
            }
        }
    }

    fill_pcurves(&mut out);
    update_face_domains(&mut out, &final_affected_faces);
    validate_body(&out)?;
    Ok(out)
}

fn collapse_short_edge(body: &Body, edge_id: EntityId) -> Result<Body, KernelError> {
    let edge = body.edge(edge_id).ok_or(KernelError::InvalidTopology {
        check: "missing short edge",
    })?;
    let v_keep = edge.vertices[0];
    let v_drop = edge.vertices[1];
    if v_keep == v_drop {
        return Err(KernelError::Degenerate {
            what: "cannot collapse closed edge",
        });
    }

    let mut out = body.clone();
    out.sweep = None;
    for shell in &mut out.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                loop_.coedges.retain(|c| c.edge != edge_id);
            }
        }
    }
    let mut touched_edges = BTreeSet::new();
    for e in &mut out.edges {
        if e.id == edge_id {
            continue;
        }
        let mut changed = false;
        for v in &mut e.vertices {
            if *v == v_drop {
                *v = v_keep;
                changed = true;
            }
        }
        if changed {
            touched_edges.insert(e.id);
        }
    }
    prune_unreferenced_entities(&mut out);

    // Recompute the merged vertex position from all incident surviving faces.
    let adj = Adjacency::build(&out);
    let mut face_surface_map: BTreeMap<EntityId, SurfaceRef> = BTreeMap::new();
    let mut affected_faces = BTreeSet::new();
    for shell in &out.shells {
        for face in &shell.faces {
            face_surface_map.insert(face.id, face.surface);
            for loop_ in &face.loops {
                if loop_
                    .coedges
                    .iter()
                    .any(|c| touched_edges.contains(&c.edge))
                {
                    affected_faces.insert(face.id);
                }
            }
        }
    }
    if let Some(incident_faces) = adj.vertex_faces.get(&v_keep)
        && let Some(seed) = out.vertex(v_keep).map(|v| v.point)
    {
        let surfs: Vec<SurfaceDef> = incident_faces
            .iter()
            .map(|fid| out.surfaces[face_surface_map[fid].0].clone())
            .collect();
        if let Ok(pt) = solve_vertex_intersection(seed, &surfs, out.tolerance.linear)
            && let Some(v) = out.vertices.iter_mut().find(|v| v.id == v_keep)
        {
            v.point = pt;
        }
    }
    recompute_touched_edges_and_pcurves(&mut out, &touched_edges, &affected_faces)?;
    Ok(out)
}

// -------------------------------------------------------------------------------------------------
// Recognition-driven fillet preservation
// -------------------------------------------------------------------------------------------------

/// A recognized fillet that was temporarily removed before a direct or draft edit.
#[derive(Clone, Debug)]
pub(crate) struct PreservedFillet {
    pub radius: f64,
    pub support_faces: Vec<EntityId>,
}

/// Recognize fillets whose `support_faces` touch `edited_faces`, temporarily delete them via
/// [`delete_faces`], and return the defilleted body along with the recorded fillet specs.
pub(crate) fn prepare_fillet_preserving_edit(
    body: &Body,
    edited_faces: &[EntityId],
    tol: Tolerance,
) -> Result<(Body, Vec<PreservedFillet>), KernelError> {
    let edited_set: BTreeSet<EntityId> = edited_faces.iter().copied().collect();
    let Ok(report) = recognition::recognize_features(body, tol) else {
        return Ok((body.clone(), Vec::new()));
    };
    let mut matching: Vec<_> = report
        .fillets
        .into_iter()
        .filter(|f| {
            !f.faces.is_empty()
                && !f.faces.iter().any(|fid| edited_set.contains(fid))
                && f.support_faces.iter().any(|sf| edited_set.contains(sf))
        })
        .collect();
    if matching.is_empty() {
        return Ok((body.clone(), Vec::new()));
    }

    let mut cur = body.clone();
    let mut preserved = Vec::new();
    for fillet in matching.drain(..) {
        // Delete single-face or chain fillet faces one by one if multi-face, or all at once.
        let deleted = if fillet.faces.len() == 1 {
            delete_faces(&cur, &fillet.faces)
        } else {
            let mut tmp = cur.clone();
            let mut ok = true;
            for fid in &fillet.faces {
                match delete_faces(&tmp, &[*fid]) {
                    Ok(next) => tmp = next,
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                Ok(tmp)
            } else {
                delete_faces(&cur, &fillet.faces)
            }
        };
        if let Ok(next) = deleted {
            cur = next;
            preserved.push(PreservedFillet {
                radius: fillet.radius,
                support_faces: fillet.support_faces,
            });
        }
    }
    Ok((cur, preserved))
}

fn map_face_through_journal(face_id: EntityId, journal: &TopologyJournal) -> BTreeSet<EntityId> {
    let mut current = BTreeSet::from([face_id]);
    for change in journal.changes() {
        match change {
            TopologyChange::Split { from, into } => {
                if current.remove(from) {
                    current.extend(into.iter().copied());
                }
            }
            TopologyChange::Merged { from, into } => {
                if from.iter().any(|id| current.contains(id)) {
                    for id in from {
                        current.remove(id);
                    }
                    current.insert(*into);
                }
            }
            TopologyChange::Deleted { id } => {
                current.remove(id);
            }
            TopologyChange::Created { .. } => {}
        }
    }
    current
}

/// Re-apply previously removed fillets onto `edited_body` by mapping `support_faces` through
/// `journal` to locate the updated shared edges and calling [`blend::fillet_edges`].
pub(crate) fn reapply_preserved_fillets(
    edited_body: &Body,
    journal: &TopologyJournal,
    preserved: &[PreservedFillet],
    tol: Tolerance,
) -> Result<(Body, TopologyJournal), KernelError> {
    let mut cur = edited_body.clone();
    let mut combined_journal = journal.clone();

    for fillet in preserved {
        let adj = Adjacency::build(&cur);
        let mapped_supports: Vec<BTreeSet<EntityId>> = fillet
            .support_faces
            .iter()
            .map(|sf| map_face_through_journal(*sf, &combined_journal))
            .collect();

        let mut shared_edges: BTreeSet<EntityId> = BTreeSet::new();
        for (edge_id, edge_faces) in &adj.edge_faces {
            if edge_faces.len() < 2 {
                continue;
            }
            for i in 0..mapped_supports.len() {
                for j in (i + 1)..mapped_supports.len() {
                    let has_i = edge_faces.iter().any(|f| mapped_supports[i].contains(f));
                    let has_j = edge_faces.iter().any(|f| mapped_supports[j].contains(f));
                    if has_i && has_j {
                        shared_edges.insert(*edge_id);
                    }
                }
            }
        }

        if shared_edges.is_empty() {
            continue;
        }
        let edge_vec: Vec<EntityId> = shared_edges.into_iter().collect();
        let blended = blend::fillet_edges(&cur, &edge_vec, fillet.radius, tol)?;
        cur = blended.body;
        for change in blended.journal.changes() {
            match change {
                TopologyChange::Created { id } => combined_journal.created(*id),
                TopologyChange::Split { from, into } => {
                    combined_journal.split(*from, into.clone());
                }
                TopologyChange::Merged { from, into } => {
                    combined_journal.merged(from.clone(), *into);
                }
                TopologyChange::Deleted { id } => combined_journal.deleted(*id),
            }
        }
    }

    validate_body(&cur)?;
    Ok((cur, combined_journal))
}
