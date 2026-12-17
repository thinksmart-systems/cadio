//! Exact deterministic B-Rep semantic topology selector evaluation.
//!
//! Evaluates [`FaceSelector`] and [`EdgeSelector`] predicates directly against a [`Body`]'s
//! exact analytic surfaces, face orientation (`Face::sense`), dihedral convexity, and
//! [`TopologyJournal`] lineage without tessellation heuristics or hash-ordered iteration.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::selector::{Axis, EdgeSelector, FaceSelector, SurfaceKindFilter};
use cadio_model::{
    Body, BodyIndex, CurveDef, EntityId, Face, Plane, Point2, Point3, Sense, SurfaceDef,
    TopologyJournal, Vector3,
};

use crate::capability::Capability;
use crate::error::KernelError;
use crate::surface_eval::SurfaceEval;

/// Directional cosine tolerance for axis/normal alignment (~0.8 degrees).
const DIR_TOL: f64 = 1e-4;
/// Normal dot-product margin separating strictly convex/concave edges from smooth/tangent edges.
const CONVEXITY_MARGIN: f64 = 1e-6;

/// Evaluate a [`FaceSelector`] against `body` (and optional `journal`), returning matching
/// face [`EntityId`]s in canonical body face order (shells, then faces).
pub fn select_faces(
    body: &Body,
    journal: Option<&TopologyJournal>,
    selector: &FaceSelector,
) -> Result<Vec<EntityId>, KernelError> {
    selector.validate().map_err(|reason| {
        KernelError::unsupported(
            Capability::FilletVerticalEdges,
            format!("invalid_selector: {reason}"),
        )
    })?;
    let all_faces = collect_body_faces(body);
    let selected = eval_faces(body, &all_faces, journal, selector)?;
    Ok(all_faces
        .iter()
        .filter(|face| selected.contains(&face.id))
        .map(|face| face.id)
        .collect())
}

/// Evaluate a [`FaceSelector`] and refuse with `empty_selection` if zero faces match.
pub fn select_faces_required(
    body: &Body,
    journal: Option<&TopologyJournal>,
    selector: &FaceSelector,
) -> Result<Vec<EntityId>, KernelError> {
    let matched = select_faces(body, journal, selector)?;
    if matched.is_empty() {
        return Err(KernelError::unsupported(
            Capability::FilletVerticalEdges,
            format!("empty_selection: face selector `{selector}` matched 0 faces"),
        ));
    }
    Ok(matched)
}

/// Evaluate an [`EdgeSelector`] against `body` (and optional `journal`), returning matching
/// edge [`EntityId`]s in canonical `body.edges` storage order.
pub fn select_edges(
    body: &Body,
    journal: Option<&TopologyJournal>,
    selector: &EdgeSelector,
) -> Result<Vec<EntityId>, KernelError> {
    selector.validate().map_err(|reason| {
        KernelError::unsupported(
            Capability::FilletVerticalEdges,
            format!("invalid_selector: {reason}"),
        )
    })?;
    let index = body.index();
    let all_faces = collect_body_faces(body);
    let selected = eval_edges(body, &index, &all_faces, journal, selector)?;
    Ok(body
        .edges
        .iter()
        .filter(|edge| selected.contains(&edge.id))
        .map(|edge| edge.id)
        .collect())
}

/// Evaluate an [`EdgeSelector`] and refuse with `empty_selection` if zero edges match.
pub fn select_edges_required(
    body: &Body,
    journal: Option<&TopologyJournal>,
    selector: &EdgeSelector,
) -> Result<Vec<EntityId>, KernelError> {
    let matched = select_edges(body, journal, selector)?;
    if matched.is_empty() {
        return Err(KernelError::unsupported(
            Capability::FilletVerticalEdges,
            format!("empty_selection: edge selector `{selector}` matched 0 edges"),
        ));
    }
    Ok(matched)
}

fn collect_body_faces(body: &Body) -> Vec<&Face> {
    body.shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .collect()
}

