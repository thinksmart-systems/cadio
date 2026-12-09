//! General 3D shelling, curved-solid offsetting, and sheet thickening.
//!
//! - [`shell`] and [`shell_faces`] hollow solids to a uniform wall thickness, leaving zero, one,
//!   or multiple faces open. Convex planar solids use half-space intersection; single-loop prisms in
//!   any plane use 2D profile erosion with reflex rounds; general 3D concave planar solids offset
//!   faces and subtract the inner solid; curved analytic, filleted, and NURBS solids offset their
//!   surfaces and bridge open rims with exact planar, cylindrical, or ruled NURBS walls.
//! - [`offset_solid`] offsets a solid outward (`+distance`) or inward (`-distance`), keeping
//!   analytic surfaces (`Plane`, `Cylinder`, `Sphere`, `Cone`, `Torus`) in their own variants and
//!   fitting smooth `SurfaceDef::Nurbs` offsets where needed, refusing curvature/radius collapse.
//! - [`thicken_sheet`] turns an open `BodyKind::Sheet` into a watertight `BodyKind::Solid`
//!   bounded by base face(s), offset face(s), and ruled/analytic side walls sharing exact topology.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::commands::ShellParams;
use cadio_model::nurbs::NurbsSurface;
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    PCurve, Point2, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance,
    TopologyJournal, Vector3, Vertex,
};

use crate::capability::{BooleanOperation, Capability};
use crate::cell_tracker::{CellKind, CellSignature, signatures_of};
use crate::error::KernelError;
use crate::nurbs_ops;
use crate::pcurve;
use crate::solid_boolean::combine_bodies;
use crate::surface_eval::SurfaceEval;
use crate::validate::{ValidationError, validate};

/// The body hollowed to `params.wall`, with `params.open` left open.
pub fn shell(body: &Body, params: &ShellParams, tolerance: Tolerance) -> Result<Body, KernelError> {
    shell_journalled(body, params, tolerance).map(|(body, _)| body)
}

/// The body hollowed to `params.wall`, with `params.open` left open, together with its topology journal.
pub fn shell_journalled(
    body: &Body,
    params: &ShellParams,
    tolerance: Tolerance,
) -> Result<(Body, TopologyJournal), KernelError> {
    let refuse = |reason: String| {
        KernelError::unsupported(Capability::Boolean(BooleanOperation::Removal), reason)
    };
    check_solid_and_wall(body, params.wall, tolerance, &refuse)?;
    let open = cadio_model::commands::open_face(params.open.as_deref()).map_err(refuse)?;
    let open_towards = match open {
        "top" => Some(Vector3::new(0.0, 0.0, 1.0)),
        "bottom" => Some(Vector3::new(0.0, 0.0, -1.0)),
        _ => None,
    };
    let open_faces = match open_towards {
        Some(towards) => select_extreme_faces(body, towards, tolerance)
            .ok_or_else(|| refuse("the body has no face to leave open".to_owned()))?,
        None => Vec::new(),
    };
    shell_faces_journalled(body, &open_faces, params.wall, tolerance)
}

/// Hollow a solid body to `wall` thickness, leaving the faces in `open_faces` open.
///
/// An empty `open_faces` slice produces a closed hollow shell with a wall all round.
pub fn shell_faces(
    body: &Body,
    open_faces: &[EntityId],
    wall: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    shell_faces_journalled(body, open_faces, wall, tolerance).map(|(body, _)| body)
}

/// Hollow a solid body to `wall` thickness, leaving the faces in `open_faces` open, and return
/// the resulting body with its [`TopologyJournal`].
///
/// An empty `open_faces` slice produces a closed hollow shell with a wall all round.
pub fn shell_faces_journalled(
    body: &Body,
    open_faces: &[EntityId],
    wall: f64,
    tolerance: Tolerance,
) -> Result<(Body, TopologyJournal), KernelError> {
    let refuse = |reason: String| {
        KernelError::unsupported(Capability::Boolean(BooleanOperation::Removal), reason)
    };
    check_solid_and_wall(body, wall, tolerance, &refuse)?;

    let mut open_set = BTreeSet::new();
    for id in open_faces {
        if find_face(body, *id).is_none() {
            return Err(KernelError::Degenerate {
                what: "open face id not found in body",
            });
        }
        open_set.insert(*id);
    }
    if open_set.len() >= body.face_count() {
        return Err(KernelError::Degenerate {
            what: "cannot open every face of a solid",
        });
    }

    // Multi-shell disjoint solid bodies: shell each component independently to preserve
    // per-shell Euler characteristics and open-face assignments.
    let non_empty_shells: Vec<&Shell> =
        body.shells.iter().filter(|s| !s.faces.is_empty()).collect();
    let out = if non_empty_shells.len() > 1 {
        shell_multi_shell_body(body, &non_empty_shells, &open_set, wall, tolerance, &refuse)?
    } else {
        shell_single_shell_body(body, &open_set, wall, tolerance, &refuse)?
    };

    let journal = shell_topology_journal(body, &out, &open_set, tolerance);
    Ok((out, journal))
}

fn shell_single_shell_body(
    body: &Body,
    open_set: &BTreeSet<EntityId>,
    wall: f64,
    tolerance: Tolerance,
    refuse: &impl Fn(String) -> KernelError,
) -> Result<Body, KernelError> {
    if open_set.is_empty() {
        closed_hollow_shell(body, wall, tolerance, refuse)
    } else if is_pure_planar(body) {
        shell_planar_faces(body, open_set, wall, tolerance, refuse)
    } else {
        curved_shell_faces(body, open_set, wall, tolerance)
    }
}

fn shell_multi_shell_body(
    body: &Body,
    shells: &[&Shell],
    open_set: &BTreeSet<EntityId>,
    wall: f64,
    tolerance: Tolerance,
    refuse: &impl Fn(String) -> KernelError,
) -> Result<Body, KernelError> {
    let mut combined = SolidAssembler::new(tolerance);
    for shell_item in shells {
        let mut sub_open = BTreeSet::new();
        for f in &shell_item.faces {
            if open_set.contains(&f.id) {
                sub_open.insert(f.id);
            }
        }
        if sub_open.len() >= shell_item.faces.len() {
            return Err(KernelError::Degenerate {
                what: "cannot open every face of a shell",
            });
        }
        let sub_body = extract_shell_subbody(body, shell_item);
        let sub_out = shell_single_shell_body(&sub_body, &sub_open, wall, tolerance, refuse)?;
        combined.append_body_shell(&sub_out, false);
    }
    let mut out = combined.finish(BodyKind::Solid);
    pcurve::fill_pcurves(&mut out);
    fill_nurbs_trim_pcurves(&mut out);
    map_validation(validate(&out))?;
    Ok(out)
}

fn extract_shell_subbody(body: &Body, shell_item: &Shell) -> Body {
    let mut edge_ids = BTreeSet::new();
    let mut vertex_ids = BTreeSet::new();
    for f in &shell_item.faces {
        for l in &f.loops {
            for c in &l.coedges {
                edge_ids.insert(c.edge);
                if let Some(e) = body.edge(c.edge) {
                    vertex_ids.insert(e.vertices[0]);
                    vertex_ids.insert(e.vertices[1]);
                }
            }
        }
    }
    let mut surf_remap = BTreeMap::new();
    let mut surfaces = Vec::new();
    let mut faces = Vec::with_capacity(shell_item.faces.len());
    for f in &shell_item.faces {
        let new_sref = *surf_remap.entry(f.surface.0).or_insert_with(|| {
            let idx = surfaces.len();
            if let Some(s) = body.surface(f.surface) {
                surfaces.push(s.clone());
            }
            SurfaceRef(idx)
        });
        let mut fc = f.clone();
        fc.surface = new_sref;
        faces.push(fc);
    }
    let mut curve_remap = BTreeMap::new();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    for e in &body.edges {
        if !edge_ids.contains(&e.id) {
            continue;
        }
        let new_cref = *curve_remap.entry(e.curve.0).or_insert_with(|| {
            let idx = curves.len();
            if let Some(c) = body.curve(e.curve) {
                curves.push(c.clone());
            }
            CurveRef(idx)
        });
        let mut ec = e.clone();
        ec.curve = new_cref;
        edges.push(ec);
    }
    let vertices: Vec<Vertex> = body
        .vertices
        .iter()
        .filter(|v| vertex_ids.contains(&v.id))
        .cloned()
        .collect();
    Body {
        kind: BodyKind::Solid,
        id: body.id,
        sweep: None,
        shells: vec![Shell { faces }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: body.tolerance,
    }
}

fn is_pure_planar(body: &Body) -> bool {
    body.shells
        .iter()
        .flat_map(|s| &s.faces)
        .all(|f| matches!(body.surface(f.surface), Some(SurfaceDef::Plane { .. })))
        && body
            .edges
            .iter()
            .all(|e| matches!(body.curve(e.curve), Some(CurveDef::Line { .. })))
}

fn shell_topology_journal(
    before: &Body,
    after: &Body,
    open_set: &BTreeSet<EntityId>,
    tolerance: Tolerance,
) -> TopologyJournal {
    let mut journal = TopologyJournal::default();
    for &open_id in open_set {
        journal.deleted(open_id);
    }

    let before_faces: Vec<&Face> = before.shells.iter().flat_map(|s| &s.faces).collect();
    let after_faces: Vec<&Face> = after.shells.iter().flat_map(|s| &s.faces).collect();

    let mut before_ids: Vec<EntityId> = before_faces.iter().map(|f| f.id).collect();
    before_ids.extend(before.edges.iter().map(|e| e.id));
    before_ids.extend(before.vertices.iter().map(|v| v.id));

    let mut after_ids: Vec<EntityId> = after_faces.iter().map(|f| f.id).collect();
    after_ids.extend(after.edges.iter().map(|e| e.id));
    after_ids.extend(after.vertices.iter().map(|v| v.id));

    let sig_before = signatures_of(before, &before_ids);
    let sig_after = signatures_of(after, &after_ids);

    let mut matched_after_faces: BTreeSet<EntityId> = BTreeSet::new();
    let plane_tol = (tolerance.linear * 10.0).max(1e-5);

    for face in &before_faces {
        if open_set.contains(&face.id) {
            continue;
        }
        let Some(sb) = sig_before.get(&face.id) else {
            continue;
        };
        let mut best: Option<((u8, u8, u64, u64), EntityId)> = None;
        for cand in &after_faces {
            if matched_after_faces.contains(&cand.id) {
                continue;
            }
            let Some(sa) = sig_after.get(&cand.id) else {
                continue;
            };
            if sa.kind != sb.kind || sa.normal != sb.normal {
                continue;
            }
            if !surfaces_match_for_shell_outer(before, face, after, cand, plane_tol) {
                continue;
            }
            let rank = sa.apart_from(sb);
            if best.is_none_or(|(standing, best_id)| (rank, cand.id) < (standing, best_id)) {
                best = Some((rank, cand.id));
            }
        }
        if let Some((_, out_id)) = best {
            matched_after_faces.insert(out_id);
            if out_id != face.id {
                journal.split(face.id, vec![out_id]);
            }
        } else {
            journal.deleted(face.id);
        }
    }

    for cand in &after_faces {
        if !matched_after_faces.contains(&cand.id) {
            journal.created(cand.id);
        }
    }

    // Match edges and vertices that border at least one kept outer face.
    let adj_before = Adjacency::build(before);
    let mut matched_after_edges: BTreeSet<EntityId> = BTreeSet::new();
    for edge in &before.edges {
        let has_kept_face = adj_before
            .edge_faces
            .get(&edge.id)
            .is_some_and(|fs| fs.iter().any(|fid| !open_set.contains(fid)));
        if !has_kept_face {
            journal.deleted(edge.id);
            continue;
        }
        let Some(sb) = sig_before.get(&edge.id) else {
            journal.deleted(edge.id);
            continue;
        };
        if let Some(out_id) = match_cell_by_signature(
            &after.edges.iter().map(|e| e.id).collect::<Vec<_>>(),
            &matched_after_edges,
            &sig_after,
            sb,
            100,
        ) {
            matched_after_edges.insert(out_id);
            if out_id != edge.id {
                journal.split(edge.id, vec![out_id]);
            }
        } else {
            journal.deleted(edge.id);
        }
    }
    for edge in &after.edges {
        if !matched_after_edges.contains(&edge.id) {
            journal.created(edge.id);
        }
    }

    let mut kept_vertices: BTreeSet<EntityId> = BTreeSet::new();
    for face in &before_faces {
        if open_set.contains(&face.id) {
            continue;
        }
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                if let Some(edge) = before.edge(coedge.edge) {
                    kept_vertices.extend(edge.vertices);
                }
            }
        }
    }
    let mut matched_after_vertices: BTreeSet<EntityId> = BTreeSet::new();
    let after_vertex_ids: Vec<EntityId> = after.vertices.iter().map(|v| v.id).collect();
    for vertex in &before.vertices {
        if !kept_vertices.contains(&vertex.id) {
            journal.deleted(vertex.id);
            continue;
        }
        let Some(sb) = sig_before.get(&vertex.id) else {
            journal.deleted(vertex.id);
            continue;
        };
        if let Some(out_id) = match_cell_by_signature(
            &after_vertex_ids,
            &matched_after_vertices,
            &sig_after,
            sb,
            100,
        ) {
            matched_after_vertices.insert(out_id);
            if out_id != vertex.id {
                journal.split(vertex.id, vec![out_id]);
            }
        } else {
            journal.deleted(vertex.id);
        }
    }
    for vertex in &after.vertices {
        if !matched_after_vertices.contains(&vertex.id) {
            journal.created(vertex.id);
        }
    }

    journal
}

