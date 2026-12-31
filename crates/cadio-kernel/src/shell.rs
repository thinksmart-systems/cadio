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

use crate::nurbs::fit::{
    bspline_basis_row, clamped_uniform_knots, greville_abscissae, solve_linear_system,
};
mod curved;
mod offset;
mod offset_surface;
mod planar;
mod rim;
mod thicken;
mod trim_offset;
mod trim_offset_2d;

pub use offset::offset_solid;
pub use offset_surface::simplify_offset;
pub use thicken::{sheet_body_from_surfaces, thicken_sheet};

use curved::curved_shell_faces;
use offset::{fill_nurbs_trim_pcurves, offset_solid_mapped};
use planar::{convex_body, is_convex_planar, planar_half_spaces, shell_planar_faces};

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::commands::ShellParams;
use cadio_model::nurbs::NurbsSurface;
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    PCurve, Point2, Point3, Profile, Sense, Shell, SolidBoundary, SurfaceDef, SurfaceRef,
    Tolerance, TopologyJournal, Vector3, Vertex,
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
    if shells
        .iter()
        .any(|s| matches!(s.boundary, Some(SolidBoundary::Void(_))))
    {
        return Err(refuse(
            "a cavity cannot be shelled as independent material".into(),
        ));
    }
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
        combined.append_body_shell(&sub_out, None)?;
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
        shells: vec![Shell::new(faces)],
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
    let plane_tol = (tolerance.linear() * 10.0).max(1e-5);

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

// -------------------------------------------------------------------------------------------------
// Validation & shared helpers
// -------------------------------------------------------------------------------------------------

fn check_tolerance(tolerance: Tolerance) -> Result<(), KernelError> {
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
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
            let mut normal = match surface {
                SurfaceDef::Plane { normal, .. } => *normal,
                SurfaceDef::Nurbs(ns) => crate::nurbs::support_plane(ns, tolerance.linear())
                    .map_or(Vector3::ZERO, |(_, normal)| normal),
                _ => pcurve::parameters(surface, centroid)
                    .map_or(Vector3::ZERO, |(u, v)| surface.eval(u, v).normal),
            };
            if face.sense == Sense::Reversed {
                normal = normal * -1.;
            }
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
            .filter(|s| s.1 > 1.0 - 1e-6 && (s.2 - top_height).abs() <= tolerance.linear() * 10.0)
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
    let convex = is_pure_planar(body) && is_convex_planar(body, tolerance);
    let inner = if convex {
        let shifted: Vec<_> = planar_half_spaces(body)?
            .into_iter()
            .map(|(origin, outward)| (origin + outward * (-wall), outward))
            .collect();
        convex_body(&shifted, tolerance, refuse)?
    } else {
        match offset_solid_mapped(body, -wall, tolerance) {
            Ok((mapped, _)) => mapped,
            Err(err) => {
                if let Ok(trimmed) =
                    trim_offset::shell_with_local_trimming(body, &BTreeSet::new(), wall, tolerance)
                {
                    return Ok(trimmed);
                }
                return Err(err);
            }
        }
    };
    if convex || inner_stays_inside_body(body, &inner, &BTreeSet::new(), tolerance) {
        let mut b = SolidAssembler::new(tolerance);
        let owner = b.builder.id();
        b.append_body_shell(body, Some(SolidBoundary::Outer(owner)))?;
        b.append_body_shell(&inner, Some(SolidBoundary::Void(owner)))?;
        let mut out = b.finish(BodyKind::Solid);
        pcurve::fill_pcurves(&mut out);
        if validate(&out).is_ok() {
            if crate::tessellate::tessellate(&out, tolerance)
                .is_ok_and(|tris| crate::tessellate::is_closed(&tris))
            {
                return Ok(out);
            }
            if let Ok(trimmed) =
                trim_offset::shell_with_local_trimming(body, &BTreeSet::new(), wall, tolerance)
            {
                return Ok(trimmed);
            }
            return Ok(out);
        }
    }
    match crate::fuse::general_fuse(body, &inner, BooleanOperation::Removal, tolerance) {
        Ok(res) => Ok(res.body),
        Err(err) => trim_offset::shell_with_local_trimming(body, &BTreeSet::new(), wall, tolerance)
            .map_err(|_| err),
    }
}