fn eval_faces(
    body: &Body,
    all_faces: &[&Face],
    journal: Option<&TopologyJournal>,
    selector: &FaceSelector,
) -> Result<BTreeSet<EntityId>, KernelError> {
    match selector {
        FaceSelector::All => Ok(all_faces.iter().map(|face| face.id).collect()),
        FaceSelector::Top => Ok(faces_with_planar_normal(
            body,
            all_faces,
            Vector3::new(0.0, 0.0, 1.0),
        )),
        FaceSelector::Bottom => Ok(faces_with_planar_normal(
            body,
            all_faces,
            Vector3::new(0.0, 0.0, -1.0),
        )),
        FaceSelector::Front => Ok(faces_with_planar_normal(
            body,
            all_faces,
            Vector3::new(0.0, -1.0, 0.0),
        )),
        FaceSelector::Back => Ok(faces_with_planar_normal(
            body,
            all_faces,
            Vector3::new(0.0, 1.0, 0.0),
        )),
        FaceSelector::Left => Ok(faces_with_planar_normal(
            body,
            all_faces,
            Vector3::new(-1.0, 0.0, 0.0),
        )),
        FaceSelector::Right => Ok(faces_with_planar_normal(
            body,
            all_faces,
            Vector3::new(1.0, 0.0, 0.0),
        )),
        FaceSelector::Sides => {
            let mut out = BTreeSet::new();
            for face in all_faces {
                if is_side_face(body, face) {
                    out.insert(face.id);
                }
            }
            Ok(out)
        }
        FaceSelector::MaxAxis { axis } => Ok(extreme_axis_faces(body, all_faces, *axis, true)),
        FaceSelector::MinAxis { axis } => Ok(extreme_axis_faces(body, all_faces, *axis, false)),
        FaceSelector::CoordGt { axis, value } => {
            let tol = body.tolerance.linear().max(1e-6);
            let mut out = BTreeSet::new();
            for face in all_faces {
                if let Some(centroid) = face_centroid(body, face)
                    && axis_coord(centroid, *axis) > *value + tol
                {
                    out.insert(face.id);
                }
            }
            Ok(out)
        }
        FaceSelector::CoordLt { axis, value } => {
            let tol = body.tolerance.linear().max(1e-6);
            let mut out = BTreeSet::new();
            for face in all_faces {
                if let Some(centroid) = face_centroid(body, face)
                    && axis_coord(centroid, *axis) < *value - tol
                {
                    out.insert(face.id);
                }
            }
            Ok(out)
        }
        FaceSelector::SurfaceKind { surface } => {
            let mut out = BTreeSet::new();
            for face in all_faces {
                if let Some(def) = body.surface(face.surface)
                    && matches_surface_kind(def, *surface)
                {
                    out.insert(face.id);
                }
            }
            Ok(out)
        }
        FaceSelector::Bore => {
            let mut out = BTreeSet::new();
            for face in all_faces {
                if matches!(
                    body.surface(face.surface),
                    Some(SurfaceDef::Cylinder { .. })
                ) && face.sense == Sense::Reversed
                {
                    out.insert(face.id);
                }
            }
            Ok(out)
        }
        FaceSelector::Boss => {
            let mut out = BTreeSet::new();
            for face in all_faces {
                if matches!(
                    body.surface(face.surface),
                    Some(SurfaceDef::Cylinder { .. })
                ) && face.sense == Sense::Forward
                {
                    out.insert(face.id);
                }
            }
            Ok(out)
        }
        FaceSelector::CreatedBy { feature } => {
            let descendants = resolve_feature_descendants(journal, feature, &selector.to_string())?;
            let desc_set: BTreeSet<EntityId> = descendants.into_iter().collect();
            let mut out = BTreeSet::new();
            for face in all_faces {
                if desc_set.contains(&face.id) {
                    out.insert(face.id);
                }
            }
            Ok(out)
        }
        FaceSelector::And { selectors } => {
            let mut iter = selectors.iter();
            let Some(first) = iter.next() else {
                return Ok(BTreeSet::new());
            };
            let mut acc = eval_faces(body, all_faces, journal, first)?;
            for child in iter {
                let next = eval_faces(body, all_faces, journal, child)?;
                acc = acc.intersection(&next).copied().collect();
            }
            Ok(acc)
        }
        FaceSelector::Or { selectors } => {
            let mut acc = BTreeSet::new();
            for child in selectors {
                let next = eval_faces(body, all_faces, journal, child)?;
                acc.extend(next);
            }
            Ok(acc)
        }
        FaceSelector::Not { selector: inner } => {
            let excluded = eval_faces(body, all_faces, journal, inner)?;
            let mut out = BTreeSet::new();
            for face in all_faces {
                if !excluded.contains(&face.id) {
                    out.insert(face.id);
                }
            }
            Ok(out)
        }
    }
}