fn surfaces_match_for_shell_outer(
    before: &Body,
    f_before: &Face,
    after: &Body,
    f_after: &Face,
    plane_tol: f64,
) -> bool {
    let (Some(sb), Some(sa)) = (
        before.surface(f_before.surface),
        after.surface(f_after.surface),
    ) else {
        return false;
    };
    match (sb, sa) {
        (
            SurfaceDef::Plane {
                origin: ob,
                normal: nb,
            },
            SurfaceDef::Plane {
                origin: oa,
                normal: na,
            },
        ) => {
            let Some(nb_u) = nb.normalized() else {
                return false;
            };
            let Some(na_u) = na.normalized() else {
                return false;
            };
            let out_b = if f_before.sense == Sense::Forward {
                nb_u
            } else {
                nb_u * -1.0
            };
            let out_a = if f_after.sense == Sense::Forward {
                na_u
            } else {
                na_u * -1.0
            };
            out_b.dot(out_a) > 1.0 - 1e-6 && (*oa - *ob).dot(out_b).abs() <= plane_tol
        }
        _ => f_before.sense == f_after.sense,
    }
}

fn match_cell_by_signature(
    candidates: &[EntityId],
    already_matched: &BTreeSet<EntityId>,
    sig_after: &BTreeMap<EntityId, CellSignature>,
    expected: &CellSignature,
    max_pos_diff: u64,
) -> Option<EntityId> {
    let mut best: Option<((u8, u8, u64, u64), EntityId)> = None;
    for &cand in candidates {
        if already_matched.contains(&cand) {
            continue;
        }
        let Some(sa) = sig_after.get(&cand) else {
            continue;
        };
        if sa.kind != expected.kind {
            continue;
        }
        let rank = sa.apart_from(expected);
        if rank.2 > max_pos_diff {
            continue;
        }
        if matches!(expected.kind, CellKind::Edge(_)) && rank.3 > max_pos_diff {
            continue;
        }
        if best.is_none_or(|(standing, best_id)| (rank, cand) < (standing, best_id)) {
            best = Some((rank, cand));
        }
    }
    best.map(|(_, id)| id)
}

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
        return Ok(out);
    }

    let (out, _) = offset_solid_mapped(body, distance, tolerance)?;
    Ok(out)
}

/// Thicken an open `BodyKind::Sheet` into a watertight `BodyKind::Solid`.
///
/// Positive `thickness` thickens along the sheet's outward normal; negative `thickness` thickens
/// along the opposite direction.
pub fn thicken_sheet(
    sheet: &Body,
    thickness: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if sheet.kind != BodyKind::Sheet {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "thicken_sheet requires a BodyKind::Sheet",
        ));
    }
    if sheet.shells.is_empty() || sheet.face_count() == 0 {
        return Err(KernelError::Degenerate {
            what: "sheet body has no faces",
        });
    }
    if !thickness.is_finite() || thickness == 0.0 {
        return Err(KernelError::Degenerate {
            what: "thickness must be finite and non-zero",
        });
    }
    check_tolerance(tolerance)?;

    let sheet_faces: Vec<&Face> = sheet.shells.iter().flat_map(|s| &s.faces).collect();
    let mut base_offsets: Vec<(EntityId, SurfaceDef, Sense, Option<Domain>)> =
        Vec::with_capacity(sheet_faces.len());
    for face in &sheet_faces {
        let surface = sheet
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing face surface",
            })?;
        let (off_surf, off_dom) = offset_surface_def(sheet, face, surface, thickness, tolerance)?;
        base_offsets.push((face.id, off_surf, face.sense, off_dom));
    }

    // Recompute offset vertex positions and offset curves.
    let adj = Adjacency::build(sheet);
    let mut new_vertex_pts: BTreeMap<EntityId, Point3> = BTreeMap::new();
    for vertex in &sheet.vertices {
        let pt = compute_offset_vertex(sheet, vertex, &base_offsets, thickness, tolerance)?;
        new_vertex_pts.insert(vertex.id, pt);
    }

    let mut off_curves: BTreeMap<EntityId, CurveDef> = BTreeMap::new();
    for edge in &sheet.edges {
        let curve = compute_offset_edge_curve(
            sheet,
            edge,
            &base_offsets,
            &new_vertex_pts,
            thickness,
            tolerance,
        )?;
        off_curves.insert(edge.id, curve);
    }

    // Build unified solid using sequential Builder IDs.
    let mut b = SolidAssembler::new(tolerance);
    let mut base_v_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut off_v_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for vertex in &sheet.vertices {
        let bv = b.add_vertex(vertex.point);
        let ov = b.add_vertex(*new_vertex_pts.get(&vertex.id).ok_or(
            KernelError::InvalidTopology {
                check: "missing offset vertex",
            },
        )?);
        base_v_map.insert(vertex.id, bv);
        off_v_map.insert(vertex.id, ov);
    }

    let mut base_e_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut off_e_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for edge in &sheet.edges {
        let orig_curve = sheet
            .curve(edge.curve)
            .ok_or(KernelError::InvalidTopology {
                check: "missing edge curve",
            })?
            .clone();
        let bv0 = base_v_map[&edge.vertices[0]];
        let bv1 = base_v_map[&edge.vertices[1]];
        let be = b.add_edge(orig_curve, [bv0, bv1]);
        base_e_map.insert(edge.id, be);

        let off_curve = off_curves[&edge.id].clone();
        let ov0 = off_v_map[&edge.vertices[0]];
        let ov1 = off_v_map[&edge.vertices[1]];
        let oe = b.add_edge(off_curve, [ov0, ov1]);
        off_e_map.insert(edge.id, oe);
    }

    // Orient base and offset faces oppositely so outward normals point out of the solid.
    let flip_base = thickness > 0.0;
    let flip_off = thickness < 0.0;

    for (idx, face) in sheet_faces.iter().enumerate() {
        let base_surf = sheet
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing face surface",
            })?
            .clone();
        let base_sense = if flip_base {
            flip_sense(face.sense)
        } else {
            face.sense
        };
        let base_loops = remap_loops(&face.loops, &base_e_map, flip_base);
        b.add_face(base_surf, base_sense, base_loops, face.domain);

        let (_, off_surf, _, off_dom) = &base_offsets[idx];
        let off_sense = if flip_off {
            flip_sense(face.sense)
        } else {
            face.sense
        };
        let off_loops = remap_loops(&face.loops, &off_e_map, flip_off);
        b.add_face(off_surf.clone(), off_sense, off_loops, *off_dom);
    }

    // Bridge every 1-use boundary rim edge with a side-wall face.
    // Side edges connecting base_v <-> off_v are shared by adjacent rim walls.
    let mut side_edges: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for (edge_id, face_ids) in &adj.edge_faces {
        if face_ids.len() != 1 {
            continue;
        }
        let orig_edge = sheet.edge(*edge_id).ok_or(KernelError::InvalidTopology {
            check: "missing rim edge",
        })?;
        // Find the coedge sense on the single adjacent sheet face.
        let adj_face = find_face(sheet, face_ids[0]).ok_or(KernelError::InvalidTopology {
            check: "missing adjacent face",
        })?;
        let sheet_coedge_sense =
            find_coedge_sense(adj_face, *edge_id).ok_or(KernelError::InvalidTopology {
                check: "missing coedge on rim",
            })?;
        // In the solid, `base_face` has `remap_loops(..., flip_base)` and `off_face` has
        // `remap_loops(..., flip_off)`.
        // When `thickness > 0` (`flip_base = true, flip_off = false`):
        // - `base_face` uses `base_e` with `flip_sense(sheet_coedge_sense)`
        // - `off_face` uses `off_e` with `sheet_coedge_sense`
        // So the side-wall face MUST use `base_e` with `sheet_coedge_sense` and `off_e` with
        // `flip_sense(sheet_coedge_sense)`.
        // When `thickness < 0` (`flip_base = false, flip_off = true`):
        // - `base_face` uses `base_e` with `sheet_coedge_sense`
        // - `off_face` uses `off_e` with `flip_sense(sheet_coedge_sense)`
        // So the side-wall face MUST use `base_e` with `flip_sense(sheet_coedge_sense)` and
        // `off_e` with `sheet_coedge_sense`.
        let base_e = base_e_map[edge_id];
        let off_e = off_e_map[edge_id];
        let base_sense = if flip_base {
            sheet_coedge_sense
        } else {
            flip_sense(sheet_coedge_sense)
        };
        let off_sense = if flip_off {
            sheet_coedge_sense
        } else {
            flip_sense(sheet_coedge_sense)
        };

        let [v0, v1] = orig_edge.vertices;
        let is_closed_edge = v0 == v1;
        if is_closed_edge {
            // Closed circular rim (e.g. spherical cap or cylinder rim).
            let wall_surf = build_closed_rim_surface(
                sheet.curve(orig_edge.curve).unwrap(),
                &off_curves[edge_id],
                thickness,
                tolerance,
            )?;
            let loops = vec![
                Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        edge: base_e,
                        sense: base_sense,
                        pcurve: None,
                    }],
                },
                Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        edge: off_e,
                        sense: off_sense,
                        pcurve: None,
                    }],
                },
            ];
            let wall_sense = orient_rim_wall_sense(
                &wall_surf,
                sheet.curve(orig_edge.curve).unwrap(),
                &off_curves[edge_id],
                adj_face,
                sheet_coedge_sense,
                sheet,
            );
            b.add_face(wall_surf, wall_sense, loops, None);
        } else {
            // Open edge: 4-coedge quad loop.
            let se0 = *side_edges.entry(v0).or_insert_with(|| {
                let bv = base_v_map[&v0];
                let ov = off_v_map[&v0];
                let p_b = sheet.vertex(v0).unwrap().point;
                let p_o = new_vertex_pts[&v0];
                b.add_edge(CurveDef::line(p_b, p_o), [bv, ov])
            });
            let se1 = *side_edges.entry(v1).or_insert_with(|| {
                let bv = base_v_map[&v1];
                let ov = off_v_map[&v1];
                let p_b = sheet.vertex(v1).unwrap().point;
                let p_o = new_vertex_pts[&v1];
                b.add_edge(CurveDef::line(p_b, p_o), [bv, ov])
            });

            // Build coedge chain:
            // If `base_sense == Forward`: v0 -> v1 (base_e, F), then v1 -> v1_off (se1, F),
            //   then v1_off -> v0_off (off_e, R), then v0_off -> v0 (se0, R).
            // If `base_sense == Reversed`: v1 -> v0 (base_e, R), then v0 -> v0_off (se0, F),
            //   then v0_off -> v1_off (off_e, F), then v1_off -> v1 (se1, R).
            let coedges = if base_sense == Sense::Forward {
                vec![
                    Coedge {
                        edge: base_e,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: se1,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: off_e,
                        sense: off_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: se0,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ]
            } else {
                vec![
                    Coedge {
                        edge: base_e,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                    Coedge {
                        edge: se0,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: off_e,
                        sense: off_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: se1,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ]
            };

            let c0 = sheet.curve(orig_edge.curve).unwrap();
            let c1 = &off_curves[edge_id];
            let (wall_surf, wall_dom) = build_open_rim_surface(
                c0,
                c1,
                sheet.vertex(v0).unwrap().point,
                sheet.vertex(v1).unwrap().point,
                new_vertex_pts[&v0],
                new_vertex_pts[&v1],
                tolerance,
            )?;
            let wall_sense =
                orient_rim_wall_sense(&wall_surf, c0, c1, adj_face, sheet_coedge_sense, sheet);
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

    let mut out = b.finish(BodyKind::Solid);
    pcurve::fill_pcurves(&mut out);
    fill_nurbs_trim_pcurves(&mut out);
    map_validation(validate(&out))?;
    Ok(out)
}

// -------------------------------------------------------------------------------------------------
// Validation & shared helpers
// -------------------------------------------------------------------------------------------------

fn check_tolerance(tolerance: Tolerance) -> Result<(), KernelError> {
    if !(tolerance.linear.is_finite()
        && tolerance.linear > 0.0
        && tolerance.angular.is_finite()
        && tolerance.angular > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "tolerance must be positive and finite",
        });
    }
    Ok(())
}

fn check_solid_and_wall(
    body: &Body,
    wall: f64,
    tolerance: Tolerance,
    refuse: &impl Fn(String) -> KernelError,
) -> Result<(), KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(refuse("shelling requires a solid body".to_owned()));
    }
    if body.shells.is_empty() || body.face_count() == 0 {
        return Err(refuse("the body has no faces to hollow".to_owned()));
    }
    if !wall.is_finite() || wall <= 0.0 {
        return Err(refuse(
            "the wall is not a positive distance, so there is nothing to hollow".to_owned(),
        ));
    }
    check_tolerance(tolerance)
}

fn map_validation(res: Result<(), ValidationError>) -> Result<(), KernelError> {
    res.map_err(|err| match err {
        ValidationError::PositiveVolume | ValidationError::DegenerateEdge => {
            KernelError::Degenerate { what: err.check() }
        }
        other => KernelError::InvalidTopology {
            check: other.check(),
        },
    })
}

fn flip_sense(sense: Sense) -> Sense {
    match sense {
        Sense::Forward => Sense::Reversed,
        Sense::Reversed => Sense::Forward,
    }
}

fn find_face(body: &Body, id: EntityId) -> Option<&Face> {
    body.shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| f.id == id)
}

fn find_coedge_sense(face: &Face, edge_id: EntityId) -> Option<Sense> {
    face.loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find(|c| c.edge == edge_id)
        .map(|c| c.sense)
}