fn inner_stays_inside_body(
    outer: &Body,
    inner: &Body,
    inner_open_set: &BTreeSet<EntityId>,
    tolerance: Tolerance,
) -> bool {
    let mut classifier: Option<crate::classify::PointClassifier<'_>> = None;
    for in_face in inner.shells.iter().flat_map(|s| &s.faces) {
        if inner_open_set.contains(&in_face.id) {
            continue;
        }
        if let Some((pt, _)) = crate::classify::sample_interior_point(inner, in_face, tolerance) {
            let probe = classifier
                .get_or_insert_with(|| crate::classify::PointClassifier::new(outer, tolerance));
            if matches!(
                probe.classify(pt),
                Ok(crate::classify::PointLocation::Outside)
            ) {
                return false;
            }
        }
    }
    true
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

fn deg(what: &'static str) -> KernelError {
    KernelError::Degenerate { what }
}
fn req_vertex(body: &Body, id: EntityId) -> Result<Point3, KernelError> {
    body.vertex(id)
        .map(|v| v.point)
        .ok_or_else(|| deg("missing vertex"))
}
fn req_edge(body: &Body, id: EntityId) -> Result<&Edge, KernelError> {
    body.edge(id).ok_or_else(|| deg("missing edge"))
}
fn req_curve(body: &Body, r: CurveRef) -> Result<&CurveDef, KernelError> {
    body.curve(r).ok_or_else(|| deg("missing curve"))
}
fn req_surface(body: &Body, r: SurfaceRef) -> Result<&SurfaceDef, KernelError> {
    body.surface(r).ok_or_else(|| deg("missing surface"))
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

    fn append_body_shell(
        &mut self,
        body: &Body,
        role: Option<SolidBoundary>,
    ) -> Result<(), KernelError> {
        let flip_faces = matches!(role, Some(SolidBoundary::Void(_)));
        self.append_body_shell_oriented(body, role, flip_faces)
    }

    fn append_body_shell_oriented(
        &mut self,
        body: &Body,
        role: Option<SolidBoundary>,
        flip_faces: bool,
    ) -> Result<(), KernelError> {
        let mut owners = BTreeMap::new();
        let mut v_map = BTreeMap::new();
        for v in &body.vertices {
            v_map.insert(v.id, self.add_vertex(v.point));
        }
        let mut e_map = BTreeMap::new();
        for e in &body.edges {
            let curve = req_curve(body, e.curve)?.clone();
            e_map.insert(
                e.id,
                self.add_edge(curve, [v_map[&e.vertices[0]], v_map[&e.vertices[1]]]),
            );
        }
        for shell in &body.shells {
            let mut shell_faces = Vec::new();
            for face in &shell.faces {
                let surf = req_surface(body, face.surface)?.clone();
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
                // Each independently shelled component has its own local ID space.
                let boundary = role.or_else(|| {
                    crate::solid_boundary::copy_boundary(shell, &mut owners, &mut self.builder)
                });
                self.shells.push(Shell {
                    faces: shell_faces,
                    boundary,
                });
            }
        }
        Ok(())
    }

    fn flush_shell(&mut self) {
        if !self.current_faces.is_empty() {
            self.shells
                .push(Shell::new(std::mem::take(&mut self.current_faces)));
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

// Copying a face, even with its orientation flipped, leaves the edge's
// parameterization on its surface intact. Only an offset changes the geometry.
fn remap_loops(
    loops: &[Loop],
    edge_map: &BTreeMap<EntityId, EntityId>,
    reverse: bool,
) -> Vec<Loop> {
    let mut mapped = loops.to_vec();
    for wire in &mut mapped {
        if reverse {
            wire.coedges.reverse();
        }
        for c in &mut wire.coedges {
            c.edge = edge_map[&c.edge];
            if reverse {
                c.sense = flip_sense(c.sense);
            }
        }
    }
    mapped
}

fn offset_loops(
    loops: &[Loop],
    edge_map: &BTreeMap<EntityId, EntityId>,
    reverse: bool,
) -> Vec<Loop> {
    let mut mapped = remap_loops(loops, edge_map, reverse);
    for c in mapped.iter_mut().flat_map(|l| &mut l.coedges) {
        c.pcurve = None;
    }
    mapped
}