fn eval_edges(
    body: &Body,
    index: &BodyIndex,
    all_faces: &[&Face],
    journal: Option<&TopologyJournal>,
    selector: &EdgeSelector,
) -> Result<BTreeSet<EntityId>, KernelError> {
    match selector {
        EdgeSelector::All => Ok(body.edges.iter().map(|edge| edge.id).collect()),
        EdgeSelector::Vertical => {
            let mut out = BTreeSet::new();
            for edge in &body.edges {
                if is_vertical_edge(body, edge.id) {
                    out.insert(edge.id);
                }
            }
            Ok(out)
        }
        EdgeSelector::Horizontal => {
            let mut out = BTreeSet::new();
            for edge in &body.edges {
                if is_horizontal_edge(body, edge.id) {
                    out.insert(edge.id);
                }
            }
            Ok(out)
        }
        EdgeSelector::TopRim => {
            let top = eval_faces(body, all_faces, journal, &FaceSelector::Top)?;
            Ok(edges_on_face_set(body, index, &top))
        }
        EdgeSelector::BottomRim => {
            let bottom = eval_faces(body, all_faces, journal, &FaceSelector::Bottom)?;
            Ok(edges_on_face_set(body, index, &bottom))
        }
        EdgeSelector::OuterRim => {
            let caps = eval_faces(
                body,
                all_faces,
                journal,
                &FaceSelector::Or {
                    selectors: vec![FaceSelector::Top, FaceSelector::Bottom],
                },
            )?;
            let mut out = BTreeSet::new();
            for face in all_faces {
                if caps.contains(&face.id)
                    && let Some(outer) = face.outer_loop()
                {
                    for coedge in &outer.coedges {
                        out.insert(coedge.edge);
                    }
                }
            }
            Ok(out)
        }
        EdgeSelector::Convex => {
            let mut out = BTreeSet::new();
            for edge in &body.edges {
                let dihedral = classify_edge_dihedral(body, index, all_faces, edge.id)?;
                if dihedral.kind == DihedralKind::Convex {
                    out.insert(edge.id);
                }
            }
            Ok(out)
        }
        EdgeSelector::Concave => {
            let mut out = BTreeSet::new();
            for edge in &body.edges {
                let dihedral = classify_edge_dihedral(body, index, all_faces, edge.id)?;
                if dihedral.kind == DihedralKind::Concave {
                    out.insert(edge.id);
                }
            }
            Ok(out)
        }
        EdgeSelector::Sharp { min_deg } => {
            let mut out = BTreeSet::new();
            for edge in &body.edges {
                let dihedral = classify_edge_dihedral(body, index, all_faces, edge.id)?;
                if dihedral.turning_deg >= *min_deg - 1e-6 {
                    out.insert(edge.id);
                }
            }
            Ok(out)
        }
        EdgeSelector::SeamOf { feature } => {
            let descendants = resolve_feature_descendants(journal, feature, &selector.to_string())?;
            let desc_set: BTreeSet<EntityId> = descendants.into_iter().collect();
            let mut out = BTreeSet::new();
            for edge in &body.edges {
                let faces = index.faces_of_edge(edge.id);
                if faces.len() == 2 {
                    let a_in = desc_set.contains(&faces[0]);
                    let b_in = desc_set.contains(&faces[1]);
                    if a_in != b_in {
                        out.insert(edge.id);
                    }
                }
            }
            Ok(out)
        }
        EdgeSelector::OnFaces { faces } => {
            let face_set = eval_faces(body, all_faces, journal, faces)?;
            Ok(edges_on_face_set(body, index, &face_set))
        }
        EdgeSelector::Between { a, b } => {
            let set_a = eval_faces(body, all_faces, journal, a)?;
            let set_b = eval_faces(body, all_faces, journal, b)?;
            let mut out = BTreeSet::new();
            for edge in &body.edges {
                let faces = index.faces_of_edge(edge.id);
                if faces.len() == 2
                    && ((set_a.contains(&faces[0]) && set_b.contains(&faces[1]))
                        || (set_a.contains(&faces[1]) && set_b.contains(&faces[0])))
                {
                    out.insert(edge.id);
                }
            }
            Ok(out)
        }
        EdgeSelector::And { selectors } => {
            let mut iter = selectors.iter();
            let Some(first) = iter.next() else {
                return Ok(BTreeSet::new());
            };
            let mut acc = eval_edges(body, index, all_faces, journal, first)?;
            for child in iter {
                let next = eval_edges(body, index, all_faces, journal, child)?;
                acc = acc.intersection(&next).copied().collect();
            }
            Ok(acc)
        }
        EdgeSelector::Or { selectors } => {
            let mut acc = BTreeSet::new();
            for child in selectors {
                let next = eval_edges(body, index, all_faces, journal, child)?;
                acc.extend(next);
            }
            Ok(acc)
        }
        EdgeSelector::Not { selector: inner } => {
            let excluded = eval_edges(body, index, all_faces, journal, inner)?;
            let mut out = BTreeSet::new();
            for edge in &body.edges {
                if !excluded.contains(&edge.id) {
                    out.insert(edge.id);
                }
            }
            Ok(out)
        }
    }
}

fn resolve_feature_descendants(
    journal: Option<&TopologyJournal>,
    feature: &str,
    selector_label: &str,
) -> Result<Vec<EntityId>, KernelError> {
    let Some(journal) = journal else {
        return Err(KernelError::unsupported(
            Capability::FilletVerticalEdges,
            format!(
                "unknown_feature: topology journal unavailable for feature `{feature}` in `{selector_label}`"
            ),
        ));
    };
    journal.surviving_descendants(feature).ok_or_else(|| {
        KernelError::unsupported(
            Capability::FilletVerticalEdges,
            format!("unknown_feature: feature `{feature}` not found in topology lineage for `{selector_label}`"),
        )
    })
}

fn faces_with_planar_normal(
    body: &Body,
    all_faces: &[&Face],
    target: Vector3,
) -> BTreeSet<EntityId> {
    let mut out = BTreeSet::new();
    for face in all_faces {
        if let Some(SurfaceDef::Plane { normal, .. }) = body.surface(face.surface)
            && let Some(unit_normal) = (*normal * face.sense.sign()).normalized()
            && unit_normal.dot(target) >= 1.0 - DIR_TOL
        {
            out.insert(face.id);
        }
    }
    out
}

fn is_side_face(body: &Body, face: &Face) -> bool {
    match body.surface(face.surface) {
        Some(SurfaceDef::Plane { normal, .. }) => {
            normal.normalized().is_some_and(|n| n.z.abs() <= DIR_TOL)
        }
        Some(SurfaceDef::Cylinder { axis, .. }) => axis
            .normalized()
            .is_some_and(|a| a.z.abs() >= 1.0 - DIR_TOL),
        Some(surface) => {
            if let Some(centroid) = face_centroid(body, face)
                && let Some(normal) = analytic_outward_normal(surface, face.sense, centroid)
            {
                normal.z.abs() <= DIR_TOL
            } else {
                false
            }
        }
        None => false,
    }
}

fn extreme_axis_faces(
    body: &Body,
    all_faces: &[&Face],
    axis: Axis,
    is_max: bool,
) -> BTreeSet<EntityId> {
    let tol = body.tolerance.linear().max(1e-5);
    let mut scored: Vec<(EntityId, f64)> = Vec::with_capacity(all_faces.len());
    let mut best = if is_max {
        f64::NEG_INFINITY
    } else {
        f64::INFINITY
    };
    for face in all_faces {
        let Some(centroid) = face_centroid(body, face) else {
            continue;
        };
        let coord = axis_coord(centroid, axis);
        if is_max {
            if coord > best {
                best = coord;
            }
        } else if coord < best {
            best = coord;
        }
        scored.push((face.id, coord));
    }
    let mut out = BTreeSet::new();
    if !best.is_finite() {
        return out;
    }
    for (id, coord) in scored {
        if (coord - best).abs() <= tol {
            out.insert(id);
        }
    }
    out
}

fn axis_coord(point: Point3, axis: Axis) -> f64 {
    match axis {
        Axis::X => point.x,
        Axis::Y => point.y,
        Axis::Z => point.z,
    }
}