/// Select the face(s) most aligned with `towards` (used by `shell(..., "top" | "bottom")`).
fn select_extreme_faces(
    body: &Body,
    towards: Vector3,
    tolerance: Tolerance,
) -> Option<Vec<EntityId>> {
    let mut scored: Vec<(EntityId, f64, f64)> = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(surface) = body.surface(face.surface) else {
                continue;
            };
            let centroid = face_centroid(body, face);
            let normal = match surface {
                SurfaceDef::Plane { normal, .. } => {
                    if face.sense == Sense::Forward {
                        *normal
                    } else {
                        *normal * -1.0
                    }
                }
                _ => {
                    if let Some((u, v)) = pcurve::parameters(surface, centroid) {
                        let n = surface.eval(u, v).normal;
                        if face.sense == Sense::Forward {
                            n
                        } else {
                            n * -1.0
                        }
                    } else {
                        Vector3::ZERO
                    }
                }
            };
            let align = normal.dot(towards);
            let height = Vector3::from(centroid).dot(towards);
            scored.push((face.id, align, height));
        }
    }
    if scored.is_empty() {
        return None;
    }
    // Prefer planar faces aligned with `towards`, breaking ties by extreme height along `towards`.
    let max_align = scored
        .iter()
        .map(|s| s.1)
        .max_by(f64::total_cmp)
        .unwrap_or(0.0);
    if max_align > 1.0 - 1e-6 {
        let top_height = scored
            .iter()
            .filter(|s| s.1 > 1.0 - 1e-6)
            .map(|s| s.2)
            .max_by(f64::total_cmp)
            .unwrap_or(0.0);
        let ids: Vec<EntityId> = scored
            .iter()
            .filter(|s| s.1 > 1.0 - 1e-6 && (s.2 - top_height).abs() <= tolerance.linear * 10.0)
            .map(|s| s.0)
            .collect();
        if !ids.is_empty() {
            return Some(ids);
        }
    }
    // Fallback for curved faces (e.g. Sphere hemispheres): pick face with highest centroid/align.
    let best = scored
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)))?;
    Some(vec![best.0])
}

fn face_centroid(body: &Body, face: &Face) -> Point3 {
    let mut sum = Vector3::ZERO;
    let mut count = 0usize;
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            if let Some(edge) = body.edge(coedge.edge)
                && let Some(curve) = body.curve(edge.curve)
            {
                sum = sum + Vector3::from(curve.point_at(0.5));
                count += 1;
            }
        }
    }
    if count == 0 {
        Point3::default()
    } else {
        let v = sum * (1.0 / count as f64);
        Point3::new(v.x, v.y, v.z)
    }
}

// -------------------------------------------------------------------------------------------------
// Closed hollow shell (2-shell solid)
// -------------------------------------------------------------------------------------------------

fn closed_hollow_shell(
    body: &Body,
    wall: f64,
    tolerance: Tolerance,
    refuse: &impl Fn(String) -> KernelError,
) -> Result<Body, KernelError> {
    if is_pure_planar(body) && is_convex_planar(body, tolerance) {
        let half_spaces = planar_half_spaces(body)?;
        let shifted: Vec<(Point3, Vector3)> = half_spaces
            .into_iter()
            .map(|(origin, outward)| (origin + outward * (-wall), outward))
            .collect();
        let inner = convex_body(&shifted, tolerance, refuse)?;
        return combine_bodies(body, &inner, BooleanOperation::Removal, tolerance);
    }

    let (inner, _) = offset_solid_mapped(body, -wall, tolerance)?;
    if inner_stays_inside_body(body, &inner, &BTreeSet::new(), tolerance) {
        let mut b = SolidAssembler::new(tolerance);
        b.append_body_shell(body, false);
        b.append_body_shell(&inner, true);
        let mut out = b.finish(BodyKind::Solid);
        pcurve::fill_pcurves(&mut out);
        if validate(&out).is_ok() {
            return Ok(out);
        }
    }
    crate::fuse::general_fuse(body, &inner, BooleanOperation::Removal, tolerance)
        .map(|res| res.body)
}

fn inner_stays_inside_body(
    outer: &Body,
    inner: &Body,
    inner_open_set: &BTreeSet<EntityId>,
    tolerance: Tolerance,
) -> bool {
    for in_face in inner.shells.iter().flat_map(|s| &s.faces) {
        if inner_open_set.contains(&in_face.id) {
            continue;
        }
        if let Some((pt, _)) = crate::classify::sample_interior_point(inner, in_face, tolerance)
            && matches!(
                crate::classify::classify_point(outer, pt, tolerance),
                Ok(crate::classify::PointLocation::Outside)
            )
        {
            return false;
        }
    }
    true
}

// -------------------------------------------------------------------------------------------------
// Planar shelling (convex, general-plane prism, and 3D concave planar)
// -------------------------------------------------------------------------------------------------

fn is_convex_planar(body: &Body, tolerance: Tolerance) -> bool {
    let Ok(planes) = planar_half_spaces(body) else {
        return false;
    };
    for vertex in &body.vertices {
        for (origin, outward) in &planes {
            let distance = (Vector3::from(vertex.point) - Vector3::from(*origin)).dot(*outward);
            if distance > tolerance.linear {
                return false;
            }
        }
    }
    true
}

fn planar_half_spaces(body: &Body) -> Result<Vec<(Point3, Vector3)>, KernelError> {
    let mut planes = Vec::new();
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Removal),
                "expected planar face",
            ));
        };
        let outward = if face.sense == Sense::Forward {
            *normal
        } else {
            *normal * -1.0
        };
        planes.push((*origin, outward));
    }
    Ok(planes)
}

fn shell_planar_faces(
    body: &Body,
    open_set: &BTreeSet<EntityId>,
    wall: f64,
    tolerance: Tolerance,
    refuse: &impl Fn(String) -> KernelError,
) -> Result<Body, KernelError> {
    if is_convex_planar(body, tolerance) {
        let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
        let mut half_spaces = Vec::with_capacity(faces.len());
        for face in faces {
            let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
                continue;
            };
            let outward = if face.sense == Sense::Forward {
                *normal
            } else {
                *normal * -1.0
            };
            let step = if open_set.contains(&face.id) {
                wall
            } else {
                -wall
            };
            half_spaces.push((*origin + outward * step, outward));
        }
        let inner = convex_body(&half_spaces, tolerance, refuse)?;
        return combine_bodies(body, &inner, BooleanOperation::Removal, tolerance);
    }

    // Try single-loop prism in any plane (preserving exact quarter-round reflex corners).
    if let Some(res) = profile_hollow_any_plane(body, wall, open_set, tolerance, refuse) {
        return res;
    }

    // Direct boundary-sewn open shelling handles multi-loop plates with holes and multi-face
    // open polyline sweeps whenever the inward offset stays cleanly inside `body`.
    if let Ok(sewn) = curved_shell_faces(body, open_set, wall, tolerance)
        && validate(&sewn).is_ok()
        && crate::tessellate::tessellate(&sewn, tolerance)
            .is_ok_and(|tris| crate::tessellate::is_closed(&tris))
    {
        return Ok(sewn);
    }

    // General 3D concave planar solid: offset all faces (closed by -wall, open by +wall) and subtract.
    concave_planar_shell(body, open_set, wall, tolerance)
}

/// Concave 3D planar solid shelling by offsetting closed faces inward and open faces outward,
/// recomputing vertices from incident offset planes, and subtracting the inner solid.
fn concave_planar_shell(
    body: &Body,
    open_set: &BTreeSet<EntityId>,
    wall: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    let mut edits: Vec<(EntityId, SurfaceDef, Sense, Option<Domain>)> =
        Vec::with_capacity(faces.len());
    for face in &faces {
        let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
            return Err(KernelError::Degenerate {
                what: "expected planar face",
            });
        };
        let outward = if face.sense == Sense::Forward {
            *normal
        } else {
            *normal * -1.0
        };
        let step = if open_set.contains(&face.id) {
            wall
        } else {
            -wall
        };
        let new_origin = *origin + outward * step;
        edits.push((
            face.id,
            SurfaceDef::plane(new_origin, *normal),
            face.sense,
            face.domain,
        ));
    }

    let mut new_vertex_pts: BTreeMap<EntityId, Point3> = BTreeMap::new();
    for vertex in &body.vertices {
        let pt = compute_offset_vertex(body, vertex, &edits, -wall, tolerance)?;
        new_vertex_pts.insert(vertex.id, pt);
    }

    let mut b = SolidAssembler::new(tolerance);
    let mut v_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for vertex in &body.vertices {
        let id = b.add_vertex(new_vertex_pts[&vertex.id]);
        v_map.insert(vertex.id, id);
    }

    let mut e_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for edge in &body.edges {
        let p0 = new_vertex_pts[&edge.vertices[0]];
        let p1 = new_vertex_pts[&edge.vertices[1]];
        if p0.distance(p1) <= tolerance.linear {
            return Err(KernelError::Degenerate {
                what: "wall is thicker than a feature edge",
            });
        }
        // Check that edge did not flip direction relative to original edge.
        let orig_p0 = body.vertex(edge.vertices[0]).unwrap().point;
        let orig_p1 = body.vertex(edge.vertices[1]).unwrap().point;
        if (p1 - p0).dot(orig_p1 - orig_p0) <= 0.0 {
            return Err(KernelError::Degenerate {
                what: "wall is thicker than the body somewhere: edge inverted",
            });
        }
        let id = b.add_edge(
            CurveDef::line(p0, p1),
            [v_map[&edge.vertices[0]], v_map[&edge.vertices[1]]],
        );
        e_map.insert(edge.id, id);
    }

    for (idx, face) in faces.iter().enumerate() {
        let loops = remap_loops(&face.loops, &e_map, false);
        b.add_face(edits[idx].1.clone(), edits[idx].2, loops, edits[idx].3);
    }

    let mut inner = b.finish(BodyKind::Solid);
    pcurve::fill_pcurves(&mut inner);
    map_validation(validate(&inner))?;
    match combine_bodies(body, &inner, BooleanOperation::Removal, tolerance) {
        Ok(res) => Ok(res),
        Err(KernelError::Unsupported { .. }) => {
            crate::fuse::general_fuse(body, &inner, BooleanOperation::Removal, tolerance)
                .map(|res| res.body)
        }
        Err(other) => Err(other),
    }
}

// -------------------------------------------------------------------------------------------------
// Curved & mixed analytic / filleted / NURBS shelling
// -------------------------------------------------------------------------------------------------

fn curved_shell_faces(
    body: &Body,
    open_set: &BTreeSet<EntityId>,
    wall: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let (inner, map) = offset_solid_mapped_with_open(body, -wall, Some(open_set), tolerance)?;
    let inner_open_set: BTreeSet<EntityId> = open_set
        .iter()
        .filter_map(|id| map.face_map.get(id).copied())
        .collect();

    if let Ok(sewn) = assemble_curved_shell(
        body,
        &inner,
        &map,
        open_set,
        &inner_open_set,
        wall,
        tolerance,
    ) {
        return Ok(sewn);
    }

    // Fallback: general boolean trimming if direct rim bridging cannot resolve overlapping
    // inner cavities (only when all open faces are planar so `+wall` cuts cleanly through them).
    let open_all_planar = open_set.iter().all(|fid| {
        find_face(body, *fid)
            .is_some_and(|f| matches!(body.surface(f.surface), Some(SurfaceDef::Plane { .. })))
    });
    if open_all_planar
        && let Ok((trim_inner, _)) =
            offset_solid_mapped_with_open_step(body, -wall, Some(open_set), Some(wall), tolerance)
        && let Ok(res) =
            crate::fuse::general_fuse(body, &trim_inner, BooleanOperation::Removal, tolerance)
    {
        return Ok(res.body);
    }

    assemble_curved_shell(
        body,
        &inner,
        &map,
        open_set,
        &inner_open_set,
        wall,
        tolerance,
    )
}