fn matches_surface_kind(surface: &SurfaceDef, filter: SurfaceKindFilter) -> bool {
    matches!(
        (surface, filter),
        (SurfaceDef::Plane { .. }, SurfaceKindFilter::Plane)
            | (SurfaceDef::Cylinder { .. }, SurfaceKindFilter::Cylinder)
            | (SurfaceDef::Cone { .. }, SurfaceKindFilter::Cone)
            | (SurfaceDef::Sphere { .. }, SurfaceKindFilter::Sphere)
            | (SurfaceDef::Torus { .. }, SurfaceKindFilter::Torus)
            | (SurfaceDef::Nurbs(..), SurfaceKindFilter::Nurbs)
    )
}

fn face_centroid(body: &Body, face: &Face) -> Option<Point3> {
    let mut edge_counts: BTreeMap<EntityId, usize> = BTreeMap::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            *edge_counts.entry(coedge.edge).or_insert(0) += 1;
        }
    }
    let has_non_seam = edge_counts.values().any(|&c| c == 1);

    let mut sum = Vector3::ZERO;
    let mut count = 0usize;
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            if has_non_seam && edge_counts.get(&coedge.edge).copied().unwrap_or(0) > 1 {
                continue;
            }
            if let Some(edge) = body.edge(coedge.edge)
                && let Some(curve) = body.curve(edge.curve)
            {
                let samples: &[f64] = match curve {
                    CurveDef::Line { .. } => &[0.5],
                    _ => &[0.125, 0.375, 0.625, 0.875],
                };
                let mut edge_sum = Vector3::ZERO;
                for &t in samples {
                    edge_sum = edge_sum + Vector3::from(curve.point_at(t));
                }
                let inv_samples = 1.0 / (samples.len() as f64);
                sum = sum + edge_sum * inv_samples;
                count += 1;
            }
        }
    }
    if count == 0 {
        return None;
    }
    let inv = 1.0 / (count as f64);
    Some(Point3::new(sum.x * inv, sum.y * inv, sum.z * inv))
}

fn edges_on_face_set(
    body: &Body,
    index: &BodyIndex,
    face_set: &BTreeSet<EntityId>,
) -> BTreeSet<EntityId> {
    let mut out = BTreeSet::new();
    for edge in &body.edges {
        if index
            .faces_of_edge(edge.id)
            .iter()
            .any(|fid| face_set.contains(fid))
        {
            out.insert(edge.id);
        }
    }
    out
}

fn is_vertical_edge(body: &Body, edge_id: EntityId) -> bool {
    let Some(edge) = body.edge(edge_id) else {
        return false;
    };
    let Some(CurveDef::Line { direction, .. }) = body.curve(edge.curve) else {
        return false;
    };
    direction
        .normalized()
        .is_some_and(|dir| dir.z.abs() >= 1.0 - DIR_TOL)
}

fn is_horizontal_edge(body: &Body, edge_id: EntityId) -> bool {
    let Some(edge) = body.edge(edge_id) else {
        return false;
    };
    let Some(curve) = body.curve(edge.curve) else {
        return false;
    };
    match curve {
        CurveDef::Line { direction, .. } => direction
            .normalized()
            .is_some_and(|dir| dir.z.abs() <= DIR_TOL),
        CurveDef::Circle { normal, .. } | CurveDef::Ellipse { normal, .. } => normal
            .normalized()
            .is_some_and(|n| n.z.abs() >= 1.0 - DIR_TOL),
        CurveDef::Nurbs(_) | CurveDef::CylinderSeam { .. } => {
            let tol = body.tolerance.linear().max(1e-5);
            let z0 = curve.point_at(0.0).z;
            [0.25, 0.5, 0.75, 1.0]
                .iter()
                .all(|&t| (curve.point_at(t).z - z0).abs() <= tol)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DihedralKind {
    Convex,
    Concave,
    Smooth,
}

#[derive(Clone, Copy, Debug)]
struct EdgeDihedral {
    kind: DihedralKind,
    turning_deg: f64,
}

fn classify_edge_dihedral(
    body: &Body,
    index: &BodyIndex,
    all_faces: &[&Face],
    edge_id: EntityId,
) -> Result<EdgeDihedral, KernelError> {
    let face_ids = index.faces_of_edge(edge_id);
    if face_ids.len() == 1
        && let Some(face) = find_face_in(all_faces, face_ids[0])
        && is_periodic_seam_edge(face, edge_id)
    {
        return Ok(EdgeDihedral {
            kind: DihedralKind::Smooth,
            turning_deg: 0.0,
        });
    }
    if face_ids.len() != 2 {
        return Err(KernelError::unsupported(
            Capability::FilletVerticalEdges,
            format!(
                "dihedral classification requires a manifold edge (valence 2); edge {} has valence {}",
                edge_id,
                face_ids.len()
            ),
        ));
    }
    let face0 = find_face_in(all_faces, face_ids[0]).ok_or(KernelError::Degenerate {
        what: "edge references missing face",
    })?;
    let face1 = find_face_in(all_faces, face_ids[1]).ok_or(KernelError::Degenerate {
        what: "edge references missing face",
    })?;
    let surface0 = body.surface(face0.surface).ok_or(KernelError::Degenerate {
        what: "face references missing surface",
    })?;
    let surface1 = body.surface(face1.surface).ok_or(KernelError::Degenerate {
        what: "face references missing surface",
    })?;
    ensure_analytic_for_dihedral(surface0, edge_id)?;
    ensure_analytic_for_dihedral(surface1, edge_id)?;

    let edge = body.edge(edge_id).ok_or(KernelError::Degenerate {
        what: "missing edge in body",
    })?;
    let curve = body.curve(edge.curve).ok_or(KernelError::Degenerate {
        what: "edge references missing curve",
    })?;
    let mid = curve.point_at(0.5);
    let tangent = edge_tangent_at(curve, 0.5).ok_or_else(|| {
        KernelError::unsupported(
            Capability::FilletVerticalEdges,
            format!("dihedral classification refused degenerate zero tangent on edge {edge_id}"),
        )
    })?;

    let n0 = analytic_outward_normal(surface0, face0.sense, mid).ok_or_else(|| {
        KernelError::unsupported(
            Capability::FilletVerticalEdges,
            format!(
                "dihedral classification could not evaluate outward normal on face {}",
                face0.id
            ),
        )
    })?;
    let n1 = analytic_outward_normal(surface1, face1.sense, mid).ok_or_else(|| {
        KernelError::unsupported(
            Capability::FilletVerticalEdges,
            format!(
                "dihedral classification could not evaluate outward normal on face {}",
                face1.id
            ),
        )
    })?;

    let turning_deg = n0.dot(n1).clamp(-1.0, 1.0).acos().to_degrees();
    if turning_deg <= 1e-3 {
        return Ok(EdgeDihedral {
            kind: DihedralKind::Smooth,
            turning_deg,
        });
    }

    let inward0 = inward_direction_into_face(body, face0, n0, tangent, mid).ok_or_else(|| {
            KernelError::unsupported(
                Capability::FilletVerticalEdges,
                format!(
                    "dihedral classification could not determine interior side of face {} at edge {edge_id}",
                    face0.id
                ),
            )
        },
    )?;

    let dot = inward0.dot(n1);
    let kind = if dot < -CONVEXITY_MARGIN {
        DihedralKind::Convex
    } else if dot > CONVEXITY_MARGIN {
        DihedralKind::Concave
    } else {
        DihedralKind::Smooth
    };
    Ok(EdgeDihedral { kind, turning_deg })
}

fn ensure_analytic_for_dihedral(
    surface: &SurfaceDef,
    edge_id: EntityId,
) -> Result<(), KernelError> {
    match surface {
        SurfaceDef::Plane { .. }
        | SurfaceDef::Cylinder { .. }
        | SurfaceDef::Cone { .. }
        | SurfaceDef::Sphere { .. }
        | SurfaceDef::Torus { .. } => Ok(()),
        SurfaceDef::Nurbs(_)
        | SurfaceDef::Extrusion { .. }
        | SurfaceDef::Revolution { .. }
        | SurfaceDef::Offset { .. } => Err(KernelError::unsupported(
            Capability::FilletVerticalEdges,
            format!(
                "free-form dihedral classification on edge {edge_id} is outside the analytic closure"
            ),
        )),
    }
}

fn find_face_in<'a>(faces: &[&'a Face], id: EntityId) -> Option<&'a Face> {
    faces.iter().copied().find(|face| face.id == id)
}

/// Return `true` when `edge_id` is a periodic surface seam traversed both `Forward` and
/// `Reversed` by `face` (for example the longitudinal seam of a full cylinder).
fn is_periodic_seam_edge(face: &Face, edge_id: EntityId) -> bool {
    let mut forward = false;
    let mut reversed = false;
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            if coedge.edge == edge_id {
                match coedge.sense {
                    Sense::Forward => forward = true,
                    Sense::Reversed => reversed = true,
                }
            }
        }
    }
    forward && reversed
}

fn edge_tangent_at(curve: &CurveDef, t: f64) -> Option<Vector3> {
    match curve {
        CurveDef::Line { direction, .. } => direction.normalized(),
        CurveDef::Circle {
            normal,
            start,
            span,
            ..
        } => {
            let axis = normal.normalized()?;
            let (right, up) = CurveDef::basis(axis);
            let angle = *start + *span * t;
            let (sin, cos) = angle.sin_cos();
            let dir = (up * cos - right * sin) * span.signum();
            dir.normalized()
        }
        CurveDef::Ellipse {
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
            ..
        } => {
            let axis = normal.normalized()?;
            let x = x_axis.normalized()?;
            let y = axis.cross(x).normalized()?;
            let angle = *start + *span * t;
            let (sin, cos) = angle.sin_cos();
            let dir = (x * (-*major * sin) + y * (*minor * cos)) * span.signum();
            dir.normalized()
        }
        CurveDef::Nurbs(_) | CurveDef::CylinderSeam { .. } => {
            let eps = 1e-4;
            let t0 = (t - eps).max(0.0);
            let t1 = (t + eps).min(1.0);
            if t1 <= t0 {
                return None;
            }
            (curve.point_at(t1) - curve.point_at(t0)).normalized()
        }
    }
}

fn analytic_outward_normal(surface: &SurfaceDef, sense: Sense, point: Point3) -> Option<Vector3> {
    let raw = match surface {
        SurfaceDef::Plane { normal, .. } => normal.normalized()?,
        SurfaceDef::Cylinder { origin, axis, .. } => {
            let axis = axis.normalized()?;
            let offset = point - *origin;
            (offset - axis * offset.dot(axis)).normalized()?
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis = axis.normalized()?;
            let offset = point - *apex;
            let axial = offset.dot(axis);
            let radial_vec = offset - axis * axial;
            let radial = radial_vec.normalized()?;
            // Surface normal of cone r(t) = slope * t points outward as (radial - slope * axis).
            (radial - axis * *slope).normalized()?
        }
        SurfaceDef::Sphere { centre, .. } => (point - *centre).normalized()?,
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            ..
        } => {
            let axis = axis.normalized()?;
            let offset = point - *centre;
            let radial = (offset - axis * offset.dot(axis)).normalized()?;
            let tube_centre = *centre + radial * *major_radius;
            (point - tube_centre).normalized()?
        }
        _ => return None,
    };
    Some(raw * sense.sign())
}