#[allow(clippy::too_many_arguments)]
fn assemble_curved_shell(
    body: &Body,
    inner: &Body,
    map: &OffsetMap,
    open_set: &BTreeSet<EntityId>,
    inner_open_set: &BTreeSet<EntityId>,
    wall: f64,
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
            out_v_map.entry(vid).or_insert_with(|| {
                let pt = body.vertex(vid).unwrap().point;
                b.add_vertex(pt)
            });
        }
        let orig_curve = body.curve(edge.curve).unwrap().clone();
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
            in_v_map.entry(vid).or_insert_with(|| {
                let pt = inner.vertex(vid).unwrap().point;
                b.add_vertex(pt)
            });
        }
        let in_curve = inner.curve(in_edge.curve).unwrap().clone();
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
        let surf = body.surface(face.surface).unwrap().clone();
        let loops = remap_loops(&face.loops, &out_e_map, false);
        b.add_face(surf, face.sense, loops, face.domain);
    }
    for in_face in &inner_faces {
        if inner_open_set.contains(&in_face.id) {
            continue;
        }
        let in_surf = inner.surface(in_face.surface).unwrap().clone();
        let in_loops = remap_loops(&in_face.loops, &in_e_map, true);
        b.add_face(in_surf, flip_sense(in_face.sense), in_loops, in_face.domain);
    }

    // Bridge open faces:
    // If an open face is planar (single outer loop) OR its boundary lies in one plane (e.g. a
    // hemisphere opened at its equator), we can bridge its rim with a single planar annulus face!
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
                    rim_coedges_outer.push(Coedge {
                        edge: out_e_map[&coedge.edge],
                        sense: coedge.sense,
                        pcurve: None,
                    });
                    rim_coedges_inner.push(Coedge {
                        edge: in_e_map[&in_eid],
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
                        match body.curve(body.edge(face.loops[0].coedges[0].edge).unwrap().curve) {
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
                    let plane_tol = (tolerance.linear * 10.0).max(1e-6);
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
                    let e0 = body.edge(face.loops[0].coedges[0].edge).unwrap();
                    let CurveDef::Circle { centre, normal, .. } = body.curve(e0.curve).unwrap()
                    else {
                        unreachable!()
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
                    let e0 = body.edge(face.loops[0].coedges[0].edge).unwrap();
                    let CurveDef::Circle { span, .. } = body.curve(e0.curve).unwrap() else {
                        unreachable!()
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
        let mut side_edges: BTreeMap<EntityId, EntityId> = BTreeMap::new();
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

                let orig_edge = body.edge(coedge.edge).unwrap();
                let Some(&in_eid) = map.edge_map.get(&coedge.edge) else {
                    continue;
                };
                let in_edge = inner.edge(in_eid).unwrap();
                let out_e = out_e_map[&coedge.edge];
                let in_e = in_e_map[&in_eid];

                let [v0, v1] = orig_edge.vertices;
                let [iv0, iv1] = in_edge.vertices;

                if v0 == v1 {
                    let wall_surf = build_closed_rim_surface(
                        body.curve(orig_edge.curve).unwrap(),
                        inner.curve(in_edge.curve).unwrap(),
                        -wall,
                        tolerance,
                    )?;
                    let loops = vec![
                        Loop {
                            internal: false,
                            split: None,
                            coedges: vec![Coedge {
                                edge: out_e,
                                sense: coedge.sense,
                                pcurve: None,
                            }],
                        },
                        Loop {
                            internal: false,
                            split: None,
                            coedges: vec![Coedge {
                                edge: in_e,
                                sense: flip_sense(coedge.sense),
                                pcurve: None,
                            }],
                        },
                    ];
                    let kept_face_id = adj_faces
                        .iter()
                        .copied()
                        .find(|fid| !open_set.contains(fid))
                        .unwrap();
                    let kept_face = find_face(body, kept_face_id).unwrap();
                    let kept_sense = find_coedge_sense(kept_face, coedge.edge).unwrap();
                    let wall_sense = orient_rim_wall_sense(
                        &wall_surf,
                        body.curve(orig_edge.curve).unwrap(),
                        inner.curve(in_edge.curve).unwrap(),
                        kept_face,
                        kept_sense,
                        body,
                    );
                    b.add_face(wall_surf, wall_sense, loops, None);
                } else {
                    let se0 = *side_edges.entry(v0).or_insert_with(|| {
                        let p_o = body.vertex(v0).unwrap().point;
                        let p_i = inner.vertex(iv0).unwrap().point;
                        b.add_edge(CurveDef::line(p_o, p_i), [out_v_map[&v0], in_v_map[&iv0]])
                    });
                    let se1 = *side_edges.entry(v1).or_insert_with(|| {
                        let p_o = body.vertex(v1).unwrap().point;
                        let p_i = inner.vertex(iv1).unwrap().point;
                        b.add_edge(CurveDef::line(p_o, p_i), [out_v_map[&v1], in_v_map[&iv1]])
                    });

                    let coedges = if coedge.sense == Sense::Forward {
                        vec![
                            Coedge {
                                edge: out_e,
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: se1,
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: in_e,
                                sense: Sense::Reversed,
                                pcurve: None,
                            },
                            Coedge {
                                edge: se0,
                                sense: Sense::Reversed,
                                pcurve: None,
                            },
                        ]
                    } else {
                        vec![
                            Coedge {
                                edge: out_e,
                                sense: Sense::Reversed,
                                pcurve: None,
                            },
                            Coedge {
                                edge: se0,
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: in_e,
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: se1,
                                sense: Sense::Reversed,
                                pcurve: None,
                            },
                        ]
                    };

                    let c0 = body.curve(orig_edge.curve).unwrap();
                    let c1 = inner.curve(in_edge.curve).unwrap();
                    let (wall_surf, wall_dom) = build_open_rim_surface(
                        c0,
                        c1,
                        body.vertex(v0).unwrap().point,
                        body.vertex(v1).unwrap().point,
                        inner.vertex(iv0).unwrap().point,
                        inner.vertex(iv1).unwrap().point,
                        tolerance,
                    )?;
                    let kept_face_id = adj_faces
                        .iter()
                        .copied()
                        .find(|fid| !open_set.contains(fid))
                        .unwrap();
                    let kept_face = find_face(body, kept_face_id).unwrap();
                    let kept_sense = find_coedge_sense(kept_face, coedge.edge).unwrap();
                    let wall_sense =
                        orient_rim_wall_sense(&wall_surf, c0, c1, kept_face, kept_sense, body);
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
// Mapped solid offsetting
// -------------------------------------------------------------------------------------------------

struct OffsetMap {
    edge_map: BTreeMap<EntityId, EntityId>,
    face_map: BTreeMap<EntityId, EntityId>,
}

fn offset_solid_mapped(
    body: &Body,
    distance: f64,
    tolerance: Tolerance,
) -> Result<(Body, OffsetMap), KernelError> {
    offset_solid_mapped_with_open(body, distance, None, tolerance)
}

fn offset_solid_mapped_with_open(
    body: &Body,
    distance: f64,
    open_set: Option<&BTreeSet<EntityId>>,
    tolerance: Tolerance,
) -> Result<(Body, OffsetMap), KernelError> {
    offset_solid_mapped_with_open_step(body, distance, open_set, None, tolerance)
}

fn offset_solid_mapped_with_open_step(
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
        let is_planar_open = open_set.is_some_and(|s| s.contains(&face.id))
            && matches!(surface, SurfaceDef::Plane { .. });
        let step = if is_planar_open {
            open_plane_step.unwrap_or(0.0)
        } else {
            distance
        };
        let (off_surf, off_dom) = if step == 0.0 {
            (surface.clone(), face.domain)
        } else {
            offset_surface_def(body, face, surface, step, tolerance)?
        };
        face_offsets.push((face.id, off_surf, face.sense, off_dom));
    }

    let mut new_vertex_pts: BTreeMap<EntityId, Point3> = BTreeMap::new();
    let mut vertex_err: Option<KernelError> = None;
    for vertex in &body.vertices {
        match compute_offset_vertex(body, vertex, &face_offsets, distance, tolerance) {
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
            let pt = compute_offset_vertex(body, vertex, &extended_offsets, distance, tolerance)?;
            new_vertex_pts.insert(vertex.id, pt);
        }
        // Only retain tangent extension on faces whose solved vertices actually fall outside
        // the unextended carrier surface's domain or miss it beyond residual tolerance.
        let residual_limit = (tolerance.linear * 10.0).max(1e-5);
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
                                    .closest_point(pt, None, tolerance.linear)
                                    .is_some_and(|p| {
                                        p.distance <= residual_limit
                                            && p.u >= u0 - 1e-7
                                            && p.u <= u1 + 1e-7
                                            && p.v >= v0 - 1e-7
                                            && p.v <= v1 + 1e-7
                                    })
                            } else {
                                orig_surf
                                    .closest_point(pt, None, tolerance.linear)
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
    for (idx, (fid, off_surf, _, off_dom)) in face_offsets.iter().enumerate() {
        all_face_ids.insert(*fid);
        let sref = SurfaceRef(working_body.surfaces.len());
        working_body.surfaces.push(off_surf.clone());
        let mut cur_idx = 0usize;
        for shell in &mut working_body.shells {
            for face in &mut shell.faces {
                if cur_idx == idx {
                    face.surface = sref;
                    face.domain = *off_dom;
                }
                cur_idx += 1;
            }
        }
    }
    let tol_lin = tolerance.linear.max(body.tolerance.linear);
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
            let loops = remap_loops(&face.loops, &edge_map, false);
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
    pcurve::fill_pcurves(&mut out);
    fill_nurbs_trim_pcurves(&mut out);
    map_validation(validate(&out))?;
    Ok((out, OffsetMap { edge_map, face_map }))
}

fn fill_nurbs_trim_pcurves(body: &mut Body) {
    const STEPS: usize = 16;
    let mut updates: Vec<(usize, usize, usize, usize, PCurve)> = Vec::new();
    for (s_idx, shell) in body.shells.iter().enumerate() {
        for (f_idx, face) in shell.faces.iter().enumerate() {
            let Some(surf @ SurfaceDef::Nurbs(patch)) = body.surface(face.surface) else {
                continue;
            };
            let ([u0, u1], [v0, v1]) = patch.domain();
            for (l_idx, loop_) in face.loops.iter().enumerate() {
                for (c_idx, coedge) in loop_.coedges.iter().enumerate() {
                    if coedge.pcurve.is_some() {
                        continue;
                    }
                    let Some(edge) = body.edge(coedge.edge) else {
                        continue;
                    };
                    let Some(curve) = body.curve(edge.curve) else {
                        continue;
                    };
                    let mut uvs = Vec::with_capacity(STEPS + 1);
                    let mut ok = true;
                    for k in 0..=STEPS {
                        let t = k as f64 / STEPS as f64;
                        let pt = curve.point_at(t);
                        let Some(proj) = surf.closest_point(pt, None, edge.tolerance.linear) else {
                            ok = false;
                            break;
                        };
                        let u = proj.u.clamp(u0, u1);
                        let v = proj.v.clamp(v0, v1);
                        uvs.push(Point2::new(u, v));
                    }
                    if !ok || uvs.len() != STEPS + 1 {
                        continue;
                    }
                    let mut knots = vec![0.0, 0.0];
                    for k in 1..STEPS {
                        knots.push(k as f64 / STEPS as f64);
                    }
                    knots.extend([1.0, 1.0]);
                    if let Ok(nc2) =
                        cadio_model::NurbsCurve2::new(1, uvs, vec![1.0; STEPS + 1], knots)
                    {
                        let cand = PCurve::Nurbs2(nc2);
                        if pcurve::agrees(surf, curve, &cand, edge.tolerance.linear) {
                            updates.push((s_idx, f_idx, l_idx, c_idx, cand));
                        }
                    }
                }
            }
        }
    }
    for (s_idx, f_idx, l_idx, c_idx, cand) in updates {
        body.shells[s_idx].faces[f_idx].loops[l_idx].coedges[c_idx].pcurve = Some(cand);
    }
}

fn offset_surface_def(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    distance: f64,
    tolerance: Tolerance,
) -> Result<(SurfaceDef, Option<Domain>), KernelError> {
    let min_r = tolerance.linear.max(1e-9);
    let sense_sign = match face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    let d_signed = sense_sign * distance;

    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let n = normal.normalized().ok_or(KernelError::Degenerate {
                what: "plane normal is zero",
            })?;
            Ok((SurfaceDef::plane(*origin + n * d_signed, n), face.domain))
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let new_radius = *radius + d_signed;
            if !new_radius.is_finite() || new_radius <= min_r {
                return Err(KernelError::Degenerate {
                    what: "cylinder offset collapses radius to zero or negative",
                });
            }
            Ok((
                SurfaceDef::cylinder(*origin, *axis, new_radius),
                face.domain,
            ))
        }
        SurfaceDef::Sphere { centre, radius } => {
            let new_radius = *radius + d_signed;
            if !new_radius.is_finite() || new_radius <= min_r {
                return Err(KernelError::Degenerate {
                    what: "sphere offset collapses radius to zero or negative",
                });
            }
            Ok((SurfaceDef::sphere(*centre, new_radius), face.domain))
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
            let delta_apex = -d_signed * (1.0 + slope * slope).sqrt() / *slope;
            let new_apex = *apex + ax * delta_apex;
            // Verify non-apex vertices do not collapse past the cone apex.
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if let Some(edge) = body.edge(coedge.edge) {
                        for vid in edge.vertices {
                            if let Some(v) = body.vertex(vid) {
                                if v.point.distance(*apex) <= min_r {
                                    continue;
                                }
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
            let new_dom = face
                .domain
                .map(|dom| Domain::new(dom.u0, dom.u1, dom.v0 - delta_apex, dom.v1 - delta_apex));
            Ok((SurfaceDef::cone(new_apex, ax, *slope), new_dom))
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let new_minor = *minor_radius + d_signed;
            if !new_minor.is_finite() || new_minor <= min_r {
                return Err(KernelError::Degenerate {
                    what: "torus offset collapses minor radius",
                });
            }
            if new_minor >= *major_radius - min_r {
                return Err(KernelError::Degenerate {
                    what: "torus offset becomes self-intersecting spindle",
                });
            }
            Ok((
                SurfaceDef::torus(*centre, *axis, *major_radius, new_minor),
                face.domain,
            ))
        }
        SurfaceDef::Nurbs(patch) => {
            let off_surf = offset_nurbs_surface_or_exact(patch, d_signed, tolerance)?;
            Ok((off_surf, face.domain))
        }
        SurfaceDef::Offset { base, distance: d0 } => {
            let total = *d0 + d_signed;
            Ok((simplify_offset(base, total), face.domain))
        }
        _ => Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "surface kind is outside the offset closure",
        )),
    }
}

fn extend_offset_surface_for_trim(surface: &SurfaceDef) -> SurfaceDef {
    match surface {
        SurfaceDef::Nurbs(patch) => {
            let ([u0, u1], [v0, v1]) = patch.domain();
            let pu = ((u1 - u0) * 0.25).max(1e-3);
            let pv = ((v1 - v0) * 0.25).max(1e-3);
            extend_nurbs_surface_tangent(patch, pu, pu, pv, pv)
                .map(SurfaceDef::nurbs)
                .unwrap_or_else(|_| surface.clone())
        }
        SurfaceDef::Offset { base, distance } => {
            let ext_base = extend_offset_surface_for_trim(base);
            SurfaceDef::offset(ext_base, *distance)
        }
        _ => surface.clone(),
    }
}

/// Extend a clamped `NurbsSurface` linearly along its boundary tangents without altering
/// its geometry inside `[u_low, u_high] x [v_low, v_high]`.
fn extend_nurbs_surface_tangent(
    patch: &NurbsSurface,
    pad_u_low: f64,
    pad_u_high: f64,
    pad_v_low: f64,
    pad_v_high: f64,
) -> Result<NurbsSurface, KernelError> {
    let u_ext = extend_nurbs_axis_u(patch, pad_u_low, pad_u_high)?;
    extend_nurbs_axis_v(&u_ext, pad_v_low, pad_v_high)
}

fn extend_nurbs_axis_u(
    patch: &NurbsSurface,
    pad_low: f64,
    pad_high: f64,
) -> Result<NurbsSurface, KernelError> {
    let p = patch.degree_u;
    let nu = patch.control.len();
    let nv = patch.control[0].len();
    if p == 0 || nu <= p {
        return Ok(patch.clone());
    }
    let ([u_low, u_high], _) = patch.domain();
    let clamped_low = patch.knots_u[..=p]
        .iter()
        .all(|&k| (k - u_low).abs() <= 1e-12);
    let clamped_high = patch.knots_u[nu..]
        .iter()
        .all(|&k| (k - u_high).abs() <= 1e-12);
    if !clamped_low || !clamped_high {
        return Ok(patch.clone());
    }

    let mut knots_u = patch.knots_u.clone();
    let mut control = patch.control.clone();
    let mut weights = patch.weights.clone();

    if pad_low > 0.0 && knots_u[p + 1] > u_low + 1e-14 {
        let span0 = knots_u[p + 1] - u_low;
        let mut pre_ctrl = vec![vec![Point3::default(); nv]; p];
        let mut pre_wt = vec![vec![1.0; nv]; p];
        for j in 0..nv {
            let p0 = control[0][j];
            let p1 = control[1][j];
            let w0 = weights[0][j];
            let w1 = weights[1][j];
            let deriv = (Vector3::from(p1) - Vector3::from(p0)) * (w1 / w0 / span0);
            for (slot, k) in (1..=p).rev().enumerate() {
                let pt = p0 + deriv * (-(pad_low * k as f64 / p as f64));
                pre_ctrl[slot][j] = pt;
                pre_wt[slot][j] = w0;
            }
        }
        knots_u.remove(0);
        let mut new_knots = vec![u_low - pad_low; p + 1];
        new_knots.extend(knots_u);
        knots_u = new_knots;
        pre_ctrl.extend(control);
        pre_wt.extend(weights);
        control = pre_ctrl;
        weights = pre_wt;
    }

    let cur_nu = control.len();
    if pad_high > 0.0 && u_high > knots_u[cur_nu - 1] + 1e-14 {
        let span1 = u_high - knots_u[cur_nu - 1];
        let mut post_ctrl = vec![vec![Point3::default(); nv]; p];
        let mut post_wt = vec![vec![1.0; nv]; p];
        for j in 0..nv {
            let pn = control[cur_nu - 1][j];
            let pm = control[cur_nu - 2][j];
            let wn = weights[cur_nu - 1][j];
            let wm = weights[cur_nu - 2][j];
            let deriv = (Vector3::from(pn) - Vector3::from(pm)) * (wm / wn / span1);
            for k in 1..=p {
                let pt = pn + deriv * (pad_high * k as f64 / p as f64);
                post_ctrl[k - 1][j] = pt;
                post_wt[k - 1][j] = wn;
            }
        }
        knots_u.pop();
        knots_u.extend(std::iter::repeat_n(u_high + pad_high, p + 1));
        control.extend(post_ctrl);
        weights.extend(post_wt);
    }

    NurbsSurface::new(
        patch.degree_u,
        patch.degree_v,
        control,
        weights,
        knots_u,
        patch.knots_v.clone(),
    )
    .map_err(|_| KernelError::Degenerate {
        what: "extended NURBS surface is invalid",
    })
}

fn extend_nurbs_axis_v(
    patch: &NurbsSurface,
    pad_low: f64,
    pad_high: f64,
) -> Result<NurbsSurface, KernelError> {
    let nu = patch.control.len();
    let nv = patch.control[0].len();
    let transposed_ctrl: Vec<Vec<Point3>> = (0..nv)
        .map(|j| (0..nu).map(|i| patch.control[i][j]).collect())
        .collect();
    let transposed_wt: Vec<Vec<f64>> = (0..nv)
        .map(|j| (0..nu).map(|i| patch.weights[i][j]).collect())
        .collect();
    let trans = NurbsSurface::new(
        patch.degree_v,
        patch.degree_u,
        transposed_ctrl,
        transposed_wt,
        patch.knots_v.clone(),
        patch.knots_u.clone(),
    )
    .map_err(|_| KernelError::Degenerate {
        what: "transposed NURBS surface is invalid",
    })?;
    let ext = extend_nurbs_axis_u(&trans, pad_low, pad_high)?;
    let enu = ext.control.len();
    let env = ext.control[0].len();
    let back_ctrl: Vec<Vec<Point3>> = (0..env)
        .map(|j| (0..enu).map(|i| ext.control[i][j]).collect())
        .collect();
    let back_wt: Vec<Vec<f64>> = (0..env)
        .map(|j| (0..enu).map(|i| ext.weights[i][j]).collect())
        .collect();
    NurbsSurface::new(
        patch.degree_u,
        patch.degree_v,
        back_ctrl,
        back_wt,
        patch.knots_u.clone(),
        ext.knots_u,
    )
    .map_err(|_| KernelError::Degenerate {
        what: "extended NURBS surface is invalid",
    })
}

/// Collapse an offset of a canonical analytic surface into the shifted/resized canonical
/// surface, keeping `SurfaceDef::Offset` for free-form/general bases or collapsed radii.
pub fn simplify_offset(base: &SurfaceDef, distance: f64) -> SurfaceDef {
    if !distance.is_finite() {
        return SurfaceDef::offset(base.clone(), distance);
    }
    match base {
        SurfaceDef::Plane { origin, normal } => {
            if let Some(n) = normal.normalized() {
                SurfaceDef::plane(*origin + n * distance, n)
            } else {
                SurfaceDef::offset(base.clone(), distance)
            }
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let new_radius = *radius + distance;
            if new_radius.is_finite() && new_radius > 1e-12 {
                SurfaceDef::cylinder(*origin, *axis, new_radius)
            } else {
                SurfaceDef::offset(base.clone(), distance)
            }
        }
        SurfaceDef::Sphere { centre, radius } => {
            let new_radius = *radius + distance;
            if new_radius.is_finite() && new_radius > 1e-12 {
                SurfaceDef::sphere(*centre, new_radius)
            } else {
                SurfaceDef::offset(base.clone(), distance)
            }
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            if let Some(ax) = axis.normalized()
                && slope.is_finite()
                && slope.abs() > 1e-12
            {
                let delta_apex = -distance * (1.0 + slope * slope).sqrt() / *slope;
                SurfaceDef::cone(*apex + ax * delta_apex, ax, *slope)
            } else {
                SurfaceDef::offset(base.clone(), distance)
            }
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let new_minor = *minor_radius + distance;
            if new_minor.is_finite() && new_minor > 1e-12 {
                SurfaceDef::torus(*centre, *axis, *major_radius, new_minor)
            } else {
                SurfaceDef::offset(base.clone(), distance)
            }
        }
        SurfaceDef::Offset {
            base: inner,
            distance: d0,
        } => simplify_offset(inner, *d0 + distance),
        SurfaceDef::Extrusion { .. } | SurfaceDef::Revolution { .. } | SurfaceDef::Nurbs(_) => {
            SurfaceDef::offset(base.clone(), distance)
        }
    }
}

/// Smoothly fit a bicubic `NurbsSurface` to `S(u, v) + d_signed * n(u, v)`, falling back to
/// exact `SurfaceDef::Offset` when uniform B-spline fitting cannot reach tolerance.
fn offset_nurbs_surface_or_exact(
    patch: &NurbsSurface,
    d_signed: f64,
    tolerance: Tolerance,
) -> Result<SurfaceDef, KernelError> {
    let ([u_low, u_high], [v_low, v_high]) = patch.domain();
    let check_steps = 10usize;
    for i in 0..=check_steps {
        let u = u_low + (u_high - u_low) * i as f64 / check_steps as f64;
        for j in 0..=check_steps {
            let v = v_low + (v_high - v_low) * j as f64 / check_steps as f64;
            let d2 = nurbs_ops::evaluate_surface_d2(patch, u, v);
            if d2.normal.length() <= 1e-12 {
                continue;
            }
            for k in d2.principal_curvatures {
                // Principal curvatures in `evaluate_surface_d2` are signed against `normal`.
                if 1.0 - d_signed * k <= 1e-4 {
                    return Err(KernelError::Degenerate {
                        what: "NURBS surface offset collapses curvature",
                    });
                }
            }
        }
    }

    // Interpolate on a clamped cubic B-spline grid over `[u_low, u_high] x [v_low, v_high]`,
    // refining if mid-span deviation exceeds `tolerance.linear`.
    let mut n_u = (patch.control.len() + 2).clamp(6, 16);
    let mut n_v = (patch.control[0].len() + 2).clamp(6, 16);
    let tol_limit = (tolerance.linear * 100.0).max(1e-4);

    loop {
        let knots_u = clamped_uniform_knots(u_low, u_high, 3, n_u);
        let knots_v = clamped_uniform_knots(v_low, v_high, 3, n_v);
        let grev_u = greville_abscissae(&knots_u, 3);
        let grev_v = greville_abscissae(&knots_v, 3);

        let mut grid = vec![vec![Point3::default(); n_v]; n_u];
        for (i, &u) in grev_u.iter().enumerate() {
            for (j, &v) in grev_v.iter().enumerate() {
                let d2 = nurbs_ops::evaluate_surface_d2(patch, u, v);
                if d2.normal.length() <= 1e-12 {
                    return Ok(SurfaceDef::offset(
                        SurfaceDef::nurbs(patch.clone()),
                        d_signed,
                    ));
                }
                grid[i][j] = d2.point + d2.normal * d_signed;
            }
        }

        let mat_u: Vec<Vec<f64>> = grev_u
            .iter()
            .map(|&u| bspline_basis_row(&knots_u, 3, n_u, u))
            .collect();
        let mat_v: Vec<Vec<f64>> = grev_v
            .iter()
            .map(|&v| bspline_basis_row(&knots_v, 3, n_v, v))
            .collect();

        let mut temp = vec![vec![Point3::default(); n_v]; n_u];
        for j in 0..n_v {
            let rhs: Vec<[f64; 3]> = (0..n_u)
                .map(|i| [grid[i][j].x, grid[i][j].y, grid[i][j].z])
                .collect();
            let Some(sol) = solve_linear_system(&mat_u, &rhs) else {
                return Ok(SurfaceDef::offset(
                    SurfaceDef::nurbs(patch.clone()),
                    d_signed,
                ));
            };
            for i in 0..n_u {
                temp[i][j] = Point3::new(sol[i][0], sol[i][1], sol[i][2]);
            }
        }

        let mut control = vec![vec![Point3::default(); n_v]; n_u];
        for i in 0..n_u {
            let rhs: Vec<[f64; 3]> = (0..n_v)
                .map(|j| [temp[i][j].x, temp[i][j].y, temp[i][j].z])
                .collect();
            let Some(sol) = solve_linear_system(&mat_v, &rhs) else {
                return Ok(SurfaceDef::offset(
                    SurfaceDef::nurbs(patch.clone()),
                    d_signed,
                ));
            };
            for j in 0..n_v {
                control[i][j] = Point3::new(sol[j][0], sol[j][1], sol[j][2]);
            }
        }

        let weights = vec![vec![1.0; n_v]; n_u];
        let fitted = NurbsSurface::new(3, 3, control, weights, knots_u, knots_v).map_err(|_| {
            KernelError::Degenerate {
                what: "fitted offset NURBS surface is invalid",
            }
        })?;

        // Check mid-span fit accuracy against `tolerance.linear`.
        let mut max_err = 0.0_f64;
        let eval_steps = 12usize;
        for i in 0..=eval_steps {
            let u = u_low + (u_high - u_low) * i as f64 / eval_steps as f64;
            for j in 0..=eval_steps {
                let v = v_low + (v_high - v_low) * j as f64 / eval_steps as f64;
                let d2 = nurbs_ops::evaluate_surface_d2(patch, u, v);
                let target = d2.point + d2.normal * d_signed;
                let (got, _, _) = crate::nurbs::evaluate(&fitted, u, v);
                max_err = max_err.max(got.distance(target));
            }
        }
        if max_err <= tol_limit {
            return Ok(SurfaceDef::nurbs(fitted));
        }
        if n_u >= 24 && n_v >= 24 {
            if max_err <= tol_limit * 10.0 {
                return Ok(SurfaceDef::nurbs(fitted));
            }
            return Ok(SurfaceDef::offset(
                SurfaceDef::nurbs(patch.clone()),
                d_signed,
            ));
        }
        n_u = (n_u + 4).min(24);
        n_v = (n_v + 4).min(24);
    }
}

fn clamped_uniform_knots(low: f64, high: f64, degree: usize, count: usize) -> Vec<f64> {
    let interior = count.saturating_sub(degree + 1);
    let mut knots = Vec::with_capacity(count + degree + 1);
    knots.extend(std::iter::repeat_n(low, degree + 1));
    for i in 1..=interior {
        knots.push(low + (high - low) * i as f64 / (interior + 1) as f64);
    }
    knots.extend(std::iter::repeat_n(high, degree + 1));
    knots
}

fn greville_abscissae(knots: &[f64], degree: usize) -> Vec<f64> {
    let count = knots.len() - degree - 1;
    (0..count)
        .map(|i| knots[i + 1..i + 1 + degree].iter().sum::<f64>() / degree as f64)
        .collect()
}

fn bspline_basis_row(knots: &[f64], degree: usize, count: usize, t: f64) -> Vec<f64> {
    let mut row = vec![0.0; count];
    let n = count - 1;
    if (t - knots[n + 1]).abs() <= 1e-14 || t >= knots[n + 1] {
        row[n] = 1.0;
        return row;
    }
    if (t - knots[degree]).abs() <= 1e-14 || t <= knots[degree] {
        row[0] = 1.0;
        return row;
    }
    let mut span = degree;
    for i in degree..=n {
        if t >= knots[i] && t < knots[i + 1] {
            span = i;
            break;
        }
    }
    let mut basis = vec![0.0; degree + 1];
    basis[0] = 1.0;
    let mut left = vec![0.0; degree + 1];
    let mut right = vec![0.0; degree + 1];
    for j in 1..=degree {
        left[j] = t - knots[span + 1 - j];
        right[j] = knots[span + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            let denom = right[r + 1] + left[j - r];
            let temp = if denom.abs() > 1e-30 {
                basis[r] / denom
            } else {
                0.0
            };
            basis[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        basis[j] = saved;
    }
    for (r, val) in basis.into_iter().enumerate() {
        row[span - degree + r] = val;
    }
    row
}

fn solve_linear_system<const K: usize>(
    matrix: &[Vec<f64>],
    rhs: &[[f64; K]],
) -> Option<Vec<[f64; K]>> {
    let n = matrix.len();
    if n == 0 || rhs.len() != n {
        return None;
    }
    let mut a: Vec<Vec<f64>> = matrix.to_vec();
    let mut b: Vec<[f64; K]> = rhs.to_vec();
    for col in 0..n {
        let mut pivot = col;
        let mut best = a[col][col].abs();
        for (row, r_vals) in a.iter().enumerate().skip(col + 1) {
            if r_vals[col].abs() > best {
                best = r_vals[col].abs();
                pivot = row;
            }
        }
        if best <= 1e-14 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let inv = 1.0 / a[col][col];
        for val in a[col].iter_mut().skip(col) {
            *val *= inv;
        }
        for val in &mut b[col] {
            *val *= inv;
        }
        for row in 0..n {
            if row == col {
                continue;
            }
            let factor = a[row][col];
            if factor.abs() <= 1e-18 {
                continue;
            }
            let (pivot_row, target_row) = if row < col {
                let (head, tail) = a.split_at_mut(col);
                (&tail[0], &mut head[row])
            } else {
                let (head, tail) = a.split_at_mut(row);
                (&head[col], &mut tail[0])
            };
            for (t, p) in target_row.iter_mut().zip(pivot_row.iter()).skip(col) {
                *t -= factor * *p;
            }
            let (b_pivot, b_target) = if row < col {
                let (head, tail) = b.split_at_mut(col);
                (&tail[0], &mut head[row])
            } else {
                let (head, tail) = b.split_at_mut(row);
                (&head[col], &mut tail[0])
            };
            for (t, p) in b_target.iter_mut().zip(b_pivot.iter()) {
                *t -= factor * *p;
            }
        }
    }
    Some(b)
}

// -------------------------------------------------------------------------------------------------
// Vertex & Edge Offset Recomputation
// -------------------------------------------------------------------------------------------------

fn compute_offset_vertex(
    body: &Body,
    vertex: &Vertex,
    face_offsets: &[(EntityId, SurfaceDef, Sense, Option<Domain>)],
    distance: f64,
    tolerance: Tolerance,
) -> Result<Point3, KernelError> {
    let mut incident: Vec<(usize, &Face, &SurfaceDef, &SurfaceDef)> = Vec::new();
    for (idx, face) in body.shells.iter().flat_map(|s| &s.faces).enumerate() {
        let uses_v = face.loops.iter().any(|l| {
            l.coedges.iter().any(|c| {
                body.edge(c.edge)
                    .is_some_and(|e| e.vertices[0] == vertex.id || e.vertices[1] == vertex.id)
            })
        });
        if uses_v {
            let old_s = body.surface(face.surface).unwrap();
            let new_s = &face_offsets[idx].1;
            incident.push((idx, face, old_s, new_s));
        }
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
        let ax = axis.normalized().unwrap();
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
            && vertex.point.distance(*old_a) <= tolerance.linear.max(1e-9)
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
                        let ok = planes
                            .iter()
                            .all(|(o, n)| ((pt - *o).dot(*n)).abs() <= tolerance.linear.max(1e-6));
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
                    let ax = axis.normalized().unwrap();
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
                    let ax = axis.normalized().unwrap();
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
        let signed = if let Some(proj) = new_s.closest_point(vertex.point, None, tolerance.linear) {
            (proj.point - vertex.point).dot(n)
        } else {
            distance
        };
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
            let Some(proj) = new_s.closest_point(x, None, tolerance.linear) else {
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
    let residual_limit = (tolerance.linear * 10.0).max(1e-5);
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
                .closest_point(snapped, None, tolerance.linear)
                .is_some_and(|p| p.distance <= residual_limit)
        })
    {
        x = snapped;
    }

    // Verify final point lies on every incident offset surface within tolerance.
    for (_, _, _, new_s) in &incident {
        let Some(proj) = new_s.closest_point(x, None, tolerance.linear) else {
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

fn surface_normal_at(surface: &SurfaceDef, sense: Sense, point: Point3) -> Vector3 {
    let n = match surface {
        SurfaceDef::Plane { normal, .. } => *normal,
        SurfaceDef::Cylinder { origin, axis, .. } => {
            let ax = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            let off = point - *origin;
            (off - ax * off.dot(ax))
                .normalized()
                .unwrap_or(Vector3::ZERO)
        }
        SurfaceDef::Sphere { centre, .. } => {
            (point - *centre).normalized().unwrap_or(Vector3::ZERO)
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            ..
        } => {
            let ax = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            let off = point - *centre;
            let rad = (off - ax * off.dot(ax))
                .normalized()
                .unwrap_or_else(|| CurveDef::basis(ax).0);
            let major_pt = *centre + rad * *major_radius;
            (point - major_pt).normalized().unwrap_or(rad)
        }
        _ => {
            if let Some(proj) = surface.closest_point(point, None, 1e-6) {
                surface.eval(proj.u, proj.v).normal
            } else {
                Vector3::ZERO
            }
        }
    };
    if sense == Sense::Forward { n } else { n * -1.0 }
}

fn compute_offset_edge_curve(
    body: &Body,
    edge: &Edge,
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
            if p0.distance(p1) <= tolerance.linear {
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
                // Closed circle: project old centre onto plane through p0 with `normal`.
                let n = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                let new_c = *centre + n * ((p0 - *centre).dot(n));
                let new_r = p0.distance(new_c);
                if new_r <= tolerance.linear {
                    return Err(KernelError::Degenerate {
                        what: "circle edge collapsed during offset",
                    });
                }
                let new_start = CurveDef::angle_of(new_c, n, p0);
                return Ok(CurveDef::arc(new_c, n, new_r, new_start, *span));
            }
            // Open arc: offset midpoint onto adjacent offset surfaces and fit circle through 3 pts.
            let old_mid = old_curve.point_at(0.5);
            let adj_surfs = edge_adjacent_offset_surfaces(body, edge.id, face_offsets);
            let mid_pt = project_point_onto_surfaces(old_mid, &adj_surfs, distance, tolerance)?;
            if let Some(circ) = circle_through_three_points(p0, mid_pt, p1, *normal, *span) {
                let q1 = circ.point_at(0.25);
                let q3 = circ.point_at(0.75);
                let fits_surfs = adj_surfs.iter().all(|(_, _, new_s)| {
                    new_s
                        .closest_point(q1, None, tolerance.linear)
                        .is_some_and(|p| p.distance <= tolerance.linear)
                        && new_s
                            .closest_point(q3, None, tolerance.linear)
                            .is_some_and(|p| p.distance <= tolerance.linear)
                });
                if fits_surfs {
                    return Ok(circ);
                }
            }
            // Fallback to NURBS curve if degenerate or non-circular.
            fit_offset_nurbs_curve(old_curve, &adj_surfs, p0, p1, distance, tolerance)
        }
        _ => {
            let adj_surfs = edge_adjacent_offset_surfaces(body, edge.id, face_offsets);
            fit_offset_nurbs_curve(old_curve, &adj_surfs, p0, p1, distance, tolerance)
        }
    }
}

fn edge_adjacent_offset_surfaces<'a>(
    body: &'a Body,
    edge_id: EntityId,
    face_offsets: &'a [(EntityId, SurfaceDef, Sense, Option<Domain>)],
) -> Vec<(Sense, &'a SurfaceDef, &'a SurfaceDef)> {
    let mut out = Vec::new();
    for (idx, face) in body.shells.iter().flat_map(|s| &s.faces).enumerate() {
        let has_edge = face
            .loops
            .iter()
            .any(|l| l.coedges.iter().any(|c| c.edge == edge_id));
        if has_edge {
            out.push((
                face.sense,
                body.surface(face.surface).unwrap(),
                &face_offsets[idx].1,
            ));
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
            .closest_point(seed, None, tolerance.linear)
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
            let Some(proj) = new_s.closest_point(x, None, tolerance.linear) else {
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
    let residual_limit = (tolerance.linear * 10.0).max(1e-5);
    for (_, _, new_s) in surfs {
        let Some(proj) = new_s.closest_point(x, None, tolerance.linear) else {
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
    let target_tol = (tolerance.linear * 0.5).max(1e-9);
    let mut best_curve: Option<CurveDef> = None;
    let mut best_err = f64::INFINITY;
    let mut best_pts: Vec<Point3> = Vec::new();

    for n_pts in [9usize, 17, 33, 65, 97] {
        let knots = clamped_uniform_knots(0.0, 1.0, 3, n_pts);
        let grev = greville_abscissae(&knots, 3);
        let mat: Vec<Vec<f64>> = grev
            .iter()
            .map(|&t| bspline_basis_row(&knots, 3, n_pts, t))
            .collect();
        let mut pts = Vec::with_capacity(n_pts);
        let mut prev_delta = p0 - old_curve.point_at(0.0);
        for (i, &t) in grev.iter().enumerate() {
            let p = if i == 0 {
                p0
            } else if i + 1 == n_pts {
                p1
            } else {
                let old_pt = old_curve.point_at(t);
                let continued = old_pt + prev_delta;
                let proj = project_point_onto_surfaces_with_seed(continued, adj_surfs, tolerance)
                    .or_else(|_| {
                    project_point_onto_surfaces(old_pt, adj_surfs, distance, tolerance)
                })?;
                prev_delta = proj - old_pt;
                proj
            };
            pts.push(p);
        }
        let rhs: Vec<[f64; 3]> = pts.iter().map(|p| [p.x, p.y, p.z]).collect();
        let sol = solve_linear_system(&mat, &rhs).ok_or(KernelError::Degenerate {
            what: "offset NURBS curve fitting failed",
        })?;
        let control: Vec<Point3> = sol
            .into_iter()
            .map(|c| Point3::new(c[0], c[1], c[2]))
            .collect();
        let nc = cadio_model::nurbs::NurbsCurve::new(3, control, vec![1.0; n_pts], knots).map_err(
            |_| KernelError::Degenerate {
                what: "fitted offset NURBS curve is invalid",
            },
        )?;
        let cand = CurveDef::Nurbs(nc);

        let mut max_surf_err = 0.0_f64;
        for step in 1..=64 {
            let t = step as f64 / 65.0;
            let pt = cand.point_at(t);
            for (_, _, new_s) in adj_surfs {
                if let Some(proj) = new_s.closest_point(pt, None, tolerance.linear) {
                    max_surf_err = max_surf_err.max(proj.distance);
                }
            }
        }
        if max_surf_err < best_err {
            best_err = max_surf_err;
            best_curve = Some(cand.clone());
            best_pts = pts;
        }
        if max_surf_err <= target_tol {
            return Ok(cand);
        }
    }

    // If uniform parameterization still exceeds target_tol, try chord-length knot parameterization
    // on the densest sampled points (common when source curve knots are strongly non-uniform).
    if best_err > target_tol
        && best_pts.len() >= 17
        && let Ok(chord_curve) = fit_chord_length_bspline(&best_pts)
    {
        let mut chord_err = 0.0_f64;
        for step in 1..=64 {
            let t = step as f64 / 65.0;
            let pt = chord_curve.point_at(t);
            for (_, _, new_s) in adj_surfs {
                if let Some(proj) = new_s.closest_point(pt, None, tolerance.linear) {
                    chord_err = chord_err.max(proj.distance);
                }
            }
        }
        if chord_err < best_err {
            best_curve = Some(chord_curve);
        }
    }

    best_curve.ok_or(KernelError::Degenerate {
        what: "offset NURBS curve fitting failed",
    })
}

fn fit_chord_length_bspline(pts: &[Point3]) -> Result<CurveDef, KernelError> {
    let n = pts.len();
    let mut params = vec![0.0_f64; n];
    let mut total = 0.0_f64;
    for i in 1..n {
        total += (pts[i] - pts[i - 1]).length();
        params[i] = total;
    }
    if total <= 1e-12 {
        return Err(KernelError::Degenerate {
            what: "chord-length B-spline fit has zero chord length",
        });
    }
    for p in &mut params {
        *p /= total;
    }
    params[n - 1] = 1.0;

    let deg = 3usize;
    let m = n + deg + 1;
    let mut knots = vec![0.0_f64; m];
    for j in 1..(n - deg) {
        let sum: f64 = params.iter().skip(j).take(deg).sum();
        knots[j + deg] = sum / deg as f64;
    }
    for slot in knots.iter_mut().take(m).skip(n) {
        *slot = 1.0;
    }
    let mat: Vec<Vec<f64>> = params
        .iter()
        .map(|&t| bspline_basis_row(&knots, deg, n, t))
        .collect();
    let rhs: Vec<[f64; 3]> = pts.iter().map(|p| [p.x, p.y, p.z]).collect();
    let sol = solve_linear_system(&mat, &rhs).ok_or(KernelError::Degenerate {
        what: "chord-length B-spline linear solve failed",
    })?;
    let control: Vec<Point3> = sol
        .into_iter()
        .map(|c| Point3::new(c[0], c[1], c[2]))
        .collect();
    let nc =
        cadio_model::nurbs::NurbsCurve::new(deg, control, vec![1.0; n], knots).map_err(|_| {
            KernelError::Degenerate {
                what: "chord-length B-spline is invalid",
            }
        })?;
    Ok(CurveDef::Nurbs(nc))
}

// -------------------------------------------------------------------------------------------------
// Rim-wall surface builders (for thicken_sheet and open curved shelling)
// -------------------------------------------------------------------------------------------------

fn build_closed_rim_surface(
    c0: &CurveDef,
    c1: &CurveDef,
    thickness: f64,
    tolerance: Tolerance,
) -> Result<SurfaceDef, KernelError> {
    let _ = (thickness, tolerance);
    if let (
        CurveDef::Circle {
            centre: cen0,
            normal: n0,
            radius: r0,
            ..
        },
        CurveDef::Circle {
            centre: cen1,
            normal: n1,
            radius: r1,
            ..
        },
    ) = (c0, c1)
    {
        let ax = n0.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        let axial = (*cen1 - *cen0).dot(ax);
        if axial.abs() <= 1e-7 && n0.dot(*n1).abs() > 1.0 - 1e-6 {
            return Ok(SurfaceDef::plane(*cen0, ax));
        }
        if (r0 - r1).abs() <= 1e-7 {
            return Ok(SurfaceDef::cylinder(*cen0, ax, *r0));
        }
        let slope = (r1 - r0) / axial;
        let apex = *cen0 + ax * (-*r0 / slope);
        return Ok(SurfaceDef::cone(apex, ax, slope));
    }
    Err(KernelError::unsupported(
        Capability::Boolean(BooleanOperation::Removal),
        "closed rim curve is not a circle",
    ))
}

fn build_open_rim_surface(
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
            (c0.point_at(t) - origin).dot(unit_n).abs() <= tolerance.linear
                && (c1.point_at(t) - origin).dot(unit_n).abs() <= tolerance.linear
        })
    };
    // Check if both curves are lines and lie on a common plane within tolerance.
    if matches!(c0, CurveDef::Line { .. }) && matches!(c1, CurveDef::Line { .. }) {
        let u = p01 - p00;
        let v = p10 - p00;
        let n = u.cross(v);
        if let Some(unit_n) = n.normalized()
            && ((p11 - p00).dot(unit_n)).abs() <= tolerance.linear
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
        if (*cen1 - *cen0).dot(ax).abs() <= tolerance.linear
            && n0.dot(*n1).abs() > 1.0 - 1e-12
            && plane_fits(*cen0, ax)
        {
            return Ok((SurfaceDef::plane(*cen0, ax), None));
        }
        // Check if coaxial cylinder (same radius, shifted along axis).
        if let (CurveDef::Circle { radius: r0, .. }, CurveDef::Circle { radius: r1, .. }) = (c0, c1)
            && (r0 - r1).abs() <= tolerance.linear
            && n0.dot(*n1).abs() > 1.0 - 1e-12
        {
            let radial_shift = (*cen1 - *cen0) - ax * ((*cen1 - *cen0).dot(ax));
            let cyl_fits = radial_shift.length() <= tolerance.linear
                && (0..=4).all(|step| {
                    let t = step as f64 / 4.0;
                    let on_cyl = |pt: Point3| {
                        let out = pt - *cen0;
                        ((out - ax * out.dot(ax)).length() - *r0).abs() <= tolerance.linear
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

fn orient_rim_wall_sense(
    wall_surf: &SurfaceDef,
    c0: &CurveDef,
    c1: &CurveDef,
    adj_face: &Face,
    adj_coedge_sense: Sense,
    body: &Body,
) -> Sense {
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
    let adj_surf = body.surface(adj_face.surface).unwrap();
    let sheet_n = surface_normal_at(adj_surf, adj_face.sense, p0);
    let local_outward = tangent.cross(sheet_n);

    if surf_n.dot(local_outward) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    }
}

// -------------------------------------------------------------------------------------------------
// Topology Helpers (Adjacency & SolidAssembler)
// -------------------------------------------------------------------------------------------------

struct Adjacency {
    edge_faces: BTreeMap<EntityId, Vec<EntityId>>,
}

impl Adjacency {
    fn build(body: &Body) -> Self {
        let mut edge_faces: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        for shell in &body.shells {
            for face in &shell.faces {
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        let list = edge_faces.entry(coedge.edge).or_default();
                        if !list.contains(&face.id) {
                            list.push(face.id);
                        }
                    }
                }
            }
        }
        Self { edge_faces }
    }
}

struct SolidAssembler {
    builder: Builder,
    tolerance: Tolerance,
    vertices: Vec<Vertex>,
    edges: Vec<Edge>,
    curves: Vec<CurveDef>,
    surfaces: Vec<SurfaceDef>,
    shells: Vec<Shell>,
    current_faces: Vec<Face>,
}

impl SolidAssembler {
    fn new(tolerance: Tolerance) -> Self {
        Self {
            builder: Builder::new(),
            tolerance,
            vertices: Vec::new(),
            edges: Vec::new(),
            curves: Vec::new(),
            surfaces: Vec::new(),
            shells: Vec::new(),
            current_faces: Vec::new(),
        }
    }

    fn add_vertex(&mut self, point: Point3) -> EntityId {
        let id = self.builder.id();
        self.vertices.push(Vertex {
            id,
            point,
            tolerance: self.tolerance,
        });
        id
    }

    fn add_edge(&mut self, curve: CurveDef, vertices: [EntityId; 2]) -> EntityId {
        let curve_ref = CurveRef(self.curves.len());
        self.curves.push(curve);
        let id = self.builder.id();
        self.edges.push(Edge {
            id,
            curve: curve_ref,
            vertices,
            tolerance: self.tolerance,
        });
        id
    }

    fn add_face(
        &mut self,
        surface: SurfaceDef,
        sense: Sense,
        loops: Vec<Loop>,
        domain: Option<Domain>,
    ) {
        let surface_ref = SurfaceRef(self.surfaces.len());
        self.surfaces.push(surface);
        let id = self.builder.id();
        self.current_faces.push(Face {
            id,
            surface: surface_ref,
            sense,
            loops,
            domain,
            tolerance: self.tolerance,
        });
    }

    fn append_body_shell(&mut self, body: &Body, flip_faces: bool) {
        let mut v_map = BTreeMap::new();
        for v in &body.vertices {
            v_map.insert(v.id, self.add_vertex(v.point));
        }
        let mut e_map = BTreeMap::new();
        for e in &body.edges {
            let curve = body.curve(e.curve).unwrap().clone();
            e_map.insert(
                e.id,
                self.add_edge(curve, [v_map[&e.vertices[0]], v_map[&e.vertices[1]]]),
            );
        }
        for shell in &body.shells {
            let mut shell_faces = Vec::new();
            for face in &shell.faces {
                let surf = body.surface(face.surface).unwrap().clone();
                let s_ref = SurfaceRef(self.surfaces.len());
                self.surfaces.push(surf);
                let loops = remap_loops(&face.loops, &e_map, flip_faces);
                shell_faces.push(Face {
                    id: self.builder.id(),
                    surface: s_ref,
                    sense: if flip_faces {
                        flip_sense(face.sense)
                    } else {
                        face.sense
                    },
                    loops,
                    domain: face.domain,
                    tolerance: self.tolerance,
                });
            }
            if !shell_faces.is_empty() {
                self.shells.push(Shell { faces: shell_faces });
            }
        }
    }

    fn flush_shell(&mut self) {
        if !self.current_faces.is_empty() {
            self.shells.push(Shell {
                faces: std::mem::take(&mut self.current_faces),
            });
        }
    }

    fn finish(mut self, kind: BodyKind) -> Body {
        self.flush_shell();
        Body {
            kind,
            id: self.builder.id(),
            sweep: None,
            shells: self.shells,
            edges: self.edges,
            vertices: self.vertices,
            surfaces: self.surfaces,
            curves: self.curves,
            tolerance: self.tolerance,
        }
    }
}

fn remap_loops(
    loops: &[Loop],
    edge_map: &BTreeMap<EntityId, EntityId>,
    reverse: bool,
) -> Vec<Loop> {
    loops
        .iter()
        .map(|l| {
            let mut coedges: Vec<Coedge> = l
                .coedges
                .iter()
                .map(|c| Coedge {
                    edge: edge_map[&c.edge],
                    sense: if reverse {
                        flip_sense(c.sense)
                    } else {
                        c.sense
                    },
                    pcurve: None,
                })
                .collect();
            if reverse {
                coedges.reverse();
            }
            Loop {
                internal: l.internal,
                split: l.split,
                coedges,
            }
        })
        .collect()
}

// -------------------------------------------------------------------------------------------------
// Convex half-space polyhedron & arbitrary-plane prism erosion (preserved & generalized)
// -------------------------------------------------------------------------------------------------

/// The convex body a set of outward half-spaces shares, as a body the kernel can cut with.
fn convex_body(
    half_spaces: &[(Point3, Vector3)],
    tolerance: Tolerance,
    refuse: &impl Fn(String) -> KernelError,
) -> Result<Body, KernelError> {
    let count = half_spaces.len();
    if count < 4 {
        return Err(refuse(
            "the hollow needs at least four planes to bound a region, and this body has fewer"
                .to_owned(),
        ));
    }
    let mut points: Vec<Point3> = Vec::new();
    let mut owners: Vec<Vec<usize>> = Vec::new();
    let mut on_plane: Vec<Vec<usize>> = vec![Vec::new(); count];
    for i in 0..count {
        for j in (i + 1)..count {
            for k in (j + 1)..count {
                let Some(point) = intersect_three(half_spaces[i], half_spaces[j], half_spaces[k])
                else {
                    continue;
                };
                let inside = half_spaces.iter().all(|(origin, outward)| {
                    (Vector3::from(point) - Vector3::from(*origin)).dot(*outward)
                        <= tolerance.linear
                });
                if !inside {
                    continue;
                }
                let existing = points.iter().position(|other| {
                    (Vector3::from(*other) - Vector3::from(point)).length() <= 1e-9
                });
                let index = match existing {
                    Some(index) => index,
                    None => {
                        points.push(point);
                        owners.push(Vec::new());
                        points.len() - 1
                    }
                };
                for plane in [i, j, k] {
                    if !owners[index].contains(&plane) {
                        owners[index].push(plane);
                    }
                }
            }
        }
    }
    if points.len() < 4 {
        return Err(refuse(
            "the wall is thicker than the body somewhere, so the half-spaces it leaves share no \
             region"
                .to_owned(),
        ));
    }
    for (index, owner) in owners.iter().enumerate() {
        for plane in owner {
            on_plane[*plane].push(index);
        }
    }
    let mut faces: Vec<(usize, Vec<usize>)> = Vec::new();
    for plane in 0..count {
        let mut ring: Vec<usize> = on_plane[plane].clone();
        ring.sort_unstable();
        ring.dedup();
        if ring.len() < 3 {
            continue;
        }
        let (_, outward) = half_spaces[plane];
        let centre = ring.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, index| {
            sum + Vector3::from(points[*index])
        }) * (1.0 / ring.len() as f64);
        let helper = if outward.z.abs() < 0.9 {
            Vector3::new(0.0, 0.0, 1.0)
        } else {
            Vector3::new(1.0, 0.0, 0.0)
        };
        let right = outward.cross(helper).normalized().unwrap_or(helper);
        let up = outward.cross(right);
        ring.sort_by(|a, b| {
            let one = Vector3::from(points[*a]) - centre;
            let two = Vector3::from(points[*b]) - centre;
            one.dot(up)
                .atan2(one.dot(right))
                .total_cmp(&two.dot(up).atan2(two.dot(right)))
        });
        faces.push((plane, ring));
    }
    if faces.len() < 4 {
        return Err(refuse(
            "the hollow's half-spaces shared no closed region".to_owned(),
        ));
    }
    let mut builder = Builder::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut vertex_id: Vec<EntityId> = Vec::new();
    for point in &points {
        let id = builder.id();
        vertex_id.push(id);
        vertices.push(Vertex {
            id,
            point: *point,
            tolerance,
        });
    }
    let mut edges: Vec<Edge> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut edge_of: BTreeMap<(usize, usize), EntityId> = BTreeMap::new();
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut body_faces: Vec<Face> = Vec::new();
    for (plane, ring) in &faces {
        let (origin, outward) = half_spaces[*plane];
        surfaces.push(SurfaceDef::plane(origin, outward));
        let surface = SurfaceRef(surfaces.len() - 1);
        let mut coedges = Vec::new();
        for step in 0..ring.len() {
            let (a, b) = (ring[step], ring[(step + 1) % ring.len()]);
            let key = if a < b { (a, b) } else { (b, a) };
            let id = match edge_of.get(&key) {
                Some(id) => *id,
                None => {
                    let (from, to) = if a < b {
                        (points[a], points[b])
                    } else {
                        (points[b], points[a])
                    };
                    let delta = Vector3::from(to) - Vector3::from(from);
                    let length = delta.length();
                    curves.push(CurveDef::Line {
                        origin: from,
                        direction: delta.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0)),
                        length,
                    });
                    let id = builder.id();
                    edges.push(Edge {
                        id,
                        curve: CurveRef(curves.len() - 1),
                        vertices: [
                            vertex_id[if a < b { a } else { b }],
                            vertex_id[if a < b { b } else { a }],
                        ],
                        tolerance,
                    });
                    edge_of.insert(key, id);
                    id
                }
            };
            let sense = if a < b {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            coedges.push(Coedge {
                pcurve: None,
                edge: id,
                sense,
            });
        }
        body_faces.push(Face {
            domain: None,
            id: builder.id(),
            surface,
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges,
            }],
            tolerance,
        });
    }
    let mut body = Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![Shell { faces: body_faces }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance,
    };
    pcurve::fill_pcurves(&mut body);
    Ok(body)
}

/// The point three planes share, when they are not parallel.
fn intersect_three(
    one: (Point3, Vector3),
    two: (Point3, Vector3),
    three: (Point3, Vector3),
) -> Option<Point3> {
    let (n1, n2, n3) = (one.1, two.1, three.1);
    let cross23 = n2.cross(n3);
    let determinant = n1.dot(cross23);
    if determinant.abs() <= 1e-12 {
        return None;
    }
    let d1 = n1.dot(Vector3::from(one.0));
    let d2 = n2.dot(Vector3::from(two.0));
    let d3 = n3.dot(Vector3::from(three.0));
    let point = (cross23 * d1 + n3.cross(n1) * d2 + n1.cross(n2) * d3) * (1.0 / determinant);
    Some(Point3::new(point.x, point.y, point.z))
}

/// A concave prism's hollow: its cap's own profile moved in by the wall, extruded along the
/// prism's axis (works in any orientation).
fn profile_hollow_any_plane(
    body: &Body,
    wall: f64,
    open_set: &BTreeSet<EntityId>,
    tolerance: Tolerance,
    refuse: &impl Fn(String) -> KernelError,
) -> Option<Result<Body, KernelError>> {
    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    if faces.len() < 5 {
        return None;
    }
    // Find a candidate sweep axis from the first pair of parallel opposite-facing planes.
    let mut axis_dir: Option<Vector3> = None;
    for i in 0..faces.len() {
        let Some(SurfaceDef::Plane { normal: ni, .. }) = body.surface(faces[i].surface) else {
            return None;
        };
        let mut parallel_count = 0usize;
        let mut perp_all = true;
        for f in &faces {
            let Some(SurfaceDef::Plane { normal: nj, .. }) = body.surface(f.surface) else {
                return None;
            };
            let dot = ni.dot(*nj).abs();
            if dot > 1.0 - 1e-9 {
                parallel_count += 1;
            } else if dot > 1e-9 {
                perp_all = false;
                break;
            }
        }
        if parallel_count == 2 && perp_all {
            axis_dir = Some(*ni);
            break;
        }
    }
    let ax = axis_dir?;
    let mut caps: Vec<(f64, usize, EntityId)> = Vec::new();
    for (idx, face) in faces.iter().enumerate() {
        let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
            return None;
        };
        if normal.dot(ax).abs() > 1.0 - 1e-9 {
            caps.push((Vector3::from(*origin).dot(ax), idx, face.id));
        } else if open_set.contains(&face.id) {
            // An open side face cannot be handled by cap-extrusion alone.
            return None;
        }
    }
    if caps.len() != 2 {
        return None;
    }
    caps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let bottom = caps[0].0;
    let top = caps[1].0;
    let cap = faces[caps[0].1];
    let Some(cap_loop) = cap.loops.first() else {
        return Some(Err(refuse(
            "the prism's cap has no loop, so there is no profile to move in".to_owned(),
        )));
    };
    if cap.loops.len() > 1 {
        return None;
    }
    let (right, up) = CurveDef::basis(ax);
    let points = match loop_points_in_basis(body, cap_loop, right, up, tolerance) {
        Ok(points) => points,
        Err(reason) => return Some(Err(refuse(reason))),
    };
    let sagitta = (wall * 1e-3).max(tolerance.linear);
    let Some(eroded) = erode_profile(&points, wall, sagitta) else {
        return Some(Err(refuse(
            "the wall is thicker than the body somewhere: the profile moved in by the wall crosses \
             itself, so no hollow is left"
                .to_owned(),
        )));
    };
    let profile = match Profile::polyline(&eroded) {
        Ok(profile) => profile,
        Err(error) => {
            return Some(Err(refuse(format!(
                "the wall is thicker than the body somewhere: the profile moved in by the wall \
                 does not bound a region ({error:?})"
            ))));
        }
    };
    let low = if open_set.contains(&caps[0].2) {
        bottom - wall
    } else {
        bottom + wall
    };
    let high = if open_set.contains(&caps[1].2) {
        top + wall
    } else {
        top - wall
    };
    if high - low <= tolerance.linear {
        return Some(Err(refuse(
            "the wall is thicker than the body: no height is left between the two faces it moves \
             in"
            .to_owned(),
        )));
    }
    let ax_mid = ax * ((low + high) * 0.5);
    let plane_origin = Point3::new(ax_mid.x, ax_mid.y, ax_mid.z);
    let plane = cadio_model::Plane::new(plane_origin, ax, right);
    let half = (high - low) * 0.5;
    let inner = match crate::extrude::extrude_on(
        &profile,
        plane,
        crate::Limit::offset(half),
        crate::Limit::offset(half),
        tolerance,
    ) {
        Ok(inner) => inner,
        Err(error) => return Some(Err(error)),
    };
    Some(combine_bodies(
        body,
        &inner,
        BooleanOperation::Removal,
        tolerance,
    ))
}

/// The cap's loop as a 2D polygon in `(right, up)`, arcs walked in chords.
fn loop_points_in_basis(
    body: &Body,
    loop_: &Loop,
    right: Vector3,
    up: Vector3,
    tolerance: Tolerance,
) -> Result<Vec<Point2>, String> {
    let project = |p: Point3| Point2::new(Vector3::from(p).dot(right), Vector3::from(p).dot(up));
    let mut points: Vec<Point2> = Vec::new();
    let mut push = |point: Point2| {
        if points
            .last()
            .is_none_or(|last| (last.x - point.x).abs() > 1e-12 || (last.y - point.y).abs() > 1e-12)
        {
            points.push(point);
        }
    };
    for coedge in &loop_.coedges {
        let edge = body
            .edges
            .iter()
            .find(|edge| edge.id == coedge.edge)
            .ok_or_else(|| "the cap's loop names an edge the body does not have".to_owned())?;
        let curve = body
            .curves
            .get(edge.curve.0)
            .ok_or_else(|| "the cap's loop names a curve the body does not have".to_owned())?;
        let forward = coedge.sense == Sense::Forward;
        match curve {
            CurveDef::Line {
                origin,
                direction,
                length,
            } => {
                let start = if forward {
                    *origin
                } else {
                    *origin + *direction * *length
                };
                push(project(start));
            }
            CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            } => {
                if *radius <= 0.0 {
                    return Err("the cap's profile has an arc of no radius".to_owned());
                }
                let each = if tolerance.linear >= *radius {
                    std::f64::consts::PI
                } else {
                    2.0 * (1.0 - tolerance.linear / *radius).acos()
                };
                let sweep = span.abs();
                let steps = ((sweep / each).ceil() as usize).clamp(1, 1024);
                let (from, to) = if forward == (*span > 0.0) {
                    (*start, *start + *span)
                } else {
                    (*start + *span, *start)
                };
                let (cr, cu) = CurveDef::basis(*normal);
                for step in 0..steps {
                    let angle = from + (to - from) * step as f64 / steps as f64;
                    let point = Vector3::from(*centre)
                        + cr * (*radius * angle.cos())
                        + cu * (*radius * angle.sin());
                    push(project(Point3::new(point.x, point.y, point.z)));
                }
            }
            _ => {
                return Err(
                    "the cap's profile has a curve other than a line or an arc, and the hollow \
                     reads only those"
                        .to_owned(),
                );
            }
        }
    }
    if points.len() < 3 {
        return Err("the cap's profile has fewer than three points".to_owned());
    }
    Ok(points)
}

/// A polygon moved in by `wall`: edges move, convex corners meet, reflex corners become an arc
/// walked in chords whose sagitta is under `sagitta`.
fn erode_profile(points: &[Point2], wall: f64, sagitta: f64) -> Option<Vec<Point2>> {
    let mut ring = points.to_vec();
    if signed_area(&ring) < 0.0 {
        ring.reverse();
    }
    let count = ring.len();
    let mut moved: Vec<Point2> = Vec::new();
    for index in 0..count {
        let previous = ring[(index + count - 1) % count];
        let here = ring[index];
        let next = ring[(index + 1) % count];
        let into = unit(previous, here)?;
        let out = unit(here, next)?;
        let left_into = Point2::new(-into.y, into.x);
        let left_out = Point2::new(-out.y, out.x);
        let one = Point2::new(here.x + left_into.x * wall, here.y + left_into.y * wall);
        let two = Point2::new(here.x + left_out.x * wall, here.y + left_out.y * wall);
        let turn = into.x * out.y - into.y * out.x;
        if turn < -1e-12 {
            let from = (one.y - here.y).atan2(one.x - here.x);
            let mut to = (two.y - here.y).atan2(two.x - here.x);
            while to > from {
                to -= std::f64::consts::TAU;
            }
            let sweep = from - to;
            let each = if sagitta >= wall {
                std::f64::consts::PI
            } else {
                2.0 * (1.0 - sagitta / wall).acos()
            };
            let steps = ((sweep / each).ceil() as usize).clamp(1, 64);
            for step in 0..steps {
                let angle = from - sweep * step as f64 / steps as f64;
                moved.push(Point2::new(
                    here.x + wall * angle.cos(),
                    here.y + wall * angle.sin(),
                ));
            }
        } else {
            match meet(one, into, two, out) {
                Some(point) => moved.push(point),
                None => moved.push(one),
            }
        }
    }
    (moved.len() >= 3).then_some(moved)
}

fn signed_area(points: &[Point2]) -> f64 {
    let count = points.len();
    (0..count)
        .map(|index| {
            let here = points[index];
            let next = points[(index + 1) % count];
            here.x * next.y - next.x * here.y
        })
        .sum::<f64>()
        * 0.5
}

fn unit(from: Point2, to: Point2) -> Option<Vector3> {
    let delta = Vector3::new(to.x - from.x, to.y - from.y, 0.0);
    let length = delta.length();
    (length > 1e-12).then(|| delta * (1.0 / length))
}

fn meet(
    one: Point2,
    one_direction: Vector3,
    two: Point2,
    two_direction: Vector3,
) -> Option<Point2> {
    let determinant = one_direction.x * -two_direction.y - one_direction.y * -two_direction.x;
    if determinant.abs() < 1e-12 {
        return None;
    }
    let delta = Point2::new(two.x - one.x, two.y - one.y);
    let along = (delta.x * -two_direction.y - delta.y * -two_direction.x) / determinant;
    Some(Point2::new(
        one.x + one_direction.x * along,
        one.y + one_direction.y * along,
    ))
}

/// Build an open `BodyKind::Sheet` from one or more NURBS surface patches.
///
/// Each patch becomes a four-sided face carried by the patch's own surface, its boundary loops
/// taken at the patch's `u`/`v` domain and their pcurves restated by [`crate::pcurve`]. Nothing is
/// approximated: a patch that does not validate is refused in the patch's own words.
pub fn sheet_body_from_surfaces(
    surfaces: &[NurbsSurface],
    tolerance: Tolerance,
) -> Result<Body, String> {
    if surfaces.is_empty() {
        return Err("cannot build a sheet body from zero NURBS surfaces".to_owned());
    }
    let mut builder = Builder::new();
    let mut body_surfaces = Vec::with_capacity(surfaces.len());
    let mut curves = Vec::with_capacity(surfaces.len() * 4);
    let mut edges = Vec::with_capacity(surfaces.len() * 4);
    let mut vertices = Vec::with_capacity(surfaces.len() * 4);
    let mut faces = Vec::with_capacity(surfaces.len());

    for surf in surfaces {
        surf.validate().map_err(|error| error.to_string())?;
        let nu = surf.control.len();
        let nv = surf.control[0].len();
        let u0 = *surf.knots_u.first().ok_or("empty u knots")?;
        let u1 = *surf.knots_u.last().ok_or("empty u knots")?;
        let v0 = *surf.knots_v.first().ok_or("empty v knots")?;
        let v1 = *surf.knots_v.last().ok_or("empty v knots")?;

        let v00 = builder.id();
        let v10 = builder.id();
        let v11 = builder.id();
        let v01 = builder.id();
        for (id, u, v) in [(v00, u0, v0), (v10, u1, v0), (v11, u1, v1), (v01, u0, v1)] {
            vertices.push(Vertex {
                id,
                point: crate::nurbs::evaluate(surf, u, v).0,
                tolerance,
            });
        }

        let c_bot = cadio_model::nurbs::NurbsCurve::new(
            surf.degree_u,
            (0..nu).map(|i| surf.control[i][0]).collect(),
            (0..nu).map(|i| surf.weights[i][0]).collect(),
            surf.knots_u.clone(),
        )
        .map_err(|error| error.to_string())?;
        let c_right = cadio_model::nurbs::NurbsCurve::new(
            surf.degree_v,
            surf.control[nu - 1].clone(),
            surf.weights[nu - 1].clone(),
            surf.knots_v.clone(),
        )
        .map_err(|error| error.to_string())?;
        let c_top = cadio_model::nurbs::NurbsCurve::new(
            surf.degree_u,
            (0..nu).map(|i| surf.control[i][nv - 1]).collect(),
            (0..nu).map(|i| surf.weights[i][nv - 1]).collect(),
            surf.knots_u.clone(),
        )
        .map_err(|error| error.to_string())?;
        let c_left = cadio_model::nurbs::NurbsCurve::new(
            surf.degree_v,
            surf.control[0].clone(),
            surf.weights[0].clone(),
            surf.knots_v.clone(),
        )
        .map_err(|error| error.to_string())?;

        let mut push_edge = |curve: cadio_model::nurbs::NurbsCurve, a: EntityId, b: EntityId| {
            let cref = CurveRef(curves.len());
            curves.push(CurveDef::Nurbs(curve));
            let eid = builder.id();
            edges.push(Edge {
                id: eid,
                curve: cref,
                vertices: [a, b],
                tolerance,
            });
            eid
        };

        let e_bot = push_edge(c_bot, v00, v10);
        let e_right = push_edge(c_right, v10, v11);
        let e_top = push_edge(c_top, v01, v11);
        let e_left = push_edge(c_left, v00, v01);

        let sref = SurfaceRef(body_surfaces.len());
        body_surfaces.push(SurfaceDef::Nurbs(Box::new(surf.clone())));

        faces.push(Face {
            id: builder.id(),
            surface: sref,
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![
                    Coedge {
                        edge: e_bot,
                        sense: Sense::Forward,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(u0, v0),
                            to: Point2::new(u1, v0),
                        }),
                    },
                    Coedge {
                        edge: e_right,
                        sense: Sense::Forward,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(u1, v0),
                            to: Point2::new(u1, v1),
                        }),
                    },
                    Coedge {
                        edge: e_top,
                        sense: Sense::Reversed,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(u0, v1),
                            to: Point2::new(u1, v1),
                        }),
                    },
                    Coedge {
                        edge: e_left,
                        sense: Sense::Reversed,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(u0, v0),
                            to: Point2::new(u0, v1),
                        }),
                    },
                ],
            }],
            domain: Some(Domain::new(u0, u1, v0, v1)),
            tolerance,
        });
    }

    let mut body = Body {
        id: builder.id(),
        kind: BodyKind::Sheet,
        shells: vec![Shell { faces }],
        vertices,
        edges,
        surfaces: body_surfaces,
        curves,
        tolerance,
        sweep: None,
    };
    pcurve::fill_pcurves(&mut body);
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reflex_corner_is_moved_in_as_a_quarter_round() {
        let bracket = [
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 4.0),
            (10.0, 4.0),
            (10.0, 8.0),
            (0.0, 8.0),
        ]
        .map(|(x, y)| Point2::new(x, y));
        let eroded = erode_profile(&bracket, 1.5, 1e-9).expect("an inset");
        let area = signed_area(&eroded);
        let expected =
            120.0 - 56.0 * 1.5 + 5.0 * 1.5 * 1.5 - std::f64::consts::PI * 1.5 * 1.5 / 4.0;
        assert!((area - expected).abs() < 0.01, "{area} against {expected}");
    }
}