/// Determine which unit vector perpendicular to `tangent` in the tangent plane of `face`
/// points into the interior of `face` at `mid`.
fn inward_direction_into_face(
    body: &Body,
    face: &Face,
    outward: Vector3,
    tangent: Vector3,
    mid: Point3,
) -> Option<Vector3> {
    let perp = outward.cross(tangent).normalized()?;
    match body.surface(face.surface)? {
        SurfaceDef::Plane { origin, normal } => {
            let (x_axis, _) = CurveDef::basis(*normal);
            let plane = Plane::new(*origin, *normal, x_axis);
            inward_planar_face(body, face, plane, perp, mid)
        }
        surface => inward_curved_face(body, face, surface, perp, mid),
    }
}

fn inward_planar_face(
    body: &Body,
    face: &Face,
    plane: Plane,
    perp: Vector3,
    mid: Point3,
) -> Option<Vector3> {
    let slack = body.tolerance.linear().max(1e-9);
    let mut rings: Vec<(Vec<Point2>, bool)> = Vec::with_capacity(face.loops.len());
    let mut min_u = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    let states_holes = face.states_holes();

    for (idx, loop_) in face.loops.iter().enumerate() {
        let pts3 = crate::tessellate::ring_of_loop(body, loop_, body.tolerance);
        let ring2: Vec<Point2> = pts3.into_iter().map(|p| plane.to_2d(p)).collect();
        for p in &ring2 {
            min_u = min_u.min(p.x);
            max_u = max_u.max(p.x);
            min_v = min_v.min(p.y);
            max_v = max_v.max(p.y);
        }
        let is_hole = if states_holes {
            loop_.internal
        } else {
            idx > 0
        };
        rings.push((ring2, is_hole));
    }

    let extent = if min_u.is_finite() {
        (max_u - min_u).hypot(max_v - min_v)
    } else {
        1.0
    };
    let base_step = (extent * 1e-3).max(slack * 32.0);

    for scale in [1.0, 8.0, 0.125] {
        let step = base_step * scale;
        let p_pos = plane.to_2d(mid + perp * step);
        let p_neg = plane.to_2d(mid + perp * -step);
        let in_pos = point_in_planar_face(&rings, p_pos);
        let in_neg = point_in_planar_face(&rings, p_neg);
        match (in_pos, in_neg) {
            (true, false) => return Some(perp),
            (false, true) => return Some(perp * -1.0),
            _ => {}
        }
    }
    None
}

fn point_in_planar_face(rings: &[(Vec<Point2>, bool)], query: Point2) -> bool {
    let mut in_outer = false;
    let mut in_hole = false;
    for (ring, is_hole) in rings {
        if point_in_polygon(ring, query) {
            if *is_hole {
                in_hole = true;
            } else {
                in_outer = true;
            }
        }
    }
    in_outer && !in_hole
}

fn point_in_polygon(ring: &[Point2], query: Point2) -> bool {
    let n = ring.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let pi = ring[i];
        let pj = ring[j];
        let intersects = ((pi.y > query.y) != (pj.y > query.y))
            && (query.x < (pj.x - pi.x) * (query.y - pi.y) / (pj.y - pi.y) + pi.x);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn inward_curved_face(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    perp: Vector3,
    mid: Point3,
) -> Option<Vector3> {
    let tol = body.tolerance.linear().max(1e-6);
    if let Some(domain) = face.domain {
        let step = tol * 100.0;
        let pos_in = surface
            .closest_point(mid + perp * step, Some(domain), tol)
            .map(|proj| proj.distance);
        let neg_in = surface
            .closest_point(mid + perp * -step, Some(domain), tol)
            .map(|proj| proj.distance);
        if let (Some(dp), Some(dn)) = (pos_in, neg_in)
            && (dp - dn).abs() > tol * 0.5
        {
            return Some(if dp < dn { perp } else { perp * -1.0 });
        }
    }
    // Fallback: compare against the face centroid (points from boundary into the curved patch).
    let centroid = face_centroid(body, face)?;
    let to_centroid = centroid - mid;
    let dot = to_centroid.dot(perp);
    if dot.abs() > 1e-9 {
        return Some(if dot > 0.0 { perp } else { perp * -1.0 });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boolean::cut_journalled;
    use crate::capability::Limit;
    use crate::extrude::extrude;
    use cadio_model::nurbs::NurbsSurface;
    use cadio_model::{
        Builder, Coedge, CurveRef, Edge, Loop, Profile, Shell, SurfaceRef, Tolerance, Vertex,
    };

    fn make_box(w: f64, h: f64, d: f64) -> Body {
        let profile = Profile::rectangle(w, h);
        extrude(
            &profile,
            Limit::offset(d * 0.5),
            Limit::offset(d * 0.5),
            Tolerance::default(),
        )
        .expect("extrude box")
    }

    fn make_cylinder(r: f64, d: f64) -> Body {
        let profile = Profile::circle(r);
        extrude(
            &profile,
            Limit::offset(d * 0.5),
            Limit::offset(d * 0.5),
            Tolerance::default(),
        )
        .expect("extrude cylinder")
    }

    fn make_l_bracket() -> Body {
        let profile = Profile::polyline(&[
            Point2::new(0.0, 0.0),
            Point2::new(20.0, 0.0),
            Point2::new(20.0, 6.0),
            Point2::new(6.0, 6.0),
            Point2::new(6.0, 16.0),
            Point2::new(0.0, 16.0),
        ])
        .expect("L-bracket profile");
        extrude(
            &profile,
            Limit::offset(2.0),
            Limit::offset(2.0),
            Tolerance::default(),
        )
        .expect("extrude L-bracket")
    }

    fn make_bored_plate() -> (Body, TopologyJournal) {
        let plate = make_box(20.0, 10.0, 4.0);
        let bore = make_cylinder(2.5, 10.0);
        let (cut_body, mut journal) = cut_journalled(&plate, &bore).expect("cut bore");
        // Tag bore cylindrical face(s) in the journal as created by feature "bore".
        let bore_faces: Vec<EntityId> = cut_body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .filter(|f| {
                matches!(
                    cut_body.surface(f.surface),
                    Some(SurfaceDef::Cylinder { .. })
                ) && f.sense == Sense::Reversed
            })
            .map(|f| f.id)
            .collect();
        journal.tag_feature("bore", bore_faces);
        (cut_body, journal)
    }

    #[test]
    fn box_vertical_convex_and_directional_selectors_are_exact_and_deterministic() {
        let body = make_box(20.0, 10.0, 4.0);
        let sel = EdgeSelector::Vertical.and(EdgeSelector::Convex);
        let first = select_edges(&body, None, &sel).expect("select vertical convex edges");
        let second = select_edges(&body, None, &sel).expect("repeat selection");
        assert_eq!(first.len(), 4);
        assert_eq!(first, second, "byte-identical deterministic repeatability");

        assert_eq!(
            select_faces(&body, None, &FaceSelector::Top)
                .expect("top")
                .len(),
            1
        );
        assert_eq!(
            select_faces(&body, None, &FaceSelector::Bottom)
                .expect("bottom")
                .len(),
            1
        );
        assert_eq!(
            select_faces(&body, None, &FaceSelector::Sides)
                .expect("sides")
                .len(),
            4
        );
        assert_eq!(
            select_faces(&body, None, &FaceSelector::MaxAxis { axis: Axis::X })
                .expect("max x")
                .len(),
            1
        );
        assert_eq!(
            select_faces(&body, None, &FaceSelector::MinAxis { axis: Axis::Y })
                .expect("min y")
                .len(),
            1
        );
        assert_eq!(
            select_edges(&body, None, &EdgeSelector::TopRim)
                .expect("top rim")
                .len(),
            4
        );
        assert_eq!(
            select_edges(&body, None, &EdgeSelector::OuterRim)
                .expect("outer rim")
                .len(),
            8
        );
        assert_eq!(
            select_edges(&body, None, &EdgeSelector::Sharp { min_deg: 89.0 })
                .expect("sharp 90 deg")
                .len(),
            12
        );
    }

    #[test]
    fn cylinder_discriminates_boss_from_bore() {
        let cyl = make_cylinder(5.0, 10.0);
        let bosses = select_faces(&cyl, None, &FaceSelector::Boss).expect("boss");
        let bores = select_faces(&cyl, None, &FaceSelector::Bore).expect("bore");
        assert_eq!(bosses.len(), 1);
        assert!(bores.is_empty());

        // Periodic longitudinal seam on a cylinder is smooth (never fails dihedral classification);
        // convex and sharp selectors cleanly return the two circular cap rims.
        let convex = select_edges(&cyl, None, &EdgeSelector::Convex).expect("cylinder convex");
        let sharp = select_edges(&cyl, None, &EdgeSelector::Sharp { min_deg: 80.0 })
            .expect("cylinder sharp");
        assert_eq!(convex.len(), 2, "top and bottom circular rims");
        assert_eq!(sharp, convex);
    }

    #[test]
    fn bored_plate_seam_of_and_bore_vs_boss() {
        let (plate, journal) = make_bored_plate();
        let bores = select_faces(&plate, Some(&journal), &FaceSelector::Bore).expect("bore");
        let bosses = select_faces(&plate, Some(&journal), &FaceSelector::Boss).expect("boss");
        assert_eq!(bores.len(), 1);
        assert!(bosses.is_empty());

        let created = select_faces(
            &plate,
            Some(&journal),
            &FaceSelector::CreatedBy {
                feature: "bore".to_owned(),
            },
        )
        .expect("created_by bore");
        assert_eq!(created, bores);

        let seam = select_edges(
            &plate,
            Some(&journal),
            &EdgeSelector::SeamOf {
                feature: "bore".to_owned(),
            },
        )
        .expect("seam_of bore");
        assert_eq!(seam.len(), 2, "top and bottom circular bore rims");

        // OuterRim excludes internal hole loops on top and bottom caps (8 outer box edges only).
        let outer = select_edges(&plate, Some(&journal), &EdgeSelector::OuterRim).expect("outer");
        assert_eq!(outer.len(), 8);
        for edge in &seam {
            assert!(!outer.contains(edge));
        }
    }

    #[test]
    fn oblique_hole_plate_resolves_bore_and_elliptical_seam() {
        let plate = make_box(24.0, 16.0, 4.0);
        let tilted_bore = make_cylinder(2.0, 20.0).rotated_about(Axis::Y, 20.0);
        let (cut_body, mut journal) = cut_journalled(&plate, &tilted_bore).expect("oblique cut");
        let bore_faces: Vec<EntityId> = cut_body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .filter(|f| {
                matches!(
                    cut_body.surface(f.surface),
                    Some(SurfaceDef::Cylinder { .. })
                ) && f.sense == Sense::Reversed
            })
            .map(|f| f.id)
            .collect();
        assert!(!bore_faces.is_empty());
        journal.tag_feature("oblique_bore", bore_faces);

        let seam = select_edges(
            &cut_body,
            Some(&journal),
            &EdgeSelector::SeamOf {
                feature: "oblique_bore".to_owned(),
            },
        )
        .expect("seam_of oblique_bore");
        assert_eq!(
            seam.len(),
            2,
            "top and bottom elliptical rims of oblique hole"
        );
    }

    #[test]
    fn l_bracket_distinguishes_convex_and_concave_vertical_edges() {
        let bracket = make_l_bracket();
        let convex = select_edges(
            &bracket,
            None,
            &EdgeSelector::Vertical.and(EdgeSelector::Convex),
        )
        .expect("convex vertical");
        let concave = select_edges(
            &bracket,
            None,
            &EdgeSelector::Vertical.and(EdgeSelector::Concave),
        )
        .expect("concave vertical");
        assert_eq!(convex.len(), 5, "L-bracket has 5 convex vertical corners");
        assert_eq!(
            concave.len(),
            1,
            "L-bracket has 1 concave reflex vertical corner"
        );
    }

    #[test]
    fn negative_controls_empty_unknown_and_freeform_unsupported() {
        let body = make_box(10.0, 10.0, 4.0);

        // 1. Empty selection refusal
        let err =
            select_faces_required(&body, None, &FaceSelector::Bore).expect_err("box has no bore");
        assert!(err.to_string().contains("empty_selection"));

        // 2. Unknown feature_id refusal
        let empty_journal = TopologyJournal::default();
        let err = select_edges(
            &body,
            Some(&empty_journal),
            &EdgeSelector::SeamOf {
                feature: "ghost_feature".to_owned(),
            },
        )
        .expect_err("unknown feature");
        assert!(err.to_string().contains("unknown_feature"));
        assert!(err.to_string().contains("ghost_feature"));

        // 3. Free-form NURBS dihedral classification refuses with KernelError::Unsupported
        let mut b = Builder::new();
        let v0 = Vertex {
            id: b.id(),
            point: Point3::new(0.0, 0.0, 0.0),
            tolerance: Tolerance::default(),
        };
        let v1 = Vertex {
            id: b.id(),
            point: Point3::new(10.0, 0.0, 0.0),
            tolerance: Tolerance::default(),
        };
        let edge_id = b.id();
        let f0_id = b.id();
        let f1_id = b.id();
        let nurbs = NurbsSurface::new(
            1,
            1,
            vec![
                vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 10.0, 0.0)],
                vec![Point3::new(10.0, 0.0, 0.0), Point3::new(10.0, 10.0, 0.0)],
            ],
            vec![vec![1.0, 1.0], vec![1.0, 1.0]],
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("nurbs surface");
        let freeform_body = Body {
            id: b.id(),
            kind: cadio_model::BodyKind::Sheet,
            sweep: None,
            shells: vec![Shell::new(vec![
                Face {
                    id: f0_id,
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop::outer(vec![Coedge {
                        edge: edge_id,
                        sense: Sense::Forward,
                        pcurve: None,
                    }])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: f1_id,
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![Loop::outer(vec![Coedge {
                        edge: edge_id,
                        sense: Sense::Reversed,
                        pcurve: None,
                    }])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ])],
            edges: vec![Edge {
                id: edge_id,
                curve: CurveRef(0),
                vertices: [v0.id, v1.id],
                tolerance: Tolerance::default(),
            }],
            vertices: vec![v0, v1],
            surfaces: vec![
                SurfaceDef::nurbs(nurbs),
                SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0)),
            ],
            curves: vec![CurveDef::Line {
                origin: Point3::new(0.0, 0.0, 0.0),
                direction: Vector3::new(1.0, 0.0, 0.0),
                length: 10.0,
            }],
            tolerance: Tolerance::default(),
        };
        let err = select_edges(&freeform_body, None, &EdgeSelector::Convex)
            .expect_err("free-form dihedral must refuse");
        assert!(matches!(err, KernelError::Unsupported { .. }));
        assert!(err.to_string().contains("outside the analytic closure"));
    }

    #[test]
    fn face_centroid_is_orientation_independent_for_centered_extrusion() {
        // `make_box` extrudes symmetrically from Z = -2 to Z = +2, so all four side faces
        // are centered at Z = 0.
        let body = make_box(10.0, 8.0, 4.0);

        let sides_lt_zero = FaceSelector::And {
            selectors: vec![
                FaceSelector::Sides,
                FaceSelector::CoordLt {
                    axis: Axis::Z,
                    value: 0.0,
                },
            ],
        };
        let selected = select_faces(&body, None, &sides_lt_zero).expect("sides coord_lt");
        assert!(
            selected.is_empty(),
            "side faces centered at Z = 0 must not match coord_lt(Z, 0.0): {selected:?}"
        );

        // Reversing every stored line curve must not change centroid-based selection.
        let mut reversed = body.clone();
        for curve in &mut reversed.curves {
            if let CurveDef::Line {
                origin,
                direction,
                length,
            } = curve
            {
                *origin = Point3::new(
                    origin.x + direction.x * *length,
                    origin.y + direction.y * *length,
                    origin.z + direction.z * *length,
                );
                *direction = Vector3::new(-direction.x, -direction.y, -direction.z);
            }
        }
        let sides_lt_eps = FaceSelector::And {
            selectors: vec![
                FaceSelector::Sides,
                FaceSelector::CoordLt {
                    axis: Axis::Z,
                    value: 1e-3,
                },
            ],
        };
        let before = select_faces(&body, None, &sides_lt_eps).expect("before");
        let after = select_faces(&reversed, None, &sides_lt_eps).expect("after");
        assert_eq!(before.len(), 4);
        assert_eq!(before, after);
    }
}
